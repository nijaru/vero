//! Ordered pattern/guard decisions preserve each retry's actual state.
use super::{FunctionChecker, destructuring::PatternStorage, memory::Snapshot, unify};
use crate::{
    ast,
    check::typing::{MatchCandidate, PatternBudget, SelectionDomain},
    ir::{
        self, Expr, ExprKind, MatchTest, PatternProjection, PatternTest, Place, Ty,
        capabilities::Position, loans::Access,
    },
    source::{Diagnostic, Result, Span},
};
use std::collections::VecDeque;

#[derive(Clone)]
struct Plan<'a> {
    syntax: &'a ast::Arm,
    candidate: MatchCandidate,
    tests: Vec<PatternTest>,
    retain_support: bool,
}

struct Head {
    value: Expr,
    original_ty: Ty,
    whole: Place,
    place: Option<Place>,
    consuming: bool,
    style: ast::MatchStyle,
    depth: usize,
    region: usize,
    result_region: usize,
    span: Span,
    expected: Ty,
    required: bool,
    values: usize,
}

struct Pending {
    node: usize,
    plan: usize,
    state: Snapshot,
    domain: SelectionDomain,
    protected: Vec<Position>,
}

struct Decisions<'a> {
    plans: Vec<Plan<'a>>,
    pending: VecDeque<Pending>,
    nodes: Vec<Option<ir::Arm>>,
    seen: Vec<bool>,
}

impl Decisions<'_> {
    fn enqueue(
        &mut self,
        mut plan: usize,
        state: Snapshot,
        domain: SelectionDomain,
        protected: Vec<Position>,
        budget: &mut PatternBudget,
    ) -> Result<Option<usize>> {
        if domain.empty() {
            return Ok(None);
        }
        while plan < self.plans.len() {
            let candidate = &self.plans[plan];
            let (possible, _) =
                domain.partition(&candidate.tests, budget, candidate.syntax.pattern.span)?;
            if !possible.empty() {
                let node = self.nodes.len();
                self.nodes.push(None);
                self.pending.push_back(Pending {
                    node,
                    plan,
                    state,
                    domain,
                    protected,
                });
                return Ok(Some(node));
            }
            plan += 1;
        }
        unreachable!("checked exhaustive match has a remaining candidate")
    }
}

