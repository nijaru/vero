use super::*;

impl CheckedFunction {
    pub(super) fn project_item(&mut self, ty: Type, always: bool) {
        let address = *self.body.tail.take().expect("intrinsic projection");
        self.accessor = Some(CheckedAccessor {
            publish_receiver: false,
            always,
            intent: if self.params[0].intent.access() == ParamIntent::Mut {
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
    pub(super) fn register_owner_constructor(&mut self, name: &str, owner: Type, op: BuiltinOp) {
        let elem = Type::Param(0);
        let inputs = [("value", ParamIntent::Take, elem.clone())];
        self.register_container_intrinsic(
            "new_recover",
            owner.clone(),
            Some("T"),
            inputs.to_vec(),
            owner.clone(),
            Some(self.allocation_refusal(elem)),
            vec![],
            op,
        );
        let b = self.checked.builtins;
        let mut f = io::io_function(
            "new",
            io::params(&inputs),
            owner.clone(),
            Some(Type::Enum(b.allocation_error_enum, vec![])),
        );
        f.inherent_on = Some(owner);
        f.impl_generic_count = 1;
        f.generics = io::binder("T", vec![io::trait_ref(b.storable_trait)]);
        self.check_io_body(
            &mut f,
            &format!(
                "fn body() {{ return {name}.[T].new_recover(take value) catch (err, _) => fail err }}"
            ),
        );
        self.push_io_function(f);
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

    // A copied view can share its backing with the collection. For an
    // abstract element without Copy, a signature must promise independence.
    pub(super) fn require_element(
        &self,
        name: &str,
        elem: &Type,
        env: &mut TypeEnv,
        span: Span,
    ) -> Result<()> {
        // A method can reuse its receiver's element without proving which
        // alternative holds. This evidence never implies Storable.
        if matches!(&env.self_ty, Some(Type::List(t) | Type::Deque(t)) if **t == *elem)
            || elem.is_copy_in(&self.checked, &env.generics)
        {
            return Ok(());
        }
        self.require_storage(name, elem, env, span)
    }

    pub(super) fn infer_storage(&self, elem: &Type, env: &mut TypeEnv) {
        if !env.infer_signature_constraints {
            return;
        }
        let obligations = elem
            .storage_obligations(&self.checked, &env.generics)
            .filter(|ty| matches!(ty, Type::Param(_) | Type::AssocProj { .. }) && ty.has_generic())
            .collect::<BTreeSet<_>>();
        for ty in obligations {
            env.generics.predicates.push((
                ty,
                vec![TraitRef {
                    trait_id: self.checked.builtins.storable_trait,
                    args: vec![],
                }],
            ));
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
                    callable: None,
                    name: name.into(),
                    bounds: vec![],
                    implicit: false,
                    const_ty: None,
                    default: None,
                })
                .collect(),
            ..Default::default()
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
                    ParamIntent::Read | ParamIntent::RangeRead => Acquisition::Read,
                    ParamIntent::Mut | ParamIntent::RangeMut => Acquisition::Mut,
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
            lending: Default::default(),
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
                    mutable: p.intent.access() == ParamIntent::Mut,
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
                exit: Some(Exit::Return),
            },
            boundary: FunctionBoundary::Safe,
            may_suspend: false,
            may_park: false,
            may_block: false,
            closure: None,
            once_captures: vec![],
            span,
        });
        id
    }
}
