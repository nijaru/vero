use super::*;
use ParamIntent::{Mut, Read};

// Related declarations occupy adjacent slots, asserted at registration.
impl Builtins {
    pub(super) fn read_trait(self) -> TraitId {
        TraitId(self.output_trait.0 + 1)
    }
    fn line_source_trait(self) -> TraitId {
        TraitId(self.output_trait.0 + 2)
    }
    fn seek_from(self) -> EnumId {
        EnumId(self.progress_error_enum.0 + 1)
    }
    fn read_exact_error(self) -> EnumId {
        EnumId(self.progress_error_enum.0 + 2)
    }
    fn read_exact(self) -> FnId {
        FnId(self.write_all_progress.0 + 1)
    }
}

pub(super) fn declarations(b: Builtins) -> impl IntoIterator<Item = (&'static str, Declaration)> {
    use Declaration::*;
    [
        ("File", File),
        ("IoError", Enum(b.io_error_enum)),
        ("Read", Trait(b.read_trait())),
        ("LineSource", Trait(b.line_source_trait())),
        ("SeekFrom", Enum(b.seek_from())),
        ("ReadExactError", Enum(b.read_exact_error())),
        ("read_exact", Function(b.read_exact())),
        ("Write", Trait(b.write_trait)),
        ("Output", Trait(b.output_trait)),
        ("ProgressWrite", Trait(b.progress_write_trait)),
        ("ProgressError", Enum(b.progress_error_enum)),
        ("write_all_progress", Function(b.write_all_progress)),
        ("Stdin", Struct(b.streams[0].ty)),
        ("Stdout", Struct(b.streams[1].ty)),
        ("Stderr", Struct(b.streams[2].ty)),
        ("stdin", Function(b.streams[0].constructor)),
        ("stdout", Function(b.streams[1].constructor)),
        ("stderr", Function(b.streams[2].constructor)),
        ("read_file", Function(b.read_bytes)),
        ("read_text", Function(b.read_text)),
    ]
}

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
            name: name.into(),
            bounds,
            implicit: false,
            const_ty: None,
            default: None,
        }],
        predicates: vec![],
    }
}