impl FunctionChecker<'_> {
    fn warn_case_like_match_binding(&mut self, pattern: &ast::Pattern, head: &Ty) {
        match &pattern.kind {
            ast::PatternKind::Alternatives(alternatives) => {
                for alternative in alternatives {
                    self.warn_case_like_match_binding(alternative, head);
                }
            }
            ast::PatternKind::Binding {
                name, target: None, ..
            } => {
                let empty_case = match head {
                    Ty::Enum(id, _) => self.program.enums[*id]
                        .variants
                        .iter()
                        .any(|(case, payload)| case == name && payload.is_none()),
                    Ty::BuiltinEnum(kind) => kind
                        .variant(name)
                        .is_some_and(|case| case.payload().is_none()),
                    _ => false,
                };
                if empty_case {
                    self.warnings.push(Diagnostic::new(
                        pattern.span,
                        "W003",
                        format!(
                            "`{name}` binds a variable here; write `.{name}` to match the variant"
                        ),
                    ));
                }
            }
            _ => {}
        }
    }

    pub(super) fn matching(
        &mut self,
        syntax: &ast::Expr,
        expected: Option<&Ty>,
        required: bool,
    ) -> Result<Expr> {
        let ast::ExprKind::Match {
            value: syntax_value,
            arms,
            style,
        } = &syntax.kind
        else {
            unreachable!("match syntax")
        };
        let span = syntax.span;
        let warnings = self.warnings.len();
        let values = self.active_values.len();
        let result_region = self.cleanup_regions.len() - 1;
        self.cleanup_regions.push();
        let mut value = self.expr(syntax_value, None)?;
        let structural = arms
            .iter()
            .flat_map(|arm| self.typing.match_candidates(arm.pattern.span))
            .any(|candidate| candidate.test != MatchTest::Catchall);
        let reference = matches!(value.ty, Ty::Reference { .. });
        value = self.own(value)?;
        let original_ty = value.ty.clone();
        // Look through the same reference shells a case test would inspect.
        // A binding itself still acquires the whole descriptor.
        let mut case_ty = &original_ty;
        while let Ty::Reference { referent, .. } = case_ty {
            case_ty = referent;
        }
        for arm in arms {
            self.warn_case_like_match_binding(&arm.pattern, case_ty);
        }
        // Retain actual head storage even when it has no Drop. A guard can
        // borrow it or leave the match before any binding is acquired.
        let whole = self.materialize_temporary(&mut value);
        self.temporary_contents
            .get_mut(&value.temporary.expect("retained head identity"))
            .expect("retained head")
            .kind = super::cleanup::TemporaryKind::MatchHead;
        let retain_support = *style == ast::MatchStyle::Arms;
        if retain_support {
            let ir::PlaceRoot::Temporary(slot) = whole.root else {
                unreachable!("retained match head");
            };
            self.cleanup_regions
                .promote_support(result_region + 1, |owner| {
                    *owner == super::cleanup::Owner::Temporary(slot)
                });
        }
        value.place = Some(whole.clone());
        let mut borrow = None;
        let mut dereferences = 0;
        if structural && reference {
            while let Ty::Reference { access, .. } = &value.ty {
                borrow = Some(match (borrow, *access) {
                    (Some(Access::Shared), _) | (_, Access::Shared) => Access::Shared,
                    _ => Access::Exclusive,
                });
                value = self.dereference(value, span, true)?;
                dereferences += 1;
            }
        }
        let place = if reference {
            if structural {
                value.place.clone()
            } else {
                None
            }
        } else {
            Some(whole.clone())
        };
        if let Some(place) = &place {
            self.available(place, span)?;
            self.conflict(place, false, span)?;
            self.complete_storage_projection(place, &value.ty, span);
        }
        let mut protected = Vec::new();
        let mut operand = &value;
        while let ExprKind::Deref(inner) = &operand.kind {
            protected.extend(inner.borrowing.positions().cloned());
            operand = inner;
        }
        let head = Head {
            expected: expected
                .cloned()
                .unwrap_or_else(|| self.typing.ty(span).clone()),
            value,
            original_ty,
            whole,
            place,
            consuming: !reference,
            style: *style,
            depth: self.depth,
            region: self.cleanup_regions.len() - 1,
            result_region,
            span,
            required,
            values,
        };
        let ir::PlaceRoot::Temporary(head_slot) = head.whole.root else {
            unreachable!("retained match head")
        };
        let mut plans = Vec::new();
        for arm in arms {
            for mut candidate in self
                .typing
                .match_candidates(arm.pattern.span)
                .iter()
                .cloned()
            {
                let mut tests = Vec::new();
                if !matches!(candidate.test, MatchTest::Record | MatchTest::Catchall) {
                    tests.push(PatternTest {
                        projection: vec![],
                        ty: head.value.ty.clone(),
                        borrow,
                        kind: candidate.test,
                        span: candidate.span,
                    });
                }
                tests.extend(candidate.pattern.tests.iter().cloned().map(|mut test| {
                    if let MatchTest::Variant(tag) = candidate.test {
                        test.projection.insert(0, PatternProjection::Variant(tag));
                    }
                    test
                }));
                // Bindings and ownership nodes share the inspected whole-head
                // root, even for a top-level enum. Coverage filters above remain
                // relative to their case payload.
                if let MatchTest::Variant(tag) = candidate.test {
                    for binding in &mut candidate.pattern.bindings {
                        binding
                            .projection
                            .insert(0, PatternProjection::Variant(tag));
                    }
                    for node in &mut candidate.pattern.nodes {
                        node.projection.insert(0, PatternProjection::Variant(tag));
                    }
                    candidate.pattern.nodes.insert(
                        0,
                        crate::check::typing::PatternNode {
                            span: candidate.span,
                            ty: head.value.ty.clone(),
                            projection: vec![],
                            borrow,
                        },
                    );
                }
                let retain_support = match style {
                    ast::MatchStyle::Arms => false,
                    ast::MatchStyle::Catch => candidate.test == MatchTest::Variant(ir::Tag::Ok),
                    ast::MatchStyle::IfLet { .. } | ast::MatchStyle::WhileLet => {
                        arm.pattern.span == arms[0].pattern.span
                    }
                };
                plans.push(Plan {
                    retain_support,
                    syntax: arm,
                    candidate,
                    tests,
                });
            }
        }
        let rows = plans
            .iter()
            .map(|plan| plan.tests.clone())
            .collect::<Vec<_>>();
        let domain = SelectionDomain::new(
            self.program,
            &head.value.ty,
            &rows,
            &mut self.alternative_work,
            span,
        )?;
        let before = self.snapshot();
        let mut decisions = Decisions {
            seen: vec![false; plans.len()],
            plans,
            pending: VecDeque::new(),
            nodes: vec![],
        };
        decisions.enqueue(
            0,
            before.clone(),
            domain,
            protected,
            &mut self.alternative_work,
        )?;
        let mut paths = Vec::new();
        let mut ty = Ty::Never;
        while let Some(mut task) = decisions.pending.pop_front() {
            let plan = decisions.plans[task.plan].clone();
            self.alternative_work.charge(
                self.typing.match_work(plan.syntax.pattern.span),
                plan.syntax.pattern.span,
            )?;
            decisions.seen[task.plan] = true;
            self.restore(task.state);
            self.inspected_heads.insert(head_slot);
            self.depth = head.depth;
            self.active_values.truncate(values);
            self.active_values.extend(task.protected.iter().cloned());
            self.loans
                .enter_candidate(plan.syntax.pattern.span, task.node);
            self.check_pattern(&plan.candidate.pattern)?;
            let mut failures = Vec::new();
            for test in &plan.tests {
                let (matched, unmatched) = task.domain.partition(
                    std::slice::from_ref(test),
                    &mut self.alternative_work,
                    test.span,
                )?;
                let current = self.contents(
                    head.place.as_ref().unwrap_or(&head.whole),
                    &head.value.ty,
                    test.span,
                );
                let source = self.inspect_pattern_read(
                    test,
                    &head.value.ty,
                    &current,
                    &PatternStorage::Borrowed(head.place.as_ref().unwrap_or(&head.whole)),
                )?;
                task.protected.extend(source.routes);
                self.active_values.truncate(values);
                self.active_values.extend(task.protected.iter().cloned());
                let failed = self.snapshot();
                // Reading a predicate does not establish its tag on failure.
                if let (Some(place), MatchTest::Variant(tag)) = (&source.place, test.kind) {
                    self.select_variant(place, tag.component());
                }
                let failure = decisions.enqueue(
                    task.plan + 1,
                    failed,
                    unmatched,
                    task.protected.clone(),
                    &mut self.alternative_work,
                )?;
                failures.push(failure);
                task.domain = matched;
            }
            let plan = &decisions.plans[task.plan];
            let (mut checked, false_state) = self.match_candidate(&head, plan, true)?;
            checked.next_pattern = failures;
            if let Some(state) = false_state {
                checked.next_guard = decisions.enqueue(
                    task.plan + 1,
                    state,
                    task.domain,
                    task.protected,
                    &mut self.alternative_work,
                )?;
            }
            if checked
                .guard
                .as_ref()
                .is_none_or(|guard| guard.ty != Ty::Never)
                && checked.body.ty != Ty::Never
            {
                ty = unify(
                    &self.inference.ty(&ty),
                    &self.inference.ty(&checked.body.ty),
                )
                .ok_or_else(|| self.mismatch(span, &checked.body.ty, &ty))?;
                paths.push(self.snapshot());
            }
            self.loans.leave_candidate();
            decisions.nodes[task.node] = Some(checked);
        }
        if matches!(
            style,
            ast::MatchStyle::IfLet { .. } | ast::MatchStyle::WhileLet
        ) && self.program.inhabited(&head.value.ty)
            && !decisions
                .plans
                .iter()
                .zip(&decisions.seen)
                .any(|(plan, seen)| *seen && !plan.retain_support)
        {
            self.warnings.push(Diagnostic::new(
                arms[0].pattern.span,
                "W002",
                if *style == ast::MatchStyle::WhileLet {
                    "irrefutable while let pattern; the pattern cannot end the loop"
                } else {
                    "irrefutable if let pattern; the pattern cannot fail"
                },
            ));
        }
        // A source-impossible plan still checks its guard/body and all static
        // obligations, but must not publish hypothetical control exits.
        for (index, plan) in decisions.plans.iter().enumerate() {
            if decisions.seen[index] {
                continue;
            }
            self.restore(before.clone());
            self.inspected_heads.insert(head_slot);
            self.depth = head.depth;
            self.active_values.truncate(values);
            self.loans
                .enter_candidate(plan.syntax.pattern.span, decisions.nodes.len());
            let isolated = self.hypothetical();
            self.check_pattern(&plan.candidate.pattern)?;
            let (mut checked, _) = self.match_candidate(&head, plan, false)?;
            self.finish_hypothetical(isolated, &mut checked.body, plan.syntax.pattern.span)?;
            self.loans.leave_candidate();
            decisions.nodes.push(Some(checked));
        }
        self.active_values.truncate(values);
        self.inspected_heads.remove(&head_slot);
        self.depth = head.depth;
        let checked_arms = decisions
            .nodes
            .into_iter()
            .map(|node| node.expect("completed match decision"))
            .collect::<Vec<_>>();
        let results = checked_arms
            .iter()
            .filter(|arm| {
                arm.reachable
                    && arm.guard.as_ref().is_none_or(|guard| guard.ty != Ty::Never)
                    && arm.body.ty != Ty::Never
            })
            .map(|arm| arm.body.tail.as_ref().map(|tail| &tail.borrowing))
            .collect::<Vec<_>>();
        // Every continuing candidate completed the head checkpoint. Do not seed
        // the join with its former owners: catch success promoted support,
        // while failure destroyed it.
        let mut before = before;
        before.cleanup_regions.take(head.region);
        let borrowing = self.join(&before, &paths, span, &results, Some(&ty));
        // Selected paths already completed the head; a noncontinuing join
        // only retires its bookkeeping, without running hypothetical cleanup.
        self.end_cleanup_region(span, false)?;
        let mut emitted = std::collections::BTreeSet::new();
        let mut diagnostics = self.warnings.split_off(warnings);
        diagnostics.retain(|warning| emitted.insert((warning.span, warning.code)));
        self.warnings.extend(diagnostics);
        let mut result = self.expression(
            ty,
            ExprKind::Match {
                value: Box::new(head.value),
                dereferences,
                consuming: head.consuming,
                retain_support,
                arms: checked_arms,
            },
            span,
        );
        result.borrowing = borrowing;
        self.complete_control_temporary(&mut result, span);
        Ok(result)
    }

    fn match_candidate(
        &mut self,
        head: &Head,
        plan: &Plan<'_>,
        reachable: bool,
    ) -> Result<(ir::Arm, Option<Snapshot>)> {
        let retain_selected_support = plan.retain_support;
        let candidate = &plan.candidate;
        let current = self.contents(
            head.place.as_ref().unwrap_or(&head.whole),
            &head.value.ty,
            candidate.span,
        );
        let (source_ty, source_borrowing, source_place) = if candidate.test == MatchTest::Catchall {
            (
                head.original_ty.clone(),
                self.temporary_contents[&match head.whole.root {
                    ir::PlaceRoot::Temporary(span) => span,
                    _ => unreachable!("match head storage"),
                }]
                    .borrowing
                    .clone(),
                head.whole.clone(),
            )
        } else {
            let current = if let MatchTest::Variant(_) = candidate.test {
                let (_, owner, _) = self.constructor(candidate.span)?;
                if self.inference.ty(&owner) != self.inference.ty(&head.value.ty) {
                    return Err(self.mismatch(candidate.span, &owner, &head.value.ty));
                }
                self.complete_projection(&head.value.ty, current, candidate.span)
            } else {
                current
            };
            (
                head.value.ty.clone(),
                current,
                head.place.clone().unwrap_or_else(|| head.whole.clone()),
            )
        };
        self.depth += 1;
        self.cleanup_regions.push();
        let guard = if let Some(syntax) = &plan.syntax.guard {
            self.cleanup_regions.push();
            self.expose_guard_bindings(
                &candidate.pattern,
                &source_ty,
                &source_borrowing,
                &source_place,
            )?;
            let guard = self.expr(syntax, Some(&Ty::Bool))?;
            let guard = self.own(guard)?;
            self.end_guard_bindings(&candidate.pattern, syntax.span, guard.ty != Ty::Never)?;
            Some(guard)
        } else {
            None
        };
        let continuing = guard.as_ref().is_none_or(|guard| guard.ty != Ty::Never);
        let false_state = (reachable && guard.is_some() && continuing).then(|| {
            let mut state = self.snapshot();
            state.cleanup_regions.pop();
            state
        });
        // Guard exits are real. Only the impossible body is isolated here.
        let isolated = (!continuing).then(|| self.hypothetical());
        // The decision is frozen. Surviving guard loans remain in actual
        // holders; inspection-only pointer snapshots are no longer uses.
        self.active_values.truncate(head.values);
        if let ir::PlaceRoot::Temporary(span) = head.whole.root {
            self.inspected_heads.remove(&span);
        }
        if head.consuming || candidate.test == MatchTest::Catchall {
            self.conflict(&head.whole, true, candidate.span)?;
            self.temporary_contents.remove(&match head.whole.root {
                ir::PlaceRoot::Temporary(span) => span,
                _ => unreachable!("retained match head"),
            });
        }
        let storage = if head.consuming || candidate.test == MatchTest::Catchall {
            PatternStorage::Acquired
        } else {
            PatternStorage::Borrowed(&source_place)
        };
        let bindings = self.bind_pattern(
            candidate.pattern.clone(),
            &source_ty,
            &source_borrowing,
            storage,
        )?;
        for binding in bindings.iter().filter(|binding| !binding.discard) {
            self.cleanup_regions
                .register(super::cleanup::Owner::Local(binding.local));
        }
        self.active_values.truncate(head.values);
        self.live = self.flow.after[&plan.syntax.pattern.span].clone();
        self.discard_pattern(&bindings, candidate.span, reachable && continuing)?;
        if retain_selected_support {
            let ir::PlaceRoot::Temporary(slot) = head.whole.root else {
                unreachable!("retained catch head");
            };
            self.cleanup_regions.promote_support(head.region, |owner| {
                *owner == super::cleanup::Owner::Temporary(slot)
            });
        }
        // Bindings belong to the arm above this head region. Failed tests and
        // false guards retain the whole head; only selection completes it.
        let owners = self.cleanup_regions.take(head.region);
        self.cleanup_owners(owners.into_iter().rev(), candidate.span, reachable && continuing)
            .and_then(|()| {
                if reachable && continuing {
                    self.validate_cleanup_retention(candidate.span)
                } else {
                    Ok(())
                }
            })
            .map_err(|mut error| {
                if error.code == "B002" {
                    error.message = "implicit Drop of a match-head temporary conflicts with a live loan".into();
                }
                error.related(
                    match head.whole.root {
                        ir::PlaceRoot::Temporary(span) => span,
                        _ => unreachable!("match head storage"),
                    },
                    if head.style == ast::MatchStyle::Arms || retain_selected_support {
                        "the acquired scrutinee is disposed before the selected arm; borrow a named owner to retain it"
                    } else {
                        "match-head temporaries are destroyed before the selected arm; bind an owner outside the match to retain it"
                    },
                )
            })?;
        let mut body = self.block_context(
            &plan.syntax.body,
            (reachable && continuing && head.expected != Ty::Never).then_some(&head.expected),
            head.required && reachable && continuing,
        )?;
        for binding in bindings.iter().filter(|_| body.ty != Ty::Never) {
            let escapes = body.tail.as_ref().is_some_and(|tail| {
                self.retained_places(tail.borrowing.positions().cloned())
                    .iter()
                    .any(|place| place.local() == Some(binding.local))
            });
            let live = &self.flow.after[&plan.syntax.body.span];
            let stored = live.locals().any(|holder| {
                self.states.get(holder).is_some_and(|state| {
                    state.may_own(*holder, &self.capabilities)
                        && self
                            .retained_places(live.positions(*holder, &state.borrowing).cloned())
                            .iter()
                            .any(|place| place.local() == Some(binding.local))
                })
            });
            if escapes || stored {
                return Err(Diagnostic::new(
                    candidate.span,
                    "B003",
                    "borrowed value escapes its pattern binding",
                ));
            }
        }
        if reachable && continuing && body.ty != Ty::Never {
            self.transfer_block_result(&body, head.span, head.result_region, head.depth);
        }
        let values = self.active_values.len();
        if reachable
            && continuing
            && body.ty != Ty::Never
            && let Some(tail) = &body.tail
        {
            self.active_values
                .extend(tail.borrowing.positions().cloned());
        }
        if let Some(isolated) = isolated {
            self.finish_hypothetical(isolated, &mut body, candidate.span)?;
        }
        self.end_cleanup_region(
            candidate.span,
            reachable && continuing && body.ty != Ty::Never,
        )?;
        self.active_values.truncate(values);
        self.depth -= 1;
        Ok((
            ir::Arm {
                test: candidate.test,
                tests: plan.tests.clone(),
                reachable,
                retain_selected_support,
                bindings,
                guard,
                next_pattern: vec![],
                next_guard: None,
                body,
            },
            false_state,
        ))
    }
}
