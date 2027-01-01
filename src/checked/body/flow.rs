use super::*;

impl Body<'_, '_> {
    pub(super) fn block(
        &mut self,
        source: &ast::Block,
        expected: Option<&Type>,
        owning_tail: bool,
    ) -> Result<CheckedBlock> {
        let block = self.block_statements(source)?;
        self.finish_block(block, source, expected, owning_tail)
    }

    // Keep the block scope live until its tail has a context.
    pub(super) fn block_statements(&mut self, source: &ast::Block) -> Result<CheckedBlock> {
        self.scopes.push(BTreeMap::new());
        let mut block = empty_block(source.span);
        for stmt in &source.statements {
            let checked = match &stmt.kind {
                // HIR resolved this graph edge. It has no runtime operation or cleanup.
                StmtKind::Import(import) => {
                    if matches!(import.origin, ast::ImportOrigin::Named)
                        && let Some(root) = import.path.first()
                        && self.find_local(root).is_some()
                    {
                        return Err(invalid(
                            stmt.span,
                            format!("import root {root:?} is a local value, not a module"),
                        )
                        .hint("Rename the local or use a different module alias."));
                    }
                    self.scopes.import(stmt.span);
                    continue;
                }
                StmtKind::Binding {
                    mutable,
                    pattern,
                    ty,
                    value,
                    otherwise,
                } => {
                    // A local callable annotation constrains the signature, not
                    // the concrete environment stored in this binding.
                    let ty = ty
                        .as_ref()
                        .map(|ty| {
                            if matches!(value.kind, E::Closure { .. })
                                && let Some((inner, markers)) = ty.callback_parts()
                            {
                                let sig = self.checker.callback_interface(
                                    inner,
                                    markers,
                                    &mut self.env,
                                )?;
                                return Ok(Type::Callable(Box::new(sig)));
                            }
                            self.ty(ty)
                        })
                        .transpose()?;
                    let destructure = !matches!(&pattern.kind, P::Path { contextual: false, names } if names.len() == 1 && names[0] != "None");
                    let value = self.pattern_value(value, ty.as_ref(), destructure)?;
                    // A parameter can use a repeatable closure just once. A local
                    // annotation must not promise consumption but allow reuse.
                    if let (Some(Type::Callable(want)), Type::Closure(actual)) = (&ty, &value.ty)
                        && want.mode != actual.signature.mode
                    {
                        return Err(invalid(
                            value.span,
                            "the invocation mode of a local callback must match its literal",
                        ));
                    }
                    if *mutable && value.is_scoped_closure_literal() {
                        return Err(invalid(
                            pattern.span,
                            "scoped closure bindings cannot be writable; use let",
                        ));
                    }
                    if matches!(&pattern.kind, P::Wildcard) {
                        scope::check_discard(&value)?;
                    }
                    let otherwise = otherwise
                        .as_ref()
                        .map(|b| self.block(b, None, true))
                        .transpose()?;
                    if let Some(otherwise) = &otherwise
                        && otherwise.ty != Type::Never
                    {
                        return Err(invalid(otherwise.span, "let else block must diverge"));
                    }
                    let pattern = self.pattern_for_value(
                        pattern,
                        ty.as_ref()
                            .filter(|t| !matches!(t, Type::Callable(_)))
                            .unwrap_or(&value.ty),
                        &value,
                        *mutable,
                    )?;
                    if otherwise.is_none() && !self.irrefutable(&pattern) {
                        return Err(invalid(pattern.span, "refutable binding requires let else"));
                    }
                    if value.ty == Type::Never {
                        block.ty = Type::Never;
                    }
                    if let Pat::Bind(local) = pattern.kind
                        && self.locals[local.0].name != "_"
                        && self.must_use(&value)
                    {
                        self.checker
                            .must_use_bindings
                            .insert(pattern.span, value.span);
                    }
                    if !*mutable {
                        self.record_index_binding(&pattern, &value);
                    }
                    CheckedStmt::Bind {
                        pattern,
                        value,
                        otherwise,
                    }
                }
                StmtKind::Assign { op, place, value } => {
                    let mut destination = self.expr_with_access(place, None, true)?;
                    destination.require_storage()?;
                    super::super::pool::reject_pool_view_write(&destination)?;
                    if Self::column_acquisition(&destination).is_some() {
                        return Err(invalid(
                            place.span,
                            "cannot replace a table column descriptor",
                        ));
                    }
                    let C::Place(place) =
                        std::mem::replace(&mut destination.kind, C::Tuple(Vec::new()))
                    else {
                        return Err(invalid(place.span, "assignment requires a place"));
                    };
                    if matches!(place.ty, Type::Dyn(_)) {
                        return Err(invalid(place.span, "cannot assign to a bare dyn place"));
                    }
                    self.require_replaceable(&place)?;
                    self.writable(&place)?;
                    let ty = self.normalize(&place.ty);
                    if *op != "=" && !self.is_simd_lane(&ty) && !matches!(ty, Type::Simd(..)) {
                        let op = binary_op(op.trim_end_matches('='), stmt.span)?;
                        self.require_operator(Operator::Binary(op), &ty, stmt.span)?;
                        let update = self
                            .program()
                            .builtins
                            .compound_update(op)
                            .expect("binary update");
                        destination.kind = C::Place(place);
                        let rhs = self.expr(value, Some(&ty))?;
                        if rhs.ty == Type::Never {
                            block.ty = Type::Never;
                        }
                        let args = vec![
                            CheckedArgument {
                                parameter: 0,
                                acquisition: Acquisition::Mut,
                                value: destination,
                            },
                            CheckedArgument {
                                parameter: 1,
                                acquisition: Acquisition::Read,
                                value: rhs,
                            },
                        ];
                        let target = CallTarget::Function(update, vec![ty]);
                        block.statements.push(CheckedStmt::Expression(self.node(
                            stmt.span,
                            Type::Void,
                            C::Call(target, args),
                        )));
                        continue;
                    }
                    let value = if *op != "=" && ty == Type::Int {
                        let value = self.integer_operand(value)?;
                        self.own(value)?
                    } else if *op != "=" && matches!(ty, Type::Simd(..)) {
                        let value = self.simd_broadcast_operand(value, &ty)?;
                        self.own(value)?
                    } else {
                        self.value(value, Some(&place.ty))?
                    };
                    let op = (*op != "=")
                        .then(|| binary_op(op.trim_end_matches('='), stmt.span))
                        .transpose()?;
                    if let Some(op) = op {
                        self.binary_types(op, &place.ty, &value.ty, stmt.span)?;
                    }
                    if value.ty == Type::Never {
                        block.ty = Type::Never;
                    }
                    CheckedStmt::Assign { place, op, value }
                }
                StmtKind::Expression(expr) => {
                    let expr = self.value(expr, None)?;
                    scope::check_discard(&expr)?;
                    self.check_must_use(&expr)?;
                    if expr.ty == Type::Never {
                        block.ty = Type::Never;
                    }
                    CheckedStmt::Expression(expr)
                }
                StmtKind::Yield(expr) => self.yield_place(expr, stmt.span)?,
                StmtKind::Defer(expr) => {
                    let was_deferred = std::mem::replace(&mut self.in_defer, true);
                    let expr = self.expr(expr, Some(&Type::Void))?;
                    self.in_defer = was_deferred;
                    let id = DeferId(self.next_defer);
                    self.next_defer += 1;
                    CheckedStmt::Defer(id, expr)
                }
            };
            block.statements.push(checked);
        }
        Ok(block)
    }

