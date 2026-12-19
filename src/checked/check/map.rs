use super::*;

fn bound(trait_id: TraitId) -> TraitRef {
    TraitRef {
        trait_id,
        args: vec![],
    }
}

fn param(local: usize, name: &str, intent: ParamIntent, ty: Type) -> CheckedParam {
    CheckedParam {
        local: LocalId(local),
        name: name.into(),
        intent,
        regions: Vec::new(),
        writeback_from: Vec::new(),
        ty,
        span: builtin_span(),
    }
}

impl Checker<'_> {
    pub(super) fn register_hash(&mut self, equal: TraitId) -> (TraitId, TraitId, EnumId) {
        let span = builtin_span();
        let hasher = TraitId(self.checked.traits.len());
        let hash = TraitId(hasher.0 + 1);
        for (name, supertraits, method) in [
            (
                "Hasher",
                vec![],
                CheckedTraitMethod {
                    name: "write".into(),
                    portable: false,
                    generics: GenericParams::default(),
                    params: vec![
                        param(0, "self", ParamIntent::Mut, Type::Param(0)),
                        param(
                            1,
                            "bytes",
                            ParamIntent::Read,
                            Type::Span(Box::new(Type::U8)),
                        ),
                    ],
                    return_ty: Type::Void,
                    result_header_err: None,
                    from_sources: vec![],
                    default_body: None,
                    span,
                },
            ),
            (
                "Hash",
                vec![bound(equal)],
                CheckedTraitMethod {
                    name: "hash".into(),
                    portable: false,
                    generics: GenericParams {
                        params: vec![GenericParam {
                            name: "H".into(),
                            bounds: vec![bound(hasher)],
                            implicit: false,
                            const_ty: None,
                            default: None,
                        }],
                        predicates: vec![],
                    },
                    params: vec![
                        param(0, "self", ParamIntent::Read, Type::Param(0)),
                        param(1, "hasher", ParamIntent::Mut, Type::Param(1)),
                    ],
                    return_ty: Type::Void,
                    result_header_err: None,
                    from_sources: vec![],
                    default_body: None,
                    span,
                },
            ),
        ] {
            self.checked.traits.push(CheckedTrait {
                name: name.into(),
                is_pub: true,
                is_builtin: true,
                generics: GenericParams::default(),
                supertraits,
                defaults: vec![],
                assoc_types: vec![],
                methods: vec![method],
                span,
            });
        }
        let error = EnumId(self.checked.enums.len());
        self.checked.enums.push(CheckedEnum {
            is_view: false,
            name: "AllocationError".into(),
            is_pub: true,
            is_builtin: true,
            is_copy: true,
            is_clone: true,
            is_equal: true,
            is_hash: false,
            is_debug: true,
            is_order: false,
            generics: GenericParams::default(),
            variants: vec![CheckedVariant {
                from: false,
                name: "Refused".into(),
                payload: VariantPayload::Unit,
                span,
            }],
            span,
        });
        (hash, hasher, error)
    }

    pub(super) fn register_map(&mut self) {
        use MapOp::*;
        use ParamIntent::{Mut, Read, Take};

        let b = self.checked.builtins;
        let key = Type::Param(0);
        let value = Type::Param(1);
        let map = Type::map(key.clone(), value.clone());
        let generics = self.hash_generics(true);
        let option = Type::Option(Box::new(value.clone()));
        // Only probes can use the specialized Text receiver. Register it
        // first: the ordinary read conversion also accepts a Text owner.
        for (owner, probe) in [
            (Type::map(Type::Text, value.clone()), Type::Str),
            (map.clone(), key.clone()),
        ] {
            for (name, op, intent, result) in [
                ("contains", Contains, Read, Type::Bool),
                ("inspect", Project, Read, Type::CaptureAddress),
                ("entry", Project, Mut, Type::CaptureAddress),
                ("remove", Remove, Mut, option.clone()),
            ] {
                let id = self.register_intrinsic(
                    name,
                    Some(owner.clone()),
                    2,
                    generics.clone(),
                    vec![("self", intent, map.clone()), ("key", Read, probe.clone())],
                    result,
                    None,
                    vec![],
                    BuiltinOp::Map(op, None),
                );
                if op == Project {
                    self.map_accessor(id);
                } else if op == Remove {
                    self.checked.functions[id.0]
                        .from_sources
                        .push(DependencySource::inherited(0, vec![]));
                }
            }
        }
        let refusal = Type::Tuple(vec![
            Type::Enum(b.allocation_error_enum, vec![]),
            key.clone(),
            value.clone(),
        ]);
        let write = ("self", Mut, map.clone());
        let take_key = ("key", Take, key.clone());
        let insert = vec![
            write.clone(),
            take_key.clone(),
            ("value", Take, value.clone()),
        ];
        for (name, op, inputs, ret, error) in [
            ("insert", Insert, insert.clone(), Type::Void, None),
            ("try_insert", TryInsert, insert, Type::Void, Some(refusal)),
        ] {
            let id = self.register_intrinsic(
                name,
                Some(map.clone()),
                2,
                generics.clone(),
                inputs,
                ret,
                error,
                vec![],
                BuiltinOp::Map(op, None),
            );
            if matches!(op, Insert | TryInsert) {
                let f = &mut self.checked.functions[id.0];
                f.params[0]
                    .writeback_from
                    .push(DependencySource::inherited(2, vec![]));
                if op == TryInsert {
                    f.from_sources.push(DependencySource::inherited(2, vec![]));
                }
            }
        }
        for (name, default) in [
            ("entry_or_insert", ("default", Take, value.clone())),
            (
                "entry_or_insert_with",
                ("make", Read, search::callback(vec![], value.clone())),
            ),
        ] {
            let id = self.register_intrinsic(
                name,
                Some(map.clone()),
                2,
                generics.clone(),
                vec![write.clone(), take_key.clone(), default],
                Type::CaptureAddress,
                None,
                vec![],
                BuiltinOp::Map(EntryOrInsert, None),
            );
            self.map_accessor(id);
        }
        let keep = search::callback(vec![(Read, key), (Read, value)], Type::Bool);
        self.register_intrinsic(
            "retain",
            Some(map),
            2,
            generics,
            vec![write, ("keep", Read, keep)],
            Type::Void,
            None,
            vec![],
            BuiltinOp::HashTraverse {
                item: EntryVisit::EntryMut,
                intent: Read,
                visit: None,
            },
        );
    }

    // Register after indexing the source-defined Key trait. Its associated
    // query is fixed by the receiver before checking the argument. Other
    // hashable keys continue to accept a read of the key itself.
    pub(super) fn register_map_lookup(&mut self, key_trait: TraitId, provider: Span) {
        // The text probe needs to replace a copy without acquiring a key or
        // yielding a writable slot. Its writeback is checked like any other.
        let item = Type::Param(0);
        let owner = Type::map(Type::Text, item.clone());
        let id = self.register_intrinsic(
            "replace_present",
            Some(owner.clone()),
            1,
            super::io::binder("V", vec![bound(self.checked.builtins.copy_trait)]),
            vec![
                ("self", ParamIntent::Mut, owner),
                ("query", ParamIntent::Read, Type::Str),
                ("item", ParamIntent::Read, item),
            ],
            Type::Bool,
            None,
            vec![],
            BuiltinOp::Map(MapOp::ReplacePresent, None),
        );
        let f = &mut self.checked.functions[id.0];
        f.span = provider;
        f.is_pub = false;
        f.params[0]
            .writeback_from
            .push(DependencySource::inherited(2, vec![]));

        let key = Type::Param(0);
        let value = Type::Param(1);
        let map = Type::map(key.clone(), value.clone());
        let mut exact = self.hash_generics(true);
        exact
            .predicates
            .push((value.clone(), vec![bound(self.checked.builtins.copy_trait)]));
        let mut borrowed = exact.clone();
        borrowed.params[0].bounds.push(bound(key_trait));
        let query = Type::AssocProj {
            base: Box::new(key.clone()),
            trait_ref: bound(key_trait),
            assoc: "Query".into(),
        };
        for (generics, probe) in [(borrowed, query), (exact, key)] {
            self.register_intrinsic(
                "get",
                Some(map.clone()),
                2,
                generics,
                vec![
                    ("self", ParamIntent::Read, map.clone()),
                    ("key", ParamIntent::Read, probe),
                ],
                Type::Option(Box::new(value.clone())),
                None,
                vec![DependencySource::inherited(0, vec![])],
                BuiltinOp::Map(MapOp::Get, None),
            );
        }
    }

    fn map_accessor(&mut self, id: FnId) {
        let f = &mut self.checked.functions[id.0];
        let address = f.body.tail.as_mut().unwrap();
        let CheckedExprKind::Call(CallTarget::Builtin(BuiltinOp::Map(op, _)), args) =
            &mut address.kind
        else {
            unreachable!()
        };
        let always = *op == MapOp::EntryOrInsert;
        if let Some(make) = args.get_mut(2)
            && let Type::Callable(signature) = &make.value.ty
        {
            // Specialize a real callable invocation. EntryOrInsert evaluates
            // it only on a miss; argument preparation still forms the closure
            // in written order. This is a compound accessor, not a primitive
            // whose only effects are the key's Hash and Equal witnesses.
            let target = CallTarget::Callable {
                callee: Box::new(make.value.clone()),
                acquisition: Acquisition::Mut,
                signature: *signature.clone(),
                direct: None,
            };
            make.acquisition = Acquisition::Move;
            make.value = CheckedExpr {
                id: ExprId(self.next_expr),
                span: f.span,
                ty: Type::Param(1),
                acquisition: Some(Acquisition::Move),
                origins: OriginSet::new(),
                loans: vec![],
                kind: CheckedExprKind::Call(target, vec![]),
            };
            self.next_expr += 1;
            let block = CheckedBlock {
                ty: Type::CaptureAddress,
                tail: f.body.tail.take(),
                ..empty_block(f.span)
            };
            f.body.tail = Some(Box::new(CheckedExpr {
                id: ExprId(self.next_expr),
                span: f.span,
                ty: Type::CaptureAddress,
                acquisition: None,
                origins: OriginSet::new(),
                loans: vec![],
                kind: CheckedExprKind::Block(block),
            }));
            self.next_expr += 1;
        }
        f.project_item(Type::Param(1), always);
    }

    pub(super) fn require_map_storage(
        &self,
        key: &Type,
        value: &Type,
        env: &mut TypeEnv,
        span: Span,
    ) -> Result<()> {
        self.infer_storage(key, env);
        if !value.is_copy_in(&self.checked, &env.generics) {
            self.infer_storage(value, env);
        }
        self.check_map_storage(key, value, &env.generics, span)
    }

    fn check_map_storage(
        &self,
        key: &Type,
        value: &Type,
        generics: &GenericParams,
        span: Span,
    ) -> Result<()> {
        let (ty, problem) = if !key.is_storable(&self.checked, generics) {
            (key, "Map keys must be Storable")
        } else if !value.is_storable(&self.checked, generics)
            && !value.is_copy_in(&self.checked, generics)
        {
            (value, "Map values must be Copy or Storable")
        } else {
            return Ok(());
        };
        Err(Diagnostic::invalid(
            "V1006",
            format!(
                "{problem}; found {}",
                ty.display_in(&self.checked, generics)
            ),
        )
        .at(span))
    }

    pub(in crate::checked) fn check_map_arguments(
        &self,
        key: &Type,
        value: &Type,
        generics: &GenericParams,
        span: Span,
    ) -> Result<()> {
        self.check_map_storage(key, value, generics, span)?;
        self.check_map_key_traits(key, generics, span)
    }

    pub(super) fn check_map_key_traits(
        &self,
        key: &Type,
        generics: &GenericParams,
        span: Span,
    ) -> Result<()> {
        for id in [
            self.checked.builtins.equal_trait,
            self.checked.builtins.hash_trait,
        ] {
            let tr = bound(id);
            if !key.implements_trait(&self.checked, generics, &tr) {
                return Err(invalid(
                    span,
                    format!(
                        "Map key type {} does not implement {}",
                        key.display_in(&self.checked, generics),
                        tr.display_in(&self.checked, generics)
                    ),
                ));
            }
        }
        Ok(())
    }

    pub(super) fn check_hash_supertrait(
        &self,
        declaration: Declaration,
        generics: &GenericParams,
        span: Span,
    ) -> Result<()> {
        let args = (0..generics.params.len()).map(Type::Param).collect();
        let ty = match declaration {
            Declaration::Struct(id) => Type::Struct(id, args),
            Declaration::Enum(id) => Type::Enum(id, args),
            _ => unreachable!(),
        };
        let mut assumed = generics.clone();
        for param in &mut assumed.params {
            param.bounds.push(bound(self.checked.builtins.hash_trait));
        }
        if !ty.is_equal_in(&self.checked, &assumed) {
            return Err(invalid(span, "deriving Hash requires Equal"));
        }
        Ok(())
    }
}
