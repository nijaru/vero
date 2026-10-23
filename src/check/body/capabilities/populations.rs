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

    fn scalar(frame: &mut Frame, id: usize) -> Position {
        let position = Position::Local(id, vec![]);
        frame.seed(
            position.clone(),
            Value {
                supply: Supply::real(),
                access: Access::Exclusive,
                places: [Place {
                    root: PlaceRoot::Local(id + 100),
                    fields: vec![],
                }]
                .into(),
                loans: BTreeSet::new(),
                guards: BTreeSet::new(),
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
            BTreeSet::new(),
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
        good.invoke(vec![crate::check::body::capabilities::Outgoing {
            position: population.clone(),
            role: None,
            value: good.value(&population).clone(),
            sources: [population.clone()].into(),
            transport: Proof::yes(),
            preserved: [population.clone()].into(),
        }]);
        assert_eq!(
            good.combined_population(&[population.clone()].into()),
            Proof::yes()
        );
        let mut fresh = good.clone();
        fresh.invoke(vec![crate::check::body::capabilities::Outgoing {
            position: population.clone(),
            role: None,
            value: good.value(&population).clone(),
            sources: [population.clone()].into(),
            transport: Proof::yes(),
            preserved: BTreeSet::new(),
        }]);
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
