//! Checked standard interfaces for hosted sockets.

use super::io::{io_function, params, trait_ref};
use super::*;
use ParamIntent::{Mut, Read};

impl Checker<'_> {
    fn net_struct(&mut self, name: &str, value: bool, fields: &[(&str, Type)]) -> StructId {
        let id = StructId(self.checked.structs.len());
        let span = builtin_span();
        self.checked.structs.push(CheckedStruct {
            name: name.into(),
            is_pub: true,
            is_view: false,
            repr_c: false,
            is_hash: value,
            is_copy: value,
            is_clone: value,
            is_equal: value,
            is_order: false,
            is_debug: value,
            generics: GenericParams::default(),
            fields: fields
                .iter()
                .map(|(name, ty)| CheckedField {
                    name: (*name).into(),
                    ty: ty.clone(),
                    is_pub: false,
                    span,
                })
                .collect(),
            regions: vec![],
            span,
        });
        id
    }

    pub(super) fn resolve_net(&self, name: &str) -> Option<Declaration> {
        let net = self.checked.builtins.net?;
        Some(Declaration::Struct(match name {
            "SocketAddr" => net.address,
            "TcpListener" => net.listener,
            "TcpStream" => net.stream,
            "UdpSocket" => net.udp,
            _ => return None,
        }))
    }

    pub(super) fn register_net(&mut self) {
        use NetOp::*;
        // Keep the native ABI private. The address fields are canonical, so
        // the ordinary checked derives implement equality and hashing.
        let address = self.net_struct(
            "SocketAddr",
            true,
            &[("hi", Type::U64), ("lo", Type::U64), ("meta", Type::U64)],
        );
        let fd = [("fd", Type::I32)];
        let listener = self.net_struct("TcpListener", false, &fd);
        let stream = self.net_struct("TcpStream", false, &fd);
        let udp = self.net_struct("UdpSocket", false, &fd);
        self.checked.builtins.net = Some(NetBuiltins {
            address,
            listener,
            stream,
            udp,
        });
        let [address, listener, stream, udp] =
            [address, listener, stream, udp].map(|id| Type::Struct(id, vec![]));
        let b = self.checked.builtins;
        let error = Type::Enum(b.io_error_enum, vec![]);
        let fallible = Some(error.clone());
        let bytes = Type::Span(Box::new(Type::U8));
        let mut_bytes = Type::MutSpan(Box::new(Type::U8));
        let endpoint = ("addr", Read, address.clone());
        let listener_ref = ("self", Read, listener.clone());
        let stream_ref = ("self", Read, stream.clone());
        let stream_mut = ("self", Mut, stream.clone());
        let udp_ref = ("self", Read, udp.clone());
        let udp_mut = ("self", Mut, udp.clone());
        let buffer = ("buf", Mut, mut_bytes.clone());
        let input = ("input", Read, bytes.clone());
        let mut method = |owner: &Type, name, op, ps: &[(&str, ParamIntent, Type)], ret, err| {
            self.primitive(
                BuiltinOp::Net(op),
                Some(owner.clone()),
                io_function(name, params(ps), ret, err),
                None,
            )
        };
        method(
            &address,
            "v4",
            V4,
            &[
                ("a", Read, Type::U8),
                ("b", Read, Type::U8),
                ("c", Read, Type::U8),
                ("d", Read, Type::U8),
                ("port", Read, Type::U16),
            ],
            address.clone(),
            None,
        );
        method(
            &address,
            "parse",
            Parse,
            &[("s", Read, Type::Str)],
            address.clone(),
            fallible.clone(),
        );
        method(
            &address,
            "port",
            Port,
            &[("self", Read, address.clone())],
            Type::U16,
            None,
        );
        let format = method(
            &address,
            "format_into",
            Format,
            &[("self", Read, address.clone()), buffer.clone()],
            Type::Int,
            None,
        );
        for (owner, tcp) in [(&listener, true), (&udp, false)] {
            method(
                owner,
                "bind",
                Bind { tcp },
                std::slice::from_ref(&endpoint),
                owner.clone(),
                fallible.clone(),
            );
        }
        for (owner, receiver) in [
            (&listener, &listener_ref),
            (&stream, &stream_ref),
            (&udp, &udp_ref),
        ] {
            method(
                owner,
                "local_addr",
                Addr { peer: false },
                std::slice::from_ref(receiver),
                address.clone(),
                fallible.clone(),
            );
            method(
                owner,
                "close",
                Close,
                &[("self", Mut, owner.clone())],
                Type::Void,
                fallible.clone(),
            );
        }
        method(
            &listener,
            "accept",
            Accept,
            &[listener_ref],
            Type::Tuple(vec![stream.clone(), address.clone()]),
            fallible.clone(),
        );
        method(
            &stream,
            "connect",
            Connect,
            std::slice::from_ref(&endpoint),
            stream.clone(),
            fallible.clone(),
        );
        method(
            &stream,
            "peer_addr",
            Addr { peer: true },
            &[stream_ref],
            address.clone(),
            fallible.clone(),
        );
        method(
            &stream,
            "read_into",
            ReadInto,
            &[stream_mut.clone(), buffer.clone()],
            Type::Int,
            fallible.clone(),
        );
        method(
            &udp,
            "send_to",
            SendTo,
            &[udp_ref, ("data", Read, bytes), endpoint],
            Type::Int,
            fallible.clone(),
        );
        method(
            &udp,
            "recv_from",
            RecvFrom,
            &[udp_mut, buffer],
            Type::Tuple(vec![Type::Int, address.clone()]),
            fallible.clone(),
        );
        self.checked.functions[format.0].is_pub = false;
        self.register_reader(stream.clone(), BuiltinOp::Net(ReadInto));

        let error_binding = vec![("Error".into(), error.clone())];
        let write_all = self.primitive(
            BuiltinOp::Net(WriteAll),
            None,
            io_function(
                "write_all",
                params(&[stream_mut.clone(), input.clone()]),
                Type::Void,
                fallible.clone(),
            ),
            None,
        );
        self.io_impl(
            stream.clone(),
            trait_ref(b.write_trait),
            error_binding.clone(),
            write_all,
        );
        let flush = self.primitive(
            BuiltinOp::Net(Flush),
            None,
            io_function(
                "flush",
                params(std::slice::from_ref(&stream_mut)),
                Type::Void,
                fallible,
            ),
            None,
        );
        self.io_impl(stream.clone(), trait_ref(b.output_trait), vec![], flush);
        let write_some = self.primitive(
            BuiltinOp::Net(WriteSome),
            None,
            io_function(
                "write_some",
                params(&[stream_mut, input]),
                Type::Tuple(vec![Type::Int, Type::result(Type::Void, error)]),
                None,
            ),
            None,
        );
        self.io_impl(
            stream.clone(),
            trait_ref(b.progress_write_trait),
            error_binding,
            write_some,
        );
        // ProgressWrite.write_progress uses its ordinary checked default.
        for resource in [listener, stream, udp] {
            let drop = self.primitive(
                BuiltinOp::Net(Drop),
                None,
                io_function(
                    "drop",
                    params(&[("self", Mut, resource.clone())]),
                    Type::Void,
                    None,
                ),
                None,
            );
            self.io_impl(resource, trait_ref(b.drop_trait), vec![], drop);
        }

        let mut display = io_function(
            "display",
            params(&[
                ("self", Read, address.clone()),
                ("sink", Mut, Type::Param(0)),
            ]),
            Type::Void,
            Some(Type::AssocProj {
                base: Box::new(Type::Param(0)),
                trait_ref: trait_ref(b.text_sink_trait),
                assoc: "Error".into(),
            }),
        );
        display.generics.params.push(GenericParam {
            name: "S".into(),
            bounds: vec![trait_ref(b.text_sink_trait)],
            implicit: false,
            const_ty: None,
            default: None,
        });
        self.check_io_body(
            &mut display,
            r#"
            fn body() {
                var buf: Array[u8, 64] = [0; 64]
                let n = self.format_into(mut buf)
                let text = Str.try_from_bytes(buf.span().slice(..n)) catch _ => { assert(false); return }
                sink.write_str(text)?
            }
        "#,
        );
        let display = self.push_io_function(display);
        self.io_impl(address, trait_ref(b.display_trait), vec![], display);
    }
}
