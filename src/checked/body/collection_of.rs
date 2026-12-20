use super::*;

impl Body<'_, '_> {
    pub(super) fn collection_of(
        &mut self,
        decl: Declaration,
        explicit: Option<Vec<Type>>,
        args: &[&ast::Expr],
        expected: Option<&Type>,
        span: Span,
    ) -> Result<(Type, C)> {
        let set = self.program().builtins.set_struct;
        let item_hint = if let Some(explicit) = explicit {
            match (decl, explicit.as_slice()) {
                (Declaration::Map, [key, value]) => {
                    Some(Type::Tuple(vec![key.clone(), value.clone()]))
                }
                (Declaration::List | Declaration::Struct(_), [item]) => Some(item.clone()),
                _ => {
                    return Err(invalid(
                        span,
                        "incorrect number of collection type arguments",
                    ));
                }
            }
        } else {
            match (decl, expected.map(|ty| self.normalize(ty))) {
                (Declaration::List, Some(Type::List(item))) => Some(*item),
                (Declaration::Map, Some(Type::Map { key, value })) => {
                    Some(Type::Tuple(vec![*key, *value]))
                }
                (Declaration::Struct(_), Some(Type::Struct(id, items))) if id == set => {
                    items.into_iter().next()
                }
                _ => None,
            }
        };
        let mut items = Vec::with_capacity(args.len());
        let mut item_ty = item_hint;
        for arg in args {
            let item = self.argument(arg, 0, ParamIntent::Take, item_ty.as_ref())?;
            if item.value.ty != Type::Never {
                item_ty.get_or_insert_with(|| item.value.ty.clone());
            }
            items.push(item);
        }
        let item = item_ty.ok_or_else(|| {
            invalid(
                span,
                "cannot infer collection item type; supply type arguments or an expected type",
            )
        })?;
        let (owner, target, insert_result) = match decl {
            Declaration::List => (
                Type::List(Box::new(item)),
                CallTarget::Builtin(BuiltinOp::List(ListOp::PushLiteral)),
                Type::Void,
            ),
            Declaration::Map => {
                let Type::Tuple(fields) = &item else {
                    return Err(invalid(span, "Map.of requires key-value pairs"));
                };
                let [key, value] = fields.as_slice() else {
                    return Err(invalid(span, "Map.of requires key-value pairs"));
                };
                self.checker
                    .check_map_arguments(key, value, &self.env.generics, span)?;
                // Keep the writeback contract of an explicit Map.insert.
                let owner = Type::map(key.clone(), value.clone());
                let (id, _) = self
                    .inherent(&owner, "insert", span, &mut None)?
                    .expect("Map.insert");
                (owner, CallTarget::Function(id, fields.clone()), Type::Void)
            }
            _ => {
                self.checker
                    .check_map_arguments(&item, &Type::Void, &self.env.generics, span)?;
                (
                    Type::Struct(set, vec![item]),
                    CallTarget::Builtin(BuiltinOp::Set(SetOp::Insert, None)),
                    Type::Bool,
                )
            }
        };
        self.checker.check_view_storage(&owner, &self.env, span)?;

        // Expand to checked bindings and existing insertion operations. The
        // ordinary cleanup graph owns the partial collection if an argument
        // returns, fails, or otherwise leaves this block before insertion.
        self.scopes.push(BTreeMap::new());
        let local = self.local("$collection", owner.clone(), true, span);
        let init = self.node(
            span,
            owner.clone(),
            C::Call(CallTarget::Builtin(BuiltinOp::EmptyCollection), Vec::new()),
        );
        let mut statements = vec![CheckedStmt::Bind {
            pattern: CheckedPattern {
                ty: owner.clone(),
                span,
                kind: Pat::Bind(local),
            },
            value: init,
            otherwise: None,
        }];
        for mut item in items {
            let receiver = self.collection_place(local, &owner, Acquisition::Mut, span);
            let mut operands = vec![CheckedArgument {
                parameter: 0,
                acquisition: Acquisition::Mut,
                value: receiver,
            }];
            if let Type::Map { key, value } = &owner {
                let pair_ty = Type::Tuple(vec![(**key).clone(), (**value).clone()]);
                let mut fields = Vec::new();
                for (i, ty) in [key.as_ref(), value.as_ref()].into_iter().enumerate() {
                    let local = self.local(
                        if i == 0 { "$key" } else { "$value" },
                        ty.clone(),
                        false,
                        span,
                    );
                    fields.push(CheckedPattern {
                        ty: ty.clone(),
                        span,
                        kind: Pat::Bind(local),
                    });
                    let acquisition = if self.is_copy(ty) {
                        Acquisition::Copy
                    } else {
                        Acquisition::Move
                    };
                    let value = self.collection_place(local, ty, acquisition, span);
                    operands.push(CheckedArgument {
                        parameter: i + 1,
                        acquisition,
                        value,
                    });
                }
                statements.push(CheckedStmt::Bind {
                    pattern: CheckedPattern {
                        ty: pair_ty,
                        span,
                        kind: Pat::Tuple(fields),
                    },
                    value: item.value,
                    otherwise: None,
                });
            } else {
                item.parameter = 1;
                operands.push(item);
            }
            let expr = self.node(
                span,
                insert_result.clone(),
                C::Call(target.clone(), operands),
            );
            statements.push(CheckedStmt::Expression(expr));
        }
        let tail = self.collection_place(local, &owner, Acquisition::Move, span);
        self.scopes.pop();
        Ok((
            owner.clone(),
            C::Block(CheckedBlock {
                span,
                statements,
                tail: Some(Box::new(tail)),
                ty: owner,
                cleanup: Vec::new(),
                exit: None,
            }),
        ))
    }

    fn collection_place(
        &mut self,
        local: LocalId,
        ty: &Type,
        acquisition: Acquisition,
        span: Span,
    ) -> CheckedExpr {
        let mut expr = self.node(
            span,
            ty.clone(),
            C::Place(CheckedPlace {
                root: local,
                projections: Vec::new(),
                ty: ty.clone(),
                span,
            }),
        );
        expr.acquisition = Some(acquisition);
        expr
    }
}
