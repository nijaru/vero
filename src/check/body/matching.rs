use super::{FunctionChecker, destructuring::PatternStorage, unify};
use crate::{
    ast,
    ir::{self, Expr, ExprKind, MatchTest, Ty, loans::Access},
    source::{Diagnostic, Result, Span},
};

impl FunctionChecker<'_> {
    pub(super) fn matching(
        &mut self,
        syntax: &ast::Expr,
        arms: &[ast::Arm],
        expected: Option<&Ty>,
        required: bool,
        span: Span,
    ) -> Result<Expr> {
        let mut value = self.expr(syntax, None)?;
        let structural = arms
            .iter()
            .flat_map(|arm| self.typing.match_candidates(arm.pattern.span))
            .any(|candidate| candidate.test != MatchTest::Catchall);
        let reference = matches!(value.ty, Ty::Reference { .. });
        let mut borrow = None;
        if !reference && self.program.destructor(&value.ty).is_some() && structural {
            return Err(Diagnostic::new(
                span,
                "B001",
                "cannot destructure a type with custom Drop",
            ));
        }
        // Acquisition is independent of the selected pattern. In particular,
        // even a wildcard transfers an exclusive reference descriptor.
        value = self.own(value)?;
        let scrutinee_ty = value.ty.clone();
        let scrutinee_borrowing = value.borrowing.clone();
        let mut dereferences = 0;
        if structural && reference {
            // Check the inspection projection without losing the acquired
            // descriptor: a whole-binding catchall receives that original value.
            while let Ty::Reference { access, .. } = &value.ty {
                let access = *access;
                borrow = Some(match (borrow, access) {
                    (Some(Access::Shared), _) | (_, Access::Shared) => Access::Shared,
                    _ => Access::Exclusive,
                });
                value = self.dereference(value, span, borrow == Some(Access::Shared))?;
                dereferences += 1;
            }
        }
        let consuming = !reference;
        if consuming {
            self.consume_temporary(&value);
        } else if let Some(place) = &value.place {
            self.available(place, span)?;
            if borrow == Some(Access::Exclusive) {
                self.writable(place, span)?;
            } else {
                self.conflict(place, false, span)?;
            }
        } else if borrow == Some(Access::Exclusive) {
            return Err(Diagnostic::new(
                span,
                "B004",
                "exclusive reference matching requires writable nominal storage",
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
        for arm in arms {
            let warnings = self.warnings.len();
            let candidates = self.typing.match_candidates(arm.pattern.span).to_vec();
            let alternatives = candidates.len() > 1;
            for (index, candidate) in candidates.into_iter().enumerate() {
                if alternatives {
                    // Count nested path processing and loop replay too; a
                    // per-source-match bound alone misses multiplicative work.
                    self.alternative_work
                        .charge(self.typing.match_work(arm.pattern.span), arm.pattern.span)?;
                }
                self.restore(before.clone());
                self.loans.enter_candidate(arm.pattern.span, index);
                let super::super::typing::MatchCandidate {
                    test,
                    reachable,
                    span: candidate_span,
                    pattern,
                } = candidate;
                let payload = if let MatchTest::Variant(_) = test {
                    let (_, owner, payload) = self.constructor(candidate_span)?;
                    if self.inference.ty(&owner) != self.inference.ty(&value.ty) {
                        return Err(self.mismatch(candidate_span, &owner, &value.ty));
                    }
                    payload
                } else {
                    None
                };
                let tag = if let MatchTest::Variant(tag) = test {
                    Some(tag)
                } else {
                    None
                };
                let isolated = (!reachable).then(|| self.hypothetical());
                if let (Some(place), Some(tag)) = (&place, tag) {
                    self.select_variant(place, tag.component());
                }
                self.depth += 1;
                self.cleanup_regions.push();
                self.check_pattern(&pattern)?;
                let pattern_tests = pattern.tests.clone();
                let bindings = if let (Some(tag), Some(payload)) = (tag, &payload) {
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
                    let storage = if consuming {
                        PatternStorage::Acquired
                    } else {
                        PatternStorage::Borrowed(
                            payload_place.as_ref().expect("borrowed match payload"),
                        )
                    };
                    for test in &pattern_tests {
                        self.inspect_pattern_test(test, payload, &borrowing, &storage)?;
                    }
                    self.bind_pattern(pattern, payload, &borrowing, storage)?
                } else if test == MatchTest::Record {
                    let storage = if consuming {
                        PatternStorage::Acquired
                    } else {
                        PatternStorage::Borrowed(place.as_ref().expect("borrowed record match"))
                    };
                    for test in &pattern_tests {
                        self.inspect_pattern_test(test, &value.ty, &value.borrowing, &storage)?;
                    }
                    self.bind_pattern(pattern, &value.ty, &value.borrowing, storage)?
                } else if test == MatchTest::Catchall {
                    // A catchall binds the acquired value, not the inspection
                    // projection used to test earlier constructors.
                    self.bind_pattern(
                        pattern,
                        &scrutinee_ty,
                        &scrutinee_borrowing,
                        PatternStorage::Acquired,
                    )?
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
                            state.may_own()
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
                self.loans.leave_candidate();
                checked_arms.push(ir::Arm {
                    test,
                    pattern_tests,
                    reachable,
                    bindings,
                    body,
                });
            }
            // Path processing uses one frozen lexical body. Diagnostics name
            // source statements, not the number of complete candidates.
            let mut emitted = std::collections::BTreeSet::new();
            let mut diagnostics = self.warnings.split_off(warnings);
            diagnostics.retain(|warning| emitted.insert((warning.span, warning.code)));
            self.warnings.extend(diagnostics);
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
                dereferences,
                consuming,
                arms: checked_arms,
            },
            span,
        );
        expression.borrowing = borrowing;
        Ok(expression)
    }
}
