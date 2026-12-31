use super::*;
use ParamIntent::{Mut, Read};

// Related declarations occupy adjacent slots, asserted at registration.
impl Builtins {
    pub(super) fn read_trait(self) -> TraitId {
        TraitId(self.output_trait.0 + 1)
    }
}

pub(super) const MEMBERS: &[super::Intrinsic] = {
    use Declaration::*;
    &[
        ("IoError", |b| Enum(b.io_error_enum)),
        ("Read", |b| Trait(b.read_trait())),
        ("Write", |b| Trait(b.write_trait)),
        ("Output", |b| Trait(b.output_trait)),
        ("ProgressWrite", |b| Trait(b.progress_write_trait)),
        ("Stdin", |b| Struct(b.streams[0].ty)),
        ("Stdout", |b| Struct(b.streams[1].ty)),
        ("Stderr", |b| Struct(b.streams[2].ty)),
        ("stdin", |b| Function(b.streams[0].constructor)),
        ("stdout", |b| Function(b.streams[1].constructor)),
        ("stderr", |b| Function(b.streams[2].constructor)),
    ]
};

pub(super) fn trait_ref(trait_id: TraitId) -> TraitRef {
    TraitRef {
        trait_id,
        args: vec![],
    }
}

fn error_projection(trait_id: TraitId) -> Type {
    Type::AssocProj {
        base: Box::new(Type::Param(0)),
        trait_ref: trait_ref(trait_id),
        assoc: "Error".into(),
    }
}

pub(super) fn callback(params: Vec<(ParamIntent, Type)>, result: Type) -> Type {
    Type::Callable(Box::new(CallableSignature {
        effects: CallableEffects::default(),
        abi: CallableAbi::Native,
        owned: false,
        send: false,
        share: false,
        mode: CallableMode::Serial,
        params,
        result,
    }))
}

pub(super) fn params(spec: &[(&str, ParamIntent, Type)]) -> Vec<CheckedParam> {
    spec.iter()
        .enumerate()
        .map(|(i, (name, intent, ty))| CheckedParam {
            local: LocalId(i),
            name: (*name).into(),
            intent: *intent,
            regions: Vec::new(),
            writeback_from: Vec::new(),
            ty: ty.clone(),
            span: builtin_span(),
        })
        .collect()
}

pub(super) fn binder(name: &str, bounds: Vec<TraitRef>) -> GenericParams {
    GenericParams {
        params: vec![GenericParam {
            callable: None,
            name: name.into(),
            bounds,
            implicit: false,
            const_ty: None,
            default: None,
        }],
        ..Default::default()
    }
}

