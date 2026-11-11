//! Invocation freezes suppliers before replacing any current descriptor.
use super::{BoundaryRole, Frame, Outgoing, Supply};
use crate::{
    check::authority::proof::Proof,
    ir::{capabilities::Position, loans::Access},
};
use std::collections::{BTreeMap, BTreeSet};

impl Frame {
    fn transported_permission(&self, left: &Outgoing, right: &Outgoing) -> Proof {
        let mut proof = left.transport.and(&right.transport);
        if let (
            Some(BoundaryRole::WholeFamily {
                port: a,
                parameter: x,
                suppliers: first,
            }),
            Some(BoundaryRole::WholeFamily {
                port: b,
                parameter: y,
                suppliers: second,
            }),
        ) = (&left.role, &right.role)
            && a != b
            && x == y
        {
            // Checked affine acquisition cannot put one opaque incoming whole
            // value in two coexisting destinations. Copy permits duplication
            // only without an exercisable exclusive owned descriptor frontier.
            // Keep supplier identities: overlapping groups must still check
            // physical diagonals reached through DISTINCT incoming occurrences.
            for (a, held) in first {
                for (b, exercised) in second {
                    for p in held {
                        for q in exercised {
                            if a != b {
                                proof = proof.and(&self.permission(p, q));
                            } else if a.is_repeated() {
                                // Affine whole-T transport separates destination
                                // occurrences, not arbitrary selected leaves.
                                // Distinct members of one supplier still need
                                // the supplier's universal population proof.
                                proof = proof.and(&self.distinct_member_permission(p, q));
                            }
                        }
                    }
                }
            }
        } else {
            for held in &left.sources {
                for exercised in &right.sources {
                    proof = proof.and(&self.permission(held, exercised));
                }
            }
        }
        proof
    }

    fn family_exclusion(&self, left: &Outgoing, right: &Outgoing) -> bool {
        let (
            Some(BoundaryRole::WholeFamily {
                port: a,
                parameter: x,
                suppliers: first,
            }),
            Some(BoundaryRole::WholeFamily {
                port: b,
                parameter: y,
                suppliers: second,
            }),
        ) = (&left.role, &right.role)
        else {
            return false;
        };
        // One opaque occurrence is selected whole, not independently by hidden
        // component. Preserve each supplier's internal variant correlation.
        a == b
            && a.finite()
            && x == y
            && first.keys().eq(second.keys())
            && first.iter().all(|(source, held)| {
                let exercised = &second[source];
                held.is_empty() || exercised.is_empty() || !self.coexist(held, exercised)
            })
    }

