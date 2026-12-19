use super::*;

impl CheckedFunction {
    pub(super) fn project_item(&mut self, ty: Type, always: bool) {
        let address = *self.body.tail.take().expect("intrinsic projection");
        self.accessor = Some(CheckedAccessor {
            publish_receiver: false,
            always,
            intent: if self.params[0].intent == ParamIntent::Mut {
                ProjectionIntent::Mut
            } else {
                ProjectionIntent::Read
            },
            ty,
        });
        self.return_ty = Type::Void;
        self.body.ty = Type::Void;
        self.body
            .statements
            .push(CheckedStmt::YieldIfPresent(address));
    }
}

impl Checker<'_> {
    pub(super) fn default_capacity(&mut self, id: FnId) {
        self.checked.parameter_defaults.insert(
            id,
            vec![Some(ParameterDefault::Scalar(ConstExpr {
                ty: Type::Int,
                kind: ConstExprKind::Integer(0),
            }))],
        );
    }

    pub(super) fn allocation_refusal(&self, item: Type) -> Type {
        Type::Tuple(vec![
            Type::Enum(self.checked.builtins.allocation_error_enum, vec![]),
            item,
        ])
    }

    // Only a signature may add assumptions. Decompose transparent products
    // and sums so e.g. List[Option[T]] exports T: Storable, not a bound
    // that the generic body cannot use when it extracts the payload.
    pub(super) fn require_storage(
        &self,
        name: &str,
        elem: &Type,
        env: &mut TypeEnv,
        span: Span,
    ) -> Result<()> {
        self.infer_storage(elem, env);
        self.check_region_item(name, elem, env, span)
    }

    pub(super) fn infer_storage(&self, elem: &Type, env: &mut TypeEnv) {
        if env.infer_signature_constraints {
            let mut pending = vec![elem.clone()];
            while let Some(ty) = pending.pop() {
                match ty.normalize(&self.checked, &env.generics) {
                    ty @ (Type::Param(_) | Type::AssocProj { .. }) if ty.has_generic() => {
                        if !ty.is_storable(&self.checked, &env.generics) {
                            env.generics.predicates.push((
                                ty,
                                vec![TraitRef {
                                    trait_id: self.checked.builtins.storable_trait,
                                    args: vec![],
                                }],
                            ));
                        }
                    }
                    Type::Array { elem, .. } | Type::Option(elem) => pending.push(*elem),
                    Type::Tuple(items) => pending.extend(items),
                    Type::Result { ok, err } => pending.extend([*ok, *err]),
                    _ => {}
                }
            }
        }
    }

    pub(super) fn check_region_item(
        &self,
        name: &str,
        elem: &Type,
        env: &TypeEnv,
        span: Span,
    ) -> Result<()> {
        if !elem.is_storable(&self.checked, &env.generics) {
            return Err(Diagnostic::invalid(
                "V1006",
                format!("{name} cannot store a dependent view or a type that may carry one"),
            )
            .at(span));
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn register_container_intrinsic(
        &mut self,
        name: &str,
        owner: Type,
        generic: Option<&str>,
        inputs: Vec<(&str, ParamIntent, Type)>,
        return_ty: Type,
        result_header_err: Option<Type>,
        from_sources: Vec<DependencySource>,
        op: BuiltinOp,
    ) -> FnId {
        let impl_generic_count = usize::from(matches!(
            owner,
            Type::Box(_)
                | Type::List(_)
                | Type::Deque(_)
                | Type::Pool(PoolKind::Pool, _)
                | Type::Span(_)
                | Type::MutSpan(_)
                | Type::Sync(..)
        ));
        let generics = GenericParams {
            params: generic
                .into_iter()
                .map(|name| GenericParam {
                    name: name.into(),
                    bounds: vec![],
                    implicit: false,
                    const_ty: None,
                    default: None,
                })
                .collect(),
            predicates: vec![],
        };
        self.register_intrinsic(
            name,
            Some(owner),
            impl_generic_count,
            generics,
            inputs,
            return_ty,
            result_header_err,
            from_sources,
            op,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn register_intrinsic(
        &mut self,
        name: &str,
        inherent_on: Option<Type>,
        impl_generic_count: usize,
        generics: GenericParams,
        inputs: Vec<(&str, ParamIntent, Type)>,
        return_ty: Type,
        result_header_err: Option<Type>,
        from_sources: Vec<DependencySource>,
        op: BuiltinOp,
    ) -> FnId {
        let span = builtin_span();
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
        let params: Vec<_> = inputs
            .into_iter()
            .enumerate()
            .map(|(i, (name, intent, ty))| CheckedParam {
                local: LocalId(i),
                name: name.into(),
                intent,
                regions: Vec::new(),
                writeback_from: Vec::new(),
                ty,
                span,
            })
            .collect();
        let args = params
            .iter()
            .map(|p| {
                let acquisition = match p.intent {
                    ParamIntent::Read => Acquisition::Read,
                    ParamIntent::Mut => Acquisition::Mut,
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
        let ty = match &result_header_err {
            Some(err) => Type::result(return_ty.clone(), err.clone()),
            None => return_ty.clone(),
        };
        let tail = expr(
            ty.clone(),
            None,
            CheckedExprKind::Call(CallTarget::Builtin(op), args),
        );
        let id = FnId(self.checked.functions.len());
        self.checked.functions.push(CheckedFunction {
            name: name.into(),
            impl_generic_count,
            inherent_on,
            impl_trait: None,
            is_pub: true,
            is_builtin: true,
            generics,
            locals: params
                .iter()
                .map(|p| CheckedLocal {
                    name: p.name.clone(),
                    ty: p.ty.clone(),
                    mutable: p.intent == ParamIntent::Mut,
                    borrowed: false,
                    span,
                })
                .collect(),
            params,
            accessor: None,
            return_ty,
            result_header_err,
            from_sources,
            body: CheckedBlock {
                span,
                statements: vec![],
                tail: Some(Box::new(tail)),
                ty,
                cleanup: vec![],
                exit: Some(Exit::Return),
            },
            boundary: FunctionBoundary::Safe,
            may_suspend: false,
            once_captures: vec![],
            span,
        });
        id
    }
}
