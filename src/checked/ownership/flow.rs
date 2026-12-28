use super::*;

impl Builder<'_> {
    pub(super) fn block(
        &mut self,
        block: &mut CheckedBlock,
        out: Option<Slot>,
        root: Option<Exit>,
    ) {
        self.block_in(block, out, root, Vec::new());
    }

    pub(super) fn block_in(
        &mut self,
        block: &mut CheckedBlock,
        out: Option<Slot>,
        root: Option<Exit>,
        mut entries: Vec<Cleanup>,
    ) {
        let scope = self.next_gpu_scope;
        self.next_gpu_scope += 1;
        self.gpu_scopes.push(scope);
        entries.insert(0, Cleanup::DrainGpu(scope, block.span));
        self.cleanup.push(entries);
        for stmt in &mut block.statements {
            match stmt {
                CheckedStmt::Bind {
                    pattern,
                    value,
                    otherwise,
                } => {
                    self.full_expression(|this| this.expr(value));
                    let source = Slot::Expr(value.id);
                    if let Some(otherwise) = otherwise {
                        let success = self.label();
                        let failure = self.label();
                        self.test_pattern(pattern, value, success, failure);
                        self.current = Some(failure);
                        self.block(otherwise, None, None);
                        self.current = Some(success);
                    }
                    self.bind(pattern, source, Vec::new());
                }
                CheckedStmt::Assign { place, op, value } => self.full_expression(|this| {
                    // Record the decision before remapping the pending slot to
                    // its capture parameter. Only the selected path moves.
                    if let Some(mut owner) =
                        this.capture_bindings.exit_moves.get(&place.root).cloned()
                    {
                        let footprint = this.place(&mut owner);
                        this.emit(Event::ProtectExit {
                            place: footprint,
                            span: owner.span,
                        });
                    }
                    let footprint = if op.is_some() {
                        // Pin the selected place through the RHS. Assign checks
                        // exclusive access only when the result is written.
                        let footprint = this.place(place);
                        let out = Slot::Update(value.id);
                        this.emit(Event::Access {
                            out,
                            whole_receiver: false,
                            access: Access {
                                place: footprint.clone(),
                                deref_projections: this.deref_projections(place),
                                acquisition: Acquisition::Read,
                                span: place.span,
                                carry: false,
                                descriptor: false,
                                shared_backing: false,
                                lifetime_only: false,
                                loan: true,
                            },
                        });
                        this.expr(value);
                        this.emit(Event::Use(vec![out]));
                        footprint
                    } else {
                        this.expr(value);
                        this.cleanup.push(vec![Cleanup::Argument(value.id)]);
                        let footprint = this.place(place);
                        this.cleanup.pop();
                        footprint
                    };
                    if place.ty.may_carry_view(this.program, this.env())
                        && may_need_drop(this.program, this.env(), &place.ty)
                    {
                        // Overwrite observes the old owner's dependencies during destruction.
                        this.emit(Event::Use(vec![
                            Slot::Local(footprint.root),
                            Slot::Expr(value.id),
                        ]));
                    }
                    this.emit(Event::Assign {
                        // A field read can carry a constructor's whole retention
                        // maximum. Writing the identical place back adds no origin.
                        identity_store: op.is_none()
                            && footprint.path.iter().all(|p| matches!(p, Part::Field(_)))
                            && this.places.get(&value.id) == Some(&footprint),
                        place: footprint,
                        deref_projections: this.deref_projections(place),
                        value: Slot::Expr(value.id),
                        value_span: value.span,
                        span: place.span,
                        requires_live: op.is_some() || this.projects_owned_storage(place),
                        alias: this.locals[place.root.0].borrowed,
                        replaced: None,
                    });
                }),
                CheckedStmt::Defer(id, expr) => self
                    .current_scope()
                    .push(Cleanup::Defer(*id, Box::new(expr.clone()))),
                CheckedStmt::Yield(expr) => self.full_expression(|this| {
                    this.expr(expr);
                    this.emit(Event::Use(vec![Slot::Expr(expr.id)]));
                    this.yields.insert(this.current.unwrap());
                }),
                CheckedStmt::YieldIfPresent(expr) | CheckedStmt::Expression(expr) => self
                    .full_expression(|this| {
                        this.expr(expr);
                        this.emit(Event::Use(vec![Slot::Expr(expr.id)]));
                    }),
            }
        }
        let tail = block.tail.as_mut().map(|expr| {
            self.full_expression(|this| this.expr(expr));
            Slot::Expr(expr.id)
        });
        let result_span = block.tail.as_ref().map_or(block.span, |expr| expr.span);
        if let (Some(out), Some(tail)) = (out, tail) {
            self.project(out, tail, Vec::new());
        } else if let Some(out) = out {
            self.set(out, vec![]);
        }
        if let Some(exit) = root {
            block.exit = root;
            self.emit(Event::Exit {
                exit,
                payload: tail,
                span: result_span,
            });
        }
        block.cleanup = self.run_cleanup(
            if root.is_some() {
                0
            } else {
                self.cleanup.len() - 1
            },
            tail.is_some(),
        );
        if root.is_some() {
            self.protect_exit(tail);
        } else if let Some(protected) = out.or(tail) {
            self.emit(Event::Use(vec![protected]));
        }
        self.cleanup.pop();
        self.gpu_scopes.pop();
    }

    pub(super) fn run_cleanup(&mut self, depth: usize, protect: bool) -> Vec<CleanupStep> {
        let entries = self.cleanup[depth..]
            .iter()
            .rev()
            .flat_map(|scope| {
                let registrar = match scope.first() {
                    Some(Cleanup::DrainGpu(id, _)) => Some(*id),
                    _ => None,
                };
                scope
                    .iter()
                    .rev()
                    .cloned()
                    .map(move |entry| (registrar, entry))
            })
            .collect::<Vec<_>>();
        let mut plan = Vec::new();
        if protect {
            plan.push(CleanupStep::ProtectOutgoing);
        }
        // Defers run in their declaring block even on a multi-block exit.
        // Preserve reverse registration order, draining before a backing can
        // drop and again if a later defer can have submitted more work.
        let mut drained = false;
        for (registrar, entry) in entries {
            match entry {
                Cleanup::EndStep(receiver, span) => self.emit(Event::EndStep(receiver, span)),
                Cleanup::Local(id) => {
                    let local = &self.locals[id.0];
                    if !local.borrowed && !local.ty.is_copy_in(self.program, self.env()) {
                        if local.ty.may_carry_view(self.program, self.env())
                            && may_need_drop(self.program, self.env(), &local.ty)
                        {
                            self.emit(Event::Use(vec![Slot::Local(id)]));
                        }
                        if !drained
                            && let Some(scope) = registrar
                            && self.gpu_registrars.contains(&scope)
                        {
                            plan.push(CleanupStep::DrainGpu(scope));
                            drained = true;
                        }
                        plan.push(CleanupStep::DropInitialized(id));
                    }
                    self.emit(Event::EndLocal(id));
                }
                Cleanup::Defer(id, mut expr) => {
                    self.gpu_scopes.push(registrar.expect("lexical defer"));
                    self.full_expression(|this| {
                        this.expr(&mut expr);
                        this.emit(Event::Use(vec![Slot::Expr(expr.id)]));
                    });
                    self.gpu_scopes.pop();
                    drained = false;
                    self.defers.insert(id, *expr);
                    plan.push(CleanupStep::RunDefer(id));
                }
                Cleanup::Argument(id) => {
                    self.emit(Event::Use(vec![Slot::Expr(id)]));
                    plan.push(CleanupStep::ReleaseArgument(id));
                }
                Cleanup::GuardInput(id) => {
                    self.emit(Event::Use(vec![Slot::Expr(id)]));
                    plan.push(CleanupStep::ReleaseGuardInput(id));
                }
                Cleanup::DrainScope(local) => {
                    self.emit(Event::DrainScope(local));
                    self.emit(Event::EndLocal(local));
                    plan.push(CleanupStep::DrainScope(local));
                }
                Cleanup::DrainGpu(scope, span) => {
                    if !drained && self.gpu_registrars.contains(&scope) {
                        plan.push(CleanupStep::DrainGpu(scope));
                    }
                    drained = false;
                    self.emit(Event::DrainGpu(scope, span));
                }
                Cleanup::EndCancelContext(id) => plan.push(CleanupStep::EndCancelContext(id)),
                Cleanup::Projection(local, arguments, publish) => {
                    if let Some(event) = publish {
                        self.emit(*event);
                    }
                    self.emit(Event::EndProjection(local));
                    self.emit(Event::Use(arguments));
                    plan.push(CleanupStep::ResumeAccessor(local));
                }
            }
        }
        plan
    }

    pub(super) fn bind(&mut self, pattern: &CheckedPattern, source: Slot, mut from: Path) {
        match &pattern.kind {
            CheckedPatternKind::Bind(id) => {
                if self.locals[id.0].borrowed {
                    self.emit(Event::BindAlias {
                        local: *id,
                        source,
                        from,
                    });
                } else if pattern.ty.may_carry_view(self.program, self.env()) {
                    self.project(Slot::Local(*id), source, from);
                } else {
                    self.emit(Event::Use(vec![source]));
                    self.set(Slot::Local(*id), vec![]);
                }
                self.current_scope().push(Cleanup::Local(*id));
            }
            CheckedPatternKind::Tuple(parts) => {
                for (index, part) in parts.iter().enumerate() {
                    let mut projection = from.clone();
                    projection.push(Part::Field(index));
                    self.bind(part, source, projection);
                }
            }
            CheckedPatternKind::Record(_, parts) | CheckedPatternKind::Variant(_, parts) => {
                if let CheckedPatternKind::Variant(tag, _) = pattern.kind {
                    from.push(Part::Variant(tag));
                }
                for (index, part) in parts {
                    let mut projection = from.clone();
                    projection.push(Part::Field(*index));
                    self.bind(part, source, projection);
                }
            }
            _ => {}
        }
    }

    pub(super) fn refine(&mut self, value: &CheckedExpr, tag: VariantId, matches: bool) {
        let place = self
            .places
            .get(&value.id)
            .filter(|p| {
                value.acquisition != Some(Acquisition::Move) && !p.path.contains(&Part::Index(None))
            })
            .cloned();
        self.emit(Event::Refine {
            source: Slot::Expr(value.id),
            place,
            tag,
            matches,
        });
    }

    pub(super) fn test_pattern(
        &mut self,
        pattern: &CheckedPattern,
        value: &CheckedExpr,
        yes: Node,
        no: Node,
    ) {
        let CheckedPatternKind::Variant(tag, fields) = &pattern.kind else {
            self.fork(yes, no);
            return;
        };
        let hit = self.label();
        let miss = self.label();
        self.fork(hit, miss);
        self.current = Some(hit);
        self.refine(value, *tag, true);
        self.jump(yes);
        self.current = Some(miss);
        if fields.iter().all(|(_, field)| always_matches(field)) {
            self.refine(value, *tag, false);
        }
        self.jump(no);
    }

    pub(super) fn condition(&mut self, condition: &mut CheckedCondition, yes: Node, no: Node) {
        let value = match condition {
            CheckedCondition::Value(expr) | CheckedCondition::Let(_, expr) => expr,
            CheckedCondition::Comptime(_) => {
                // Neither constant selection nor a capability query is a
                // runtime access. Analyze both arms even for a literal query.
                self.fork(yes, no);
                self.current = Some(yes);
                return;
            }
        };
        self.full_expression(|this| {
            this.expr(value);
            this.emit(Event::Use(vec![Slot::Expr(value.id)]));
        });
        match condition {
            CheckedCondition::Value(_) => self.fork(yes, no),
            CheckedCondition::Let(pattern, expr) => self.test_pattern(pattern, expr, yes, no),
            CheckedCondition::Comptime(_) => unreachable!(),
        }
        self.current = Some(yes);
        if let CheckedCondition::Let(pattern, expr) = condition {
            self.bind(pattern, Slot::Expr(expr.id), Vec::new());
        }
    }

    pub(super) fn enter_arm(
        &mut self,
        arm: &mut CheckedArm,
        source: Slot,
        prefix: Path,
        next: Node,
        out: Slot,
    ) -> Vec<CleanupStep> {
        self.cleanup.push(Vec::new());
        self.bind(&arm.pattern, source, prefix);
        if let Some(guard) = &mut arm.guard {
            let Slot::Expr(input) = source else {
                unreachable!("match scrutinee")
            };
            self.current_scope().push(Cleanup::GuardInput(input));
            self.full_expression(|this| this.expr(guard));
            self.current_scope().pop();
            self.emit(Event::Use(vec![Slot::Expr(guard.id)]));
            let yes = self.label();
            let no = self.label();
            self.fork(yes, no);
            self.current = Some(no);
            self.run_cleanup(self.cleanup.len() - 1, false);
            self.jump(next);
            self.current = Some(yes);
        }
        self.full_expression(|this| this.expr(&mut arm.body));
        self.project(out, Slot::Expr(arm.body.id), Vec::new());
        let cleanup = self.run_cleanup(self.cleanup.len() - 1, true);
        self.cleanup.pop();
        cleanup
    }

    pub(super) fn full_expression(&mut self, visit: impl FnOnce(&mut Self)) {
        let depth = self.cleanup.len();
        self.cleanup.push(Vec::new());
        self.full_expressions.push(depth);
        visit(self);
        self.full_expressions.pop();
        self.run_cleanup(depth, false);
        self.cleanup.pop();
    }

    pub(super) fn extend_temporary(&mut self, expr: &CheckedExpr) {
        if (!matches!(
            expr.kind,
            CheckedExprKind::Place(_) | CheckedExprKind::Project(..)
        ) || expr.acquisition == Some(Acquisition::Move))
            && expr.ty.may_carry_view(self.program, self.env())
            && may_need_drop(self.program, self.env(), &expr.ty)
        {
            // Native borrowing materializes this owner. Its destructor can use
            // the backing storage even after the borrowing operation completes.
            let depth = *self
                .full_expressions
                .last()
                .expect("temporary is in a full expression");
            self.cleanup[depth].push(Cleanup::Argument(expr.id));
        }
    }
}

fn always_matches(pattern: &CheckedPattern) -> bool {
    match &pattern.kind {
        CheckedPatternKind::Wildcard | CheckedPatternKind::Bind(_) => true,
        CheckedPatternKind::Tuple(parts) => parts.iter().all(always_matches),
        CheckedPatternKind::Record(_, parts) => parts.iter().all(|(_, part)| always_matches(part)),
        _ => false,
    }
}
