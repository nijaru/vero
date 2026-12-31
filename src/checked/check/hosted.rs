//! Checked interfaces for filesystem, environment, and process operations.

use super::io::{io_function, params, trait_ref};
use super::*;
use ParamIntent::{Mut, Read};

impl Checker<'_> {
    pub(super) fn register_hosted(&mut self) {
        use HostedOp::*;
        let io_error = Type::Enum(self.checked.builtins.io_error_enum, vec![]);
        let fallible = Some(io_error.clone());
        let byte_span = Type::Span(Box::new(Type::U8));
        let path = ("path", Read, Type::Str);
        let path_arg = std::slice::from_ref(&path);
        let false_default = || {
            Some(ParameterDefault::Scalar(ConstExpr {
                ty: Type::Bool,
                kind: ConstExprKind::Bool(false),
            }))
        };
        for (name, result) in [
            ("read", Type::Text),
            ("read_bytes", Type::List(Box::new(Type::U8))),
        ] {
            let text = result == Type::Text;
            let id = self.host_function(
                "fs",
                io_function(
                    name,
                    params(&[path.clone(), ("max_bytes", Read, Type::Int)]),
                    result,
                    fallible.clone(),
                ),
                ReadFile { text },
                None,
            );
            self.host_int_defaults(id, &[None, Some(67_108_864)]);
        }
        for (name, input) in [
            ("write", ("text", Read, Type::Str)),
            ("write_bytes", ("data", ParamIntent::RangeRead, byte_span)),
        ] {
            let id = self.host_function(
                "fs",
                io_function(
                    name,
                    params(&[path.clone(), input, ("atomic", Read, Type::Bool)]),
                    Type::Void,
                    fallible.clone(),
                ),
                WriteFile,
                None,
            );
            self.checked
                .parameter_defaults
                .insert(id, vec![None, None, false_default()]);
        }
        for (name, probe) in [
            ("exists", FsProbe::Exists),
            ("is_file", FsProbe::IsFile),
            ("is_dir", FsProbe::IsDir),
        ] {
            self.host_function(
                "fs",
                io_function(name, params(path_arg), Type::Bool, None),
                Probe(probe),
                None,
            );
        }
        let create_dir = self.host_function(
            "fs",
            io_function(
                "create_dir",
                params(&[path.clone(), ("parents", Read, Type::Bool)]),
                Type::Void,
                fallible.clone(),
            ),
            Change(FsChange::CreateDir),
            None,
        );
        self.checked
            .parameter_defaults
            .insert(create_dir, vec![None, false_default()]);
        for (name, change) in [
            ("remove_file", FsChange::RemoveFile),
            ("remove_dir", FsChange::RemoveDir),
            ("rename", FsChange::Rename),
        ] {
            let rename = [("from", Read, Type::Str), ("to", Read, Type::Str)];
            let ps = if matches!(change, FsChange::Rename) {
                &rename[..]
            } else {
                path_arg
            };
            self.host_function(
                "fs",
                io_function(name, params(ps), Type::Void, fallible.clone()),
                Change(change),
                None,
            );
        }
        let read_dir = self.host_function(
            "fs",
            io_function(
                "read_dir",
                params(&[path.clone(), ("max_entries", Read, Type::Int)]),
                Type::List(Box::new(Type::Text)),
                fallible.clone(),
            ),
            ReadDir,
            None,
        );
        self.host_int_defaults(read_dir, &[None, Some(65_536)]);
        let kind = self.host_enum(
            "fs",
            "EntryKind",
            ["Unknown", "File", "Directory", "Symlink", "Other"],
        );
        self.register_dir_cursor(
            path_arg,
            io_error.clone(),
            "DirEntries",
            "entries",
            HostedOp::OpenDirEntries,
            kind.clone(),
            Type::Str,
        );
        self.register_dir_cursor(
            path_arg,
            io_error.clone(),
            "RawDirEntries",
            "entries_bytes",
            HostedOp::OpenRawDirEntries,
            kind,
            Type::Span(Box::new(Type::U8)),
        );
        self.host_function(
            "fs",
            io_function("sync_dir", params(path_arg), Type::Void, fallible.clone()),
            SyncDir,
            None,
        );
        let metadata = self.host_struct(
            Some("fs"),
            "Metadata",
            true,
            &[
                ("size", Type::Int),
                ("is_file", Type::Bool),
                ("is_dir", Type::Bool),
            ],
        );
        self.host_function(
            "fs",
            io_function("metadata", params(path_arg), metadata, fallible.clone()),
            Metadata,
            None,
        );
        self.host_function(
            "fs",
            io_function("file_size", params(path_arg), Type::Int, fallible.clone()),
            FileSize,
            None,
        );
        self.host_function(
            "env",
            io_function(
                "get_var",
                params(&[("name", Read, Type::Str)]),
                Type::Option(Box::new(Type::Text)),
                fallible.clone(),
            ),
            EnvGetVar,
            None,
        );
        self.host_function(
            "env",
            io_function("current_dir", vec![], Type::Text, fallible.clone()),
            CurrentDir,
            None,
        );
        self.host_function(
            "env",
            io_function("temp_dir", vec![], Type::Text, fallible.clone()),
            TempDir,
            None,
        );

        let command = self.host_struct(
            Some("process"),
            "Command",
            false,
            &[("handle", Type::RawPtr(true, Box::new(Type::CVoid)))],
        );
        let byte_list = Type::List(Box::new(Type::U8));
        let output = self.host_struct(
            Some("process"),
            "ProcessOutput",
            true,
            &[
                ("status", Type::I32),
                ("stdout", byte_list.clone()),
                ("stderr", byte_list),
            ],
        );
        for (name, op, ps, ret) in [
            (
                "new",
                CommandNew,
                params(&[
                    ("program", Read, Type::Str),
                    (
                        "args",
                        ParamIntent::RangeRead,
                        Type::Span(Box::new(Type::Str)),
                    ),
                ]),
                command.clone(),
            ),
            (
                "add_arg",
                CommandArg,
                params(&[("self", Mut, command.clone()), ("arg", Read, Type::Str)]),
                Type::Void,
            ),
            (
                "set_env",
                CommandArg,
                params(&[
                    ("self", Mut, command.clone()),
                    ("key", Read, Type::Str),
                    ("value", Read, Type::Str),
                ]),
                Type::Void,
            ),
            (
                "set_working_dir",
                CommandArg,
                params(&[("self", Mut, command.clone()), ("dir", Read, Type::Str)]),
                Type::Void,
            ),
            (
                "set_stdin",
                CommandArg,
                params(&[
                    ("self", Mut, command.clone()),
                    (
                        "input",
                        ParamIntent::RangeRead,
                        Type::Span(Box::new(Type::U8)),
                    ),
                ]),
                Type::Void,
            ),
            (
                "run",
                CommandOutput,
                params(&[
                    ("self", Read, command.clone()),
                    ("timeout_ms", Read, Type::Int),
                ]),
                Type::I32,
            ),
            (
                "capture",
                CommandOutput,
                params(&[
                    ("self", Read, command.clone()),
                    ("max_bytes", Read, Type::Int),
                    ("timeout_ms", Read, Type::Int),
                ]),
                output.clone(),
            ),
        ] {
            let id = self.primitive(
                BuiltinOp::Hosted(op),
                Some(command.clone()),
                io_function(name, ps, ret, fallible.clone()),
                None,
            );
            match name {
                "capture" => self.host_int_defaults(id, &[None, Some(67_108_864), Some(30_000)]),
                "run" => self.host_int_defaults(id, &[None, Some(30_000)]),
                "set_working_dir" | "add_arg" => self.primitive_flag(id, name == "set_working_dir"),
                _ => {}
            }
        }
        let drop = self.primitive(
            BuiltinOp::Hosted(CommandDrop),
            None,
            io_function(
                "drop",
                params(&[("self", Mut, command.clone())]),
                Type::Void,
                None,
            ),
            None,
        );
        self.io_impl(
            command.clone(),
            trait_ref(self.checked.builtins.drop_trait),
            vec![],
            drop,
        );
        self.primitive(
            BuiltinOp::Hosted(ProcessSuccess),
            Some(output.clone()),
            io_function(
                "success",
                params(&[("self", Read, output)]),
                Type::Bool,
                None,
            ),
            None,
        );
        let channel = self.host_enum("process", "OutputChannel", ["Stdout", "Stderr"]);
        self.register_process_stream(command, channel, io_error);
        self.host_function(
            "process",
            io_function(
                "exit",
                params(&[("code", Read, Type::I32)]),
                Type::Never,
                None,
            ),
            Exit,
            None,
        );
    }

    // Variant order defines the tags returned by the hosted runtime.
    fn host_enum<const N: usize>(
        &mut self,
        module: &'static str,
        name: &str,
        variants: [&str; N],
    ) -> Type {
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
                .map(|name| CheckedVariant {
                    name: name.into(),
                    payload: VariantPayload::Unit,
                    span: builtin_span(),
                })
                .into(),
            span: builtin_span(),
        });
        self.standard
            .entry(module)
            .or_default()
            .insert(name.into(), Declaration::Enum(id));
        Type::Enum(id, vec![])
    }

    #[allow(clippy::too_many_arguments)]
    fn register_dir_cursor(
        &mut self,
        path_arg: &[(&str, ParamIntent, Type)],
        error: Type,
        type_name: &'static str,
        open_name: &str,
        open_op: HostedOp,
        kind: Type,
        item: Type,
    ) {
        let b = self.checked.builtins;
        let cursor = self.host_struct(
            Some("fs"),
            type_name,
            false,
            &[("handle", Type::RawPtr(true, Box::new(Type::CVoid)))],
        );
        self.host_function(
            "fs",
            io_function(
                open_name,
                params(path_arg),
                cursor.clone(),
                Some(error.clone()),
            ),
            open_op,
            None,
        );
        let receiver = [("self", Mut, cursor.clone())];
        self.register_fallible_cursor(
            cursor.clone(),
            item.clone(),
            error.clone(),
            BuiltinOp::Hosted(HostedOp::NextDirEntry),
        );
        self.primitive(
            BuiltinOp::Hosted(HostedOp::NextDirEntryWithKind),
            Some(cursor.clone()),
            io_function(
                "next_with_kind",
                params(&receiver),
                Type::Option(Box::new(Type::Tuple(vec![item.clone(), kind]))),
                Some(error.clone()),
            ),
            Some(0),
        );
        let drop = self.primitive(
            BuiltinOp::Hosted(HostedOp::DropDirEntries),
            None,
            io_function("drop", params(&receiver), Type::Void, None),
            None,
        );
        self.io_impl(cursor, trait_ref(b.drop_trait), vec![], drop);
    }

    fn register_process_stream(&mut self, command: Type, channel: Type, error: Type) {
        use HostedOp::*;
        let stream = self.host_struct(
            None,
            "ProcessStream",
            false,
            &[("handle", Type::RawPtr(true, Box::new(Type::CVoid)))],
        );
        let chunk = Type::Span(Box::new(Type::U8));
        let batch = Type::Option(Box::new(Type::Tuple(vec![channel.clone(), chunk.clone()])));
        let status = Type::Option(Box::new(Type::I32));
        let stream_receiver = [("self", Mut, stream.clone())];
        for (name, op, owner, parameters, ret, from) in [
            (
                "start_stream",
                CommandStreamStart,
                command.clone(),
                params(&[
                    ("self", Read, command.clone()),
                    ("timeout_ms", Read, Type::Int),
                ]),
                stream.clone(),
                Some(0),
            ),
            (
                "next",
                CommandStreamNext,
                stream.clone(),
                params(&stream_receiver),
                batch,
                Some(0),
            ),
            (
                "finish",
                CommandStreamFinish,
                stream.clone(),
                params(&stream_receiver),
                Type::I32,
                None,
            ),
            (
                "stop",
                CommandStreamStop,
                stream.clone(),
                params(&stream_receiver),
                Type::Void,
                None,
            ),
        ] {
            let mut f = io_function(name, parameters, ret, Some(error.clone()));
            f.is_pub = false;
            self.primitive(BuiltinOp::Hosted(op), Some(owner), f, from);
        }
        let drop = self.primitive(
            BuiltinOp::Hosted(CommandStreamDrop),
            None,
            io_function("drop", params(&stream_receiver), Type::Void, None),
            None,
        );
        self.io_impl(
            stream,
            trait_ref(self.checked.builtins.drop_trait),
            vec![],
            drop,
        );

        let control = Type::Enum(self.checked.builtins.control_enum, vec![]);
        let visit = Type::Callable(Box::new(CallableSignature {
            effects: CallableEffects::default(),
            abi: CallableAbi::Native,
            owned: false,
            send: false,
            share: false,
            mode: CallableMode::Serial,
            params: vec![(Read, channel), (Read, chunk)],
            result: Type::result(control, error.clone()),
        }));
        let mut f = io_function(
            "stream",
            params(&[
                ("self", Read, command.clone()),
                ("visit", Read, visit),
                ("timeout_ms", Read, Type::Int),
            ]),
            status,
            Some(error),
        );
        f.inherent_on = Some(command);
        // The checked wrapper makes the scoped call and observes its result
        // before the buffer can be refilled. Primitives own OS cleanup on I/O errors.
        self.check_io_body(
            &mut f,
            r#"
            fn body() {
                var stream = self.start_stream(timeout_ms)?
                for {
                    let Some((channel, chunk)) = stream.next()? else {
                        return Some(stream.finish()?)
                    }
                    match visit(channel, chunk) {
                        Ok(.More) => (),
                        Ok(.Stop) => { stream.stop()?; return None },
                        Err(error) => { stream.stop()?; fail error },
                    }
                }
            }
        "#,
        );
        let id = self.push_io_function(f);
        self.host_int_defaults(id, &[None, None, Some(30_000)]);
    }

    fn host_function(
        &mut self,
        module: &'static str,
        function: CheckedFunction,
        op: HostedOp,
        from: Option<usize>,
    ) -> FnId {
        let name = function.name.clone();
        let id = self.primitive(BuiltinOp::Hosted(op), None, function, from);
        self.standard
            .entry(module)
            .or_default()
            .insert(name, Declaration::Function(id));
        id
    }

    fn host_int_defaults(&mut self, id: FnId, defaults: &[Option<i128>]) {
        self.checked.parameter_defaults.insert(
            id,
            defaults
                .iter()
                .map(|value| {
                    value.map(|value| {
                        let Type::Const(value) = Type::const_integer(value) else {
                            unreachable!()
                        };
                        ParameterDefault::Scalar(*value)
                    })
                })
                .collect(),
        );
    }

    pub(super) fn host_struct(
        &mut self,
        module: Option<&'static str>,
        name: &'static str,
        public_fields: bool,
        fields: &[(&str, Type)],
    ) -> Type {
        let id = StructId(self.checked.structs.len());
        let span = builtin_span();
        self.checked.structs.push(CheckedStruct {
            name: name.into(),
            is_pub: module.is_some(),
            is_view: false,
            repr_c: false,
            is_hash: false,
            is_copy: false,
            is_clone: false,
            is_equal: false,
            is_order: false,
            is_debug: false,
            generics: GenericParams::default(),
            fields: fields
                .iter()
                .map(|(name, ty)| CheckedField {
                    name: (*name).into(),
                    ty: ty.clone(),
                    is_pub: public_fields,
                    span,
                })
                .collect(),
            regions: vec![],
            span,
        });
        if let Some(module) = module {
            self.standard
                .entry(module)
                .or_default()
                .insert(name.into(), Declaration::Struct(id));
        }
        Type::Struct(id, vec![])
    }
}
