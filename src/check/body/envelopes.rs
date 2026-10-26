use super::{
    FunctionChecker,
    capabilities::{Referent, Value},
    inputs::{Input, Operand},
};
use crate::{
    check::authority::{Access as Obligation, Requirement, proof::Proof},
    ir::{Passing, Ty, borrowing::Borrowing, capabilities::Position, loans::Access},
    source::{Diagnostic, Result, Span},
};
use std::collections::{BTreeMap, BTreeSet};

impl FunctionChecker<'_> {
    pub(super) fn require_ready_envelope(
        &mut self,
        leaves: &[(&Input, Access)],
        span: Span,
    ) -> Result<()> {
        // At each pruned Shared frontier, actual memory supplies its concrete
        // descendants. Include them before acquisition's dying source holders
        // disappear from entitlement checks; retain the frontier's occurrence
        // so alternative variants are not mistaken for coexistent capabilities.
        let mut reads = Vec::new();
        for (owner, (input, _)) in leaves.iter().enumerate() {
            if let Ty::Reference { referent, .. } = &input.ty
                && self.program.contains_borrow(referent)
                && !self.program.may_contain_exclusive(referent)
            {
                for position in self.retained_positions(input.positions.iter().cloned()) {
                    if !input.positions.contains(&position)
                        && self.capabilities.value(&position).access == Access::Shared
                    {
                        reads.push((owner, position));
                    }
                }
            }
        }
        let mut group = leaves
            .iter()
            .map(|(input, access)| (*access, input.positions.clone()))
            .collect::<Vec<_>>();
        let mut owners = (0..leaves.len()).collect::<Vec<_>>();
        for (owner, position) in &reads {
            group.push((Access::Shared, [position.clone()].into()));
            owners.push(*owner);
        }
        let coexist = |left: usize, right: usize| {
            let a = &leaves[owners[left]].0;
            let b = &leaves[owners[right]].0;
            !a.source.incompatible(&b.source)
                && self.capabilities.coexist(&a.positions, &b.positions)
        };
        // Guards are independent of Q, including within a moved aggregate.
        for (target, (access, positions)) in group.iter().enumerate() {
            let conflict = group.iter().enumerate().any(|(held, (_, holders))| {
                coexist(target, held) && self.descriptor_guard_conflict(positions, holders)
            });
            if *access == Access::Exclusive && conflict {
                return Err(Diagnostic::new(
                    span,
                    "B002",
                    "live child protects borrowed descriptor storage",
                ));
            }
        }
        // A repeated coordinate denotes all current members, not an arbitrary
        // one. Ordinary Q's irreflexive Ex diagonal cannot express their joint
        // usability; this distinct-member obligation grants no second owner.
        let mut permission = self.capabilities.simultaneous_when(&group, coexist);
        for (input, _) in leaves {
            if input.source.is_repeated()
                && input
                    .ty
                    .borrow()
                    .is_some_and(|(_, access)| access == Access::Exclusive)
            {
                permission =
                    permission.and(&self.capabilities.combined_population(&input.positions));
            }
        }
        if permission == Proof::no() {
            return Err(Diagnostic::new(
                span,
                "B002",
                "borrowed components must be jointly usable for the requested access",
            ));
        }
        if permission != Proof::yes() {
            self.proofs.accesses.push(Obligation {
                kind: Requirement::Authority,
                permission,
                span,
            });
        }
        for (input, access) in leaves {
            self.exercise_input(input, *access, span)?;
        }
        for (_, position) in &reads {
            self.exercise_shared_position(position, span)?;
        }
        Ok(())
    }

    // Freeze typed observations in the current address world. Repeated owners
    // keep their population coordinate, not an exact selected-member address.
    // No borrow is minted.
    pub(super) fn capture_referents(
        &mut self,
        ty: &Ty,
        borrowing: &Borrowing,
        span: Span,
        ready: bool,
    ) {
        let operand = Operand {
            ty,
            borrowing,
            place: None,
            span,
        };
        let Some(inputs) = self.result_descriptors(operand) else {
            return;
        };
        let mut routes = BTreeMap::new();
        let mut views: BTreeMap<Position, Referent> = BTreeMap::new();
        let mut projected = BTreeSet::new();
        let mut roots = BTreeSet::new();
        for input in inputs {
            if input.family_graph.is_some() {
                continue;
            }
            let Some((parent, path)) = input.source.storage() else {
                roots.extend(input.positions.iter().cloned());
                routes.insert(input.source, input.positions);
                continue;
            };
            let Some(parents) = routes.get(&parent) else {
                continue;
            };
            let mut positions = BTreeSet::new();
            for owner in parents {
                let position = Position::Referent(Box::new(owner.clone()), path.clone());
                if input.inactive {
                    self.capabilities.seed_inactive(
                        position.clone(),
                        Value {
                            address: crate::check::body::capabilities::Address::Exact,
                            opaque: Default::default(),
                            supply: input.supply.clone(),
                            access: input.ty.borrow().expect("result descriptor").1,
                            places: BTreeSet::new(),
                            loans: BTreeSet::new(),
                            validity: crate::check::validity::Validity::target(
                                crate::ir::loans::Target::Lifetime(
                                    input.actual.borrow().expect("descriptor").0,
                                ),
                            ),
                            derived: Proof::yes(),
                        },
                    );
                } else if input.positions.is_empty() {
                    let value = Value {
                        address: crate::check::body::capabilities::Address::Exact,
                        opaque: super::capabilities::Opaque::Unknown,
                        supply: input.supply.clone(),
                        access: input.ty.borrow().expect("result descriptor").1,
                        places: BTreeSet::new(),
                        loans: input.roots.iter().copied().collect(),
                        validity: crate::check::validity::Validity::target(
                            crate::ir::loans::Target::Lifetime(
                                input.actual.borrow().expect("descriptor").0,
                            ),
                        ),
                        derived: input.derived.clone(),
                    };
                    self.capabilities.seed(position.clone(), value);
                } else {
                    self.capabilities
                        .project(position.clone(), &input.positions);
                    let value = self
                        .capabilities
                        .values
                        .get_mut(&position)
                        .expect("referent observation");
                    value.supply = input.supply.clone();
                    value.derived = input.derived.clone();
                }
                let view = views.entry(owner.clone()).or_default();
                view.descriptors
                    .entry(path.clone())
                    .or_default()
                    .insert(position.clone());
                if let Some(storage) = &input.storage {
                    view.storage
                        .entry(path.clone())
                        .or_default()
                        .extend(self.physical(&storage.descriptor()));
                }
                projected.insert(position.clone());
                positions.insert(position);
            }
            routes.insert(input.source, positions);
        }
        // A pointee-field write changes that observation, not its ancestor
        // pointer bits. Deeper views retain and invalidate their own slots.
        self.capabilities.referents.extend(views);
        if ready {
            self.capabilities.ready_referents(&projected, &roots);
        }
    }

    pub(super) fn require_result_envelope(&mut self, value: &Borrowing, span: Span) -> Result<()> {
        let ty = self.program.signatures[self.function].result.clone();
        self.capture_referents(&ty, value, span, false);
        let inputs = self
            .result_descriptors(Operand {
                ty: &ty,
                borrowing: value,
                place: None,
                span,
            })
            .ok_or_else(|| {
                Diagnostic::new(
                    span,
                    "T010",
                    "recursive result capability envelopes are not supported yet",
                )
            })?;
        let held = self.held_positions();
        for input in inputs {
            if input.inactive || input.family_graph.is_some() {
                continue;
            }
            let access = if input.passing == Passing::Shared {
                Access::Shared
            } else {
                input.ty.borrow().expect("result descriptor").1
            };
            if access == Access::Exclusive
                && self.descriptor_guard_conflict(&input.positions, &held)
            {
                return Err(Diagnostic::new(
                    span,
                    "B002",
                    "returned capabilities must be jointly usable alongside continuing caller storage",
                ));
            }
            let current_holder = input
                .storage
                .as_ref()
                .and_then(|storage| self.storage_holder(&storage.descriptor(), &input.positions))
                .or_else(|| self.population_holder(&input));
            let mut permission = if input.source.is_repeated()
                && input
                    .ty
                    .borrow()
                    .is_some_and(|(_, access)| access == Access::Exclusive)
            {
                self.capabilities.combined_population(&input.positions)
            } else {
                Proof::yes()
            };
            for target in &input.positions {
                let target_value = self.capabilities.value(target);
                for holder in &held {
                    if target == holder {
                        continue;
                    }
                    let holder_value = self.capabilities.value(holder);
                    if (access == Access::Shared && holder_value.access == Access::Shared)
                        || !holder_value
                            .places
                            .iter()
                            .any(|a| target_value.places.iter().any(|b| a.overlaps(b)))
                    {
                        continue;
                    }
                    let current = if let Some(current) = &current_holder {
                        self.capabilities.holder_permission(holder, target, current)
                    } else if access == Access::Shared {
                        self.capabilities.shared_permission(holder, target)
                    } else {
                        self.capabilities.observation_permission(holder, target)
                    };
                    permission = permission.and(&current);
                }
            }
            self.proofs.accesses.push(Obligation {
                kind: Requirement::Result,
                permission,
                span,
            });
        }
        Ok(())
    }
}
