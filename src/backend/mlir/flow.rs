use super::*;
const PTR: &str = "!llvm.ptr";

impl<'p> Function<'_, 'p> {
    pub(super) fn block(&mut self, block: &'p CheckedBlock) -> Option<Value> {
        let Some(CleanupStep::DrainGpu(id)) = block
            .cleanup
            .iter()
            .find(|s| matches!(s, CleanupStep::DrainGpu(_)))
        else {
            return self.block_body(block);
        };
        let slot = self.slot(PTR);
        let empty = self.zero(PTR);
        self.store(&slot, &empty);
        self.frame.gpu_scopes.push((*id, slot));
        let result = self.block_body(block);
        self.frame.gpu_scopes.pop();
        result
    }

    fn block_body(&mut self, block: &'p CheckedBlock) -> Option<Value> {
        for statement in &block.statements {
            self.full_expression(|this| this.statement(statement))?;
        }
        let mut tail = block.tail.as_deref();
        let mut exit = block.exit;
        if exit == Some(Exit::ReturnOk)
            && let Some(call) = self.forwarded_result(tail, &block.cleanup)
        {
            tail = Some(call);
            exit = Some(Exit::Return);
        }
        let value = match tail {
            Some(tail) => self.full_expression(|this| this.expr(tail))?,
            None => self.unit(),
        };
        self.cleanup(&block.cleanup)?;
        if let Some(exit) = exit {
            self.transfer(exit, value);
            None
        } else {
            Some(value)
        }
    }

    /// `callee(...)?` at the end of a fallible body can forward the complete
    /// Result rather than unpacking and rebuilding it. Do not remove cleanup
    /// or force a tail call: LLVM decides whether the caller frame is needed.
    pub(super) fn forwarded_result(
        &self,
        payload: Option<&'p CheckedExpr>,
        on_success: &[CleanupStep],
    ) -> Option<&'p CheckedExpr> {
        let Expr::Propagate {
            value,
            failure: Some(Exit::Fail),
            cleanup,
        } = &payload?.kind
        else {
            return None;
        };
        // Limit this to identical exits and ordinary local destruction. Other
        // failure paths can cancel scopes or unwind enclosing temporaries.
        (self.frame.suspension.is_none()
            && self.frame.temporaries.is_empty()
            && matches!(value.kind, Expr::Call(..))
            && value.ty == self.ret
            && cleanup == on_success
            && cleanup.iter().all(|s| {
                matches!(
                    s,
                    CleanupStep::ProtectOutgoing | CleanupStep::DropInitialized(_)
                )
            }))
        .then_some(value)
    }

    fn statement(&mut self, statement: &'p CheckedStmt) -> Option<()> {
        match statement {
            CheckedStmt::Bind {
                pattern,
                value,
                otherwise,
            } => {
                // Initialize fresh storage directly. Materializing the full array
                // as an SSA value can make LLVM scalarize thousands of elements.
                if let Pattern::Bind(local) = pattern.kind
                    && let Expr::Repeat(item, len) = &value.kind
                    && !self.frame.local_types[local.0].borrowed
                    && self.frame.drop_readiness[local.0].is_none()
                {
                    let dest = self.frame.locals[local.0].clone();
                    return self.repeat_into(&dest, item, len.array_length());
                }
                let depth = self.frame.temporaries.len();
                let input = self.pattern_input(value)?;
                let yes = self.label();
                let no = self.label();
                self.pattern(pattern, &input.value, input.borrowed.as_ref(), yes, no);
                if self.begin(no) {
                    self.drop_temporaries(depth);
                    if let Some(otherwise) = otherwise {
                        self.block(otherwise);
                        assert!(!self.live, "checked let-else must diverge");
                    } else {
                        self.unreachable();
                    }
                }
                self.begin(yes).then_some(())?;
                self.commit_pattern(pattern, &input);
            }
            CheckedStmt::Assign { place, op, value } => {
                if op.is_none()
                    && let Some((receiver, lane, replacement)) = simd::lane_update(place, value)
                {
                    let base = self.place(receiver)?;
                    let index = self.expr(lane)?;
                    let scalar = self.expr(replacement)?;
                    // SIMD storage is a packed lane array. Index[N] proves the bound.
                    let ptr = self.element_ptr(&base, &scalar.ir, &index);
                    self.store(&ptr, &scalar);
                    return Some(());
                }
                let partial = self
                    .module
                    .program
                    .partial_initializations
                    .contains(&value.id);
                let dest = if op.is_some() {
                    Some(self.place(place)?)
                } else {
                    None
                };
                let rhs = self.expr(value)?;
                let owner = self.prepare_owner(&rhs, &value.ty);
                let ptr = match dest {
                    Some(ptr) => ptr,
                    None => self.place(place)?,
                };
                let tracked = if place.projections.is_empty() {
                    self.frame.drop_readiness[place.root.0]
                        .is_some()
                        .then(Vec::new)
                } else if partial {
                    self.tracked_drop_path(place)
                } else {
                    None
                };
                let value = if let Some(op) = op {
                    let previous = self.load(&ptr, &rhs.ir);
                    self.binary(*op, &place.ty, &previous, &rhs, place.span)
                } else {
                    if let Some(path) = &tracked {
                        self.drop_live_place(place.root, path, &ptr, &place.ty);
                    } else if !partial {
                        self.drop_ptr(&ptr, &place.ty);
                    }
                    rhs
                };
                self.relinquish(owner);
                self.store(&ptr, &value);
                if let Some(path) = &tracked {
                    self.set_place_live(place.root, path, true);
                }
            }
            CheckedStmt::Defer(id, body) => {
                self.frame
                    .defers
                    .insert(*id, (body, self.frame.gpu_scopes.len()));
            }
            CheckedStmt::Yield(value) => {
                let Expr::Place(place) = &value.kind else {
                    unreachable!("checked yield must lend a direct place");
                };
                let address = self.full_expression(|this| this.place(place))?;
                self.yield_address(&address);
            }
            CheckedStmt::YieldIfPresent(expr) => {
                let address = self.full_expression(|this| this.expr(expr))?;
                let null = self.zero("!llvm.ptr");
                let hit = self.icmp("ne", &address, &null);
                let lend = self.label();
                let done = self.label();
                if let Type::Result { err, .. } =
                    self.frame.suspension.as_ref().unwrap().result.clone()
                {
                    // A null address from a growing intrinsic means refusal.
                    let refused = self.label();
                    self.conditional(&hit, lend, refused);
                    self.begin(refused);
                    let error = self.allocation_refused(&err);
                    self.transfer(Exit::Fail, error);
                } else {
                    self.conditional(&hit, lend, done);
                }
                self.begin(lend);
                self.yield_address(&address);
                self.jump(done);
                self.begin(done);
            }
            CheckedStmt::Expression(expr) => {
                let value = self.expr(expr)?;
                if drop::owns_value(expr) {
                    // Register last, so the discarded result drops before its operand temporaries.
                    self.prepare_owner(&value, &expr.ty);
                }
            }
        }
        Some(())
    }

    pub(super) fn cleanup(&mut self, steps: &[CleanupStep]) -> Option<()> {
        self.cleanup_with_reason(steps, None)
    }

    fn cleanup_with_reason(
        &mut self,
        steps: &[CleanupStep],
        mut reason: Option<Value>,
    ) -> Option<()> {
        for step in steps {
            match step {
                CleanupStep::DrainGpu(id) => {
                    let slot = self
                        .frame
                        .gpu_scopes
                        .iter()
                        .rev()
                        .find(|(scope, _)| scope == id)
                        .unwrap()
                        .1
                        .clone();
                    let code = reason.clone().unwrap_or_else(|| self.int("i32", 0));
                    self.call("__vero_gpu_drain", &[slot, code], UNIT);
                }
                // Outgoing values are already acquired. Abandoned expression
                // owners were destroyed before entering lexical cleanup.
                CleanupStep::ProtectOutgoing | CleanupStep::ReleaseArgument(_) => {}
                CleanupStep::DropInitialized(local) => self.drop_local(*local),
                CleanupStep::DrainScope(local) => self.drain_scope(*local),
                CleanupStep::EndCancelContext(id) => self.end_cancel_context(*id),
                CleanupStep::ReleaseGuardInput(id) => {
                    if let Some(range) = self.frame.guard_inputs.get(id).cloned() {
                        self.drop_temporary_range(range);
                    }
                }
                CleanupStep::RunDefer(id) => {
                    let (body, depth) = self.frame.defers[id];
                    let crossed = self.frame.gpu_scopes.split_off(depth);
                    let result = self.full_expression(|this| this.expr(body));
                    self.frame.gpu_scopes.extend(crossed);
                    result?;
                }
                CleanupStep::ResumeAccessor(binding) => {
                    // The dispatcher is shared by unrelated exits. Like the
                    // payload, any dynamic exit state must survive that join.
                    let saved_reason = reason.as_ref().map(|code| self.spill(code));
                    let destination = self.label();
                    let projection = self
                        .frame
                        .projections
                        .iter_mut()
                        .rev()
                        .find(|projection| projection.binding == *binding)
                        .expect("checked cleanup refers to an active projection");
                    projection.early.push(destination);
                    let selector = projection.selector.clone();
                    let resume = projection.resume;
                    let arg_temporaries = projection.arg_temporaries.clone();
                    let index = projection.early.len() + 1;
                    let index = self.int("i64", index);
                    self.store(&selector, &index);
                    self.jump(resume);
                    self.incoming.insert(destination);
                    self.begin(destination);
                    reason = saved_reason.map(|ptr| self.load(&ptr, "i32"));
                    self.drop_temporary_range(arg_temporaries);
                }
            }
        }
        Some(())
    }

    pub(super) fn cleanup_transfer(
        &mut self,
        steps: &[CleanupStep],
        exit: Exit,
        value: Value,
        payload_ty: &Type,
    ) {
        // An exit payload is evaluated before all cleanup. A resumed accessor
        // joins several exits, so an SSA value from one exit cannot dominate
        // its continuation. Save it in a per-exit stack slot across the join.
        let resumes = steps
            .iter()
            .any(|s| matches!(s, CleanupStep::ResumeAccessor(_)));
        let saved = (resumes && abi_type(&value.ir).is_some()).then(|| self.spill(&value));
        let depth = match exit {
            Exit::Break(id) | Exit::Continue(id) => self.frame.loops[&id].temporary_depth,
            _ => 0,
        };
        // Cancellation is a prelude to the entire crossed cleanup, not a
        // side effect of individual drains. The checked steps are inner-first.
        // Only qualification receipts distinguish failure and cancellation.
        let mut reason = (self.module.test_entry
            && steps.iter().any(|s| matches!(s, CleanupStep::DrainGpu(_))))
        .then(|| self.int("i32", i32::from(exit == Exit::Fail)));
        for step in steps {
            if let CleanupStep::DrainScope(registrar) = step {
                if matches!(exit, Exit::Return | Exit::ReturnOk)
                    && let Some(code) = &reason
                {
                    let scope = self.load(&self.frame.locals[registrar.0].clone(), PTR);
                    let cancelled = self.call("__vero_scope_requested_cancel", &[scope], "i1");
                    let cancel = self.int("i32", 2);
                    reason = Some(self.select(&cancelled, &cancel, code));
                }
                self.cancel_scope(*registrar);
            }
        }
        self.drop_abandoned_temporaries(depth);
        if self.cleanup_with_reason(steps, reason).is_some() {
            // Unit has no ABI slot, but constructing Ok(()) still uses an
            // SSA operand. Recreate it on the far side of the dispatcher.
            let payload = match saved {
                Some(ptr) => self.load(&ptr, &value.ir),
                None if resumes => self.unit(),
                None => value,
            };
            if exit == Exit::Report {
                self.report(&payload, payload_ty, None);
                self.drop_value(&payload, payload_ty);
                let unit = self.unit();
                self.transfer(Exit::Return, unit);
            } else {
                self.transfer(exit, payload);
            }
        }
    }

    fn transfer(&mut self, exit: Exit, value: Value) {
        match exit {
            Exit::Return => {
                if let Some(suspension) = &self.frame.suspension {
                    self.jump(suspension.finished);
                } else {
                    self.ret(&value);
                }
            }
            Exit::ReturnOk | Exit::Fail | Exit::ReturnNone => {
                let (variant, payload) = match exit {
                    Exit::ReturnOk => (VariantId::Ok, vec![(0, value)]),
                    Exit::ReturnNone => (VariantId::None, vec![]),
                    _ => (VariantId::Err, vec![(0, value)]),
                };
                let ty = self
                    .frame
                    .suspension
                    .as_ref()
                    .map_or(&self.ret, |s| &s.result)
                    .clone();
                let result = self.sum(&ty, variant, &payload);
                if let Some(suspension) = &self.frame.suspension {
                    self.jump_with(suspension.finished, &result);
                } else {
                    self.ret(&result);
                }
            }
            Exit::Report => unreachable!("entry reporting follows cleanup"),
            Exit::Break(id) => self.jump_with(self.frame.loops[&id].end, &value),
            Exit::Continue(id) => self.jump(self.frame.loops[&id].next),
        }
    }

    pub(super) fn choose(
        &mut self,
        condition: &Value,
        ir: &str,
        left: impl FnOnce(&mut Self) -> Option<Value>,
        right: impl FnOnce(&mut Self) -> Option<Value>,
    ) -> Option<Value> {
        let yes = self.label();
        let no = self.label();
        self.conditional(condition, yes, no);
        self.join(yes, no, ir, left, right)
    }

    pub(super) fn join(
        &mut self,
        yes: usize,
        no: usize,
        ir: &str,
        left: impl FnOnce(&mut Self) -> Option<Value>,
        right: impl FnOnce(&mut Self) -> Option<Value>,
    ) -> Option<Value> {
        let end = self.label();
        if self.begin(yes)
            && let Some(value) = left(self)
        {
            self.jump_with(end, &value);
        }
        if self.begin(no)
            && let Some(value) = right(self)
        {
            self.jump_with(end, &value);
        }
        self.joined(end, ir)
    }

    pub(super) fn counted(&mut self, count: &Value, body: impl FnOnce(&mut Self, Value)) {
        self.counted_until(count, |this, index, _| body(this, index));
    }

    pub(super) fn counted_until(
        &mut self,
        count: &Value,
        body: impl FnOnce(&mut Self, Value, usize),
    ) {
        let counter = self.slot("i64");
        let zero = self.int("i64", 0);
        self.store(&counter, &zero);
        let head = self.label();
        let step = self.label();
        let end = self.label();
        self.jump(head);
        self.begin(head);
        let index = self.load(&counter, "i64");
        let valid = self.icmp("ult", &index, count);
        self.conditional(&valid, step, end);
        self.begin(step);
        body(self, index.clone(), end);
        if self.live {
            let one = self.int("i64", 1);
            let next = self.op("add", &index, &one);
            self.store(&counter, &next);
            self.jump(head);
        }
        self.begin(end);
    }

    pub(super) fn iteration(
        &mut self,
        id: LoopId,
        head: &'p CheckedLoopHead,
        body: &'p CheckedBlock,
        cleanup: &[CleanupStep],
        ir: &str,
    ) -> Option<Value> {
        if let CheckedLoopHead::Expanded(iterations) = head {
            return self.expanded_iteration(id, iterations, cleanup);
        }
        let start = self.label();
        let enter = self.label();
        let end = self.label();
        let advance = if matches!(head, CheckedLoopHead::For(..)) {
            self.label()
        } else {
            start
        };
        let range = if let CheckedLoopHead::For(_, expr) = head {
            let value = self.full_expression(|this| this.expr(expr))?;
            let first = self.extract(&value, 0, "i64");
            let cursor = self.spill(&first);
            // A suspended activation can re-enter the loop body through the
            // site dispatcher rather than through the range's SSA definition.
            let saved = self.frame.suspension.is_some().then(|| self.spill(&value));
            Some((cursor, value, saved, expr.span))
        } else {
            None
        };
        self.frame.loops.insert(
            id,
            LoopTarget {
                next: advance,
                end,
                temporary_depth: self.frame.temporaries.len(),
            },
        );
        self.jump(start);
        self.begin(start);
        match head {
            CheckedLoopHead::Loop => self.jump(enter),
            CheckedLoopHead::While(condition) => {
                self.condition(condition, enter, end);
            }
            CheckedLoopHead::For(pattern, _) => {
                let (cursor, range, saved, _) = range.as_ref().unwrap();
                let range = saved
                    .as_ref()
                    .map_or_else(|| range.clone(), |ptr| self.load(ptr, RANGE));
                let index = self.range_item(&range, cursor, end);
                self.pattern(pattern, &index, None, enter, end);
            }
            CheckedLoopHead::ComptimeFor(..) | CheckedLoopHead::Expanded(_) => {
                unreachable!("native runtime iteration requires a runtime loop")
            }
        }
        if self.begin(enter) && self.block(body).is_some() && self.cleanup(cleanup).is_some() {
            self.jump(advance);
        }
        if let Some((cursor, range, saved, span)) = range
            && self.begin(advance)
        {
            let range = saved.map_or(range, |ptr| self.load(&ptr, RANGE));
            self.advance_range(&range, &cursor, span, start, end);
        }
        self.frame.loops.remove(&id);
        self.joined(end, ir)
    }

    // Direct loops and Each visitors must agree even when the range has no
    // representable length. Only continuing past an item needs a successor.
    pub(super) fn range_item(&mut self, range: &Value, cursor: &Value, end: usize) -> Value {
        let bound = self.extract(range, 1, "i64");
        let inclusive = self.extract(range, 2, "i1");
        let open = self.extract(range, 3, "i1");
        let index = self.load(cursor, "i64");
        let before = self.icmp("slt", &index, &bound);
        let at = self.icmp("eq", &index, &bound);
        let last = self.op("and", &inclusive, &at);
        let bounded = self.op("or", &before, &last);
        let valid = self.op("or", &open, &bounded);
        let bind = self.label();
        self.conditional(&valid, bind, end);
        self.begin(bind);
        index
    }

    pub(super) fn advance_range(
        &mut self,
        range: &Value,
        cursor: &Value,
        span: Span,
        start: usize,
        end: usize,
    ) {
        let bound = self.extract(range, 1, "i64");
        let inclusive = self.extract(range, 2, "i1");
        let open = self.extract(range, 3, "i1");
        let index = self.load(cursor, "i64");
        let at = self.icmp("eq", &index, &bound);
        let last = self.op("and", &inclusive, &at);
        let closed = self.invert(&open);
        let done = self.op("and", &last, &closed);
        let increment = self.label();
        self.conditional(&done, end, increment);
        self.begin(increment);
        let one = self.int("i64", 1);
        let next = self.binary(BinaryOp::Add, &Type::Int, &index, &one, span);
        self.store(cursor, &next);
        self.jump(start);
    }

    pub(super) fn full_expression<T>(
        &mut self,
        lower: impl FnOnce(&mut Self) -> Option<T>,
    ) -> Option<T> {
        let depth = self.frame.temporaries.len();
        let result = lower(self);
        if result.is_some() {
            self.drop_temporaries(depth);
        }
        self.frame.temporaries.truncate(depth);
        result
    }
}
