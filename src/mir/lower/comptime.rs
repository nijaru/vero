use super::*;

impl<E: MirTypeEnv, P: Phase> Builder<'_, '_, E, P> {
    pub(super) fn const_operand(t: Type, ty: &Type) -> MirConstantValue {
        match t {
            Type::Param(i) => MirConstantValue::ConstParam(i),
            Type::Const(e) => match e.literal() {
                Some(c) => MirConstantValue::from_checked_typed(&c, ty),
                None => MirConstantValue::ConstExpr(e),
            },
            _ => unreachable!("checked constant argument"),
        }
    }

    pub(super) fn comptime_expr(&mut self, e: &CheckedExpr) -> MirComptimeExpr {
        use crate::checked::walk::{Visitor, walk_expr};
        struct UnsafeSites<'a>(&'a CheckedProgram, &'a mut Vec<Span>);
        impl Visitor for UnsafeSites<'_> {
            fn expression(&mut self, e: &mut CheckedExpr) {
                if self.0.unsafe_blocks.contains(&e.id) {
                    self.1.push(e.span);
                }
            }
        }
        let mut scalar = Box::new(e.clone());
        walk_expr(
            &mut scalar,
            &mut UnsafeSites(
                self.program,
                &mut self.body.semantics.provenance.unsafe_sites,
            ),
        );
        MirComptimeExpr(scalar)
    }

    pub(super) fn comptime_bound(
        &mut self,
        pattern: &CheckedPattern,
        range: &CheckedExpr,
        body_entry: BlockId,
        continuing: BlockId,
        merge: BlockId,
        span: Span,
    ) -> LoopBound {
        let checked_induction = match pattern.kind {
            Pattern::Bind(id) => Some(id),
            _ => None,
        };
        let binding = checked_induction.map(|id| self.local_map[&id]);
        let plan = if let Some(locals) = self.program.pack_visits.get(&range.id) {
            let Type::Param(witness_slot) = pattern.ty else {
                unreachable!("pack witness")
            };
            ComptimeLoopPlan::Pack {
                witness_slot,
                binding,
                inner_locals: locals
                    .clone()
                    .map(|i| self.local_map[&CheckedLocalId(i)])
                    .collect(),
                body_entry,
                continuing,
                merge,
                span,
            }
        } else {
            let Expr::Range {
                start: Some(s),
                end: Some(e),
                inclusive: false,
            } = &range.kind
            else {
                unreachable!("checked comptime range")
            };
            ComptimeLoopPlan::Range {
                checked_induction,
                mir_induction: binding,
                start: self.comptime_expr(s),
                end: self.comptime_expr(e),
                body_entry,
                continuing,
                merge,
                span,
            }
        };
        LoopBound::Comptime(self.body.semantics.comptime_loops.push(plan))
    }
}
