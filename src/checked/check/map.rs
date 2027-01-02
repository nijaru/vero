use super::*;

impl CheckedFunction {
    pub(crate) fn map_visitor(&self) -> Option<ParamIntent> {
        if !self.is_builtin || !matches!(self.inherent_on, Some(Type::Map { .. })) {
            return None;
        }
        match &self.body.tail.as_ref()?.kind {
            CheckedExprKind::Call(
                CallTarget::Builtin(BuiltinOp::HashTraverse {
                    item: EntryVisit::EntryMut,
                    intent,
                    ..
                }),
                _,
            ) => Some(*intent),
            _ => None,
        }
    }
}

impl CallableEffects {
    pub(crate) fn map_entry() -> Self {
        let mut effects = Self::default();
        effects
            .writes
            .insert(1, vec![DependencySource::inherited(0, vec![])]);
        effects
    }
}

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
                    lending: Default::default(),
                    name: "write".into(),
                    portable: None,
                    generics: GenericParams::default(),
                    params: vec![
                        param(0, "self", ParamIntent::Mut, Type::Param(0)),
                        param(
                            1,
                            "bytes",
                            ParamIntent::RangeRead,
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
                    lending: Default::default(),
                    name: "hash".into(),
                    portable: None,
                    generics: GenericParams {
                        params: vec![GenericParam {
                            callable: None,
                            name: "H".into(),
                            bounds: vec![bound(hasher)],
                            implicit: false,
                            const_ty: None,
                            default: None,
                        }],
                        ..Default::default()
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
        for (name, op, error) in [
            (
                "insert",
                Insert,
                Some(Type::Enum(b.allocation_error_enum, vec![])),
            ),
            ("insert_recover", InsertRecover, Some(refusal)),
        ] {
            let id = self.register_intrinsic(
                name,
                Some(map.clone()),
                2,
                generics.clone(),
                insert.clone(),
                Type::Void,
                error,
                vec![],
                BuiltinOp::Map(op, None),
            );
            let f = &mut self.checked.functions[id.0];
            for input in [1, 2] {
                f.params[0]
                    .writeback_from
                    .push(DependencySource::inherited(input, vec![]));
                if op == InsertRecover {
                    let mut source = DependencySource::inherited(input, vec![]);
                    source.component = vec![
                        LoanProjection::Variant(VariantId::Err),
                        LoanProjection::Field(0),
                        LoanProjection::Field(input),
                    ];
                    f.from_sources.push(source);
                }
            }
        }
        let keep = io::callback(vec![(Read, key), (Read, value)], Type::Bool);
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
    pub(super) fn register_map_lookup(&mut self, key_trait: TraitId) {
        let key = Type::Param(0);
        let value = Type::Param(1);
        let map = Type::map(key.clone(), value.clone());
        use MapOp::*;
        use ParamIntent::{Mut, Read, Take};
        let exact = self.hash_generics(true);
        let mut borrowed = exact.clone();
        borrowed.params[0].bounds.push(bound(key_trait));
        let query = Type::AssocProj {
            base: Box::new(key.clone()),
            trait_ref: bound(key_trait),
            assoc: "Query".into(),
        };
        let option = Type::Option(Box::new(value.clone()));
        for (is_borrowed, generics, probe) in [(true, borrowed, query), (false, exact, key)] {
            for (name, op, intent, result) in [
                ("contains", Contains, Read, Type::Bool),
                ("inspect", Project, Read, Type::CaptureAddress),
                ("entry", Project, Mut, Type::CaptureAddress),
                ("remove", Remove, Mut, option.clone()),
                ("get", Get, Read, option.clone()),
            ] {
                let mut bounds = generics.clone();
                if op == Get {
                    bounds
                        .predicates
                        .push((value.clone(), vec![bound(self.checked.builtins.copy_trait)]));
                }
                let id = self.register_intrinsic(
                    name,
                    Some(map.clone()),
                    2,
                    bounds,
                    vec![("self", intent, map.clone()), ("key", Read, probe.clone())],
                    result,
                    None,
                    vec![],
                    BuiltinOp::Map(op, None),
                );
                if op == Project {
                    self.map_accessor(id);
                } else if matches!(op, Get | Remove) {
                    self.checked.functions[id.0]
                        .from_sources
                        .push(DependencySource::inherited(
                            0,
                            vec![LoanProjection::Field(1)],
                        ));
                }
            }
            let key_intent = if is_borrowed { Read } else { Take };
            let mut factory = io::callback(vec![], value.clone());
            let Type::Callable(sig) = &mut factory else {
                unreachable!()
            };
            // The nullary factory may lend from its scoped environment.
            sig.effects.from.push(DependencySource::broad(0));
            for (name, default) in [
                ("entry_or_insert", ("default", Take, value.clone())),
                ("entry_or_insert_with", ("make", Read, factory)),
            ] {
                let id = self.register_intrinsic(
                    name,
                    Some(map.clone()),
                    2,
                    generics.clone(),
                    vec![
                        ("self", Mut, map.clone()),
                        ("key", key_intent, probe.clone()),
                        default,
                    ],
                    Type::CaptureAddress,
                    None,
                    vec![],
                    BuiltinOp::Map(EntryOrInsert, None),
                );
                let f = &mut self.checked.functions[id.0];
                if !is_borrowed {
                    f.params[0]
                        .writeback_from
                        .push(DependencySource::inherited(1, vec![]));
                }
                let source = if name == "entry_or_insert_with" {
                    DependencySource::broad(2)
                } else {
                    DependencySource::inherited(2, vec![])
                };
                f.params[0].writeback_from.push(source);
                self.map_accessor(id);
            }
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
        let inserting = *op == MapOp::EntryOrInsert;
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
                kind: CheckedExprKind::Block(block),
            }));
            self.next_expr += 1;
        }
        f.project_item(Type::Param(1), inserting);
        if inserting {
            f.result_header_err = Some(Type::Enum(
                self.checked.builtins.allocation_error_enum,
                vec![],
            ));
            f.body.exit = Some(Exit::ReturnOk);
        }
    }

    pub(super) fn require_map_storage(
        &self,
        key: &Type,
        value: &Type,
        env: &mut TypeEnv,
        span: Span,
    ) -> Result<()> {
        for (name, ty) in [("keys", key), ("values", value)] {
            if ty.is_copy_in(&self.checked, &env.generics) {
                continue;
            }
            self.infer_storage(ty, env);
            if !ty.is_storable(&self.checked, &env.generics) {
                return Err(Diagnostic::invalid(
                    "V1006",
                    format!(
                        "Map {name} must be Copy or Storable; found {}",
                        ty.display_in(&self.checked, &env.generics)
                    ),
                )
                .at(span));
            }
        }
        Ok(())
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
