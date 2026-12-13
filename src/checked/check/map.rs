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

        let span = builtin_span();
        let b = self.checked.builtins;
        let key = Type::Param(0);
        let value = Type::Param(1);
        let receiver = Type::map(key.clone(), value.clone());
        let option = Type::Option(Box::new(value.clone()));
        let make =
            |name: &str, op, access: Option<ParamIntent>, ret, error: Option<Type>, project| {
                let takes_entry = matches!(op, Insert | TryInsert | EntryOrInsert);
                let params = access
                    .map(|intent| param(0, "self", intent, receiver.clone()))
                    .into_iter()
                    .chain((!matches!(op, New | Len)).then(|| {
                        param(1, "key", if takes_entry { Take } else { Read }, key.clone())
                    }))
                    .chain(takes_entry.then(|| {
                        let name = if op == EntryOrInsert {
                            "default"
                        } else {
                            "value"
                        };
                        param(2, name, Take, value.clone())
                    }))
                    .collect::<Vec<_>>();
                let call_ty = if project {
                    Type::CaptureAddress
                } else if let Some(err) = &error {
                    Type::result(Type::Void, err.clone())
                } else {
                    ret
                };
                (name.to_owned(), op, access, params, call_ty, error, project)
            };
        for (name, op, access, params, call_ty, error, project) in [
            make("new", New, None, receiver.clone(), None, false),
            make("len", Len, Some(Read), Type::Int, None, false),
            make("contains", Contains, Some(Read), Type::Bool, None, false),
            make("get", Get, Some(Read), option.clone(), None, false),
            make("inspect", Project, Some(Read), Type::Void, None, true),
            make("entry", Project, Some(Mut), Type::Void, None, true),
            make(
                "entry_or_insert",
                EntryOrInsert,
                Some(Mut),
                Type::Void,
                None,
                true,
            ),
            make("insert", Insert, Some(Mut), Type::Void, None, false),
            make(
                "try_insert",
                TryInsert,
                Some(Mut),
                Type::Void,
                Some(Type::Tuple(vec![
                    Type::Enum(b.allocation_error_enum, vec![]),
                    key.clone(),
                    value.clone(),
                ])),
                false,
            ),
            make("remove", Remove, Some(Mut), option, None, false),
        ] {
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
            let args = params
                .iter()
                .map(|p| {
                    let acquisition = match p.intent {
                        Read => Acquisition::Read,
                        Mut => Acquisition::Mut,
                        Take => Acquisition::Move,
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
            let tail = expr(
                call_ty.clone(),
                None,
                CheckedExprKind::Call(CallTarget::Builtin(BuiltinOp::Map(op, None)), args),
            );
            let (statements, tail, body_ty) = if project {
                (vec![CheckedStmt::YieldIfPresent(tail)], None, Type::Void)
            } else {
                (vec![], Some(Box::new(tail)), call_ty.clone())
            };
            self.checked.functions.push(CheckedFunction {
                name,
                inherent_on: Some(receiver.clone()),
                impl_trait: None,
                impl_generic_count: 2,
                is_pub: true,
                is_builtin: true,
                generics: GenericParams {
                    params: vec![
                        GenericParam {
                            name: "K".into(),
                            bounds: vec![bound(b.equal_trait), bound(b.hash_trait)],
                            implicit: false,
                            const_ty: None,
                            default: None,
                        },
                        GenericParam {
                            name: "V".into(),
                            bounds: vec![],
                            implicit: false,
                            const_ty: None,
                            default: None,
                        },
                    ],
                    predicates: if matches!(op, Get) {
                        vec![(value.clone(), vec![bound(b.copy_trait)])]
                    } else {
                        vec![]
                    },
                },
                locals: params
                    .iter()
                    .map(|p| CheckedLocal {
                        name: p.name.clone(),
                        ty: p.ty.clone(),
                        mutable: p.intent == Mut,
                        borrowed: false,
                        span,
                    })
                    .collect(),
                params,
                accessor: project.then(|| CheckedAccessor {
                    always: op == EntryOrInsert,
                    intent: if access == Some(Mut) {
                        ProjectionIntent::Mut
                    } else {
                        ProjectionIntent::Read
                    },
                    ty: value.clone(),
                }),
                return_ty: if project || error.is_some() {
                    Type::Void
                } else {
                    call_ty.clone()
                },
                result_header_err: error,
                from_sources: vec![],
                body: CheckedBlock {
                    span,
                    statements,
                    tail,
                    ty: body_ty,
                    cleanup: vec![],
                    exit: Some(Exit::Return),
                },
                boundary: FunctionBoundary::Safe,
                may_suspend: false,
                once_captures: vec![],
                span,
            });
        }
    }

    pub(in crate::checked) fn check_map_arguments(
        &self,
        key: &Type,
        value: &Type,
        generics: &GenericParams,
        span: Span,
    ) -> Result<()> {
        if [key, value]
            .iter()
            .any(|ty| !ty.is_storable(&self.checked, generics))
        {
            return Err(Diagnostic::invalid(
                "V1006",
                "Map cannot store a dependent view or a type that may carry one",
            )
            .at(span));
        }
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
