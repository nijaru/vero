use super::{BoundaryRole, Frame, Outgoing, Proof};
use crate::ir::{Place, borrowing::Component, capabilities::Position};
use std::collections::{BTreeMap, BTreeSet};

// Current typed observations, not additional owners or loans. Each field keeps
// its own descriptor-storage dependencies so sibling writes remain independent.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(in crate::check::body) struct Referent {
    pub descriptors: BTreeMap<Vec<Component>, BTreeSet<Position>>,
    pub storage: BTreeMap<Vec<Component>, BTreeSet<Place>>,
}

impl Referent {
    fn conjunction<'a>(views: impl IntoIterator<Item = &'a Self>) -> Self {
        let mut views = views.into_iter();
        let Some(first) = views.next() else {
            return Self::default();
        };
        let mut result = first.clone();
        for view in views {
            result.descriptors.retain(|path, positions| {
                if let Some(incoming) = view.descriptors.get(path) {
                    positions.extend(incoming.iter().cloned());
                    true
                } else {
                    false
                }
            });
            result.storage.retain(|path, slots| {
                if !result.descriptors.contains_key(path) {
                    return false;
                }
                if let Some(incoming) = view.storage.get(path) {
                    slots.extend(incoming.iter().cloned());
                }
                true
            });
        }
        result
    }
}

impl Frame {
    pub(in crate::check::body) fn referent(&self, position: &Position) -> Option<&Referent> {
        self.referents.get(position)
    }

    pub(in crate::check::body) fn install_referents(
        &mut self,
        views: BTreeMap<Position, Referent>,
    ) {
        self.referents.extend(views);
    }

    pub(super) fn copy_referent(&self, sources: &BTreeSet<Position>) -> Option<Referent> {
        let views = sources
            .iter()
            .map(|source| self.referents.get(source))
            .collect::<Option<Vec<_>>>()?;
        Some(Referent::conjunction(views))
    }

    pub(in crate::check::body) fn project(
        &mut self,
        position: Position,
        sources: &BTreeSet<Position>,
    ) {
        // An observation is the same current descriptor, not an independent
        // exclusive peer. Keep that identity separate from Q, or a later child
        // of the source would incorrectly become a peer of its observation.
        let roles: BTreeSet<_> = sources
            .iter()
            .filter(|source| !self.value(source).supply.is_absent())
            .flat_map(|source| self.storage_roles(source))
            .cloned()
            .collect();
        // An observed descendant cannot coexist with a role excluded by its
        // enclosing pointer, even if its current source slot exists on both
        // branches. Preserve that presence context separately from supplier Q.
        let excluded = if let Position::Referent(owner, _) = &position {
            self.copied_exclusions(&position, &[owner.as_ref().clone()].into())
        } else {
            BTreeSet::new()
        };
        self.copy(position.clone(), sources);
        self.exclude(&position, &excluded);
        if !roles.is_empty() {
            self.current_roles.insert(position, roles);
        }
    }

    // A whole opaque occurrence selects its pointee observations with the same
    // supplier as its owned descriptor. Preserve that coupling across output
    // ports; subsequent canonical writes invalidate these views normally.
    pub(super) fn transport_referents(
        &self,
        outgoing: &mut Vec<Outgoing>,
    ) -> (
        BTreeMap<Position, Referent>,
        BTreeMap<Position, BTreeSet<Position>>,
    ) {
        let mut views = BTreeMap::new();
        let mut roles = BTreeMap::new();
        let mut index = 0;
        while index < outgoing.len() {
            let output = &outgoing[index];
            index += 1;
            let Some(BoundaryRole::WholeFamily {
                port,
                parameter,
                suppliers,
            }) = &output.role
            else {
                continue;
            };
            if output.sources.is_empty() || !output.sources.is_subset(&output.preserved) {
                continue;
            }
            let Some(mut view) = self.copy_referent(&output.sources) else {
                continue;
            };
            let mut children = Vec::new();
            for (path, sources) in &mut view.descriptors {
                let position = Position::Referent(Box::new(output.position.clone()), path.clone());
                let nested = suppliers
                    .iter()
                    .map(|(incoming, parents)| {
                        let positions = parents
                            .iter()
                            .flat_map(|parent| &self.referents[parent].descriptors[path])
                            .cloned()
                            .collect();
                        (incoming.clone(), positions)
                    })
                    .collect();
                roles.insert(
                    position.clone(),
                    sources
                        .iter()
                        .flat_map(|source| self.storage_roles(source))
                        .cloned()
                        .collect(),
                );
                children.push(Outgoing {
                    position: position.clone(),
                    role: Some(BoundaryRole::WholeFamily {
                        port: port.clone(),
                        parameter: *parameter,
                        suppliers: nested,
                    }),
                    value: self.supplied_value(sources),
                    sources: sources.clone(),
                    preserved: sources.clone(),
                    transport: output.transport.clone(),
                });
                *sources = [position].into();
            }
            views.insert(output.position.clone(), view);
            outgoing.extend(children);
        }
        (views, roles)
    }