    pub fn invoke(
        &mut self,
        exposed: &BTreeSet<Position>,
        outgoing: Vec<Outgoing>,
        images: Vec<(Position, Position)>,
    ) -> BTreeSet<Position> {
        let images = images.into_iter().collect::<BTreeMap<_, _>>();
        for output in &outgoing {
            if let Some(source) = images.get(&output.position) {
                assert_eq!(
                    self.value(source),
                    &output.value,
                    "captured invocation image"
                );
                assert!(
                    outgoing.iter().all(|output| &output.position != source),
                    "invocation images are frozen before outgoing values"
                );
            }
        }
        // Uncertain formal destinations can share a candidate address. One
        // current position retains all their effects, never the last formal's
        // candidates. Distinct formal ports cannot certify that merged value.
        let mut positions = BTreeMap::<Position, Outgoing>::new();
        for mut output in outgoing {
            output.value.derived = output.value.derived.and(output.value.supply.when_present());
            match positions.entry(output.position.clone()) {
                std::collections::btree_map::Entry::Vacant(entry) => {
                    entry.insert(output);
                }
                std::collections::btree_map::Entry::Occupied(mut entry) => {
                    assert!(
                        !images.contains_key(&output.position),
                        "prospective effects have distinct outgoing coordinates"
                    );
                    let current = entry.get_mut();
                    assert_eq!(
                        current.value.access, output.value.access,
                        "destination descriptor class"
                    );
                    current.value.derived = current.value.derived.and(&output.value.derived);
                    if output.value.supply.possible {
                        current.value.places.extend(output.value.places);
                        current.value.address.merge(output.value.address);
                    }
                    current.value.opaque.merge(&output.value.opaque);
                    current.value.loans.extend(output.value.loans);
                    current.value.validity.merge(&output.value.validity);
                    current.value.supply =
                        Supply::alternatives([&current.value.supply, &output.value.supply]);
                    let fresh = current
                        .sources
                        .difference(&current.preserved)
                        .chain(output.sources.difference(&output.preserved))
                        .cloned()
                        .collect::<BTreeSet<_>>();
                    current.preserved.extend(output.preserved);
                    current.preserved.retain(|source| !fresh.contains(source));
                    current.transport = current.transport.and(&output.transport);
                    current.sources.extend(output.sources);
                    if current.role != output.role {
                        current.role = None;
                    }
                }
            }
        }
        let mut outgoing = positions.into_values().collect::<Vec<_>>();
        let (referents, current_roles) = self.transport_referents(&mut outgoing);
        let preserves = |output: &Outgoing| {
            !output.sources.is_empty() && output.sources.is_subset(&output.preserved)
        };
        // Compute relationships from before-call values. Whole transport keeps
        // existing peer facts; only the owning result's declared usability gives
        // fresh sibling permission. Private bodies supply no caller authority.
        let fresh = outgoing
            .iter()
            .map(|output| output.position.clone())
            .collect::<BTreeSet<_>>();
        let mut exclusions = BTreeSet::new();
        for (index, left) in outgoing.iter().enumerate() {
            for right in &outgoing[..index] {
                if self.family_exclusion(left, right) {
                    exclusions.insert((left.position.clone(), right.position.clone()));
                    exclusions.insert((right.position.clone(), left.position.clone()));
                }
            }
        }
        let mut pairs = BTreeMap::new();
        let mut populations = BTreeMap::new();
        for output in &outgoing {
            if output.value.access == Access::Exclusive
                && output.role.as_ref().is_some_and(BoundaryRole::population)
            {
                // Producers check result groups and declaration-qualified
                // current frontier groups after cleanup. This supplies no
                // access past outside children or independent storage guards.
                populations.insert(
                    (output.position.clone(), output.position.clone()),
                    Proof::yes(),
                );
            } else if preserves(output) {
                populations.insert(
                    (output.position.clone(), output.position.clone()),
                    self.combined_population(&output.sources)
                        .and(&output.transport),
                );
            }
            for (old, value) in self.values.iter() {
                if fresh.contains(old) {
                    continue;
                }
                if preserves(output) {
                    let proof = output
                        .sources
                        .iter()
                        .fold(output.transport.clone(), |proof, source| {
                            proof.and(&self.distinct_member_permission(old, source))
                        });
                    populations.insert(Self::population_pair(old, &output.position), proof);
                }
                let supplied_sources = output.sources.iter().collect::<Vec<_>>();
                let mut forward = if supplied_sources.is_empty() {
                    Proof::no()
                } else {
                    Proof::yes()
                };
                let mut reverse = forward.clone();
                for source in supplied_sources {
                    if old != source || output.preserved.contains(source) {
                        forward =
                            forward.and(&self.transported_observation_permission(old, source));
                    }
                    reverse = reverse.and(&self.transported_observation_permission(source, old));
                    if !output.preserved.contains(source) {
                        // A fresh child needs peers; an unchanged old owner
                        // keeps its original one-way permission while retained.
                        reverse =
                            reverse.and(&self.transported_observation_permission(old, source));
                    }
                }
                forward = forward.and(&output.transport);
                reverse = reverse.and(&output.transport);
                let mut apart = Self::separation(value, &output.value);
                if let super::Opaque::External { qualification, .. } = &output.value.opaque {
                    // An independent checked result has no route to an old
                    // capability jointly usable with every exposed argument.
                    // This is contextual Q, not generic external disjointness.
                    let unexposed = exposed.iter().fold(qualification.clone(), |proof, source| {
                        proof
                            .and(&self.permission(old, source))
                            .and(&self.permission(source, old))
                    });
                    if apart == Proof::no() {
                        apart = unexposed;
                    }
                }
                if apart != Proof::no() {
                    forward = apart.clone();
                    reverse = apart;
                }
                if output.value.access == Access::Shared {
                    forward = Proof::yes();
                }
                if value.access == Access::Shared {
                    reverse = Proof::yes();
                }
                pairs.insert((old.clone(), output.position.clone()), forward);
                pairs.insert((output.position.clone(), old.clone()), reverse);
            }
        }
        for left in &outgoing {
            for right in &outgoing {
                if left.position == right.position {
                    continue;
                }
                let joint = matches!((&left.role, &right.role),
                    (Some(a), Some(b)) if a.joint_with(b));
                if joint {
                    populations.insert(
                        Self::population_pair(&left.position, &right.position),
                        Proof::yes(),
                    );
                } else if preserves(left) && preserves(right) {
                    let mut proof = left.transport.and(&right.transport);
                    for held in &left.sources {
                        for accessed in &right.sources {
                            proof = proof.and(&self.distinct_member_permission(held, accessed));
                        }
                    }
                    populations.insert(
                        Self::population_pair(&left.position, &right.position),
                        proof,
                    );
                }
                let apart = Self::separation(&left.value, &right.value);
                let mut permission = if joint || right.value.access == Access::Shared {
                    Proof::yes()
                } else if apart != Proof::no() {
                    apart
                } else if preserves(left) && preserves(right) {
                    self.transported_permission(left, right)
                } else if matches!((&left.role, &right.role),
                    (Some(a @ BoundaryRole::Declared { port: crate::ir::capabilities::Port::Slot(_), .. }),
                     Some(b @ BoundaryRole::Declared { port: crate::ir::capabilities::Port::Slot(_), .. }))
                    if a.finite() && b.finite())
                    && !left.sources.is_empty()
                    && !right.sources.is_empty()
                    && left.sources.is_subset(&left.preserved)
                {
                    // A transported current parent permits a freshly lent child
                    // of that same labelled supplier. Never grant the inverse,
                    // sibling permission, DATA, or a descriptor-storage waiver.
                    let mut proof = left.transport.and(&right.transport);
                    for held in &left.sources {
                        for target in &right.sources {
                            proof = proof.and(&if right.preserved.contains(target) {
                                self.permission(held, target)
                            } else {
                                // Source labels may be distinct observations of
                                // the same current canonical parent under R.
                                self.current_parent_permission(held, target)
                            });
                        }
                    }
                    proof
                } else {
                    Proof::no()
                };
                if matches!((&left.role, &right.role),
                    (Some(_), Some(exercised))
                    if exercised.result())
                {
                    permission = Proof::yes();
                }
                pairs.insert((left.position.clone(), right.position.clone()), permission);
            }
        }
        let ready = outgoing
            .iter()
            .filter(|output| {
                output.value.access == Access::Exclusive
                    && matches!(&output.role, Some(role) if role.result())
            })
            .map(|output| output.position.clone())
            .collect::<BTreeSet<_>>();
        // Source identities above belong to the before-call world, just like
        // their DATA and Q. Revoke them only after freezing transport evidence.
        self.invalidate_storage_refinements(&fresh);
        self.populations
            .retain(|(a, b), _| !fresh.contains(a) && !fresh.contains(b));
        self.storage
            .retain(|(held, target)| !fresh.contains(held) && !fresh.contains(target));
        // The producer checked storage availability too, independently of Q.
        // A returned child may still guard old storage; never grant the inverse.
        for held in self.values.keys().chain(fresh.iter()) {
            for target in &ready {
                self.storage.insert((held.clone(), target.clone()));
            }
        }
        // Joint declaration roles carry the producer's separate storage check,
        // not an implication from Q. Only new current peers receive it; an old
        // outside holder's actual guard remains an independent obstruction.
        for held in &outgoing {
            for target in &outgoing {
                if held.position != target.position
                    && matches!((&held.role, &target.role),
                        (Some(a), Some(b)) if a.joint_with(b))
                {
                    self.storage
                        .insert((held.position.clone(), target.position.clone()));
                }
            }
        }
        self.permissions
            .retain(|(held, exercised), _| !fresh.contains(held) && !fresh.contains(exercised));
        self.permissions.extend(pairs);
        self.exclusions.extend(exclusions);
        for output in outgoing {
            // Replacement is not an observation copy: a reused coordinate
            // must not attach the old pointer's pointee graph to the new value.
            self.referents.remove(&output.position);
            self.readonly.remove(&output.position);
            if let Some(source) = images.get(&output.position) {
                self.values.copy(output.position, source);
            } else {
                self.values.insert(output.position, output.value);
            }
        }
        for ((a, b), proof) in populations {
            self.set_population(&a, &b, proof);
        }
        self.referents.extend(referents);
        for (position, roles) in current_roles {
            if !roles.is_empty() {
                self.values.set_roles(&position, roles);
            }
        }
        fresh
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ir::{
        Place, PlaceRoot, incoming::Incoming, origins::Owner, parameters::TypeParameter,
    };

    fn position(n: usize) -> Position {
        Position::Local(n, vec![])
    }
    fn source(n: usize) -> Incoming {
        Incoming::new(n, vec![]).contents(&[])
    }
    fn parameter(n: usize) -> TypeParameter {
        TypeParameter {
            owner: Owner::Function(0),
            index: n,
        }
    }
    fn frame() -> Frame {
        let mut frame = Frame::default();
        for n in 0..2 {
            frame.seed(
                position(n),
                super::super::Value {
                    address: crate::check::body::capabilities::Address::Exact,
                    opaque: Default::default(),
                    supply: Supply::real(),
                    access: Access::Exclusive,
                    derived: Proof::yes(),
                    // Overlapping abstract targets can still have checked peer Q.
                    places: [Place {
                        root: PlaceRoot::Local(9),
                        fields: vec![],
                    }]
                    .into(),
                    loans: BTreeSet::new(),
                    validity: crate::check::validity::Validity::unknown(),
                },
            );
        }
        frame
            .permissions
            .insert((position(0), position(1)), Proof::yes());
        frame
            .permissions
            .insert((position(1), position(0)), Proof::yes());
        frame
    }
    fn output(
        frame: &Frame,
        destination: usize,
        port: usize,
        color: usize,
        suppliers: BTreeMap<Incoming, BTreeSet<Position>>,
    ) -> Outgoing {
        let sources = suppliers
            .values()
            .flatten()
            .cloned()
            .collect::<BTreeSet<_>>();
        Outgoing {
            position: position(destination),
            role: Some(BoundaryRole::WholeFamily {
                port: super::super::Port::Slot(source(port)),
                parameter: parameter(color),
                suppliers,
            }),
            value: frame.supplied_value(&sources),
            preserved: sources.clone(),
            sources,
            transport: Proof::yes(),
        }
    }

    #[test]
    fn replacing_an_invocation_owner_discards_its_previous_pointee_observation() {
        use super::super::Referent;
        for transported in [false, true] {
            let mut state = frame();
            let place = |n| Place {
                root: PlaceRoot::Local(n),
                fields: vec![],
            };
            for (owner, target) in [(0, 10), (1, 20), (2, 100), (3, 200)] {
                let mut value = state.value(&position(0)).clone();
                value.places = [place(target)].into();
                state.seed(position(owner), value);
            }
            let view = |slot, descriptor| Referent {
                descriptors: [(vec![], [position(descriptor)].into())].into(),
                storage: [(vec![], [place(slot)].into())].into(),
            };
            state.referents.insert(position(0), view(10, 2));
            let unaffected = view(20, 3);
            state.referents.insert(position(1), unaffected.clone());
            let replacement = Outgoing {
                position: position(0),
                value: state.value(&position(1)).clone(),
                sources: [position(1)].into(),
                preserved: if transported {
                    [position(1)].into()
                } else {
                    BTreeSet::new()
                },
                role: transported.then(|| BoundaryRole::WholeFamily {
                    port: crate::ir::capabilities::Port::Slot(source(0)),
                    parameter: parameter(0),
                    suppliers: [(source(0), [position(1)].into())].into(),
                }),
                transport: Proof::yes(),
            };
            state.invoke(&[position(1)].into(), vec![replacement], vec![]);
            if transported {
                let data = state.referents[&position(0)].descriptors[&vec![]]
                    .first()
                    .unwrap();
                assert_eq!(state.value(data).places, [place(200)].into());
                assert_eq!(state.permission(data, data), Proof::no());
            } else {
                assert!(
                    !state.referents.contains_key(&position(0)),
                    "a replaced pointer cannot keep the previous pointer's typed view"
                );
            }
            assert_eq!(state.value(&position(0)).places, [place(20)].into());
            assert_eq!(state.referents.get(&position(1)), Some(&unaffected));
            state.invalidate_referents(&[place(20)].into());
            assert!(!state.referents.contains_key(&position(0)));
            assert!(!state.referents.contains_key(&position(1)));
        }
    }

    #[test]
    fn directional_result_context_is_not_joint_readiness_or_inverse_authority() {
        for unqualified_alias in [false, true] {
            let mut state = frame();
            state.borrow(
                position(1),
                BTreeSet::new(),
                Access::Exclusive,
                &crate::check::body::capabilities::test_referent(position(0)),
            );
            let old = [position(0)].into();
            let inputs = [position(1)].into();
            assert!(state.current_group_holds_inputs(&old, &inputs));
            assert!(!state.current_group_closed(&old, &inputs));
            let role = BoundaryRole::ResultContext;
            assert!(!role.finite() && !role.result() && !role.population());
            assert!(!role.joint_with(&role));
            let context = |target| {
                let sources = [position(0), position(1)].into();
                let mut value = state.supplied_value(&sources);
                value.derived = Proof::no();
                Outgoing {
                    position: position(target),
                    role: Some(role.clone()),
                    value,
                    sources,
                    preserved: [position(0)].into(),
                    transport: Proof::yes(),
                }
            };
            let mut outputs = vec![context(2), context(3)];
            if unqualified_alias {
                let mut alias = context(2);
                alias.role = None;
                outputs.push(alias);
            }
            let mut result_value = state.value(&position(1)).clone();
            result_value
                .validity
                .retain_storage(result_value.places.iter().cloned());
            outputs.push(Outgoing {
                position: position(4),
                role: Some(super::super::Port::Result(vec![]).into()),
                value: result_value,
                sources: [position(1)].into(),
                preserved: BTreeSet::new(),
                transport: Proof::yes(),
            });
            state.invoke(&inputs, outputs, vec![]);
            assert_eq!(
                state.permission(&position(2), &position(4)),
                if unqualified_alias {
                    Proof::no()
                } else {
                    Proof::yes()
                }
            );
            assert_eq!(state.permission(&position(4), &position(2)), Proof::no());
            assert_eq!(state.permission(&position(2), &position(3)), Proof::no());
            assert_eq!(state.permission(&position(2), &position(2)), Proof::no());
            assert_eq!(state.value(&position(2)).derived, Proof::no());
            assert!(!state.storage_permitted(&position(4), &position(2)));
        }
    }

    #[test]
    fn correlation_uses_distinct_supplier_identities_not_physical_diagonal_elision() {
        for (same_port, different_color, overlapping_groups, expected) in [
            (false, false, false, Proof::yes()),
            (true, false, false, Proof::no()),
            (false, true, false, Proof::no()),
            (false, false, true, Proof::no()),
        ] {
            let mut frame = frame();
            let groups: BTreeMap<_, _> = [
                (source(0), [position(0)].into()),
                (
                    source(1),
                    [position(usize::from(!overlapping_groups))].into(),
                ),
            ]
            .into();
            let left = output(&frame, 10, 0, 0, groups.clone());
            let right = output(
                &frame,
                11,
                usize::from(!same_port),
                usize::from(different_color),
                groups,
            );
            frame.invoke(&BTreeSet::new(), vec![left, right], vec![]);
            assert_eq!(frame.permission(&position(10), &position(11)), expected);
            assert_eq!(frame.permission(&position(11), &position(10)), expected);
        }
    }

    #[test]
    fn aliased_destinations_do_not_keep_distinct_whole_port_permissions() {
        let mut frame = frame();
        let groups: BTreeMap<_, _> = [
            (source(0), [position(0)].into()),
            (source(1), [position(1)].into()),
        ]
        .into();
        let first = output(&frame, 10, 0, 0, groups.clone());
        let alias = output(&frame, 10, 1, 0, groups.clone());
        let other = output(&frame, 11, 2, 0, groups);
        frame.invoke(&BTreeSet::new(), vec![first, alias, other], vec![]);
        assert_eq!(frame.permission(&position(10), &position(11)), Proof::no());
        assert_eq!(frame.permission(&position(11), &position(10)), Proof::no());
    }

    #[test]
    fn declared_joint_frontiers_do_not_reset_outside_suspension_or_merged_ports() {
        use crate::ir::{borrowing::Component, capabilities::Port};
        let receiver = Incoming::new(0, vec![]);
        let at = |field| Position::Local(10, vec![Component::Element, Component::Field(field)]);
        let declared = |frame: &Frame, field| {
            let sources = [position(0), position(1)].into();
            Outgoing {
                position: at(field),
                role: Some(BoundaryRole::Declared {
                    port: Port::Slot(
                        receiver.contents(&[Component::Element, Component::Field(field)]),
                    ),
                    joint: Some(crate::ir::origins::Origin::Parameter {
                        owner: Owner::Function(0),
                        index: 0,
                    }),
                }),
                value: frame.supplied_value(&sources),
                sources,
                preserved: BTreeSet::new(),
                transport: Proof::yes(),
            }
        };
        let mut state = frame();
        let left = declared(&state, 0);
        let right = declared(&state, 1);
        let mut child = state.value(&position(0)).clone();
        child.access = Access::Shared;
        state.invoke(
            &BTreeSet::new(),
            vec![
                left,
                right,
                Outgoing {
                    position: position(20),
                    role: None,
                    value: child,
                    sources: [position(0)].into(),
                    preserved: BTreeSet::new(),
                    transport: Proof::yes(),
                },
            ],
            vec![],
        );
        assert_eq!(state.permission(&at(0), &at(1)), Proof::yes());
        assert_eq!(state.permission(&at(1), &at(0)), Proof::yes());
        assert_eq!(state.permission(&at(0), &at(0)), Proof::no());
        assert_eq!(
            state.combined_population(&[at(0), at(1)].into()),
            Proof::yes()
        );
        assert_eq!(state.permission(&position(20), &at(0)), Proof::no());
        assert_eq!(state.permission(&position(20), &at(1)), Proof::no());

        let mut state = frame();
        let left = declared(&state, 0);
        let mut alias = declared(&state, 1);
        alias.position = at(0);
        let right = declared(&state, 1);
        state.invoke(&BTreeSet::new(), vec![left, alias, right], vec![]);
        assert_eq!(state.permission(&at(0), &at(1)), Proof::no());
        assert_eq!(state.combined_population(&[at(0)].into()), Proof::no());
    }

    #[test]
    fn internal_whole_graph_ancestry_is_preserved_without_a_peer_reset() {
        let mut frame = frame();
        frame
            .permissions
            .insert((position(1), position(0)), Proof::no());
        let left = output(&frame, 10, 0, 0, [(source(0), [position(0)].into())].into());
        let right = output(&frame, 11, 0, 0, [(source(0), [position(1)].into())].into());
        frame.invoke(&BTreeSet::new(), vec![left, right], vec![]);
        assert_eq!(frame.permission(&position(10), &position(11)), Proof::yes());
        assert_eq!(frame.permission(&position(11), &position(10)), Proof::no());
    }
}
