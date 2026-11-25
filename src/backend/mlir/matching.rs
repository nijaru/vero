//! Lower the checked selection graph; no source or loan reconstruction.
use super::{Emitter, Storage, Value};
use crate::ir::{self, Expr, ExprKind, MatchTest, Ty};

impl Emitter<'_, '_> {
    pub(super) fn matching(
        &mut self,
        value: &Expr,
        dereferences: usize,
        consuming: bool,
        retain_support: bool,
        arms: &[ir::Arm],
        ty: &Ty,
    ) -> Option<Value> {
        // The result outlives the head, including when it owns a Drop value.
        let output = (ty != &Ty::Never).then(|| self.slot(ty, false));
        self.push_region();
        let result =
            self.matching_head(value, dereferences, consuming, arms, output, retain_support);
        self.pop_region(false);
        if let Some(output) = &result
            && output.needs_cleanup()
        {
            self.regions.register(output.clone());
        }
        result
    }

    fn matching_head(
        &mut self,
        value: &Expr,
        dereferences: usize,
        consuming: bool,
        arms: &[ir::Arm],
        output: Option<Value>,
        retain_support: bool,
    ) -> Option<Value> {
        let head_region = self.regions.len() - 1;
        let mut input = value;
        for _ in 0..dereferences {
            let ExprKind::Deref(inner) = &input.kind else {
                unreachable!("checked match inspection")
            };
            input = inner;
        }
        let scrutinee = self.expr(input)?;
        if retain_support {
            self.regions
                .promote_support(head_region, |owner| owner.ptr == scrutinee.ptr);
        }
        if !arms.iter().any(|arm| arm.reachable) {
            self.line("llvm.unreachable");
            return None;
        }
        assert!(
            !consuming || scrutinee.owned(),
            "consuming match owns its head"
        );
        let mut inspected = scrutinee.clone();
        for _ in 0..dereferences {
            let Ty::Reference { referent, .. } = &inspected.ty else {
                unreachable!("checked reference inspection")
            };
            inspected = Value {
                ptr: self.load(&inspected),
                ty: *referent.clone(),
                storage: Storage::Borrowed,
            };
        }
        let labels = arms.iter().map(|_| self.label()).collect::<Vec<_>>();
        let impossible = self.label();
        let join = self.label();
        let head_owners = self.regions.take(head_region);
        self.br(&labels[0]);
        let mut any = false;
        let mut continuing_support = Vec::new();
        for (index, arm) in arms.iter().enumerate().filter(|(_, arm)| arm.reachable) {
            // Each decision node starts with the still-initialized head. Native
            // flags preserve actual ownership along failure and retry edges.
            for owner in &head_owners {
                self.regions.register_in(head_region, owner.clone());
            }
            self.mark(&labels[index]);
            assert_eq!(
                arm.tests.len(),
                arm.next_pattern.len(),
                "checked predicate failure edges"
            );
            for (test, failure) in arm.tests.iter().zip(&arm.next_pattern) {
                let success = self.label();
                let next = failure.map_or(impossible.as_str(), |node| labels[node].as_str());
                let address = self.pattern_projection(&inspected, &test.projection);
                let scalar = if matches!(test.kind, MatchTest::Variant(_)) {
                    self.load_raw(&address.ptr, "i64")
                } else {
                    self.load(&address)
                };
                self.branch_match(test.kind, &test.ty, Some(&scalar), &success, next);
                self.mark(&success);
            }
            let root = if arm.test == MatchTest::Catchall {
                &scrutinee
            } else {
                &inspected
            };
            if let Some(guard) = &arm.guard {
                self.push_region();
                let mut saved = Vec::new();
                for binding in arm.bindings.iter().filter(|binding| !binding.discard) {
                    let mut address = self.pattern_projection(root, &binding.projection);
                    if binding.passing.borrowed() {
                        let slot = self.slot(&self.locals[binding.local].ty.clone(), false);
                        let llvm = self.module.llvm(&slot.ty);
                        self.store_raw(&slot.ptr, &address.ptr, &llvm);
                        address = slot;
                    }
                    address.storage = Storage::Borrowed;
                    saved.push((
                        binding.local,
                        std::mem::replace(&mut self.locals[binding.local], address),
                    ));
                }
                let result = self.expr(guard);
                // Freeze the Bool before cleanup; hooks can mutate outer state.
                let condition = result.as_ref().map(|result| self.load(result));
                for (local, value) in saved {
                    self.locals[local] = value;
                }
                self.pop_region(condition.is_some());
                let Some(condition) = condition else {
                    // The guard's exit already cleaned crossed owners.
                    self.regions.take(head_region);
                    continue;
                };
                let selected = self.label();
                let failed = arm
                    .next_guard
                    .map_or(impossible.as_str(), |node| labels[node].as_str());
                self.cond(&condition, &selected, failed);
                self.mark(&selected);
            }
            self.push_region();
            for binding in arm.bindings.iter().filter(|binding| !binding.discard) {
                self.regions.register(self.locals[binding.local].clone());
            }
            self.install_pattern(root, &arm.bindings);
            if consuming || arm.test == MatchTest::Catchall {
                self.initialized(&scrutinee, false);
            }
            self.discard_pattern(&arm.bindings);
            let outer = head_region - 1;
            let saved = self.regions.owner_count(outer);
            if arm.retain_catch_support {
                self.regions
                    .promote_support(head_region, |owner| owner.ptr == scrutinee.ptr);
            }
            for owner in self.regions.take(head_region).iter().rev() {
                self.drop_value(owner);
            }
            let result = self.block(&arm.body);
            if let Some(result) = &result {
                self.transfer(output.as_ref().expect("continuing match output"), result);
            }
            self.pop_region(result.is_some());
            let support = self.regions.split_owners(outer, saved);
            if result.is_some() {
                if arm.retain_catch_support {
                    // Catch has one synthesized success arm. On failure these
                    // same owners were dropped and their live flags cleared.
                    assert!(continuing_support.is_empty());
                    continuing_support = support;
                }
                any = true;
                self.br(&join);
            }
        }
        self.mark(&impossible);
        self.line("llvm.unreachable");
        if !any {
            return None;
        }
        self.mark(&join);
        for owner in continuing_support {
            self.regions.register_in(head_region - 1, owner);
        }
        output
    }
}
