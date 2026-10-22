//! Lower the checked selection graph; no source or loan reconstruction.
use super::{Emitter, Storage, Value};
use crate::ir::{self, Expr, ExprKind, MatchTest, Ty};

impl Emitter<'_, '_> {
    pub(super) fn matching(
        &mut self,
        value: &Expr,
        dereferences: usize,
        consuming: bool,
        arms: &[ir::Arm],
        ty: &Ty,
    ) -> Option<Value> {
        let mut input = value;
        for _ in 0..dereferences {
            let ExprKind::Deref(inner) = &input.kind else {
                unreachable!("checked match inspection")
            };
            input = inner;
        }
        let scrutinee = self.expr(input)?;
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
        let output = (ty != &Ty::Never).then(|| self.slot(ty, true));
        self.br(&labels[0]);
        let mut any = false;
        for (index, arm) in arms.iter().enumerate().filter(|(_, arm)| arm.reachable) {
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
            let root = match arm.test {
                MatchTest::Variant(tag) => self
                    .module
                    .program
                    .payload_type(&inspected.ty, tag)
                    .map(|ty| self.payload(&inspected, &ty)),
                MatchTest::Record => Some(inspected.clone()),
                MatchTest::Catchall => Some(scrutinee.clone()),
                _ => None,
            };
            if let Some(guard) = &arm.guard {
                self.push_region();
                let mut saved = Vec::new();
                if let Some(root) = &root {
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
                }
                let result = self.expr(guard);
                // Freeze the Bool before cleanup; hooks can mutate outer state.
                let condition = result.as_ref().map(|result| self.load(result));
                for (local, value) in saved {
                    self.locals[local] = value;
                }
                self.pop_region(condition.is_some());
                let Some(condition) = condition else {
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
            if let Some(root) = &root {
                self.install_pattern(root, &arm.bindings);
            }
            if consuming || arm.test == MatchTest::Catchall {
                self.initialized(&scrutinee, false);
            }
            self.discard_pattern(&arm.bindings);
            let result = self.block(&arm.body);
            if let Some(result) = &result {
                self.transfer(output.as_ref().expect("continuing match output"), result);
            }
            self.pop_region(result.is_some());
            if result.is_some() {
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
        output
    }
}
