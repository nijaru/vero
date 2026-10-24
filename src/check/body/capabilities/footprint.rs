//! Nonphysical provenance, independent of exact addresses and value presence.
use crate::{
    check::authority::proof::Proof,
    ir::{Place, PlaceRoot},
};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(in crate::check::body) enum Opaque {
    // All sources are represented by Value::places (possibly a static constant).
    #[default]
    None,
    // Missing metadata is not an independently rooted result.
    Unknown,
    // Data beyond captured sources, qualified by a checked boundary and complete
    // source accounting. It cannot refer into this frame's directly owned storage,
    // but may alias incoming/external data. This is neither presence nor an address.
    External(Proof),
}

impl super::Value {
    pub(super) fn qualified_footprint(&self) -> bool {
        !matches!(self.opaque, Opaque::None) || self.supply.possible || self.supply.is_absent()
    }

    pub(in crate::check::body) fn separation_from(
        &self,
        places: &std::collections::BTreeSet<Place>,
        opaque: &Opaque,
    ) -> Proof {
        if !self.qualified_footprint() {
            return Proof::no();
        }
        separation(&self.places, &self.opaque, places, opaque)
    }
}

impl Opaque {
    pub fn merge(&mut self, other: &Self) {
        *self = match (&*self, other) {
            (Self::Unknown, _) | (_, Self::Unknown) => Self::Unknown,
            (Self::None, other) => other.clone(),
            (this, Self::None) => this.clone(),
            (Self::External(a), Self::External(b)) => Self::External(a.and(b)),
        };
    }

    pub fn apart_from(&self, other: &Self, places: &std::collections::BTreeSet<Place>) -> Proof {
        match self {
            Self::None => Proof::yes(),
            Self::External(proof)
                if matches!(other, Self::None)
                    && !places.is_empty()
                    && places.iter().all(|place| {
                        matches!(
                            place.root,
                            PlaceRoot::Local(_) | PlaceRoot::Temporary(_) | PlaceRoot::Member(_)
                        )
                    }) =>
            {
                proof.clone()
            }
            _ => Proof::no(),
        }
    }
}

pub(in crate::check::body) fn separation(
    left: &std::collections::BTreeSet<Place>,
    left_opaque: &Opaque,
    right: &std::collections::BTreeSet<Place>,
    right_opaque: &Opaque,
) -> Proof {
    if left.iter().any(|a| right.iter().any(|b| a.overlaps(b))) {
        return Proof::no();
    }
    left_opaque
        .apart_from(right_opaque, right)
        .and(&right_opaque.apart_from(left_opaque, left))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        check::{
            authority::proof::Fact,
            body::capabilities::{Frame, Supply, Value},
        },
        ir::{
            capabilities::{Port, Position},
            loans::Access,
        },
    };
    use std::collections::BTreeSet;

    #[test]
    fn opaque_provenance_survives_union_without_creating_addresses_or_peers() {
        let position = |id| Position::Local(id, vec![]);
        let place = |id| Place {
            root: PlaceRoot::Local(id),
            fields: vec![],
        };
        let qualification = Proof::fact(Fact::DataWhenPresent(0, Port::Result(vec![])));
        let opaque = position(0);
        let owned = position(1);
        let mixed = position(2);
        let copy = position(3);
        let child = position(4);
        let sibling = position(5);
        let mut frame = Frame::default();
        frame.seed(
            opaque.clone(),
            Value {
                supply: Supply::lifetime().called(&Proof::no(), &qualification, &Proof::yes()),
                access: Access::Exclusive,
                places: BTreeSet::new(),
                opaque: Opaque::External(qualification.clone()),
                loans: BTreeSet::new(),
                guards: BTreeSet::new(),
                derived: qualification.clone(),
            },
        );
        frame.seed(
            owned.clone(),
            Value {
                supply: Supply::real(),
                access: Access::Exclusive,
                places: [place(10)].into(),
                opaque: Opaque::None,
                loans: BTreeSet::new(),
                guards: BTreeSet::new(),
                derived: Proof::yes(),
            },
        );
        assert_eq!(frame.permission(&opaque, &owned), qualification);
        assert_eq!(frame.permission(&owned, &opaque), qualification);
        assert!(!frame.value(&opaque).supply.possible);
        assert!(!frame.value(&opaque).supply.is_absent());
        assert_eq!(frame.value(&opaque).supply.guarantee(), &Proof::no());
        assert!(frame.value(&opaque).places.is_empty());
        assert_eq!(frame.permission(&opaque, &opaque), Proof::no());

        frame.copy(copy.clone(), &[opaque.clone()].into());
        assert_eq!(frame.permission(&opaque, &copy), Proof::no());
        assert_eq!(
            Frame::separation(frame.value(&opaque), frame.value(&copy)),
            Proof::no()
        );
        for target in [&child, &sibling] {
            frame.borrow(
                target.clone(),
                BTreeSet::new(),
                BTreeSet::new(),
                Access::Exclusive,
                BTreeSet::new(),
                &[opaque.clone()].into(),
            );
        }
        assert_eq!(frame.permission(&opaque, &child), Proof::yes());
        assert_eq!(frame.permission(&child, &opaque), Proof::no());
        assert_eq!(frame.permission(&child, &sibling), Proof::no());

        let value = frame.supplied_value(&[opaque.clone(), owned.clone()].into());
        frame.seed(mixed.clone(), value);
        assert_eq!(frame.value(&mixed).places, [place(10)].into());
        assert_eq!(
            frame.value(&mixed).opaque,
            Opaque::External(qualification.clone())
        );
        assert_eq!(frame.permission(&mixed, &owned), Proof::no());
        let mut incoming = frame.value(&owned).clone();
        incoming.places = [Place {
            root: PlaceRoot::Incoming(crate::ir::incoming::Incoming::new(0, vec![])),
            fields: vec![],
        }]
        .into();
        assert_eq!(
            Frame::separation(frame.value(&opaque), &incoming),
            Proof::no()
        );

        let destination = position(6);
        let mut left = frame.clone();
        left.copy(destination.clone(), &[opaque].into());
        let mut right = frame;
        right.copy(destination.clone(), &[owned].into());
        let joined = Frame::join(&[left.clone(), right.clone()], |_, _| false);
        assert_eq!(
            joined.value(&destination).opaque,
            Opaque::External(qualification)
        );
        assert_eq!(joined.value(&destination).places, [place(10)].into());
        let missing = right.values.get_mut(&destination).unwrap();
        missing.supply = Supply::lifetime();
        missing.opaque = Opaque::Unknown;
        missing.places.clear();
        let joined = Frame::join(&[left, right], |_, _| false);
        assert_eq!(joined.value(&destination).opaque, Opaque::Unknown);
        assert_eq!(
            Frame::separation(joined.value(&destination), &incoming),
            Proof::no()
        );
    }
}