    fn must_use(&self, expr: &CheckedExpr) -> bool {
        let program = self.program();
        (match &expr.ty {
            Type::Result { .. } => true,
            Type::Struct(id, _) => program.must_use_structs.contains(id),
            Type::Enum(id, _) => program.must_use_enums.contains(id),
            _ => false,
        }) || match &expr.kind {
            C::Call(CallTarget::Function(id, _), _) => program.must_use_functions.contains(id),
            C::Call(CallTarget::Callable { callee, .. }, _) => {
                matches!(callee.kind, C::FunctionAddress(id, _) if program.must_use_functions.contains(&id))
            }
            C::Call(
                CallTarget::DynMethod {
                    trait_id,
                    method_index,
                    ..
                },
                _,
            ) => program
                .must_use_trait_methods
                .contains(&(*trait_id, *method_index)),
            C::Call(
                CallTarget::TraitMethod {
                    trait_id,
                    method_index,
                    receiver_ty,
                    trait_args,
                    ..
                },
                _,
            ) => {
                let method = &program.traits[trait_id.0].methods[*method_index];
                program
                    .must_use_trait_methods
                    .contains(&(*trait_id, *method_index))
                    || types::find_matching_impl(
                        program,
                        &self.env.generics,
                        *trait_id,
                        receiver_ty,
                        trait_args,
                    )
                    .is_some_and(|(id, _)| {
                        program.impls[id.0].methods.iter().any(|(name, id)| {
                            *name == method.name && program.must_use_functions.contains(id)
                        })
                    })
            }
            _ => false,
        }
    }