    pub(super) fn relocate_referent(&mut self, owner: &Position, mut view: Referent) {
        for (path, sources) in &mut view.descriptors {
            let position = Position::Referent(Box::new(owner.clone()), path.clone());
            self.project(position.clone(), sources);
            *sources = [position].into();
        }
        self.referents.insert(owner.clone(), view);
    }

    pub(super) fn join_referents(
        &mut self,
        paths: &[Self],
        absent: &impl Fn(usize, &Position) -> bool,
    ) {
        for owner in self.values.keys() {
            let views = paths
                .iter()
                .enumerate()
                .filter(|(index, _)| !absent(*index, owner))
                .map(|(_, frame)| frame.referents.get(owner))
                .collect::<Option<Vec<_>>>();
            if let Some(views) = views {
                let view = Referent::conjunction(views);
                if !view.descriptors.is_empty() {
                    self.referents.insert(owner.clone(), view);
                }
            }
        }
    }

    pub(in crate::check::body) fn ready_referents(
        &mut self,
        projected: &BTreeSet<Position>,
        roots: &BTreeSet<Position>,
    ) {
        for held in self.values.keys() {
            for target in projected {
                self.permissions
                    .insert((held.clone(), target.clone()), Proof::yes());
                self.storage.insert((held.clone(), target.clone()));
            }
        }
        for held in projected {
            for target in roots {
                self.permissions
                    .insert((held.clone(), target.clone()), Proof::yes());
                self.storage.insert((held.clone(), target.clone()));
            }
        }
        // The checked whole result includes all actual pointees of each
        // returned population. This does not qualify its canonical MAY targets
        // or turn ordinary Exclusive Q's diagonal into a reflexive permission.
        for position in projected {
            self.set_population(position, position, Proof::yes());
        }
    }

    pub(in crate::check::body) fn lend_referent(
        &mut self,
        owner: &Position,
        parents: &BTreeSet<Position>,
        prefix: &[Component],
    ) {
        let Some(mut view) = self.copy_referent(parents) else {
            return;
        };
        view.descriptors = view
            .descriptors
            .into_iter()
            .filter_map(|(path, positions)| {
                path.strip_prefix(prefix)
                    .map(|path| (path.to_vec(), positions))
            })
            .collect();
        if view.descriptors.is_empty() {
            return;
        }
        view.storage = view
            .storage
            .into_iter()
            .filter_map(|(path, slots)| {
                path.strip_prefix(prefix).map(|path| (path.to_vec(), slots))
            })
            .collect();
        self.relocate_referent(owner, view);
    }

