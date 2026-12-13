//! Select and expand checked compile-time control flow without reopening types or bodies.

use super::*;
use crate::checked::{CleanupStep, ComptimePredicate};

/// Required expansions may emit at most this many iterations in one native program.
pub(super) const MAX_EXPANDED_ITERATIONS: usize = 16_384;

impl Specializer<'_> {
    pub(super) fn lower_comptime_if(
        &mut self,
        predicate: &ComptimePredicate,
        body: &CheckedBlock,
        otherwise: Option<&CheckedExpr>,
        subst: &[Type],
        span: Span,
    ) -> Result<CheckedExprKind> {
        let selected = match predicate {
            ComptimePredicate::Target(matches) => *matches,
            ComptimePredicate::Capability(ty, witness) => {
                let ty = self.concrete(ty, subst);
                let witness =
                    witness.substitute_and_normalize(self.src, &GenericParams::default(), subst);
                ty.implements_trait(self.src, &GenericParams::default(), &witness)
            }
            ComptimePredicate::Scalar(expr) => {
                let Constant::Bool(value) =
                    self.src
                        .eval_scalar_with_locals(expr, subst, &self.induction_values)?
                else {
                    unreachable!("checked comptime if predicate has type bool")
                };
                value
            }
        };
        let block = if selected {
            self.lower_block(body, subst)
        } else if let Some(expr) = otherwise {
            let tail = self.lower_expr(expr, subst);
            CheckedBlock {
                ty: tail.ty.clone(),
                tail: Some(Box::new(tail)),
                ..empty_block(span)
            }
        } else {
            empty_block(span)
        };
        Ok(CheckedExprKind::Block(block))
    }

    pub(super) fn lower_comptime_for(
        &mut self,
        id: LoopId,
        pattern: &CheckedPattern,
        range: &CheckedExpr,
        body: &CheckedBlock,
        cleanup: &[CleanupStep],
        subst: &[Type],
    ) -> Result<CheckedExprKind> {
        let CheckedExprKind::Range {
            start: Some(start),
            end: Some(bound),
            inclusive: false,
        } = &range.kind
        else {
            unreachable!("checked comptime range")
        };
        let endpoint = |expr: &CheckedExpr| -> Result<i128> {
            let Constant::Integer(n) =
                self.src
                    .eval_scalar_with_locals(expr, subst, &self.induction_values)?
            else {
                unreachable!("checked comptime for bound has type int")
            };
            Ok(n)
        };
        let start = endpoint(start)?;
        let end = endpoint(bound)?;
        let count = usize::try_from((end - start).max(0)).ok().filter(|count| *count <= self.expansion_left)
            .ok_or_else(|| Diagnostic::new(
                "V0610",
                DiagClass::ImplementationLimit,
                format!("comptime for exceeds the program's {MAX_EXPANDED_ITERATIONS}-iteration expansion limit"),
            ).at(bound.span))?;
        self.expansion_left -= count;
        let binding = match pattern.kind {
            CheckedPatternKind::Bind(local) => Some(local),
            CheckedPatternKind::Wildcard => None,
            _ => unreachable!("checked induction binding"),
        };
        let mut iterations = Vec::with_capacity(count);
        for i in 0..count {
            let value = Constant::Integer(start + i as i128);
            if let Some(local) = binding {
                self.induction_values.insert(local, value.clone());
            }
            let mut iteration = self.lower_block(body, subst);
            if let Some(local) = binding {
                self.induction_values.remove(&local);
                let value = CheckedExpr {
                    id: self.fresh_expr_id(),
                    span: bound.span,
                    ty: Type::Int,
                    origins: OriginSet::new(),
                    loans: Vec::new(),
                    acquisition: None,
                    kind: CheckedExprKind::Literal(value),
                };
                iteration.statements.insert(
                    0,
                    CheckedStmt::Bind {
                        pattern: self.lower_pattern(pattern, subst),
                        value,
                        otherwise: None,
                    },
                );
            }
            iterations.push(iteration);
            if self.comptime_error.is_some() {
                break;
            }
        }
        Ok(CheckedExprKind::Loop(
            id,
            Box::new(CheckedLoopHead::Expanded(iterations)),
            empty_block(body.span),
            cleanup.to_vec(),
        ))
    }
}

fn empty_block(span: Span) -> CheckedBlock {
    CheckedBlock {
        span,
        statements: Vec::new(),
        tail: None,
        ty: Type::Void,
        cleanup: Vec::new(),
        exit: None,
    }
}
