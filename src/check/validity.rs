use crate::ir::{Place, PlaceRoot, loans::Target};
use std::collections::BTreeSet;

// Obligations of an actual value, frozen when supplied or borrowed. Issuance
// IDs and mutable descriptor positions cannot stand in for this evidence.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Validity {
    pub guards: BTreeSet<Place>,
    targets: BTreeSet<Target>,
    unknown: bool,
}

impl Default for Validity {
    fn default() -> Self {
        Self::empty()
    }
}

impl Validity {
    pub fn empty() -> Self {
        Self {
            guards: BTreeSet::new(),
            targets: BTreeSet::new(),
            unknown: false,
        }
    }

    pub fn unknown() -> Self {
        Self {
            unknown: true,
            ..Self::empty()
        }
    }

    pub fn target(target: Target) -> Self {
        if let Target::Storage(place) | Target::Enclosing(place) = &target {
            assert!(
                !matches!(place.root, PlaceRoot::Through { .. }),
                "frozen validity names canonical storage"
            );
        }
        Self {
            targets: [target].into(),
            ..Self::empty()
        }
    }

    pub fn merge(&mut self, other: &Self) -> bool {
        let before = (self.targets.len(), self.guards.len(), self.unknown);
        self.targets.extend(other.targets.iter().cloned());
        self.guards.extend(other.guards.iter().cloned());
        self.unknown |= other.unknown;
        before != (self.targets.len(), self.guards.len(), self.unknown)
    }

    pub fn alternatives<'a>(sources: impl IntoIterator<Item = (&'a Self, bool)>) -> Self {
        let mut present = None;
        let mut absent = None;
        for (validity, verified_absent) in sources {
            let group = if verified_absent {
                &mut absent
            } else {
                &mut present
            };
            group.get_or_insert_with(Self::empty).merge(validity);
        }
        // Absent alternatives supply no competing pointer or guard. When all
        // alternatives are absent, retain their evidence for hypothetical source
        // checking; missing evidence must never prove static validity by vacuity.
        present.or(absent).unwrap_or_else(Self::unknown)
    }

    pub fn retain_storage(&mut self, places: impl IntoIterator<Item = Place>) {
        for place in places {
            assert!(
                !matches!(place.root, PlaceRoot::Through { .. }),
                "frozen guard names canonical storage"
            );
            self.targets.insert(Target::Storage(place.clone()));
            self.guards.insert(place);
        }
    }

    pub fn targets(&self) -> impl Iterator<Item = &Target> {
        self.targets.iter()
    }

    pub fn places(&self) -> impl Iterator<Item = Place> + '_ {
        self.targets.iter().filter_map(|target| match target {
            Target::Storage(place) | Target::Enclosing(place) => Some(place.clone()),
            Target::Incoming(incoming) => Some(Place {
                root: PlaceRoot::Incoming(incoming.clone()),
                fields: vec![],
            }),
            Target::Static | Target::Lifetime(_) => None,
        })
    }

    pub fn complete(&self) -> bool {
        !self.unknown
    }

    pub fn is_empty(&self) -> bool {
        !self.unknown && self.targets.is_empty()
    }
}
