//! Keep selected binding order correlated with state until original-scope exit.
use super::{FunctionChecker, cleanup::Owner, destructuring::PatternStorage};
use crate::{
    ast,
    ir::{self, Expr, ExprKind, Ty},
    source::{Diagnostic, Result},
};

impl FunctionChecker<'_> {
    // A nonreturning initializer still leaves the written else source-checked.
    fn check_unreachable_else(
        &mut self,
        syntax: &ast::Block,
        span: crate::source::Span,
    ) -> Result<()> {
        let isolated = self.hypothetical();
        let mut body = self.block(syntax, None)?;
        self.finish_hypothetical(isolated, &mut body, span)?;
        Ok(())
    }

    pub(super) fn declaration_continuation(
        &mut self,
        syntax: &ast::Block,
        index: usize,
        expected: Option<&Ty>,
        required: bool,
    ) -> Result<Expr> {
        let statement = &syntax.statements[index];
        let ast::StmtKind::Destructure {
            pattern,
            annotation,
            value: initializer,
            otherwise,
            ..
        } = &statement.kind
        else {
            unreachable!("declaration continuation");
        };
        if let Some(annotation) = annotation {
            let ty = self.local_type(annotation)?;
            self.require_type(&ty, statement.span)?;
        }
        let facts = self.typing.destructure(statement.span).clone();
        let lexical_region = self.cleanup_regions.len() - 1;
        let depth = self.depth;
        let warnings = self.warnings.len();
        // Coverage is frozen from public type facts, not the initializer's tag
        // or any operational refinement. Never-valued heads cannot select either edge.
        if facts.failure.as_ref().is_some_and(|exit| !exit.reachable)
            && self.program.inhabited(self.typing.ty(initializer.span))
        {
            self.warnings.push(Diagnostic::new(
                pattern.span,
                "W002",
                "irrefutable declaration pattern; the else block cannot be selected",
            ));
        }
        self.cleanup_regions.push();
        // Static type-use and Drop-ancestor rules apply even when evaluating
        // the initializer never reaches selection, as for ordinary declarations.
        for candidate in &facts.candidates {
            self.check_pattern(&candidate.pattern)?;
        }
        let value = self.expr(initializer, Some(&facts.head))?;
        let value = self.own(value)?;
        if !self.program.inhabited(&value.ty) {
            if let Some(otherwise) = otherwise {
                self.check_unreachable_else(otherwise, statement.span)?;
            }
            self.end_cleanup_region(statement.span, false)?;
            self.end_cleanup_region(syntax.span, false)?;
            self.depth -= 1;
            return Ok(value);
        }
        let before = self.snapshot();
        let mut outside = before.clone();
        // Candidate continuations complete this scope. Their join baseline must
        // have that same boundary, not the initializer's two extra regions.
        outside.cleanup_regions.truncate(lexical_region);
        let work = self.typing.continuation_work(statement.span, syntax.span);
        let mut paths = Vec::new();
        let mut candidates = Vec::new();
        let mut ty = Ty::Never;
        for (candidate_index, candidate) in facts.candidates.into_iter().enumerate() {
            self.alternative_work.charge(work, statement.span)?;
            self.restore(before.clone());
            self.depth = depth;
            self.loans.enter_candidate(statement.span, candidate_index);
            let isolated = (!candidate.reachable).then(|| self.hypothetical());
            // This path assumes selection. Relocate the head before its pure
            // projections; the failure path restores the intact `before` owner.
            self.consume_temporary(&value);
            for test in &candidate.pattern.tests {
                self.inspect_pattern_test(
                    test,
                    &value.ty,
                    &value.borrowing,
                    &PatternStorage::Acquired,
                )?;
            }
            let tests = candidate.pattern.tests.clone();
            let bindings = self.bind_pattern(
                candidate.pattern,
                &value.ty,
                &value.borrowing,
                PatternStorage::Acquired,
            )?;
            for binding in bindings.iter().filter(|binding| !binding.discard) {
                if self.ephemeral_borrow(
                    self.retained_places(
                        self.states[&binding.local].borrowing.positions().cloned(),
                    ),
                ) {
                    return Err(Diagnostic::new(
                        binding.span,
                        "B003",
                        "a view cannot retain a temporary owner; bind the owner first",
                    ));
                }
                self.cleanup_regions
                    .register_in(lexical_region, Owner::Local(binding.local));
            }
            self.live = self.flow.after[&statement.span].clone();
            self.discard_pattern(&bindings, statement.span, candidate.reachable)?;
            self.end_cleanup_region(statement.span, candidate.reachable)?;
            // No new lexical scope or AST: process the remaining original
            // statements, including prior locals' cleanup, in this exact state.
            let mut continuation = self.block_contents(
                syntax,
                index + 1,
                if candidate.reachable { expected } else { None },
                required && candidate.reachable,
            )?;
            if candidate.reachable && continuation.ty != Ty::Never {
                ty = super::unify(
                    &self.inference.ty(&ty),
                    &self.inference.ty(&continuation.ty),
                )
                .ok_or_else(|| self.mismatch(statement.span, &continuation.ty, &ty))?;
                paths.push(self.snapshot());
            }
            if let Some(isolated) = isolated {
                self.finish_hypothetical(isolated, &mut continuation, statement.span)?;
            }
            self.loans.leave_candidate();
            candidates.push(ir::DeclarationCandidate {
                tests,
                bindings,
                reachable: candidate.reachable,
                continuation,
            });
        }
        let failure = if let Some(otherwise) = otherwise {
            self.restore(before);
            self.depth = depth;
            self.loans.enter_candidate(statement.span, candidates.len());
            let reachable = facts.failure.expect("early-exit declaration").reachable;
            let isolated = (!reachable).then(|| self.hypothetical());
            self.live = self.flow.failures[&statement.span].clone();
            // Abandon the whole unselected head and its auxiliaries before else.
            self.end_cleanup_region(statement.span, reachable)?;
            let mut body = self.block(otherwise, None)?;
            if let Some(isolated) = isolated {
                self.finish_hypothetical(isolated, &mut body, statement.span)?;
                self.cleanup_regions.truncate(lexical_region);
            } else {
                self.end_cleanup_region(syntax.span, false)?;
            }
            self.loans.leave_candidate();
            Some(ir::DeclarationFailure { reachable, body })
        } else {
            None
        };
        self.depth = depth - 1;
        let values = candidates
            .iter()
            .filter(|candidate| candidate.reachable && candidate.continuation.ty != Ty::Never)
            .map(|candidate| {
                candidate
                    .continuation
                    .tail
                    .as_ref()
                    .map(|tail| &tail.borrowing)
            })
            .collect::<Vec<_>>();
        let borrowing = self.join(&outside, &paths, syntax.span, &values, Some(&ty));
        let mut emitted = std::collections::BTreeSet::new();
        let mut diagnostics = self.warnings.split_off(warnings);
        diagnostics.retain(|warning| emitted.insert((warning.span, warning.code)));
        self.warnings.extend(diagnostics);
        let mut result = self.expression(
            ty,
            ExprKind::Declaration {
                value: Box::new(value),
                candidates,
                failure,
            },
            syntax.span,
        );
        result.borrowing = borrowing;
        Ok(result)
    }
}
