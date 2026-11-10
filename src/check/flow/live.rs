//! Demand for current stored data, independent of ownership and cleanup uses.
use crate::ir::{
    borrowing::{Borrowing, Component},
    capabilities::Position,
};
use std::collections::BTreeMap;

// Unmentioned children inherit the default. Overrides represent both selected
// subtrees and whole-value demand minus overwritten fields without type expansion.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Demand {
    default: bool,
    children: BTreeMap<Component, Demand>,
}

impl Demand {
    fn uniform(default: bool) -> Self {
        Self {
            default,
            children: BTreeMap::new(),
        }
    }

    fn any(&self) -> bool {
        self.default || self.children.values().any(Self::any)
    }

    fn wants(&self, path: &[Component]) -> bool {
        let Some((head, tail)) = path.split_first() else {
            // A stored occurrence at an ancestor cannot be split by demand.
            return self.any();
        };
        self.children
            .get(head)
            .map_or(self.default, |child| child.wants(tail))
    }

    fn set(&mut self, path: &[Component], wanted: bool) {
        let Some((head, tail)) = path.split_first() else {
            *self = Self::uniform(wanted);
            return;
        };
        let child = self
            .children
            .entry(head.clone())
            .or_insert_with(|| Self::uniform(self.default));
        child.set(tail, wanted);
        if child.children.is_empty() && child.default == self.default {
            self.children.remove(head);
        }
    }

    fn union(&mut self, other: &Self) {
        let old_default = self.default;
        self.default |= other.default;
        let keys = self
            .children
            .keys()
            .chain(other.children.keys())
            .cloned()
            .collect::<std::collections::BTreeSet<_>>();
        for key in keys {
            let child = self
                .children
                .entry(key.clone())
                .or_insert_with(|| Self::uniform(old_default));
            if let Some(right) = other.children.get(&key) {
                child.union(right);
            } else {
                child.union(&Self::uniform(other.default));
            }
            if child.children.is_empty() && child.default == self.default {
                self.children.remove(&key);
            }
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(in crate::check) struct Live(BTreeMap<usize, Demand>);

impl Live {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn demand(&mut self, local: usize, path: &[Component]) {
        self.0.entry(local).or_default().set(path, true);
    }

    pub fn use_local(&mut self, local: usize) {
        self.demand(local, &[]);
    }

    pub fn remove(&mut self, local: &usize) {
        self.0.remove(local);
    }

    pub fn kill(&mut self, local: usize, path: &[Component]) {
        // Element denotes all coexistent members, not a selected runtime index.
        // Reference/unknown addresses are never represented as local field paths.
        assert!(path.iter().all(|part| matches!(part, Component::Field(_))));
        if let Some(demand) = self.0.get_mut(&local) {
            demand.set(path, false);
            if !demand.any() {
                self.0.remove(&local);
            }
        }
    }

    pub fn clear(&mut self) {
        self.0.clear();
    }

    #[cfg(test)]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn union(&mut self, other: &Self) {
        for (&local, demand) in &other.0 {
            self.0.entry(local).or_default().union(demand);
        }
    }

    pub fn locals(&self) -> impl Iterator<Item = &usize> {
        self.0.keys()
    }

    pub fn positions<'a>(
        &'a self,
        local: usize,
        borrowing: &'a Borrowing,
    ) -> impl Iterator<Item = &'a Position> {
        let wants =
            move |path: &[Component]| self.0.get(&local).is_some_and(|demand| demand.wants(path));
        // Opaque family positions are occurrence identities, not concrete
        // Frame descriptor values. Their separate authority rules are unchanged.
        borrowing
            .components()
            .filter(move |(path, _)| wants(path))
            .flat_map(move |(path, _)| borrowing.positions_at(path))
    }
}

impl<const N: usize> From<[usize; N]> for Live {
    fn from(locals: [usize; N]) -> Self {
        let mut live = Self::new();
        for local in locals {
            live.use_local(local);
        }
        live
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Component::{Element, Field};

    #[test]
    fn whole_minus_field_preserves_siblings_and_nested_remainders() {
        let mut live = Live::from([0]);
        live.kill(0, &[Field(1), Field(2)]);
        let demand = &live.0[&0];
        assert!(!demand.wants(&[Field(1), Field(2)]));
        assert!(demand.wants(&[Field(1), Field(3)]));
        assert!(demand.wants(&[Field(0)]));
        assert!(demand.wants(&[]));
        live.kill(0, &[Field(1)]);
        assert_eq!(live.0[&0].children[&Field(1)], Demand::uniform(false));
        live.demand(0, &[Field(1)]);
        assert_eq!(live, Live::from([0]));
        live.kill(0, &[]);
        assert!(live.is_empty());
    }

    #[test]
    fn joins_are_canonical_unions_including_default_overrides() {
        let mut all_but_left = Live::from([0]);
        all_but_left.kill(0, &[Field(0)]);
        let mut left = Live::new();
        left.demand(0, &[Field(0), Element]);
        let mut forward = all_but_left.clone();
        forward.union(&left);
        left.union(&all_but_left);
        assert_eq!(forward, left);
        assert!(!forward.0[&0].wants(&[Field(0), Field(1)]));
        assert!(forward.0[&0].wants(&[Field(0), Element]));
        assert!(forward.0[&0].wants(&[Field(1)]));
        let stable = forward.clone();
        forward.union(&stable);
        assert_eq!(forward, stable);
        forward.demand(0, &[Field(0)]);
        assert_eq!(forward, Live::from([0]));
    }
}