impl Checker<'_> {
    pub(super) fn register_io_error(&mut self) -> EnumId {
        use IoErrorTag::*;
        let id = EnumId(self.checked.enums.len());
        let tags = [
            Argument,
            Open,
            Read,
            TooLarge,
            Write,
            Cancelled,
            InvalidPath,
            Close,
            InvalidUtf8,
            Timeout,
            Sync,
        ];
        self.checked.enums.push(CheckedEnum {
            is_view: false,
            name: "IoError".into(),
            is_pub: true,
            is_builtin: true,
            is_hash: false,
            is_copy: true,
            is_clone: true,
            is_equal: true,
            is_order: false,
            is_debug: true,
            generics: GenericParams::default(),
            variants: tags
                .into_iter()
                .enumerate()
                .map(|(index, tag)| {
                    assert_eq!(index, tag as usize);
                    CheckedVariant {
                        name: format!("{tag:?}"),
                        payload: VariantPayload::Unit,
                        span: builtin_span(),
                    }
                })
                // Additional unit tags follow the stable operation errors.
                // Their order is shared with runtime_hosted::Error.
                .chain(
                    [
                        "NotFound",
                        "PermissionDenied",
                        "AlreadyExists",
                        "BrokenPipe",
                        "TimedOut",
                        "InvalidInput",
                        "UnexpectedEof",
                        "Allocation",
                        "Flush",
                    ]
                    .map(|name| CheckedVariant {
                        name: name.into(),
                        payload: VariantPayload::Unit,
                        span: builtin_span(),
                    }),
                )
                .collect(),
            span: builtin_span(),
        });
        id
    }

    pub(super) fn register_writer_trait(
        &mut self,
        name: &str,
        method: &str,
        result: fn(Type) -> (Type, Option<Type>),
    ) -> TraitId {
        let span = builtin_span();
        let id = TraitId(self.checked.traits.len());
        let (return_ty, result_header_err) = result(error_projection(id));
        self.checked.traits.push(CheckedTrait {
            name: name.into(),
            is_pub: true,
            is_builtin: true,
            generics: GenericParams::default(),
            defaults: vec![],
            supertraits: vec![],
            assoc_types: vec![CheckedAssocType {
                name: "Error".into(),
                bounds: vec![],
                span,
            }],
            methods: vec![CheckedTraitMethod {
                lending: Default::default(),
                name: method.into(),
                portable: false,
                generics: GenericParams::default(),
                params: params(&[
                    ("self", Mut, Type::Param(0)),
                    (
                        "input",
                        ParamIntent::RangeRead,
                        Type::Span(Box::new(Type::U8)),
                    ),
                ]),
                return_ty,
                result_header_err,
                from_sources: vec![],
                default_body: None,
                span,
            }],
            span,
        });
        id
    }

    pub(super) fn register_io(&mut self) {
        let span = builtin_span();
        let b = self.checked.builtins;
        let io_error = Type::Enum(b.io_error_enum, vec![]);
        let mut_bytes = Type::MutSpan(Box::new(Type::U8));
        use Type::{File, FileLines};
        let file_receiver = [("self", Mut, File)];
        let cursor_receiver = [("self", Mut, FileLines)];

        let output_trait = TraitId(self.checked.traits.len());
        self.checked.traits.push(CheckedTrait {
            name: "Output".into(),
            is_pub: true,
            is_builtin: true,
            generics: GenericParams::default(),
            supertraits: vec![trait_ref(b.write_trait)],
            defaults: vec![],
            assoc_types: vec![],
            methods: vec![CheckedTraitMethod {
                lending: Default::default(),
                name: "flush".into(),
                portable: false,
                generics: GenericParams::default(),
                params: params(&[("self", Mut, Type::Param(0))]),
                return_ty: Type::Void,
                result_header_err: Some(error_projection(b.write_trait)),
                from_sources: vec![],
                default_body: None,
                span,
            }],
            span,
        });
        self.checked.builtins.output_trait = output_trait;
        let read = self.checked.builtins.read_trait();
        assert_eq!(read.0, self.checked.traits.len());
        self.checked.traits.push(CheckedTrait {
            name: "Read".into(),
            is_pub: true,
            is_builtin: true,
            generics: GenericParams::default(),
            defaults: vec![],
            supertraits: vec![],
            assoc_types: vec![CheckedAssocType {
                name: "Error".into(),
                bounds: vec![trait_ref(b.storable_trait)],
                span,
            }],
            methods: vec![CheckedTraitMethod {
                lending: Default::default(),
                name: "read".into(),
                portable: false,
                generics: GenericParams::default(),
                params: params(&[
                    ("self", Mut, Type::Param(0)),
                    ("buf", ParamIntent::RangeMut, mut_bytes),
                ]),
                return_ty: Type::Int,
                result_header_err: Some(error_projection(read)),
                from_sources: vec![],
                default_body: None,
                span,
            }],
            span,
        });

        let b = self.checked.builtins;
        let seek = EnumId(self.checked.enums.len());
        self.checked.enums.push(CheckedEnum {
            name: "SeekFrom".into(),
            variants: ["Start", "Current", "End"]
                .map(|name| CheckedVariant {
                    name: name.into(),
                    payload: VariantPayload::Tuple(vec![Type::Int]),
                    span,
                })
                .into(),
            ..self.checked.enums[b.io_error_enum.0].clone()
        });
        self.standard
            .entry("fs")
            .or_default()
            .insert("SeekFrom".into(), Declaration::Enum(seek));
        self.io_primitive(
            "seek",
            IoOp::Read,
            Some(File),
            &[("self", Mut, File), ("pos", Read, Type::Enum(seek, vec![]))],
            Type::Int,
            Some(io_error.clone()),
            false,
        );

        let stream = self.register_fallible_cursor(
            FileLines,
            Type::Str,
            io_error.clone(),
            BuiltinOp::Io(IoOp::NextLine),
        );
        let opaque = OpaqueId(self.checked.opaques.len());
        self.checked.opaques.push(CheckedOpaque {
            collection: None,
            bounds: vec![stream],
            callable: None,
            dependent: true,
            hidden: Some(FileLines),
            span,
        });
        let opaque_lines = Type::Opaque(opaque, vec![]);

        for (name, mode) in [
            ("open", FileOpenMode::Read),
            ("create", FileOpenMode::Truncate),
            ("create_new", FileOpenMode::CreateNew),
            ("open_append", FileOpenMode::Append),
        ] {
            self.io_primitive(
                name,
                IoOp::Open(mode),
                Some(File),
                &[("path", Read, Type::Str)],
                File,
                Some(io_error.clone()),
                false,
            );
        }
        for (name, op) in [("sync_all", IoOp::SyncAll), ("close", IoOp::Close)] {
            self.io_primitive(
                name,
                op,
                Some(File),
                &file_receiver,
                Type::Void,
                Some(io_error.clone()),
                false,
            );
        }
        self.register_reader(File, BuiltinOp::Io(IoOp::Read));
        self.register_lines(File, Mut, IoOp::Lines, opaque_lines.clone());
        let drop_file = self.io_primitive(
            "drop",
            IoOp::DropFile,
            None,
            &file_receiver,
            Type::Void,
            None,
            false,
        );
        self.io_impl(File, trait_ref(b.drop_trait), vec![], drop_file);
        let drop_lines = self.io_primitive(
            "drop",
            IoOp::DropLines,
            None,
            &cursor_receiver,
            Type::Void,
            None,
            false,
        );
        self.io_impl(FileLines, trait_ref(b.drop_trait), vec![], drop_lines);
        self.register_standard_streams(opaque_lines);
    }

    // Keep the host ABI's Result[Option[T], E] private. An error is a
    // produced item; only successful exhaustion ends a cursor loop.
    pub(super) fn register_fallible_cursor(
        &mut self,
        owner: Type,
        item: Type,
        error: Type,
        op: BuiltinOp,
    ) -> TraitRef {
        let receiver = [("self", ParamIntent::Mut, owner.clone())];
        let mut raw = io_function(
            "read_step",
            params(&receiver),
            Type::Option(Box::new(item.clone())),
            Some(error.clone()),
        );
        raw.is_pub = false;
        self.primitive(op, Some(owner.clone()), raw, Some(0));
        let result = Type::result(item, error);
        let mut step = io_function(
            "next",
            params(&receiver),
            Type::Option(Box::new(result.clone())),
            None,
        );
        step.from_sources.push(DependencySource::broad(0));
        self.check_io_body(&mut step, r#"fn body() {
            let Some(item) = self.read_step() catch e => return Some(.Err(take e)) else { return None }
            return Some(.Ok(take item))
        }"#);
        let next = self.push_io_function(step);
        let witness = TraitRef {
            trait_id: self.checked.builtins.cursor_trait,
            args: vec![result],
        };
        self.io_impl(owner, witness.clone(), vec![], next);
        witness
    }

    pub(super) fn register_reader(&mut self, owner: Type, op: BuiltinOp) {
        let b = self.checked.builtins;
        let error = Type::Enum(b.io_error_enum, vec![]);
        let ps = params(&[
            ("self", Mut, owner.clone()),
            (
                "buf",
                ParamIntent::RangeMut,
                Type::MutSpan(Box::new(Type::U8)),
            ),
        ]);
        let read = self.primitive(
            op,
            Some(owner.clone()),
            io_function("read", ps, Type::Int, Some(error.clone())),
            None,
        );
        self.io_impl(
            owner,
            trait_ref(b.read_trait()),
            vec![("Error".into(), error)],
            read,
        );
    }

    fn register_standard_streams(&mut self, lines: Type) {
        for (index, (name, constructor)) in [
            ("Stdin", "stdin"),
            ("Stdout", "stdout"),
            ("Stderr", "stderr"),
        ]
        .into_iter()
        .enumerate()
        {
            let id = StructId(self.checked.structs.len());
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
                fields: vec![CheckedField {
                    name: "$stream".into(),
                    ty: Type::Void,
                    is_pub: false,
                    span: builtin_span(),
                }],
                regions: vec![],
                span: builtin_span(),
            });
            let stream = Type::Struct(id, vec![]);
            let constructor = self.io_primitive(
                constructor,
                IoOp::StandardStream,
                None,
                &[],
                stream.clone(),
                None,
                false,
            );
            self.checked.builtins.streams[index] = StandardStreamBuiltin {
                ty: id,
                constructor,
            };
            if index == 0 {
                self.register_reader(stream.clone(), BuiltinOp::Io(IoOp::StdinRead));
                self.register_lines(stream, ParamIntent::Take, IoOp::StdinLines, lines.clone());
            }
        }
    }

    pub(super) fn register_io_outputs(&mut self) {
        let [_, stdout, stderr] = self.checked.builtins.streams;
        self.register_output(
            Type::File,
            BuiltinOp::Io(IoOp::Write),
            BuiltinOp::Io(IoOp::Flush),
        );
        for (stream, stderr) in [(stdout, false), (stderr, true)] {
            self.register_output(
                Type::Struct(stream.ty, vec![]),
                BuiltinOp::Io(IoOp::StandardWrite { stderr }),
                BuiltinOp::Io(IoOp::StandardFlush),
            );
        }
    }

    // Native outputs write the same byte range for Str and view [u8].
    // Register both contracts on these types, not on arbitrary Write impls.
    pub(super) fn register_output(&mut self, owner: Type, write: BuiltinOp, flush: BuiltinOp) {
        let b = self.checked.builtins;
        let error = Type::Enum(b.io_error_enum, vec![]);
        let receiver = ("self", Mut, owner.clone());
        for (id, name, input) in [
            (
                b.write_trait,
                "write_all",
                (
                    "input",
                    ParamIntent::RangeRead,
                    Type::Span(Box::new(Type::U8)),
                ),
            ),
            (b.text_sink_trait, "write_str", ("text", Read, Type::Str)),
        ] {
            let method = self.primitive(
                write.clone(),
                None,
                io_function(
                    name,
                    params(&[receiver.clone(), input]),
                    Type::Void,
                    Some(error.clone()),
                ),
                None,
            );
            self.io_impl(
                owner.clone(),
                trait_ref(id),
                vec![("Error".into(), error.clone())],
                method,
            );
        }
        let method = self.primitive(
            flush,
            None,
            io_function("flush", params(&[receiver]), Type::Void, Some(error)),
            None,
        );
        self.io_impl(owner, trait_ref(b.output_trait), vec![], method);
    }

    pub(super) fn crlf_default() -> ParameterDefault {
        ParameterDefault::Scalar(ConstExpr {
            ty: Type::Bool,
            kind: ConstExprKind::Bool(false),
        })
    }

    fn register_lines(&mut self, owner: Type, intent: ParamIntent, op: IoOp, lines: Type) {
        let id = self.io_primitive(
            "lines",
            op,
            Some(owner.clone()),
            &[
                ("self", intent, owner),
                ("limit", Read, Type::Option(Box::new(Type::UInt))),
                ("crlf", Read, Type::Bool),
            ],
            lines,
            None,
            intent == Mut,
        );
        self.checked.parameter_defaults.insert(
            id,
            vec![
                None,
                Some(ParameterDefault::Absent),
                Some(Self::crlf_default()),
            ],
        );
    }

    pub(super) fn check_io_body(&mut self, _f: &mut CheckedFunction, source: &str) {
        assert!(
            self.pending_io_body.is_none(),
            "check_io_body must be followed immediately by push_io_function"
        );
        self.pending_io_body = Some(std::rc::Rc::from(source));
    }

    pub(super) fn check_deferred_builtin_body(&mut self, id: FnId, source: &str) {
        let parsed =
            crate::syntax::parse(source, builtin_span().file).expect("parse builtin IO body");
        let DeclKind::Function(decl) = &parsed.declarations[0].kind else {
            unreachable!()
        };
        let (name, generics, self_ty, params, from_sources, return_ty, result_header_err) = {
            let f = &self.checked.functions[id.0];
            (
                f.name.clone(),
                f.generics.clone(),
                f.inherent_on.clone(),
                f.params.clone(),
                f.from_sources.clone(),
                f.return_ty.clone(),
                f.result_header_err.clone(),
            )
        };
        let prev_validate_bounds = std::mem::replace(&mut self.validate_bounds, false);
        let (locals, body) = body::check(
            self,
            generics,
            self_ty,
            None,
            &params,
            &from_sources,
            return_ty,
            result_header_err,
            None,
            body::Owner::Function(id),
            decl.body.as_ref().unwrap(),
        )
        .unwrap_or_else(|err| panic!("invalid builtin {name}: {err:?}"));
        self.validate_bounds = prev_validate_bounds;
        let f = &mut self.checked.functions[id.0];
        f.locals = locals;
        f.body = body;
    }

    pub(super) fn push_io_function(&mut self, f: CheckedFunction) -> FnId {
        let id = FnId(self.checked.functions.len());
        self.checked.functions.push(f);
        if let Some(source) = self.pending_io_body.take() {
            self.deferred_builtin_bodies.insert(id, source);
        }
        id
    }

    pub(super) fn io_impl(
        &mut self,
        target_ty: Type,
        trait_ref: TraitRef,
        assoc_bindings: Vec<(String, Type)>,
        method: FnId,
    ) {
        let f = &mut self.checked.functions[method.0];
        let name = f.name.clone();
        let impl_id = ImplId(self.checked.impls.len());
        f.impl_trait = Some(impl_id);
        self.checked.push_impl(CheckedImpl {
            generics: GenericParams::default(),
            trait_ref,
            target_ty,
            assoc_bindings,
            methods: vec![(name, method)],
            span: builtin_span(),
        });
    }

    #[allow(clippy::too_many_arguments)]
    fn io_primitive(
        &mut self,
        name: &str,
        op: IoOp,
        owner: Option<Type>,
        parameters: &[(&str, ParamIntent, Type)],
        ret: Type,
        err: Option<Type>,
        from_self: bool,
    ) -> FnId {
        self.primitive(
            BuiltinOp::Io(op),
            owner,
            io_function(name, params(parameters), ret, err),
            from_self.then_some(0),
        )
    }

    pub(super) fn primitive(
        &mut self,
        op: BuiltinOp,
        owner: Option<Type>,
        mut f: CheckedFunction,
        from: Option<usize>,
    ) -> FnId {
        let span = builtin_span();
        f.inherent_on = owner;
        f.from_sources
            .extend(from.into_iter().map(DependencySource::broad));
        let mut expr = |ty, acquisition, kind| {
            let id = ExprId(self.next_expr);
            self.next_expr += 1;
            CheckedExpr {
                id,
                span,
                ty,
                acquisition,
                kind,
            }
        };
        let args = f
            .params
            .iter()
            .map(|p| {
                let acquisition = match p.intent {
                    Mut | ParamIntent::RangeMut => Acquisition::Mut,
                    Read | ParamIntent::RangeRead => Acquisition::Read,
                    ParamIntent::Take => Acquisition::Move,
                };
                CheckedArgument {
                    parameter: p.local.0,
                    acquisition,
                    value: expr(
                        p.ty.clone(),
                        Some(acquisition),
                        CheckedExprKind::Place(CheckedPlace {
                            root: p.local,
                            projections: vec![],
                            ty: p.ty.clone(),
                            span,
                        }),
                    ),
                }
            })
            .collect();
        let ty = f.call_type();
        let call = expr(
            ty.clone(),
            None,
            CheckedExprKind::Call(CallTarget::Builtin(op), args),
        );
        f.locals = f
            .params
            .iter()
            .map(|p| CheckedLocal {
                name: p.name.clone(),
                ty: p.ty.clone(),
                mutable: p.intent.access() == Mut,
                borrowed: false,
                span,
            })
            .collect();
        f.body = CheckedBlock {
            tail: Some(Box::new(call)),
            ty,
            exit: Some(Exit::Return),
            ..empty_block(span)
        };
        self.push_io_function(f)
    }
}

pub(super) fn io_function(
    name: &str,
    params: Vec<CheckedParam>,
    return_ty: Type,
    result_header_err: Option<Type>,
) -> CheckedFunction {
    let span = builtin_span();
    CheckedFunction {
        lending: Default::default(),
        name: name.into(),
        inherent_on: None,
        impl_trait: None,
        impl_generic_count: 0,
        is_pub: true,
        is_builtin: true,
        generics: GenericParams::default(),
        params,
        accessor: None,
        return_ty,
        result_header_err,
        from_sources: vec![],
        locals: vec![],
        body: empty_block(span),
        boundary: FunctionBoundary::Safe,
        may_suspend: false,
        may_park: false,
        may_block: false,
        closure: None,
        once_captures: vec![],
        span,
    }
}
