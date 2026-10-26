//! Universal compatibility at one descriptor coordinate, not exact-slot authority.
//!
//! Ordinary Q compares two retained capabilities. Its exclusive diagonal is
//! always false. A population instead needs a separate proof for two DISTINCT
//! descriptor occurrences represented by the same coordinate. Overlapping
//! candidate populations can contain the SAME transported occurrence: unioning
//! their knowledge is not inserting that owner twice. In particular, this proof
//! cannot authorize another owner or a selected runtime index.
use super::Frame;
use crate::{check::authority::proof::Proof, ir::capabilities::Position};
use std::collections::BTreeSet;

impl Frame {
    // Bind one owned occurrence and reinterpret the original coordinates as
    // residual members. Copying alone would retain ordinary alias conflicts;
    // only original distinct-member proofs justify these new cross permissions.
    pub(in crate::check::body) fn partition_member(
        &mut self,
        selected: &std::collections::BTreeMap<Position, BTreeSet<Position>>,
    ) {
        let before = self.clone();
        let residual = selected
            .values()
            .flatten()
            .cloned()
            .collect::<BTreeSet<_>>();
        for (position, sources) in selected {
            assert!(
                sources.iter().all(Position::is_repeated),
                "original population coordinates"
            );
            self.copy(position.clone(), sources);
        }
        for (position, sources) in selected {
            for other in &residual {
                let proof = sources.iter().fold(Proof::yes(), |proof, source| {
                    proof.and(&before.distinct_member_permission(source, other))
                });
                self.permissions
                    .insert((position.clone(), other.clone()), proof.clone());
                self.permissions
                    .insert((other.clone(), position.clone()), proof);
            }
            // Two fields of THIS member use ordinary Q, not permission between
            // fields belonging to distinct members. Finite tags remain exclusive.
            for (other, other_sources) in selected {
                if position == other {
                    continue;
                }
                let proof = sources.iter().fold(Proof::yes(), |proof, source| {
                    other_sources.iter().fold(proof, |proof, target| {
                        proof.and(&before.permission(source, target))
                    })
                });
                self.permissions
                    .insert((position.clone(), other.clone()), proof);
            }
        }
    }

    // A checked parameter acquisition promises readable current members at
    // entry. Unknown memory, lifetime-only graphs and fresh call outputs must
    // not use this constructor to invent a population guarantee.
    pub(in crate::check::body) fn seed_input(&mut self, position: Position, value: super::Value) {
        self.seed(position.clone(), value);
        self.set_population(&position, &position, Proof::yes());
    }

    pub(super) fn distinct_member_permission(&self, held: &Position, accessed: &Position) -> Proof {
        if (held == accessed && !held.is_repeated())
            || self.value(held).supply.is_absent()
            || self.value(accessed).supply.is_absent()
        {
            Proof::yes()
        } else {
            let inherited = self
                .permission(held, accessed)
                .and(&self.permission(accessed, held));
            if inherited == Proof::yes() {
                inherited
            } else {
                self.populations
                    .get(&Self::population_pair(held, accessed))
                    .cloned()
                    .unwrap_or(inherited)
            }
        }
    }

    pub(super) fn population_pair(a: &Position, b: &Position) -> (Position, Position) {
        if a <= b {
            (a.clone(), b.clone())
        } else {
            (b.clone(), a.clone())
        }
    }

    pub(super) fn set_population(&mut self, a: &Position, b: &Position, proof: Proof) {
        let pair = Self::population_pair(a, b);
        let inherited = self.permission(a, b).and(&self.permission(b, a));
        if (a == b && !a.is_repeated()) || proof == Proof::no() || proof == inherited {
            self.populations.remove(&pair);
        } else {
            self.populations.insert(pair, proof);
        }
    }

