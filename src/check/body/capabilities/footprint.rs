//! Nonphysical provenance, independent of exact addresses and value presence.
use crate::{
    check::authority::proof::Proof,
    ir::{Place, PlaceRoot},
};

// Exact means a typed subobject route, not a singleton physical address or
// an independently identifiable List element.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub(in crate::check::body) enum Address {
    #[default]
    Exact,
    Enclosing,
}

impl Address {
    pub fn merge(&mut self, other: Self) {
        if other == Self::Enclosing {
            *self = other;
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub(in crate::check::body) enum Opaque {
    // All sources are represented by Value::places (possibly a static constant).
    #[default]
    None,
    // Missing metadata is not an independently rooted result.
    Unknown,
    // Data beyond captured sources, qualified by a checked boundary and complete
    // source accounting. It cannot refer into this frame's directly owned storage,
    // but may alias incoming/external data. This is neither presence nor an address.
    External {
        qualification: Proof,
        // A checked fixed-data slot cannot retain its receiver's metadata.
        // This qualifies only the opaque part, never an exact address or DATA.
        apart_storage: std::collections::BTreeSet<Place>,
    },
}

impl super::Value {
    // Coexisting descriptor inventory, not a pointer/member selection.
    pub(super) fn supplied(sources: &[&Self]) -> Self {
        let access = sources.first().expect("descriptor source").access;
        let mut value = Self {
            supply: super::Supply::alternatives(sources.iter().map(|source| &source.supply)),
            access,
            places: Default::default(),
            address: Address::Exact,
            opaque: Opaque::None,
            derived: Proof::yes(),
            loans: Default::default(),
            validity: crate::check::validity::Validity::alternatives(
                sources
                    .iter()
                    .map(|source| (&source.validity, source.supply.is_absent())),
            ),
        };
        for incoming in sources {
            assert_eq!(incoming.access, access, "descriptor access class");
            if incoming.supply.possible {
                value.places.extend(incoming.places.iter().cloned());
                value.address.merge(incoming.address);
            }
            value.opaque.merge(&incoming.opaque);
            value.loans.extend(&incoming.loans);
            value.derived = value.derived.and(&incoming.derived);
        }
        value
    }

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
    pub fn external(qualification: Proof) -> Self {
        Self::External {
            qualification,
            apart_storage: Default::default(),
        }
    }

    pub fn separate_storage(&mut self, storage: Place) {
        if let Self::External { apart_storage, .. } = self {
            apart_storage.insert(storage);
        }
    }

    pub fn merge(&mut self, other: &Self) {
        *self = match (&*self, other) {
            (Self::Unknown, _) | (_, Self::Unknown) => Self::Unknown,
            (Self::None, other) => other.clone(),
            (this, Self::None) => this.clone(),
            (
                Self::External {
                    qualification: a,
                    apart_storage: left,
                },
                Self::External {
                    qualification: b,
                    apart_storage: right,
                },
            ) => Self::External {
                qualification: a.and(b),
                apart_storage: left.intersection(right).cloned().collect(),
            },
        };
    }

    pub fn apart_from(&self, other: &Self, places: &std::collections::BTreeSet<Place>) -> Proof {
        match self {
            Self::None => Proof::yes(),
            Self::External {
                qualification,
                apart_storage,
            } if matches!(other, Self::None)
                && !places.is_empty()
                && places.iter().all(|place| {
                    matches!(
                        place.root,
                        PlaceRoot::Local(_) | PlaceRoot::Temporary(_) | PlaceRoot::Member(_)
                    ) || apart_storage.iter().any(|storage| {
                        storage.root == place.root && place.fields.starts_with(&storage.fields)
                    })
                }) =>
            {
                qualification.clone()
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
    fn metadata_separation_is_qualified_local_to_storage_and_conjoined() {
        use crate::ir::{borrowing::Component, incoming::Incoming};
        let incoming = |parameter, fields| Place {
            root: PlaceRoot::Incoming(Incoming::new(parameter, vec![])),
            fields,
        };
        let receiver = incoming(0, vec![Component::Field(0)]);
        let nested = incoming(0, vec![Component::Field(0), Component::Variant(1)]);
        let parent = incoming(0, vec![]);
        let sibling = incoming(0, vec![Component::Field(1)]);
        let unrelated = incoming(1, vec![]);
        let qualification = Proof::fact(Fact::DataWhenPresent(0, Port::Result(vec![])));
        let mut certified = Opaque::external(qualification.clone());
        certified.separate_storage(receiver.clone());
        for place in [&receiver, &nested] {
            assert_eq!(
                certified.apart_from(&Opaque::None, &[place.clone()].into()),
                qualification
            );
        }
        for place in [&parent, &sibling, &unrelated] {
            assert_eq!(
                certified.apart_from(&Opaque::None, &[place.clone()].into()),
                Proof::no()
            );
        }
        assert_eq!(
            certified.apart_from(&Opaque::None, &[receiver.clone(), sibling].into()),
            Proof::no()
        );
        assert_eq!(
            certified.apart_from(&certified, &[receiver.clone()].into()),
            Proof::no()
        );
        // Known addresses still overlap: a certificate never hides a source.
        assert_eq!(
            separation(
                &[receiver.clone()].into(),
                &certified,
                &[receiver.clone()].into(),
                &Opaque::None
            ),
            Proof::no()
        );
        let mut copied = certified.clone();
        copied.merge(&certified);
        assert_eq!(copied, certified);
        copied.merge(&Opaque::external(Proof::yes()));
        assert_eq!(
            copied.apart_from(&Opaque::None, &[receiver.clone()].into()),
            Proof::no()
        );
        copied = certified;
        copied.merge(&Opaque::Unknown);
        assert_eq!(copied, Opaque::Unknown);
        assert_eq!(
            copied.apart_from(&Opaque::None, &[receiver].into()),
            Proof::no()
        );
    }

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
                address: crate::check::body::capabilities::Address::Exact,
                supply: Supply::lifetime().called(
                    &Proof::no(),
                    &qualification,
                    &Proof::yes(),
                    &Proof::no(),
                ),
                access: Access::Exclusive,
                places: BTreeSet::new(),
                opaque: Opaque::external(qualification.clone()),
                loans: BTreeSet::new(),
                validity: crate::check::validity::Validity::unknown(),
                derived: qualification.clone(),
            },
        );
        frame.seed(
            owned.clone(),
            Value {
                address: crate::check::body::capabilities::Address::Exact,
                supply: Supply::real(),
                access: Access::Exclusive,
                places: [place(10)].into(),
                opaque: Opaque::None,
                loans: BTreeSet::new(),
                validity: crate::check::validity::Validity::unknown(),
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
                Access::Exclusive,
                &crate::check::body::capabilities::test_referent(opaque.clone()),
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
            Opaque::external(qualification.clone())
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
            Opaque::external(qualification)
        );
        assert_eq!(joined.value(&destination).places, [place(10)].into());
        right.values.transform(&destination, |missing| {
            missing.supply = Supply::lifetime();
            missing.opaque = Opaque::Unknown;
            missing.places.clear();
        });
        let joined = Frame::join(&[left, right], |_, _| false);
        assert_eq!(joined.value(&destination).opaque, Opaque::Unknown);
        assert_eq!(
            Frame::separation(joined.value(&destination), &incoming),
            Proof::no()
        );
    }
}