fn progress_error(name: &str, stopped: &str, cause: &str) -> CheckedEnum {
    let span = builtin_span();
    CheckedEnum {
        is_view: false,
        name: name.into(),
        is_pub: true,
        is_builtin: true,
        is_hash: false,
        is_copy: false,
        is_clone: false,
        is_equal: false,
        is_order: false,
        is_debug: true,
        generics: binder("E", vec![]),
        variants: vec![
            CheckedVariant {
                from: false,
                name: stopped.into(),
                payload: VariantPayload::Unit,
                span,
            },
            CheckedVariant {
                from: false,
                name: cause.into(),
                payload: VariantPayload::Tuple(vec![Type::Param(0)]),
                span,
            },
        ],
        span,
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
                        from: false,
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
                        from: false,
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

    pub(super) fn check_io_error_binding(
        &self,
        id: TraitId,
        name: &str,
        ty: &Type,
        env: &TypeEnv,
        span: Span,
    ) -> Result<()> {
        let b = self.checked.builtins;
        if name == "Error"
            && [
                b.read_trait(),
                b.write_trait,
                b.progress_write_trait,
                b.text_sink_trait,
            ]
            .contains(&id)
            && !ty.is_storable(&self.checked, &env.generics)
        {
            return Err(invalid(
                span,
                "sink Error must be an independent storage-eligible type",
            ));
        }
        Ok(())
    }

    pub(super) fn register_io(&mut self) {
        let span = builtin_span();
        let b = self.checked.builtins;
        let io_error = Type::Enum(b.io_error_enum, vec![]);
        let bytes = Type::Span(Box::new(Type::U8));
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
                name: "read".into(),
                portable: false,
                generics: GenericParams::default(),
                params: params(&[
                    ("self", Mut, Type::Param(0)),
                    ("buf", Mut, mut_bytes.clone()),
                ]),
                return_ty: Type::Int,
                result_header_err: Some(error_projection(read)),
                from_sources: vec![],
                default_body: None,
                span,
            }],
            span,
        });

        let progress_error_enum = EnumId(self.checked.enums.len());
        self.checked
            .enums
            .push(progress_error("ProgressError", "NoProgress", "Write"));
        self.checked.builtins.progress_error_enum = progress_error_enum;
        let b = self.checked.builtins;
        let seek = b.seek_from();
        assert_eq!(seek.0, self.checked.enums.len());
        self.checked.enums.push(CheckedEnum {
            name: "SeekFrom".into(),
            variants: ["Start", "Current", "End"]
                .map(|name| CheckedVariant {
                    from: false,
                    name: name.into(),
                    payload: VariantPayload::Tuple(vec![Type::Int]),
                    span,
                })
                .into(),
            ..self.checked.enums[b.io_error_enum.0].clone()
        });
        assert_eq!(b.read_exact_error().0, self.checked.enums.len());
        self.checked
            .enums
            .push(progress_error("ReadExactError", "UnexpectedEof", "Read"));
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

        let source = b.line_source_trait();
        assert_eq!(source.0, self.checked.traits.len());
        self.checked.traits.push(CheckedTrait {
            name: "LineSource".into(),
            is_pub: true,
            is_builtin: true,
            generics: GenericParams::default(),
            defaults: vec![],
            supertraits: vec![],
            assoc_types: vec![],
            methods: vec![CheckedTraitMethod {
                name: "next".into(),
                portable: false,
                generics: GenericParams::default(),
                params: params(&[("self", Mut, Type::Param(0))]),
                return_ty: Type::Option(Box::new(Type::Str)),
                result_header_err: Some(io_error.clone()),
                from_sources: vec![DependencySource::broad(0)],
                default_body: None,
                span,
            }],
            span,
        });
        let stream = TraitRef {
            trait_id: b.each_stream_trait,
            args: vec![Type::Str, io_error.clone()],
        };
        let opaque = OpaqueId(self.checked.opaques.len());
        self.checked.opaques.push(CheckedOpaque {
            bounds: vec![stream.clone(), trait_ref(source)],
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
        self.io_primitive(
            "read_into",
            IoOp::Read,
            Some(File),
            &[("self", Mut, File), ("buffer", Mut, mut_bytes)],
            Type::Int,
            Some(io_error.clone()),
            false,
        );
        self.register_reader(File, BuiltinOp::Io(IoOp::Read));
        self.register_lines(File, Mut, IoOp::Lines, opaque_lines.clone());
        let next = self.io_primitive(
            "next",
            IoOp::NextLine,
            Some(FileLines),
            &cursor_receiver,
            Type::Option(Box::new(Type::Str)),
            Some(io_error.clone()),
            true,
        );
        self.io_impl(FileLines, trait_ref(source), vec![], next);

        let write = self.io_primitive(
            "write_all",
            IoOp::Write,
            None,
            &[("self", Mut, File), ("input", Read, bytes.clone())],
            Type::Void,
            Some(io_error.clone()),
            false,
        );
        self.io_impl(
            File,
            trait_ref(b.write_trait),
            vec![("Error".into(), io_error.clone())],
            write,
        );
        let flush = self.io_primitive(
            "flush",
            IoOp::Flush,
            None,
            &file_receiver,
            Type::Void,
            Some(io_error.clone()),
            false,
        );
        self.io_impl(File, trait_ref(output_trait), vec![], flush);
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
        self.register_standard_streams(opaque_lines, &io_error, &bytes);

        let visit = self.checked.traits[b.each_stream_trait.0].methods[0].params[1]
            .ty
            .substitute(&[FileLines, Type::Str, io_error.clone()]);
        let mut each = io_function(
            "each_stream",
            params(&[("self", Mut, FileLines), ("visit", Read, visit)]),
            Type::Void,
            Some(io_error),
        );
        self.check_io_body(
            &mut each,
            include_str!("../../../stdlib/file_lines_each.vro"),
        );
        let each_id = self.push_io_function(each);
        self.io_impl(FileLines, stream, vec![], each_id);

        let progress = b.progress_write_trait;
        let progress_err = Type::Enum(progress_error_enum, vec![error_projection(progress)]);
        let mut all = io_function(
            "write_all_progress",
            params(&[("w", Mut, Type::Param(0)), ("bytes", Read, bytes)]),
            Type::Int,
            Some(Type::Tuple(vec![progress_err, Type::Int])),
        );
        all.generics = binder("W", vec![trait_ref(progress)]);
        // Use the ordinary span view and trait dispatch, checked once against W's bound.
        self.check_io_body(
            &mut all,
            include_str!("../../../stdlib/write_all_progress.vro"),
        );
        self.checked.builtins.write_all_progress = self.push_io_function(all);
        let mut exact = io_function(
            "read_exact",
            params(&[
                ("reader", Mut, Type::Param(0)),
                ("buf", Mut, Type::MutSpan(Box::new(Type::U8))),
            ]),
            Type::Void,
            Some(Type::Enum(
                b.read_exact_error(),
                vec![error_projection(read)],
            )),
        );
        exact.generics = binder("R", vec![trait_ref(read)]);
        self.check_io_body(&mut exact, include_str!("../../../stdlib/read_exact.vro"));
        let id = self.push_io_function(exact);
        assert_eq!(id, self.checked.builtins.read_exact());
    }

    pub(super) fn register_reader(&mut self, owner: Type, op: BuiltinOp) {
        let b = self.checked.builtins;
        let error = Type::Enum(b.io_error_enum, vec![]);
        let ps = params(&[
            ("self", Mut, owner.clone()),
            ("buf", Mut, Type::MutSpan(Box::new(Type::U8))),
        ]);
        let read = self.primitive(
            op,
            Some(owner.clone()),
            io_function("read", ps.clone(), Type::Int, Some(error.clone())),
            None,
        );
        self.io_impl(
            owner.clone(),
            trait_ref(b.read_trait()),
            vec![("Error".into(), error.clone())],
            read,
        );
        let mut exact = io_function("read_exact", ps, Type::Void, Some(error));
        exact.inherent_on = Some(owner);
        self.check_io_body(
            &mut exact,
            include_str!("../../../stdlib/reader_read_exact.vro"),
        );
        self.push_io_function(exact);
    }

    fn register_standard_streams(&mut self, lines: Type, error: &Type, bytes: &Type) {
        let b = self.checked.builtins;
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
            let receiver = [("self", Mut, stream.clone())];
            if index == 0 {
                self.io_primitive(
                    "read_into",
                    IoOp::StdinRead,
                    Some(stream.clone()),
                    &[
                        ("self", Mut, stream.clone()),
                        ("buffer", Mut, Type::MutSpan(Box::new(Type::U8))),
                    ],
                    Type::Int,
                    Some(error.clone()),
                    false,
                );
                self.register_reader(stream.clone(), BuiltinOp::Io(IoOp::StdinRead));
                self.register_lines(stream, ParamIntent::Take, IoOp::StdinLines, lines.clone());
            } else {
                let write = self.io_primitive(
                    "write_all",
                    IoOp::StandardWrite { stderr: index == 2 },
                    None,
                    &[
                        ("self", Mut, stream.clone()),
                        ("input", Read, bytes.clone()),
                    ],
                    Type::Void,
                    Some(error.clone()),
                    false,
                );
                self.io_impl(
                    stream.clone(),
                    trait_ref(b.write_trait),
                    vec![("Error".into(), error.clone())],
                    write,
                );
                let flush = self.io_primitive(
                    "flush",
                    IoOp::StandardFlush,
                    None,
                    &receiver,
                    Type::Void,
                    Some(error.clone()),
                    false,
                );
                self.io_impl(stream, trait_ref(b.output_trait), vec![], flush);
            }
        }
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
                Some(ParameterDefault::Scalar(ConstExpr {
                    ty: Type::Bool,
                    kind: ConstExprKind::Bool(false),
                })),
            ],
        );
    }

    pub(super) fn check_io_body(&mut self, f: &mut CheckedFunction, source: &str) {
        let parsed =
            crate::syntax::parse(source, builtin_span().file).expect("parse builtin IO body");
        let DeclKind::Function(decl) = &parsed.declarations[0].kind else {
            unreachable!()
        };
        (f.locals, f.body) = body::check(
            self,
            f.generics.clone(),
            None,
            None,
            &f.params,
            &f.from_sources,
            f.return_ty.clone(),
            f.result_header_err.clone(),
            None,
            None,
            decl.body.as_ref().unwrap(),
        )
        .unwrap_or_else(|err| panic!("invalid builtin {}: {err:?}", f.name));
    }

    pub(super) fn push_io_function(&mut self, f: CheckedFunction) -> FnId {
        let id = FnId(self.checked.functions.len());
        self.checked.functions.push(f);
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
        f.impl_trait = Some(ImplId(self.checked.impls.len()));
        self.checked.impls.push(CheckedImpl {
            generics: GenericParams::default(),
            trait_ref,
            target_ty,
            assoc_bindings,
            methods: vec![(f.name.clone(), method)],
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
                origins: OriginSet::new(),
                loans: vec![],
                acquisition,
                kind,
            }
        };
        let args = f
            .params
            .iter()
            .map(|p| {
                let acquisition = match p.intent {
                    Mut => Acquisition::Mut,
                    Read => Acquisition::Read,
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
                mutable: p.intent == Mut,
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
        once_captures: vec![],
        span,
    }
}
