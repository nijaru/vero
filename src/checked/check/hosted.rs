//! Checked interfaces for filesystem, path, environment and process operations.

use super::io::{io_function, params, trait_ref};
use super::*;
use ParamIntent::{Mut, Read};

impl Checker<'_> {
    pub(super) fn register_hosted(&mut self) {
        use HostedOp::*;
        let io_error = Type::Enum(self.checked.builtins.io_error_enum, vec![]);
        let fallible = Some(io_error);
        let byte_span = Type::Span(Box::new(Type::U8));
        let path = ("path", Read, Type::Str);
        let path_arg = std::slice::from_ref(&path);
        for (name, data) in [("write_file", byte_span), ("write_text", Type::Str)] {
            let arg = if name == "write_file" { "data" } else { "text" };
            self.host_function(
                "fs",
                io_function(
                    name,
                    params(&[path.clone(), (arg, Read, data)]),
                    Type::Void,
                    fallible.clone(),
                ),
                WriteFile,
                None,
            );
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
        for (name, change) in [
            ("create_dir", FsChange::CreateDir),
            ("create_dir_all", FsChange::CreateDirAll),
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
        self.host_function(
            "fs",
            io_function("file_size", params(path_arg), Type::Int, fallible.clone()),
            FileSize,
            None,
        );
        self.host_function(
            "path",
            io_function(
                "join",
                params(&[("base", Read, Type::Str), ("part", Read, Type::Str)]),
                Type::Text,
                None,
            ),
            PathJoin,
            None,
        );
        let p = [("p", Read, Type::Str)];
        for (name, part) in [
            ("parent", PathPart::Parent),
            ("file_name", PathPart::FileName),
            ("extension", PathPart::Extension),
            ("stem", PathPart::Stem),
        ] {
            self.host_function(
                "path",
                io_function(name, params(&p), Type::Option(Box::new(Type::Str)), None),
                PathComponent(part),
                Some(0),
            );
        }
        self.host_function(
            "path",
            io_function("is_absolute", params(&p), Type::Bool, None),
            PathIsAbsolute,
            None,
        );
        self.host_function(
            "env",
            io_function(
                "get_var",
                params(&[("name", Read, Type::Str)]),
                Type::Option(Box::new(Type::Text)),
                None,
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
            io_function("temp_dir", vec![], Type::Text, None),
            TempDir,
            None,
        );

        let command = self.process_struct(
            "Command",
            false,
            &[("handle", Type::RawPtr(true, Box::new(Type::CVoid)))],
        );
        let byte_list = Type::List(Box::new(Type::U8));
        let output = self.process_struct(
            "ProcessOutput",
            true,
            &[
                ("status", Type::I32),
                ("stdout", byte_list.clone()),
                ("stderr", byte_list),
            ],
        );
        for (name, op, ps, ret, err) in [
            (
                "new",
                CommandNew,
                params(&[("program", Read, Type::Str)]),
                command.clone(),
                None,
            ),
            (
                "arg",
                CommandArg,
                params(&[("self", Mut, command.clone()), ("arg", Read, Type::Str)]),
                Type::Void,
                None,
            ),
            (
                "output",
                CommandOutput,
                params(&[
                    ("self", Mut, command.clone()),
                    ("max_bytes", Read, Type::Int),
                    ("timeout_ms", Read, Type::Int),
                ]),
                output.clone(),
                fallible,
            ),
        ] {
            let id = self.primitive(
                BuiltinOp::Hosted(op),
                Some(command.clone()),
                io_function(name, ps, ret, err),
                None,
            );
            if matches!(op, CommandOutput) {
                self.host_int_defaults(id, &[None, Some(67_108_864), Some(30_000)]);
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
            command,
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

    fn host_function(
        &mut self,
        module: &'static str,
        function: CheckedFunction,
        op: HostedOp,
        from: Option<usize>,
    ) -> FnId {
        let name = function.name.clone();
        let id = self.primitive(BuiltinOp::Hosted(op), None, function, from);
        self.hosted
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
                        *value
                    })
                })
                .collect(),
        );
    }

    fn process_struct(
        &mut self,
        name: &'static str,
        public_fields: bool,
        fields: &[(&str, Type)],
    ) -> Type {
        let id = StructId(self.checked.structs.len());
        let span = builtin_span();
        self.checked.structs.push(CheckedStruct {
            name: name.into(),
            is_pub: true,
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
        self.hosted
            .entry("process")
            .or_default()
            .insert(name.into(), Declaration::Struct(id));
        Type::Struct(id, vec![])
    }
}
