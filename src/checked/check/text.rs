use super::io::{io_function, params, trait_ref};
use super::*;
use ParamIntent::{Mut, Read, Take};

impl Builtins {
    fn text_join(self) -> FnId {
        FnId(self.env_args.0 + 1)
    }

    // The parse errors form a contiguous pair, checked at registration.
    pub(in crate::checked) fn parse_float_error(self) -> EnumId {
        EnumId(self.parse_int_error.0 + 1)
    }
}

pub(super) fn declarations(b: Builtins) -> impl IntoIterator<Item = (&'static str, Declaration)> {
    use Declaration::*;
    [
        ("Utf8Error", Enum(b.utf8_error)),
        ("ParseIntError", Enum(b.parse_int_error)),
        ("ParseFloatError", Enum(b.parse_float_error())),
        ("Str", Text(TextType::Str)),
        ("Bytes", Text(TextType::Bytes)),
        ("Text", Text(TextType::Text)),
        ("TextBuilder", Text(TextType::Builder)),
        ("TextSink", Trait(b.text_sink_trait)),
        ("Display", Trait(b.display_trait)),
        ("join", Function(b.text_join())),
    ]
}

impl Checker<'_> {
    pub(super) fn register_presentation(&mut self) {
        let span = builtin_span();
        let sink = TraitId(self.checked.traits.len());
        let display = TraitId(sink.0 + 1);
        let projection = |base, id| Type::AssocProj {
            base: Box::new(base),
            trait_ref: trait_ref(id),
            assoc: "Error".into(),
        };
        let bound = |name: &str, id| GenericParams {
            params: vec![GenericParam {
                callable: None,
                name: name.into(),
                bounds: vec![trait_ref(id)],
                implicit: false,
                const_ty: None,
                default: None,
            }],
            predicates: vec![],
        };
        let sink_method =
            |receiver: Type| params(&[("self", Mut, receiver), ("text", Read, Type::Str)]);
        let display_method =
            |receiver: Type, sink: Type| params(&[("self", Read, receiver), ("sink", Mut, sink)]);
        for (name, associated, method, generics, ps, error) in [
            (
                "TextSink",
                vec![CheckedAssocType {
                    name: "Error".into(),
                    bounds: vec![trait_ref(self.checked.builtins.storable_trait)],
                    span,
                }],
                "write_str",
                GenericParams::default(),
                sink_method(Type::Param(0)),
                projection(Type::Param(0), sink),
            ),
            (
                "Display",
                vec![],
                "display",
                bound("S", sink),
                display_method(Type::Param(0), Type::Param(1)),
                projection(Type::Param(1), sink),
            ),
        ] {
            self.checked.traits.push(CheckedTrait {
                name: name.into(),
                is_pub: true,
                is_builtin: true,
                generics: GenericParams::default(),
                supertraits: vec![],
                defaults: vec![],
                assoc_types: associated,
                methods: vec![CheckedTraitMethod {
                    lending: Default::default(),
                    name: method.into(),
                    portable: false,
                    generics,
                    params: ps,
                    return_ty: Type::Void,
                    result_header_err: Some(error),
                    from_sources: vec![],
                    default_body: None,
                    span,
                }],
                span,
            });
        }
        self.checked.builtins.text_sink_trait = sink;
        self.checked.builtins.display_trait = display;
        let b = self.checked.builtins;
        let mut debug = self.checked.traits[display.0].methods[0].clone();
        debug.name = "debug".into();
        self.checked.traits[b.debug_trait.0]
            .methods
            .push(debug.clone());
        self.checked.traits[b.structural_debug().0]
            .methods
            .push(debug.clone());
        let provider = bound("T", b.debug_trait);
        let mut f = io_function("debug", debug.params, Type::Void, debug.result_header_err);
        f.impl_generic_count = 1;
        f.generics = provider.clone();
        f.generics.params.extend(debug.generics.params);
        // The display intrinsic specializes TextSink.write_str. A third,
        // constant operand requests structural rendering rather than display.
        let id = self.primitive(BuiltinOp::DisplayScalar(None), None, f, None);
        self.primitive_flag(id, true);
        self.io_impl(Type::Param(0), trait_ref(b.structural_debug()), vec![], id);
        self.checked.impls.last_mut().unwrap().generics = provider;
        let writer_generics = bound("W", b.write_trait);
        let adapter = self.collection_wrapper(
            "$writer_sink",
            false,
            false,
            writer_generics.clone(),
            Type::CaptureAddress,
        );
        self.checked.builtins.writer_sink = adapter;
        for (target, error, op, generics) in [
            (
                Type::TextBuilder,
                Type::Enum(b.allocation_error_enum, vec![]),
                BuiltinOp::Text(TextOp::BuilderAppend),
                GenericParams::default(),
            ),
            (
                Type::Struct(adapter, vec![Type::Param(0)]),
                projection(Type::Param(0), b.write_trait),
                BuiltinOp::WriteSink(None),
                writer_generics,
            ),
        ] {
            let mut f = io_function(
                "write_str",
                sink_method(target.clone()),
                Type::Void,
                Some(error.clone()),
            );
            f.impl_generic_count = generics.params.len();
            f.generics = generics.clone();
            let id = self.primitive(op, None, f, None);
            self.io_impl(target, trait_ref(sink), vec![("Error".into(), error)], id);
            self.checked.impls.last_mut().unwrap().generics = generics;
        }
        for ty in [
            Type::Bool,
            Type::Int,
            Type::UInt,
            Type::I8,
            Type::I16,
            Type::I32,
            Type::I64,
            Type::U8,
            Type::U16,
            Type::U32,
            Type::U64,
            Type::F32,
            Type::F64,
            Type::Str,
            Type::Text,
        ] {
            let mut f = io_function(
                "display",
                display_method(ty.clone(), Type::Param(0)),
                Type::Void,
                Some(projection(Type::Param(0), sink)),
            );
            f.generics = bound("S", sink);
            let id = self.primitive(BuiltinOp::DisplayScalar(None), None, f, None);
            self.io_impl(ty.clone(), trait_ref(display), vec![], id);
            if ty.integer_layout().is_some() {
                let f = io_function(
                    "to_text",
                    params(&[("self", Read, ty.clone()), ("radix", Read, Type::Int)]),
                    Type::Text,
                    Some(Type::Enum(b.allocation_error_enum, vec![])),
                );
                self.primitive(BuiltinOp::Text(TextOp::FormatRadix), Some(ty), f, None);
            }
        }

        // A format is a balanced tree of ordinary view records. The private
        // representation uses the same loan tracking and Display dispatch as
        // a user-defined adapter, without a heap buffer or deferred code.
        for (arity, body) in [
            "fn body() {}",
            "fn body() { self.left.display(mut sink)? }",
            "fn body() { self.left.display(mut sink)?; self.right.display(mut sink)? }",
        ]
        .into_iter()
        .enumerate()
        {
            let mut fields = GenericParams::default();
            for name in ["L", "R"].into_iter().take(arity) {
                let mut parameter = bound(name, display).params.pop().unwrap();
                parameter
                    .bounds
                    .push(trait_ref(self.checked.builtins.copy_trait));
                fields.params.push(parameter);
            }
            let pair = StructId(self.checked.structs.len());
            self.checked.builtins.format_nodes[arity] = pair;
            self.checked.structs.push(CheckedStruct {
                name: "Format".into(),
                is_pub: false,
                is_view: true,
                repr_c: false,
                is_hash: false,
                is_copy: true,
                is_clone: false,
                is_equal: false,
                is_order: false,
                is_debug: false,
                generics: fields.clone(),
                regions: vec![],
                span,
                fields: ["left", "right"]
                    .into_iter()
                    .take(arity)
                    .enumerate()
                    .map(|(i, name)| CheckedField {
                        name: name.into(),
                        ty: Type::Param(i),
                        is_pub: false,
                        span,
                    })
                    .collect(),
            });
            let target = Type::Struct(pair, (0..arity).map(Type::Param).collect());
            let mut method = io_function(
                "display",
                display_method(target.clone(), Type::Param(arity)),
                Type::Void,
                Some(projection(Type::Param(arity), sink)),
            );
            method.impl_generic_count = arity;
            method.generics = fields.clone();
            method.generics.params.extend(bound("S", sink).params);
            self.check_io_body(&mut method, body);
            let id = self.push_io_function(method);
            self.io_impl(target, trait_ref(display), vec![], id);
            self.checked.impls.last_mut().unwrap().generics = fields;
        }

        let mut snapshot = io_function(
            "text",
            params(&[("value", Read, Type::Param(0))]),
            Type::Text,
            Some(Type::Enum(b.allocation_error_enum, vec![])),
        );
        snapshot.generics = bound("T", display);
        self.check_io_body(
            &mut snapshot,
            r#"fn body() {
            var out = TextBuilder.new()
            value.display(mut out)?
            return (take out).finish()
        }"#,
        );
        let id = self.push_io_function(snapshot);
        self.standard
            .entry("prelude")
            .or_default()
            .insert("text".into(), Declaration::Function(id));
    }

    fn text_error(&mut self, name: &str, variants: &[&str]) -> EnumId {
        let id = EnumId(self.checked.enums.len());
        self.checked.enums.push(CheckedEnum {
            is_view: false,
            name: name.into(),
            is_pub: true,
            is_builtin: true,
            is_hash: false,
            is_copy: true,
            is_clone: true,
            is_equal: true,
            is_order: false,
            is_debug: true,
            generics: GenericParams::default(),
            variants: variants
                .iter()
                .map(|name| CheckedVariant {
                    name: (*name).into(),
                    payload: VariantPayload::Unit,
                    span: builtin_span(),
                })
                .collect(),
            span: builtin_span(),
        });
        id
    }

    pub(super) fn register_text(&mut self) {
        use TextOp::*;
        let utf8 = self.text_error("Utf8Error", &["InvalidUtf8"]);
        self.checked.builtins.utf8_error = utf8;
        self.checked.builtins.parse_int_error =
            self.text_error("ParseIntError", &["Empty", "InvalidDigit", "Overflow"]);
        let float_error = self.text_error("ParseFloatError", &["Empty", "Invalid"]);
        assert_eq!(float_error, self.checked.builtins.parse_float_error());
        let b = self.checked.builtins;
        let utf8 = Type::Enum(utf8, vec![]);
        let alloc = Type::Enum(b.allocation_error_enum, vec![]);
        let bytes = Type::List(Box::new(Type::U8));
        let span_bytes = Type::Span(Box::new(Type::U8));
        let str = Type::Str;
        let text = Type::Text;
        let builder = Type::TextBuilder;
        let args = Type::Args;
        let read_text = [("self", Read, text.clone())];
        let take_text = [("self", Take, text.clone())];
        let read_builder = [("self", Read, builder.clone())];
        let append = [("self", Mut, builder.clone()), ("text", Read, str.clone())];
        let mut make = |name, op, owner, ps: &[(&str, ParamIntent, Type)], ret, err, from| {
            self.primitive(
                BuiltinOp::Text(op),
                owner,
                io_function(name, params(ps), ret, err),
                from,
            )
        };
        let read_bytes = make(
            "read_bytes",
            ReadFile,
            None,
            &[("path", Read, str.clone()), ("max_bytes", Read, Type::Int)],
            bytes.clone(),
            Some(Type::Enum(b.io_error_enum, vec![])),
            None,
        );
        let read_text_file = make(
            "read",
            ReadText,
            None,
            &[("path", Read, str.clone()), ("max_bytes", Read, Type::Int)],
            text.clone(),
            Some(Type::Enum(b.io_error_enum, vec![])),
            None,
        );
        make(
            "try_from_bytes",
            Validate,
            Some(str.clone()),
            &[("bytes", ParamIntent::RangeRead, span_bytes.clone())],
            str.clone(),
            Some(utf8.clone()),
            Some(0),
        );
        let text_view = make(
            "str",
            StrView,
            Some(text.clone()),
            &read_text,
            str.clone(),
            None,
            Some(0),
        );
        let clone = make(
            "clone",
            Retain,
            Some(text.clone()),
            &read_text,
            text.clone(),
            None,
            None,
        );
        make(
            "compact",
            Compact,
            Some(text.clone()),
            &[("self", Mut, text.clone())],
            Type::Void,
            Some(alloc.clone()),
            None,
        );
        make(
            "into_bytes_recover",
            IntoBytes,
            Some(text.clone()),
            &take_text,
            bytes.clone(),
            Some(Type::Tuple(vec![alloc.clone(), text.clone()])),
            None,
        );
        make(
            "new",
            BuilderCapacity,
            Some(builder.clone()),
            &[],
            builder.clone(),
            None,
            None,
        );
        make(
            "with_capacity",
            BuilderCapacity,
            Some(builder.clone()),
            &[("capacity", Read, Type::Int)],
            builder.clone(),
            Some(alloc.clone()),
            None,
        );
        make(
            "capacity",
            BuilderCapacity,
            Some(builder.clone()),
            &read_builder,
            Type::Int,
            None,
            None,
        );
        make(
            "clear",
            BuilderCapacity,
            Some(builder.clone()),
            &[("self", Mut, builder.clone())],
            Type::Void,
            None,
            None,
        );
        make(
            "reserve",
            BuilderCapacity,
            Some(builder.clone()),
            &[
                ("self", Mut, builder.clone()),
                ("additional", Read, Type::Int),
            ],
            Type::Void,
            Some(alloc.clone()),
            None,
        );
        make(
            "append",
            BuilderAppend,
            Some(builder.clone()),
            &append,
            Type::Void,
            Some(alloc.clone()),
            None,
        );
        let builder_view = make(
            "str",
            StrView,
            Some(builder.clone()),
            &read_builder,
            str.clone(),
            None,
            Some(0),
        );
        make(
            "finish",
            BuilderFinish,
            Some(builder.clone()),
            &[("self", Take, builder.clone())],
            text.clone(),
            None,
            None,
        );
        let text_drop = make(
            "drop",
            Release,
            None,
            &[("self", Mut, text.clone())],
            Type::Void,
            None,
            None,
        );
        let builder_drop = make(
            "drop",
            Release,
            None,
            &[("self", Mut, builder.clone())],
            Type::Void,
            None,
            None,
        );
        for (name, op, param) in [
            ("starts_with", StartsWith, "prefix"),
            ("ends_with", EndsWith, "suffix"),
            ("contains", Contains, "needle"),
            ("strip_prefix", StripPrefix, "prefix"),
            ("strip_suffix", StripSuffix, "suffix"),
        ] {
            let (ret, from) = match op {
                StripPrefix | StripSuffix => (Type::Option(Box::new(str.clone())), Some(0)),
                _ => (Type::Bool, None),
            };
            make(
                name,
                op,
                Some(str.clone()),
                &[("self", Read, str.clone()), (param, Read, str.clone())],
                ret,
                None,
                from,
            );
            if op != Contains {
                let (byte_ret, byte_from) = match op {
                    StripPrefix | StripSuffix => {
                        (Type::Option(Box::new(span_bytes.clone())), Some(0))
                    }
                    _ => (Type::Bool, None),
                };
                make(
                    name,
                    op,
                    Some(span_bytes.clone()),
                    &[
                        ("self", Read, span_bytes.clone()),
                        (param, ParamIntent::RangeRead, span_bytes.clone()),
                    ],
                    byte_ret,
                    None,
                    byte_from,
                );
            }
        }
        make(
            "replace",
            Replace,
            Some(str.clone()),
            &[
                ("self", Read, Type::Str),
                ("from", Read, Type::Str),
                ("to", Read, Type::Str),
            ],
            Type::Text,
            Some(alloc.clone()),
            None,
        );
        make(
            "len",
            ArgsLen,
            Some(args.clone()),
            &[("self", Read, args.clone())],
            Type::Int,
            None,
            None,
        );
        for (name, op, item, err, indexed) in [
            ("get", ArgsGet, str.clone(), Some(utf8.clone()), true),
            ("get_bytes", ArgsBytes, span_bytes.clone(), None, true),
            (
                "program",
                ArgsProgram,
                str.clone(),
                Some(utf8.clone()),
                false,
            ),
            (
                "program_bytes",
                ArgsProgramBytes,
                span_bytes.clone(),
                None,
                false,
            ),
        ] {
            let mut ps = vec![("self", Read, args.clone())];
            if indexed {
                ps.push(("index", Read, Type::Int));
            }
            make(
                name,
                op,
                Some(args.clone()),
                &ps,
                Type::Option(Box::new(item)),
                err,
                None,
            );
        }
        let env_args = make("args", Args, None, &[], args.clone(), None, None);
        self.checked.builtins.read_bytes = read_bytes;
        self.checked.builtins.read_text = read_text_file;
        self.checked.builtins.text_view = text_view;
        self.checked.builtins.builder_view = builder_view;
        let Type::Const(limit) = Type::const_integer(67_108_864) else {
            unreachable!()
        };
        for id in [read_bytes, read_text_file] {
            self.checked.parameter_defaults.insert(
                id,
                vec![None, Some(ParameterDefault::Scalar((*limit).clone()))],
            );
        }
        self.checked.builtins.env_args = env_args;
        self.register_join();
        self.io_impl(text.clone(), trait_ref(b.clone_trait), vec![], clone);
        self.io_impl(text.clone(), trait_ref(b.drop_trait), vec![], text_drop);
        self.io_impl(
            builder.clone(),
            trait_ref(b.drop_trait),
            vec![],
            builder_drop,
        );
        self.text_body(
            "len",
            builder.clone(),
            Type::Int,
            "fn body() { return self.str().len() }",
        );
        self.text_body(
            "is_empty",
            builder,
            Type::Bool,
            "fn body() { return self.len() == 0 }",
        );
        self.collection_body(
            io_function("into_bytes", params(&take_text), bytes, Some(alloc)),
            GenericParams::default(),
            "fn body() { return (take self).into_bytes_recover() catch (err, _) => fail err }",
        );
        self.register_string_methods();
        let error = Type::Enum(b.allocation_error_enum, vec![]);
        let callback = Type::Callable(Box::new(CallableSignature {
            effects: CallableEffects::default(),
            abi: CallableAbi::Native,
            owned: false,
            send: false,
            share: false,
            mode: CallableMode::Serial,
            params: vec![(Mut, Type::TextBuilder)],
            result: Type::result(Type::Void, error.clone()),
        }));
        let mut build = io_function(
            "build",
            params(&[("f", Read, callback)]),
            Type::Text,
            Some(error),
        );
        self.check_io_body(
            &mut build,
            r#"fn body() {
            var out = TextBuilder.new()
            f(mut out)?
            return (take out).finish()
        }"#,
        );
        let id = self.push_io_function(build);
        self.standard
            .entry("text")
            .or_default()
            .insert("build".into(), Declaration::Function(id));
        for (owner, expr) in [(text, "self.str().len()"), (args, "self.len()")] {
            if owner == Type::Text {
                self.text_body(
                    "len",
                    owner.clone(),
                    Type::Int,
                    "fn body() { return self.str().len() }",
                );
            }
            self.text_body(
                "is_empty",
                owner,
                Type::Bool,
                &format!("fn body() {{ return {expr} == 0 }}"),
            );
        }
        self.register_arg_each(Type::Args, str.clone(), Some(utf8), "self.get(i)?");
        let raw = self.host_struct(
            None,
            "$byte_args",
            false,
            &[("args", Type::Args), ("index", Type::Int)],
        );
        let byte_args = self.text_opaque(&raw, &span_bytes, false);
        self.primitive(
            BuiltinOp::Text(ArgsByteTraversal),
            Some(Type::Args),
            io_function(
                "bytes",
                params(&[("self", Read, Type::Args)]),
                byte_args,
                None,
            ),
            None,
        );
        self.register_text_step(
            raw,
            span_bytes.clone(),
            GenericParams::default(),
            "fn body() { let i = self.index; self.index += 1; return self.args.get_bytes(i) }",
        );
        self.register_split(str.clone(), str);
        self.register_split(span_bytes, Type::U8);
        self.register_span_groups();
    }

    fn register_join(&mut self) {
        let mut join = io_function(
            "join",
            params(&[
                (
                    "parts",
                    ParamIntent::RangeRead,
                    Type::Span(Box::new(Type::Str)),
                ),
                ("sep", Read, Type::Str),
            ]),
            Type::Text,
            Some(Type::Enum(
                self.checked.builtins.allocation_error_enum,
                vec![],
            )),
        );
        self.check_io_body(&mut join, include_str!("../../../stdlib/text_join.vro"));
        let id = self.push_io_function(join);
        assert_eq!(id, self.checked.builtins.text_join());
    }

    fn register_span_groups(&mut self) {
        let generics = io::binder("T", vec![]);
        let view = Type::Span(Box::new(Type::Param(0)));
        let wrapper = StructId(self.checked.structs.len());
        self.checked.structs.push(CheckedStruct {
            name: "$span_groups".into(),
            is_pub: false,
            is_view: true,
            repr_c: false,
            is_hash: false,
            is_copy: false,
            is_clone: false,
            is_equal: false,
            is_order: false,
            is_debug: false,
            generics: generics.clone(),
            regions: vec![],
            span: builtin_span(),
            fields: [
                ("items", view.clone()),
                ("size", Type::Int),
                ("sliding", Type::Bool),
                ("index", Type::Int),
            ]
            .map(|(name, ty)| CheckedField {
                name: name.into(),
                ty,
                is_pub: false,
                span: builtin_span(),
            })
            .into(),
        });
        let cursor = Type::Struct(wrapper, vec![Type::Param(0)]);
        let Type::Opaque(opaque, _) = self.text_opaque(&cursor, &view, true) else {
            unreachable!()
        };
        for (name, sliding) in [("chunks", false), ("windows", true)] {
            let mut f = io_function(
                name,
                params(&[("self", Read, view.clone()), ("size", Read, Type::Int)]),
                Type::Opaque(opaque, vec![Type::Param(0)]),
                None,
            );
            f.generics = generics.clone();
            f.impl_generic_count = 1;
            let id = self.primitive(
                BuiltinOp::Text(TextOp::Split),
                Some(view.clone()),
                f,
                Some(0),
            );
            self.primitive_flag(id, sliding);
        }
        self.register_text_step(
            cursor,
            view,
            generics,
            r#"fn body() {
            let i = self.index
            if i >= self.items.len() { return None }
            let left = self.items.len() - i
            if self.sliding and left < self.size { return None }
            let end = i + min(left, self.size)
            self.index = if self.sliding { i + 1 } else { end }
            return Some(self.items[i..end])
        }"#,
        );
    }

    fn register_string_methods(&mut self) {
        let mut boundary = io_function(
            "is_char_boundary",
            params(&[("self", Read, Type::Str), ("index", Read, Type::Int)]),
            Type::Bool,
            None,
        );
        boundary.inherent_on = Some(Type::Str);
        self.check_io_body(
            &mut boundary,
            "fn body() {
                return match self.get(index) {
                    Some(byte) => (byte & 0xc0) != 0x80,
                    None => index == self.len(),
                }
            }",
        );
        self.push_io_function(boundary);

        // Str is already valid UTF-8. Peel one complete scalar, retaining the
        // original backing for the suffix but not for the returned number.
        let mut next = io_function(
            "next_char",
            params(&[("self", Mut, Type::Str)]),
            Type::Option(Box::new(Type::U32)),
            None,
        );
        next.inherent_on = Some(Type::Str);
        self.check_io_body(
            &mut next,
            r#"fn body() {
            let bytes = self.bytes()
            if bytes.is_empty() { return None }
            let head = bytes[0]
            var code = head.widen.[u32]()
            var n = 1
            if head >= 128 {
                let mask: u8 = if head < 224 { 31 } else if head < 240 { 15 } else { 7 }
                code = (head & mask).widen.[u32]()
                for n < bytes.len() and (bytes[n] & 192) == 128 {
                    code = (code << 6) | (bytes[n] & 63).widen.[u32]()
                    n += 1
                }
            }
            self = self.slice(n..)
            return Some(code)
        }"#,
        );
        self.push_io_function(next);

        let bool_default = |value| {
            Some(ParameterDefault::Scalar(ConstExpr {
                ty: Type::Bool,
                kind: ConstExprKind::Bool(value),
            }))
        };
        let trim = self.primitive(
            BuiltinOp::Text(TextOp::Trim),
            Some(Type::Str),
            io_function(
                "trim",
                params(&[
                    ("self", Read, Type::Str),
                    ("start", Read, Type::Bool),
                    ("end", Read, Type::Bool),
                    ("ascii", Read, Type::Bool),
                ]),
                Type::Str,
                None,
            ),
            Some(0),
        );
        self.checked.parameter_defaults.insert(
            trim,
            vec![
                None,
                bool_default(true),
                bool_default(true),
                bool_default(false),
            ],
        );
        let span_bytes = Type::Span(Box::new(Type::U8));
        for (owner, name) in [(Type::Str, "find"), (span_bytes.clone(), "find_bytes")] {
            let find = self.primitive(
                BuiltinOp::Text(TextOp::SplitOnce),
                Some(owner.clone()),
                io_function(
                    name,
                    params(&[
                        ("self", Read, owner.clone()),
                        ("needle", Read, owner),
                        ("reverse", Read, Type::Bool),
                    ]),
                    Type::Option(Box::new(Type::Int)),
                    None,
                ),
                None,
            );
            self.checked
                .parameter_defaults
                .insert(find, vec![None, None, bool_default(false)]);
        }
        for (owner, sep_ty) in [(Type::Str, Type::Str), (span_bytes, Type::U8)] {
            let split_once = self.primitive(
                BuiltinOp::Text(TextOp::SplitOnce),
                Some(owner.clone()),
                io_function(
                    "split_once",
                    params(&[
                        ("self", Read, owner.clone()),
                        ("sep", Read, sep_ty),
                        ("reverse", Read, Type::Bool),
                    ]),
                    Type::Option(Box::new(Type::Tuple(vec![owner.clone(), owner]))),
                    None,
                ),
                Some(0),
            );
            self.checked
                .parameter_defaults
                .insert(split_once, vec![None, None, bool_default(false)]);
        }

        // Case direction is an operand of the checked primitive, not a lookup
        // of the original method spelling during specialization or lowering.
        for (name, upper) in [("to_ascii_lowercase", false), ("to_ascii_uppercase", true)] {
            let error = Some(Type::Enum(
                self.checked.builtins.allocation_error_enum,
                vec![],
            ));
            let f = io_function(
                name,
                params(&[("self", Read, Type::Str)]),
                Type::Text,
                error,
            );
            let id = self.primitive(BuiltinOp::Text(TextOp::AsciiCase), Some(Type::Str), f, None);
            self.primitive_flag(id, upper);
        }
    }

    pub(super) fn primitive_flag(&mut self, id: FnId, flag: bool) {
        let call = self.checked.functions[id.0].body.tail.as_mut().unwrap();
        let CheckedExprKind::Call(_, args) = &mut call.kind else {
            unreachable!()
        };
        args.push(CheckedArgument {
            parameter: args.len(),
            acquisition: Acquisition::Read,
            value: CheckedExpr {
                id: ExprId(self.next_expr),
                span: builtin_span(),
                ty: Type::Bool,
                origins: OriginSet::new(),
                loans: vec![],
                acquisition: None,
                kind: CheckedExprKind::Literal(Constant::Bool(flag)),
            },
        });
        self.next_expr += 1;
    }

    fn text_opaque(&mut self, hidden: &Type, item: &Type, dependent: bool) -> Type {
        let id = OpaqueId(self.checked.opaques.len());
        self.checked.opaques.push(CheckedOpaque {
            collection: None,
            bounds: vec![TraitRef {
                trait_id: self.checked.builtins.cursor_trait,
                args: vec![item.clone()],
            }],
            callable: None,
            dependent,
            hidden: Some(hidden.clone()),
            span: builtin_span(),
        });
        Type::Opaque(id, vec![])
    }

    fn register_split(&mut self, item: Type, separator: Type) {
        let mut line = io_function(
            "next_line",
            params(&[("self", Mut, item.clone()), ("crlf", Read, Type::Bool)]),
            Type::Option(Box::new(item.clone())),
            None,
        );
        line.inherent_on = Some(item.clone());
        line.from_sources
            .push(DependencySource::inherited(0, vec![]));
        let source = if item == Type::Str {
            include_str!("../../../stdlib/str_next_line.vro")
        } else {
            include_str!("../../../stdlib/bytes_next_line.vro")
        };
        self.check_io_body(&mut line, source);
        let id = self.push_io_function(line);
        self.checked
            .parameter_defaults
            .insert(id, vec![None, Some(Self::crlf_default())]);

        let cursor = self.host_struct(
            None,
            if item == Type::Str {
                "$str_parts"
            } else {
                "$byte_parts"
            },
            false,
            &[
                ("input", item.clone()),
                ("separator", separator.clone()),
                ("mode", Type::U8),
                ("index", Type::Int),
            ],
        );
        let Type::Struct(id, _) = &cursor else {
            unreachable!()
        };
        self.checked.structs[id.0].is_view = true;
        let view = self.text_opaque(&cursor, &item, true);
        let lines = self.primitive(
            BuiltinOp::Text(TextOp::Lines),
            Some(item.clone()),
            io_function(
                "lines",
                params(&[("self", Read, item.clone()), ("crlf", Read, Type::Bool)]),
                view.clone(),
                None,
            ),
            Some(0),
        );
        self.checked
            .parameter_defaults
            .insert(lines, vec![None, Some(Self::crlf_default())]);

        let sep = if item == Type::Str {
            Type::Option(Box::new(separator))
        } else {
            separator
        };
        let split = self.primitive(
            BuiltinOp::Text(TextOp::Split),
            Some(item.clone()),
            io_function(
                "split",
                params(&[("self", Read, item.clone()), ("sep", Read, sep)]),
                view,
                None,
            ),
            Some(0),
        );
        if item == Type::Str {
            self.checked
                .parameter_defaults
                .insert(split, vec![None, Some(ParameterDefault::Absent)]);
            self.checked.functions[split.0]
                .from_sources
                .push(DependencySource::broad(1));
        }
        let next = self.primitive(
            BuiltinOp::Text(TextOp::SplitNext),
            Some(cursor.clone()),
            io_function(
                "split_next",
                params(&[("self", Read, cursor.clone()), ("index", Read, Type::Int)]),
                Type::Option(Box::new(Type::Tuple(vec![item.clone(), Type::Int]))),
                None,
            ),
            Some(0),
        );
        self.checked.functions[next.0].is_pub = false;
        // Parts borrow the descriptor's backing, not the position field.
        self.checked.functions[next.0].from_sources = vec![DependencySource::inherited(0, vec![])];
        self.register_text_step(
            cursor,
            item,
            GenericParams::default(),
            r#"fn body() {
            if self.index < 0 { return None }
            let Some((part, next)) = self.split_next(self.index) else { return None }
            self.index = next
            return Some(part)
        }"#,
        );
    }

    fn register_text_step(
        &mut self,
        cursor: Type,
        item: Type,
        generics: GenericParams,
        source: &str,
    ) {
        let witness = TraitRef {
            trait_id: self.checked.builtins.cursor_trait,
            args: vec![item.clone()],
        };
        let mut f = io_function(
            "next",
            params(&[("self", Mut, cursor.clone())]),
            Type::Option(Box::new(item)),
            None,
        );
        f.from_sources.push(DependencySource::broad(0));
        f.impl_generic_count = generics.params.len();
        f.generics = generics.clone();
        self.check_io_body(&mut f, source);
        let id = self.push_io_function(f);
        self.io_impl(cursor, witness, vec![], id);
        self.checked.impls.last_mut().unwrap().generics = generics;
    }

    fn text_body(&mut self, name: &str, owner: Type, ret: Type, source: &str) {
        let mut f = io_function(name, params(&[("self", Read, owner.clone())]), ret, None);
        f.inherent_on = Some(owner);
        self.check_io_body(&mut f, source);
        self.push_io_function(f);
    }

    fn register_arg_each(&mut self, owner: Type, item: Type, error: Option<Type>, get: &str) {
        let visit = io::callback(
            vec![(Read, item)],
            Type::Enum(self.checked.builtins.control_enum, vec![]),
        );
        let mut f = io_function(
            "each",
            params(&[("self", Read, owner.clone()), ("visit", Read, visit)]),
            Type::Void,
            error,
        );
        self.check_io_body(
            &mut f,
            &format!(
                r#"fn body() {{
            var i = 0
            for {{
                let Some(item) = {get} else {{ return }}
                if visit(item) == .Stop {{ return }}
                i += 1
            }}
        }}"#
            ),
        );
        f.inherent_on = Some(owner);
        self.push_io_function(f);
    }
}