    pub(super) fn check_must_use(&self, expr: &CheckedExpr) -> Result<()> {
        if !self.must_use(expr) {
            return Ok(());
        }
        let message = if let Type::Result { err, .. } = &expr.ty {
            if !self.in_defer
                && (**err == Type::Never
                    || self.error_target().as_ref() == Some(err)
                    || (self.reporting && self.reportable(err)))
            {
                "Result must be used; propagate with `?` or handle it with `catch` or `match`"
            } else {
                "Result must be used; handle it with `catch` or `match`"
            }
        } else {
            "@must_use value must be used"
        };
        Err(invalid(expr.span, message).hint(
            "Bind the value for later use. Only use `let _ = ...` if you intend to discard it.",
        ))
    }

    pub(super) fn finish_block(
        &mut self,
        block: CheckedBlock,
        source: &ast::Block,
        expected: Option<&Type>,
        owning_tail: bool,
    ) -> Result<CheckedBlock> {
        if let Some(tail) = &source.tail {
            let expr = self.expr(
                tail,
                if block.ty == Type::Never {
                    None
                } else {
                    expected
                },
            )?;
            let value = if owning_tail { self.own(expr)? } else { expr };
            return self.complete_block(block, value, expected, source.span);
        }
        self.scopes.pop();
        self.expect(source.span, &block.ty, expected)?;
        Ok(block)
    }

    pub(super) fn complete_block(
        &mut self,
        mut block: CheckedBlock,
        value: CheckedExpr,
        expected: Option<&Type>,
        span: Span,
    ) -> Result<CheckedBlock> {
        if block.ty != Type::Never {
            block.ty = value.ty.clone();
        }
        block.tail = Some(Box::new(value));
        self.scopes.pop();
        self.expect(span, &block.ty, expected)?;
        Ok(block)
    }

    pub(super) fn ensure_transfer(&self, span: Span) -> Result<()> {
        if self.in_defer {
            return Err(invalid(span, "defer cannot transfer control"));
        }
        Ok(())
    }

    pub(super) fn transfer(
        &mut self,
        kind: &str,
        label: Option<&str>,
        value: Option<&ast::Expr>,
        span: Span,
    ) -> Result<CheckedExpr> {
        self.ensure_transfer(span)?;
        if matches!(kind, "break" | "continue") {
            let index = self
                .loops
                .iter()
                .rposition(|context| label.is_none() || context.label.as_deref() == label)
                .ok_or_else(|| invalid(span, "loop transfer has no matching loop"))?;
            let id = self.loops[index].id;
            if kind == "continue" {
                return Ok(self.route_exit(span, Exit::Continue(id), None));
            }
            let context = &self.loops[index];
            let hint = context.expected.clone();
            let sibling = context.result.clone();
            let call = hint.context();
            let value = value
                .map(|value| {
                    let expected = call
                        .exact()
                        .or_else(|| super::join::sibling_hint(sibling.as_ref()?, value));
                    self.join_value(value, call, expected)
                })
                .transpose()?
                .map(Box::new);
            let ty = value.as_ref().map_or(&Type::Void, |value| &value.ty);
            if *ty != Type::Never {
                // Checking the operand may itself have added another exit.
                let context = &self.loops[index];
                self.expect(span, ty, call.exact())?;
                let result = self.join(
                    context.result.as_ref().unwrap_or(&Type::Never),
                    ty,
                    call.exact(),
                    span,
                )?;
                self.loops[index].result = Some(result);
            }
            return Ok(self.route_exit(span, Exit::Break(id), value));
        }
        if kind == "return" && self.infer_return {
            let value = value
                .map(|v| self.value(v, None))
                .transpose()?
                .map(Box::new);
            self.ret = value.as_ref().map_or(Type::Void, |v| v.ty.clone());
            self.infer_return = false;
            return Ok(self.route_exit(span, Exit::Return, value));
        }
        let (exit, ty) = match kind {
            "return" => (
                if self.err.is_some() {
                    Exit::ReturnOk
                } else {
                    Exit::Return
                },
                self.ret.clone(),
            ),
            "fail" => (
                Exit::Fail,
                self.error_target().ok_or_else(|| {
                    invalid(span, "cannot fail here: no enclosing error result").hint(
                        "Declare a fallible result such as `-> T ! E` or supply a result type for the closure.",
                    )
                })?,
            ),
            _ => unreachable!(),
        };
        if value.is_none() && ty != Type::Void {
            return Err(invalid(span, "transfer requires a value"));
        }
        let hint = self.return_hint(&ty);
        let value = value
            .map(|value| {
                let value = self.value(value, hint.as_ref())?;
                self.infer_hidden(&ty, &value.ty, value.span)?;
                Ok(Box::new(value))
            })
            .transpose()?;
        Ok(self.route_exit(span, exit, value))
    }
}
