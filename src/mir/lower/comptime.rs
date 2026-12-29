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

    pub(super) fn comptime_expr(&self, e: &CheckedExpr) -> MirComptimeExpr {
        let mut expr = Box::new(e.clone());
        if !self.type_subst.is_empty() {
            self.subst_scalar(&mut expr);
        }
        MirComptimeExpr(expr)
    }

    // Only the scalar subset admitted in predicates and range endpoints can occur here.
    fn subst_scalar(&self, e: &mut CheckedExpr) {
        e.ty = self.subst_ty(&e.ty);
        match &mut e.kind {
            Expr::ConstParam(i) => match self.subst_ty(&Type::Param(*i)) {
                Type::Param(j) => *i = j,
                Type::Const(c) => e.kind = Expr::ConstValue(c),
                _ => unreachable!(),
            },
            Expr::ConstValue(c) => {
                let Type::Const(v) = self.subst_ty(&Type::Const(c.clone())) else {
                    unreachable!()
                };
                *c = v;
            }
            Expr::Place(p) => p.ty = self.subst_ty(&p.ty),
            Expr::Unary(_, a) => self.subst_scalar(a),
            Expr::Binary(_, a, b) => {
                self.subst_scalar(a);
                self.subst_scalar(b);
            }
            Expr::Block(b) => self.subst_scalar(b.tail.as_mut().unwrap()),
            Expr::If(c, y, Some(n), _) => {
                let CheckedCondition::Value(cond) = c.as_mut() else {
                    unreachable!()
                };
                self.subst_scalar(cond);
                self.subst_scalar(y.tail.as_mut().unwrap());
                self.subst_scalar(n);
            }
            Expr::Catch(v, arm) => {
                self.subst_scalar(v);
                arm.pattern.ty = self.subst_ty(&arm.pattern.ty);
                self.subst_scalar(&mut arm.body);
            }
            Expr::Call(target, args) => {
                if let CallTarget::Function(_, types) = target {
                    for t in types {
                        *t = self.subst_ty(t);
                    }
                }
                for arg in args {
                    self.subst_scalar(&mut arg.value);
                }
            }
            Expr::Literal(_) | Expr::Const(_) => (),
            _ => unreachable!("checked comptime scalar"),
        }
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
