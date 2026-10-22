use super::{Emitter, Expr, MatchTest, Ty, Value};
use crate::ir::DeclarationCandidate;

impl Emitter<'_, '_> {
    pub(super) fn declaration(
        &mut self,
        initializer: &Expr,
        candidates: &[DeclarationCandidate],
        failure: Option<&crate::ir::DeclarationFailure>,
        ty: &Ty,
    ) -> Option<Value> {
        self.push_region();
        let Some(value) = self.expr(initializer) else {
            self.pop_region(false);
            return None;
        };
        assert!(value.owned(), "declaration acquires its head");
        // Detach this initializer's owners, not its cleanup. The selected path
        // releases them after relocation/residue and before any suffix operation.
        let initializer_owners = self.regions.pop();
        let output = (ty != &Ty::Never).then(|| self.slot(ty, true));
        let join = self.label();
        let mut continuing = false;
        for candidate in candidates.iter().filter(|candidate| candidate.reachable) {
            let selected = self.label();
            let next = self.label();
            if candidate.tests.is_empty() {
                self.br(&selected);
            }
            for (index, test) in candidate.tests.iter().enumerate() {
                let last = index + 1 == candidate.tests.len();
                let success = if last { selected.clone() } else { self.label() };
                let address = self.pattern_projection(&value, &test.projection);
                let scalar = if matches!(test.kind, MatchTest::Variant(_)) {
                    self.load_raw(&address.ptr, "i64")
                } else {
                    self.load(&address)
                };
                self.branch_match(test.kind, &test.ty, Some(&scalar), &success, &next);
                if !last {
                    self.mark(&success);
                }
            }
            self.mark(&selected);
            self.push_region();
            for binding in candidate.bindings.iter().filter(|binding| !binding.discard) {
                self.regions.register(self.locals[binding.local].clone());
            }
            self.install_pattern(&value, &candidate.bindings);
            self.initialized(&value, false);
            self.discard_pattern(&candidate.bindings);
            for owner in initializer_owners.iter().rev() {
                self.drop_value(owner);
            }
            // These blocks contain checked continuations, not source scopes:
            // suffix locals precede selected bindings, then the parent's prefix
            // locals. Prefix cleanup code may be shared, but was checked in every
            // candidate's state before their original scope was completed.
            let result = self.block(&candidate.continuation);
            let returns = result.is_some();
            if let Some(result) = result {
                self.transfer(
                    output.as_ref().expect("continuing declaration result"),
                    &result,
                );
            }
            self.pop_region(returns);
            continuing |= returns;
            if returns {
                self.br(&join);
            }
            self.mark(&next);
        }
        if let Some(failure) = failure.filter(|failure| failure.reachable) {
            for owner in initializer_owners.iter().rev() {
                self.drop_value(owner);
            }
            let result = self.block(&failure.body);
            assert!(result.is_none(), "declaration else has no continuing edge");
        } else {
            self.line("llvm.unreachable");
        }
        if continuing {
            self.mark(&join);
            output
        } else {
            None
        }
    }
}
