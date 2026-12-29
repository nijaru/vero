//! Lexical obligations in registration order. Payloads are protected by the
//! pending-exit SSA value, not by an instruction in the cleanup chain.
use super::*;

impl<'p, E: MirTypeEnv, P: Phase> Builder<'p, '_, E, P> {
    pub(super) fn enter_function(&mut self, func: &'p crate::checked::CheckedFunction) {
        self.generics = func.generics.clone();
        for param in &func.params {
            if param.intent == ParamIntent::Take || func.once_captures.contains(&param.local) {
                self.register_local(param.local, None);
            }
        }
    }

    fn register_local(&mut self, id: CheckedLocalId, gpu: Option<LocalId>) {
        let local = &self.locals[id.0];
        if !P::IS_SPECIALIZED {
            self.cleanup.push(CleanupAction::Dead(self.local_map[&id]));
        }
        if !local.borrowed && !local.ty.is_copy_in(self.program, &self.generics) {
            self.cleanup.push(CleanupAction::Drop(self.local_map[&id]));
            // This is a potential drain point before destroying backing. The
            // exit planner coalesces it with others in the same defer interval.
            if let Some(slot) = gpu {
                self.cleanup.push(CleanupAction::Gpu(slot));
            }
        }
    }

    pub(super) fn register_pattern(&mut self, pattern: &CheckedPattern, gpu: Option<LocalId>) {
        match &pattern.kind {
            Pattern::Bind(id) => self.register_local(*id, gpu),
            Pattern::Tuple(parts) => {
                for part in parts {
                    self.register_pattern(part, gpu);
                }
            }
            Pattern::Record(_, fields) | Pattern::Variant(_, fields) => {
                for (_, field) in fields {
                    self.register_pattern(field, gpu);
                }
            }
            _ => {}
        }
    }

    // A spilled operand already has a backing on the stack. Register only
    // unconsumed values, including a match input borrowed during its guard.
    pub(super) fn protect_operand(&mut self, id: ExprId) {
        if let Some(&action @ CleanupAction::Release(_)) = self.temporaries.get(&id) {
            self.cleanup.push(action);
        } else if !P::IS_SPECIALIZED
            && let Some(&value) = self.operands.get(&id)
        {
            // Normal completion consumes the operand at its instruction. On
            // an early exit from a later operand, retain it until unwind.
            self.cleanup.push(CleanupAction::Keep(value));
        }
    }

    pub(super) fn exit_depth(&self, exit: Exit) -> usize {
        match exit {
            Exit::Break(id) | Exit::Continue(id) => self.loops[&id].cleanup_depth,
            _ => 0,
        }
    }

    pub(super) fn cleanup_plan(&self, depth: usize) -> Vec<CleanupAction> {
        let mut drained = None;
        self.cleanup[depth..]
            .iter()
            .rev()
            .copied()
            .filter(|action| {
                match action {
                    CleanupAction::Gpu(slot) => return drained.replace(*slot) != Some(*slot),
                    CleanupAction::Defer(_) => drained = None,
                    _ => {}
                }
                true
            })
            .collect()
    }

    pub(super) fn emit_action(
        &mut self,
        action: CleanupAction,
        pending: Option<ValueId>,
        span: Span,
    ) {
        use CleanupAction::*;
        let op = match action {
            Dead(local) => ObligationOp::StorageDead { local },
            Step(receiver, span) => ObligationOp::EndStep { receiver, span },
            Keep(value) => ObligationOp::LiveUses(Box::new([value])),
            Drain(registrar) => {
                self.emit_void(
                    InstKind::Effect(ObligationOp::DrainScope { registrar }),
                    span,
                );
                if P::IS_SPECIALIZED {
                    return;
                }
                ObligationOp::StorageDead { local: registrar }
            }
            Gpu(slot) => ObligationOp::DrainGpu {
                slot,
                pending: pending.or(self.defer_pending),
            },
            Drop(local) | Backing(local) => ObligationOp::DropLocal { local },
            Release(value) => ObligationOp::DropValue { value },
            End(slot) => ObligationOp::ExitCancelContext { slot },
            Defer(id) => return self.run_defer(id, pending),
            Resume(_) => unreachable!("accessor resumes terminate cleanup chains"),
        };
        self.emit_void(InstKind::Effect(op), span);
    }
}
