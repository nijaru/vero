//! Current descriptor identity is distinct from directed access permission.
use super::Frame;
use crate::{
    check::authority::proof::Proof,
    ir::{
        borrowing::{Component, Holder},
        capabilities::Position,
    },
};
impl Frame {
    pub fn storage_role<'a>(&'a self, position: &'a Position) -> &'a Position {
        match self.values.roles(position) {
            Some(sources) if sources.len() == 1 => sources.first().expect("one current role"),
            _ => position,
        }
    }

    pub(super) fn storage_roles<'a>(
        &'a self,
        position: &'a Position,
    ) -> impl Iterator<Item = &'a Position> {
        let roles = self.values.roles(position);
        roles
            .into_iter()
            .flatten()
            .chain(roles.is_none().then_some(position))
    }

    pub fn holder_permission(
        &self,
        held: &Position,
        accessed: &Position,
        holder: &Holder,
    ) -> Proof {
        self.role_permission(held, accessed, |role| match holder {
            Holder::Exact(roles) if roles.contains(role) => Proof::yes(),
            Holder::Population(roles) if roles.contains(role) => {
                self.distinct_member_permission(role, role)
            }
            _ => Proof::no(),
        })
    }

    pub(super) fn role_permission(
        &self,
        held: &Position,
        accessed: &Position,
        identical: impl Fn(&Position) -> Proof,
    ) -> Proof {
        // Current-slot identity is additional evidence, not a replacement for
        // existing direction or branch-relative noncoexistence guarantees.
        let inherited = self.permission(held, accessed);
        if inherited != Proof::no() {
            return inherited;
        }
        self.values
            .roles_conjunction(held, accessed, |a, a_roles, b, b_roles| {
                if Self::separation(a, b) == Proof::yes() {
                    return Proof::yes();
                }
                let default_a = [held.clone()].into();
                let default_b = [accessed.clone()].into();
                let mut proof = Proof::yes();
                for a in a_roles.unwrap_or(&default_a) {
                    for b in b_roles.unwrap_or(&default_b) {
                        proof = proof.and(&if a == b {
                            identical(a)
                        } else {
                            self.permission(a, b)
                        });
                    }
                }
                proof
            })
    }

    fn finite_roles(&self, held: &Position, accessed: &Position) -> bool {
        // A coarse member coordinate is not one descriptor, even when two
        // observations have identical role sets. Keep population proof separate.
        !self
            .storage_roles(accessed)
            .chain(self.storage_roles(held))
            .any(|role| {
                !matches!(role,
                Position::Local(_, path) | Position::Temporary(_, path) | Position::Member(_, path)
                    if !path.contains(&Component::Element))
                    && !matches!(role, Position::Incoming(source, path)
                    if !source.is_repeated()
                        && !path.contains(&Component::Element))
            })
    }

    pub(in crate::check::body) fn shared_permission(
        &self,
        held: &Position,
        accessed: &Position,
    ) -> Proof {
        // Compatible reads may observe one current member of a population.
        // This never supplies Ex permission or a selected-member holder.
        self.role_permission(held, accessed, |_| Proof::yes())
    }

    pub(super) fn transported_observation_permission(
        &self,
        held: &Position,
        accessed: &Position,
    ) -> Proof {
        // Preserve nonreflexive Q through a typed current-value observation.
        // Equal descriptors remain aliases, not independent exclusive peers.
        self.role_permission(held, accessed, |_| Proof::no())
    }

    // A call may observe the same current descriptor without owning a second
    // copy of it. This is only a transition premise, never reflexive Q.
    fn current_compatibility(&self, left: &Position, right: &Position) -> Proof {
        self.values
            .roles_conjunction(left, right, |a, left_roles, b, right_roles| {
                // Current identity is required only where both occurrences
                // exist. Missing DATA alone does not establish that absence.
                if a.supply.is_absent() || b.supply.is_absent() {
                    return Proof::yes();
                }
                let default_left = [left.clone()].into();
                let default_right = [right.clone()].into();
                let mut proof = Proof::yes();
                for a in left_roles.unwrap_or(&default_left) {
                    for b in right_roles.unwrap_or(&default_right) {
                        if a == b {
                            // Equal current occurrences are observations, not
                            // extra owners. A population also requires Q for
                            // distinct occurrences; this grants no Ex diagonal.
                            if a.is_repeated() {
                                proof = proof.and(&self.distinct_member_permission(a, a));
                            }
                        } else {
                            proof = proof
                                .and(&self.permission(a, b))
                                .and(&self.permission(b, a));
                        }
                    }
                }
                proof
            })
    }

    pub(in crate::check::body) fn current_group_closed(
        &self,
        group: &std::collections::BTreeSet<Position>,
        exposed: &std::collections::BTreeSet<Position>,
    ) -> bool {
        !group.is_empty()
            && group.iter().all(|old| self.values.contains_key(old))
            && group.iter().all(|old| {
                !old.is_repeated() || self.distinct_member_permission(old, old) == Proof::yes()
            })
            && group.iter().all(|old| {
                group
                    .iter()
                    .filter(|other| *other != old)
                    .chain(exposed)
                    .all(|other| {
                        self.current_compatibility(old, other) == Proof::yes()
                            && self.storage_permitted(old, other)
                            && self.storage_permitted(other, old)
                    })
            })
    }

    // Producers check both Q and descriptor-storage compatibility for these
    // current typed observations. Preserve the guard sets themselves: this
    // conditional relation says nothing about an unselected/outside holder.
    pub(in crate::check::body) fn qualify_joint_frontiers(
        &mut self,
        group: &std::collections::BTreeSet<Position>,
    ) {
        for held in group {
            if self.value(held).access == crate::ir::loans::Access::Exclusive {
                self.set_population(held, held, Proof::yes());
            }
            for target in group {
                if held != target {
                    self.permissions
                        .insert((held.clone(), target.clone()), Proof::yes());
                    self.storage.insert((held.clone(), target.clone()));
                }
            }
        }
    }

    pub(super) fn current_parent_permission(&self, held: &Position, source: &Position) -> Proof {
        if self.finite_roles(held, source) {
            self.role_permission(held, source, |_| Proof::yes())
        } else {
            self.permission(held, source)
        }
    }

    pub(in crate::check::body) fn current_group_holds_inputs(
        &self,
        group: &std::collections::BTreeSet<Position>,
        exposed: &std::collections::BTreeSet<Position>,
    ) -> bool {
        !group.is_empty()
            && group.iter().all(|old| self.values.contains_key(old))
            && group.iter().all(|old| {
                exposed.iter().all(|input| {
                    // The right side remains the actual observation, not every
                    // canonical value it might denote. Unlike joint closure,
                    // this needs neither reverse nor old/old compatibility.
                    self.current_parent_permission(old, input) == Proof::yes()
                })
            })
    }

    pub(in crate::check::body) fn observation_permission(
        &self,
        held: &Position,
        accessed: &Position,
    ) -> Proof {
        if self.values.roles(accessed).is_some() && self.finite_roles(held, accessed) {
            self.role_permission(held, accessed, |_| Proof::yes())
        } else {
            self.permission(held, accessed)
        }
    }
}