    // Every source contributes its entire population. This transports internal
    // compatibility, including overlap between old contents and a weak update's
    // candidates. Affine acquisition and ordinary Q separately prohibit keeping
    // two independent exclusive owners of an overlapping population.
    pub(in crate::check::body) fn combined_population(
        &self,
        sources: &BTreeSet<Position>,
    ) -> Proof {
        let mut proof = Proof::yes();
        for held in sources {
            for accessed in sources {
                proof = proof.and(&self.distinct_member_permission(held, accessed));
            }
        }
        proof
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        check::body::capabilities::{Supply, Value},
        ir::{Place, PlaceRoot, borrowing::Component, loans::Access},
    };

    #[test]
    fn a_member_partition_is_not_a_duplicate_owner_or_a_readiness_reset() {
        use crate::{
            ir::capabilities::{CallSite, MemberScope},
            source::Span,
        };
        let mut frame = Frame::default();
        let parent = scalar(&mut frame, 0);
        let population = Position::Local(1, vec![Component::Element]);
        frame.copy(population.clone(), &[parent].into());
        let snapshot = Position::Local(2, vec![Component::Element]);
        frame.copy(snapshot.clone(), &[population.clone()].into());
        let scope = MemberScope {
            site: CallSite::Replacement {
                assignment: Span {
                    source: 0,
                    start: 1,
                    end: 2,
                },
                path: vec![],
            },
            population: Place {
                root: PlaceRoot::Local(1),
                fields: vec![],
            },
        };
        let selected = Position::Member(Box::new(scope), vec![]);
        let original = frame.value(&population).clone();
        frame.partition_member(&[(selected.clone(), [population.clone()].into())].into());
        assert_eq!(
            frame.value(&selected),
            &original,
            "DATA, guards and lineage are transported"
        );
        assert_eq!(frame.permission(&population, &population), Proof::no());
        assert_eq!(frame.permission(&selected, &population), Proof::yes());
        assert_eq!(frame.permission(&population, &selected), Proof::yes());
        assert_eq!(
            frame.permission(&selected, &snapshot),
            Proof::no(),
            "an independently retained overlapping snapshot is not residual storage"
        );
        let child = Position::Local(3, vec![]);
        frame.borrow(
            child.clone(),
            BTreeSet::new(),
            crate::check::validity::Validity::empty(),
            Access::Exclusive,
            frame.value(&selected).places.clone(),
            &[selected.clone()].into(),
        );
        assert_eq!(
            frame.permission(&child, &selected),
            Proof::no(),
            "parent stays suspended"
        );
        assert_eq!(
            frame.permission(&child, &population),
            Proof::yes(),
            "residual members remain apart"
        );

        let mut missing = frame.clone();
        let mut value = original;
        value.supply = Supply::lifetime();
        missing.seed(population.clone(), value);
        missing.partition_member(&[(selected.clone(), [population.clone()].into())].into());
        assert_eq!(missing.value(&selected).supply, Supply::lifetime());
        assert_eq!(
            missing.permission(&selected, &population),
            Proof::no(),
            "unknown population compatibility cannot become member authority"
        );
    }

    fn scalar(frame: &mut Frame, id: usize) -> Position {
        let position = Position::Local(id, vec![]);
        frame.seed(
            position.clone(),
            Value {
                address: crate::check::body::capabilities::Address::Exact,
                opaque: Default::default(),
                supply: Supply::real(),
                access: Access::Exclusive,
                places: [Place {
                    root: PlaceRoot::Local(id + 100),
                    fields: vec![],
                }]
                .into(),
                loans: BTreeSet::new(),
                validity: crate::check::validity::Validity::unknown(),
                derived: Proof::yes(),
            },
        );
        position
    }

