use super::FunctionChecker;
use crate::ir::{
    self, Expr, Passing, Ty,
    borrowing::{Borrowing, Component},
    incoming::Incoming,
};
use std::collections::BTreeMap;

impl FunctionChecker<'_> {
    pub(super) fn observe_return(&mut self, value: &Expr) {
        if value.ty != Ty::Never {
            self.observe_outgoing(Some(&value.borrowing));
        }
    }

    pub(super) fn observe_outgoing(&mut self, value: Option<&Borrowing>) {
        use crate::check::authority::{Outcome, proof::Proof};
        use ir::capabilities::Port;
        let mut frame = BTreeMap::new();
        if let Some(value) = value {
            for (path, roots) in value.components() {
                if !roots.is_empty() {
                    frame.insert(
                        Port::Result(path.to_vec()),
                        value
                            .positions_at(path)
                            .cloned()
                            .collect::<std::collections::BTreeSet<_>>(),
                    );
                }
            }
        }
        // Implicit writable parameter slots remain caller-owned on every exit,
        // independently of whether their names are still syntactically live.
        for (parameter, declaration) in self.program.signatures[self.function]
            .params
            .iter()
            .enumerate()
        {
            if declaration.passing != Passing::Exclusive {
                continue;
            }
            let state = &self.states[&parameter];
            assert!(state.alive && !state.moved, "continuing caller slot");
            for (path, roots) in state.borrowing.components() {
                if !roots.is_empty() {
                    frame.insert(
                        Port::Slot(Incoming::new(parameter, path.to_vec())),
                        state
                            .borrowing
                            .positions_at(path)
                            .cloned()
                            .collect::<std::collections::BTreeSet<_>>(),
                    );
                }
            }
        }
        let mut outcome = Outcome::default();
        for (port, positions) in &frame {
            assert!(!positions.is_empty(), "active outgoing value");
            let derived = positions.iter().fold(Proof::yes(), |proof, position| {
                proof.and(&self.capabilities.value(position).derived)
            });
            outcome.derived.insert(port.clone(), derived);
            for (other, exercised) in &frame {
                if port == other {
                    continue;
                }
                let mut permission = Proof::yes();
                for held in positions {
                    for accessed in exercised {
                        permission = permission.and(&self.capabilities.permission(held, accessed));
                    }
                }
                outcome
                    .permissions
                    .insert((port.clone(), other.clone()), permission);
            }
        }
        self.proofs.outgoing.push(outcome);
    }

    pub(super) fn observe_error(&mut self, value: &Borrowing) {
        // Freeze before success-path stores or scope cleanup can alter slots.
        let mut error = Borrowing::default();
        let projected = value.project(Component::Variant(1));
        for (path, roots) in projected.components() {
            let mut result_path = vec![Component::Variant(1)];
            result_path.extend_from_slice(path);
            error.insert(result_path.clone(), roots.iter().copied());
            error.locate(&result_path, projected.positions_at(path).cloned());
        }
        self.observe_outgoing(Some(&error));
    }
}
