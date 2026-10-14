use super::{FunctionChecker, unify};
use crate::{
    ast::{self, MatchMode},
    ir::{self, Expr, ExprKind, Ty},
    source::{Diagnostic, Result, Span},
};

impl FunctionChecker<'_> {
    pub(super) fn matching(
        &mut self,
        mode: MatchMode,
        syntax: &ast::Expr,
        arms: &[ast::Arm],
        expected: Option<&Ty>,
        required: bool,
        span: Span,
    ) -> Result<Expr> {
        let mut value = self.expr(syntax, None)?;
        if mode == MatchMode::Read {
            while matches!(value.ty, Ty::Reference { .. }) {
                value = self.dereference(value, span, true)?;
            }
        } else if matches!(value.ty, Ty::Reference { .. }) {
            return Err(Diagnostic::new(
                span,
                "B001",
                "match move and match mut require a nominal value; dereference explicitly to access its referent",
            ));
        }
        let tags = self.typing.match_tags(span).to_vec();
        let consuming = mode == MatchMode::Move;
        if consuming {
            if self.program.destructor(&value.ty).is_some()
                && arms
                    .iter()
                    .any(|arm| matches!(arm.pattern.kind, ast::PatternKind::Constructor { .. }))
            {
                return Err(Diagnostic::new(
                    span,
                    "B001",
                    "cannot destructure a type with custom Drop",
                ));
            }
            value = self.own(value)?;
            self.consume_temporary(&value);
        } else if let Some(place) = &value.place {
            self.available(place, span)?;
            if mode == MatchMode::Mut {
                self.writable(place, span)?;
            } else {
                self.conflict(place, false, span)?;
            }
        } else if mode == MatchMode::Mut {
            return Err(Diagnostic::new(
                span,
                "B004",
                "match mut requires writable nominal storage",
            ));
        }
        let place =
            if consuming {
                None
            } else {
                Some(value.place.clone().unwrap_or_else(|| {
                    self.temporary_place(value.span, &value.ty, &value.borrowing)
                }))
            };
        if let Some(place) = &place {
            self.complete_storage_projection(place, &value.ty, span);
        }
        let output_region = self.cleanup_regions.len() - 1;
        let output_depth = self.depth;
        let before = self.snapshot();
        let mut paths = Vec::new();
        let mut checked_arms = Vec::new();
        let mut ty = Ty::Never;
        let mut seen = Vec::new();
        for arm in arms {
            self.restore(before.clone());
            let (tag, payload) = match arm.pattern.kind {
                ast::PatternKind::Constructor { .. } => {
                    let (tag, owner, payload) = self.constructor(arm.pattern.span)?;
                    if self.inference.ty(&owner) != self.inference.ty(&value.ty) {
                        return Err(self.mismatch(arm.pattern.span, &owner, &value.ty));
                    }
                    seen.push(tag);
                    (Some(tag), payload)
                }
                ast::PatternKind::Wildcard => (None, None),
            };
            let reachable = self.program.inhabited(&value.ty)
                && tag.map_or_else(
                    || tags.iter().any(|tag| !seen.contains(tag)),
                    |tag| tags.contains(&tag),
                );
            let isolated = (!reachable).then(|| self.hypothetical());
            if let (Some(place), Some(tag)) = (&place, tag) {
                self.select_variant(place, tag.component());
            }
            self.depth += 1;
            self.cleanup_regions.push();
            let pattern = self.typing.pattern(arm.pattern.span).clone();
            self.check_pattern(&pattern, consuming)?;
            let bindings = if let (Some(tag), Some(_)) = (tag, &payload) {
                let payload_place = place.as_ref().map(|place| {
                    let mut place = place.clone();
                    place.fields.push(tag.component());
                    place
                });
                // Complete the sum before projection so inactive payload
                // evidence survives into nested descriptor leaves.
                let borrowing = self
                    .complete_projection(&value.ty, value.borrowing.clone(), arm.pattern.span)
                    .project(tag.component());
                self.bind_pattern(pattern, &borrowing, payload_place.as_ref())?
            } else if tag.is_none() {
                // Only consuming catchalls bind: the whole owner, not an
                // arbitrarily selected or copied payload.
                self.bind_pattern(pattern, &value.borrowing, None)?
            } else {
                Vec::new()
            };
            for binding in bindings.iter().filter(|binding| !binding.discard) {
                self.cleanup_regions
                    .register(super::cleanup::Owner::Local(binding.local));
            }
            self.live = self.flow.after[&arm.pattern.span].clone();
            self.discard_pattern(&bindings, arm.pattern.span, reachable)?;
            let inferred = if ty == Ty::Never { None } else { Some(&ty) };
            let mut body = self.block_context(
                &arm.body,
                if reachable {
                    expected.or(inferred)
                } else {
                    None
                },
                required && reachable,
            )?;
            if reachable {
                ty = unify(&self.inference.ty(&ty), &self.inference.ty(&body.ty))
                    .ok_or_else(|| self.mismatch(arm.pattern.span, &body.ty, &ty))?;
            }
            for binding in bindings.iter().filter(|_| body.ty != Ty::Never) {
                let local = binding.local;
                let escapes = body.tail.as_ref().is_some_and(|tail| {
                    self.loans
                        .places(self.retained_loans(tail.borrowing.loans()))
                        .iter()
                        .any(|place| place.local() == Some(local))
                });
                let stored = self.flow.after[&arm.body.span].iter().any(|holder| {
                    self.states.get(holder).is_some_and(|state| {
                        state.alive
                            && !state.moved
                            && self
                                .loans
                                .places(self.retained_loans(state.borrowing.loans()))
                                .iter()
                                .any(|place| place.local() == Some(local))
                    })
                });
                if escapes || stored {
                    return Err(Diagnostic::new(
                        arm.pattern.span,
                        "B003",
                        "borrowed value escapes its pattern binding",
                    ));
                }
            }
            if reachable && body.ty != Ty::Never {
                self.transfer_block_result(&body, span, output_region, output_depth);
            }
            let values = self.active_values.len();
            if reachable
                && body.ty != Ty::Never
                && let Some(tail) = &body.tail
            {
                self.active_values
                    .extend(tail.borrowing.positions().cloned());
            }
            self.end_cleanup_region(arm.pattern.span, reachable && body.ty != Ty::Never)?;
            self.active_values.truncate(values);
            if reachable && body.ty != Ty::Never {
                paths.push(self.snapshot());
            }
            if let Some(isolated) = isolated {
                self.finish_hypothetical(isolated, &mut body, arm.pattern.span)?;
            }
            self.depth -= 1;
            checked_arms.push(ir::Arm {
                tag,
                reachable,
                bindings,
                body,
            });
        }
        let values = checked_arms
            .iter()
            .filter(|arm| arm.reachable && arm.body.ty != Ty::Never)
            .map(|arm| arm.body.tail.as_ref().map(|tail| &tail.borrowing))
            .collect::<Vec<_>>();
        let borrowing = self.join(&before, &paths, span, &values, Some(&ty));
        let mut expression = self.expression(
            ty,
            ExprKind::Match {
                value: Box::new(value),
                consuming,
                arms: checked_arms,
            },
            span,
        );
        expression.borrowing = borrowing;
        Ok(expression)
    }
}