    pub(in crate::check::body) fn invalidate_referents(&mut self, writes: &BTreeSet<Place>) {
        self.referents.retain(|_, view| {
            let invalid = view
                .storage
                .iter()
                .filter_map(|(path, slots)| {
                    slots
                        .iter()
                        .any(|slot| writes.iter().any(|write| slot.overlaps(write)))
                        .then_some(path.clone())
                })
                .collect::<Vec<_>>();
            for path in invalid {
                view.storage.remove(&path);
                view.descriptors.remove(&path);
            }
            !view.descriptors.is_empty()
        });
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Supply, Value};
    use super::*;
    use crate::{
        ir::{PlaceRoot, capabilities::CallSite, loans::Access},
        source::Span,
    };
    fn place(id: usize) -> Place {
        Place {
            root: PlaceRoot::Local(id),
            fields: vec![],
        }
    }
    fn value(id: usize) -> Value {
        Value {
            address: crate::check::body::capabilities::Address::Exact,
            opaque: Default::default(),
            supply: Supply::real(),
            access: Access::Exclusive,
            places: [place(id)].into(),
            loans: BTreeSet::new(),
            validity: crate::check::validity::Validity::unknown(),
            derived: Proof::yes(),
        }
    }
    #[test]
    fn typed_observations_freeze_older_results_and_retire_only_changed_slots() {
        let mut frame = Frame::default();
        let source = Position::Local(0, vec![]);
        let root = Position::Prepared(
            CallSite::Source(Span {
                source: 0,
                start: 1,
                end: 2,
            }),
            vec![],
        );
        let projection = Position::Referent(Box::new(root.clone()), vec![]);
        let saved = Position::Local(1, vec![]);
        frame.seed(source.clone(), value(100));
        frame.seed(root.clone(), value(10));
        frame.project(projection.clone(), &[source.clone()].into());
        frame.referents.insert(
            root.clone(),
            Referent {
                descriptors: [(vec![], [projection.clone()].into())].into(),
                storage: [(vec![], [place(10)].into())].into(),
            },
        );
        frame.copy(saved.clone(), &[root.clone()].into());
        let old = frame.referents[&saved].descriptors[&vec![]]
            .first()
            .unwrap()
            .clone();
        frame.seed(source.clone(), value(101));
        frame.seed(root.clone(), value(20));
        frame.project(projection.clone(), &[source].into());
        frame.referents.insert(
            root.clone(),
            Referent {
                descriptors: [(vec![], [projection.clone()].into())].into(),
                storage: [(vec![], [place(20)].into())].into(),
            },
        );
        assert_eq!(frame.value(&old).places, [place(100)].into());
        assert_eq!(frame.value(&projection).places, [place(101)].into());
        frame.invalidate_referents(&[place(99)].into());
        assert!(frame.referents.contains_key(&saved));
        frame.invalidate_referents(&[place(10)].into());
        assert!(!frame.referents.contains_key(&saved));
        assert!(frame.referents.contains_key(&root));
    }
    #[test]
    fn unchanged_sources_preserve_direction_without_excusing_fresh_derivation() {
        for (preserved, also_fresh) in [(false, false), (true, false), (true, true)] {
            let mut frame = Frame::default();
            let parent = Position::Local(0, vec![]);
            let child = Position::Local(1, vec![]);
            let target = Position::Local(2, vec![]);
            frame.seed(parent.clone(), value(100));
            frame.borrow(
                child.clone(),
                BTreeSet::new(),
                crate::check::validity::Validity::empty(),
                Access::Exclusive,
                [place(100)].into(),
                &[parent.clone()].into(),
            );
            let output = |preserved| super::super::Outgoing {
                position: target.clone(),
                role: None,
                value: frame.value(&parent).clone(),
                sources: [parent.clone()].into(),
                transport: Proof::yes(),
                preserved: if preserved {
                    [parent.clone()].into()
                } else {
                    BTreeSet::new()
                },
            };
            let mut outgoing = vec![output(preserved)];
            if also_fresh {
                outgoing.push(output(false))
            }
            frame.invoke(&BTreeSet::new(), outgoing);
            assert_eq!(
                frame.permission(&target, &child),
                if preserved && !also_fresh {
                    Proof::yes()
                } else {
                    Proof::no()
                }
            );
            assert_eq!(frame.permission(&child, &target), Proof::no());
        }
    }
    #[test]
    fn result_readiness_is_not_underlying_slot_or_future_child_permission() {
        for repeated in [false, true] {
            let mut frame = Frame::default();
            let path = if repeated {
                vec![Component::Element]
            } else {
                vec![]
            };
            let slot = Position::Local(0, path.clone());
            let peer = Position::Local(1, vec![]);
            // The inner path has no Element; multiplicity belongs to its owner.
            let projected = Position::Referent(Box::new(Position::Local(2, path)), vec![]);
            frame.seed(slot.clone(), value(100));
            frame.seed(peer.clone(), value(100));
            frame.project(projected.clone(), &[slot.clone()].into());
            let original = frame.combined_population(&[slot.clone()].into());
            assert_eq!(original, if repeated { Proof::no() } else { Proof::yes() });
            frame.ready_referents(&[projected.clone()].into(), &BTreeSet::new());
            assert_eq!(
                frame.combined_population(&[projected.clone()].into()),
                Proof::yes()
            );
            assert_eq!(frame.combined_population(&[slot.clone()].into()), original);
            assert_eq!(frame.permission(&projected, &projected), Proof::no());
            assert_eq!(frame.permission(&peer, &projected), Proof::yes());
            assert_eq!(frame.permission(&peer, &slot), Proof::no());
            assert_eq!(frame.permission(&projected, &peer), Proof::no());
            let child = Position::Local(3, vec![]);
            frame.borrow(
                child.clone(),
                BTreeSet::new(),
                crate::check::validity::Validity::empty(),
                Access::Exclusive,
                [place(100)].into(),
                &[projected.clone()].into(),
            );
            assert_eq!(frame.permission(&child, &projected), Proof::no());
        }
    }
}
