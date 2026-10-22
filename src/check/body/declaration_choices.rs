//! Keep selected binding order correlated with state until original-scope exit.
use super::{FunctionChecker, cleanup::Owner, destructuring::PatternStorage};
use crate::{
    ast,
    ir::{self, Expr, ExprKind, Ty},
    source::{Diagnostic, Result},
};

impl FunctionChecker<'_> {
    pub(super) fn declaration_continuation(
        &mut self,
        syntax: &ast::Block,
        index: usize,
        expected: Option<&Ty>,
        required: bool,
    ) -> Result<Expr> {
        let statement = &syntax.statements[index];
        let ast::StmtKind::Destructure {
            annotation,
            value: initializer,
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
        self.cleanup_regions.push();
        // Static type-use and Drop-ancestor rules apply even when evaluating
        // the initializer never reaches selection, as for ordinary declarations.
        for candidate in &facts.candidates {
            self.check_pattern(&candidate.pattern)?;
        }
        let value = self.expr(initializer, Some(&facts.head))?;
        let value = self.own(value)?;
        if !self.program.inhabited(&value.ty) {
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
            self.consume_temporary(&value);
            for binding in bindings.iter().filter(|binding| !binding.discard) {
                if self
                    .loans
                    .temporary(self.retained_loans(self.states[&binding.local].borrowing.loans()))
                {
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
            },
            syntax.span,
        );
        result.borrowing = borrowing;
        Ok(result)
    }
}
