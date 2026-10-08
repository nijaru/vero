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
        let outcome = freeze(&self.capabilities, frame);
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

fn freeze(
    capabilities: &super::capabilities::Frame,
    mut ports: BTreeMap<
        ir::capabilities::Port,
        std::collections::BTreeSet<ir::capabilities::Position>,
    >,
) -> crate::check::authority::Outcome {
    use crate::check::authority::{Outcome, proof::Proof};
    for positions in ports.values_mut() {
        positions.retain(|position| capabilities.value(position).supplied);
    }
    ports.retain(|_, positions| !positions.is_empty());
    let mut outcome = Outcome::default();
    for (port, positions) in &ports {
        let derived = positions.iter().fold(Proof::yes(), |proof, position| {
            proof.and(&capabilities.value(position).derived)
        });
        outcome.derived.insert(port.clone(), derived);
        for (other, exercised) in &ports {
            if port == other {
                continue;
            }
            let mut permission = Proof::yes();
            for held in positions {
                for accessed in exercised {
                    permission = permission.and(&capabilities.permission(held, accessed));
                }
            }
            outcome
                .permissions
                .insert((port.clone(), other.clone()), permission);
        }
    }
    outcome
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        check::{
            authority::proof::Proof,
            body::capabilities::{Frame, Value},
        },
        ir::{
            Place, PlaceRoot,
            capabilities::{Port, Position},
            loans::Access,
        },
    };
    use std::collections::BTreeSet;

    #[test]
    fn lifetime_only_values_do_not_publish_authority_or_taint_supplied_alternatives() {
        let parent = Position::Local(0, vec![]);
        let result = Position::Local(1, vec![]);
        let slot = Port::Slot(Incoming::new(0, vec![]));
        let returned = Port::Result(vec![]);
        let ports = BTreeMap::from([
            (slot.clone(), BTreeSet::from([parent.clone()])),
            (returned.clone(), BTreeSet::from([result.clone()])),
        ]);
        let mut absent = Frame::default();
        absent.seed(
            parent.clone(),
            Value {
                supplied: true,
                access: Access::Exclusive,
                places: BTreeSet::from([Place {
                    root: PlaceRoot::Local(10),
                    fields: vec![],
                }]),
                derived: Proof::yes(),
            },
        );
        absent.seed(
            result.clone(),
            Value {
                supplied: false,
                access: Access::Shared,
                places: BTreeSet::new(),
                derived: Proof::no(),
            },
        );
        let outcome = freeze(&absent, ports.clone());
        assert!(!outcome.derived.contains_key(&returned));
        assert!(
            !outcome
                .permissions
                .contains_key(&(returned.clone(), slot.clone()))
        );
        let mut supplied = absent.clone();
        // Actual static data has an empty physical region too.
        supplied.seed(
            result.clone(),
            Value {
                supplied: true,
                access: Access::Shared,
                places: BTreeSet::new(),
                derived: Proof::no(),
            },
        );
        let joined = Frame::join(&[absent, supplied]);
        assert!(joined.value(&result).supplied);
        let outcome = freeze(&joined, ports);
        assert_eq!(outcome.permissions[&(returned, slot)], Proof::yes());
    }
}