    #[test]
    fn combining_populations_does_not_duplicate_owners_or_change_exclusive_q() {
        let mut frame = Frame::default();
        let a = scalar(&mut frame, 0);
        let b = scalar(&mut frame, 1);
        let c = scalar(&mut frame, 2);
        let population = Position::Local(3, vec![Component::Element]);
        frame.copy(population.clone(), &[a.clone(), b].into());
        assert_eq!(
            frame.combined_population(&[population.clone()].into()),
            Proof::yes()
        );
        assert_eq!(frame.permission(&population, &population), Proof::no());
        assert_eq!(frame.permission(&a, &population), Proof::no());

        let moved = Position::Local(4, vec![Component::Element]);
        frame.copy(moved.clone(), &[population.clone()].into());
        assert_eq!(
            frame.combined_population(&[moved.clone(), c].into()),
            Proof::yes()
        );
        // A weak update can retain the same logical members through two
        // snapshots. That union is coherent, but neither Q nor acquisition may
        // treat those snapshots as independent exclusive owners.
        assert_eq!(
            frame.combined_population(&[population.clone(), moved.clone()].into()),
            Proof::yes()
        );
        assert_eq!(frame.permission(&population, &moved), Proof::no());
        assert_eq!(
            frame.simultaneous(&[
                (Access::Exclusive, [population.clone()].into()),
                (Access::Exclusive, [moved].into())
            ]),
            Proof::no()
        );
        assert_eq!(
            frame.combined_population(&[population, a].into()),
            Proof::yes()
        );
    }

    #[test]
    fn descendants_are_new_occurrences_not_overlapping_population_snapshots() {
        let mut frame = Frame::default();
        let parent = scalar(&mut frame, 0);
        let child = Position::Local(1, vec![]);
        frame.borrow(
            child.clone(),
            BTreeSet::new(),
            crate::check::validity::Validity::empty(),
            Access::Exclusive,
            frame.value(&parent).places.clone(),
            &[parent.clone()].into(),
        );
        assert_eq!(frame.permission(&parent, &child), Proof::yes());
        assert_eq!(frame.permission(&child, &parent), Proof::no());
        let population = Position::Local(2, vec![Component::Element]);
        frame.copy(population.clone(), &[parent, child].into());
        assert_eq!(frame.combined_population(&[population].into()), Proof::no());
    }

    #[test]
    fn population_proofs_follow_current_values_and_every_continuing_world() {
        let mut good = Frame::default();
        let source = scalar(&mut good, 0);
        let population = Position::Local(1, vec![Component::Element]);
        good.copy(population.clone(), &[source.clone()].into());
        // The source and destination may share their coordinate at a call.
        // Preserve the before-call proof, not a certificate revoked mid-update.
        good.invoke(
            &BTreeSet::new(),
            vec![crate::check::body::capabilities::Outgoing {
                position: population.clone(),
                role: None,
                value: good.value(&population).clone(),
                sources: [population.clone()].into(),
                transport: Proof::yes(),
                preserved: [population.clone()].into(),
            }],
        );
        assert_eq!(
            good.combined_population(&[population.clone()].into()),
            Proof::yes()
        );
        let mut fresh = good.clone();
        fresh.invoke(
            &BTreeSet::new(),
            vec![crate::check::body::capabilities::Outgoing {
                position: population.clone(),
                role: None,
                value: good.value(&population).clone(),
                sources: [population.clone()].into(),
                transport: Proof::yes(),
                preserved: BTreeSet::new(),
            }],
        );
        assert_eq!(
            fresh.combined_population(&[population.clone()].into()),
            Proof::no()
        );

        let mut unknown = good.clone();
        unknown.seed(population.clone(), good.value(&source).clone());
        assert_eq!(
            unknown.combined_population(&[population.clone()].into()),
            Proof::no()
        );
        let joined = Frame::join(&[good.clone(), unknown], |_, _| false);
        assert_eq!(
            joined.combined_population(&[population.clone()].into()),
            Proof::no()
        );

        let joined = Frame::join(&[good.clone(), Frame::default()], |index, _| index == 1);
        assert_eq!(
            joined.combined_population(&[population.clone()].into()),
            Proof::yes()
        );
        good.forget(&[population.clone()].into());
        assert!(
            !good
                .populations
                .keys()
                .any(|(a, b)| a == &population || b == &population)
        );
        good.seed(population.clone(), good.value(&source).clone());
        assert_eq!(good.combined_population(&[population].into()), Proof::no());
    }
}
