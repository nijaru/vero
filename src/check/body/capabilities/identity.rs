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
        let role = position.storage_role();
        match self.current_roles.get(role) {
            Some(sources) if sources.len() == 1 => sources.first().expect("one current role"),
            _ => role,
        }
    }

    pub(super) fn storage_roles<'a>(
        &'a self,
        position: &'a Position,
    ) -> impl Iterator<Item = &'a Position> {
        let role = position.storage_role();
        let roles = self.current_roles.get(role);
        roles
            .into_iter()
            .flatten()
            .chain(roles.is_none().then_some(role))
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
        let mut proof = Proof::yes();
        for a in self.storage_roles(held) {
            for b in self.storage_roles(accessed) {
                proof = proof.and(&if a == b {
                    identical(a)
                } else {
                    self.permission(a, b)
                });
            }
        }
        proof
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
        if !self.finite_roles(left, right) {
            return self
                .permission(left, right)
                .and(&self.permission(right, left));
        }
        let mut proof = Proof::yes();
        for a in self.storage_roles(left) {
            for b in self.storage_roles(right) {
                if a != b {
                    proof = proof
                        .and(&self.permission(a, b))
                        .and(&self.permission(b, a));
                }
            }
        }
        proof
    }

    pub(in crate::check::body) fn current_group_closed(
        &self,
        group: &std::collections::BTreeSet<Position>,
        exposed: &std::collections::BTreeSet<Position>,
    ) -> bool {
        !group.is_empty()
            && group.iter().all(|old| self.values.contains_key(old))
            && group.iter().all(|old| {
                group
                    .iter()
                    .filter(|other| *other != old)
                    .chain(exposed)
                    .all(|other| self.current_compatibility(old, other) == Proof::yes())
            })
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
                    let permission = if self.finite_roles(old, input) {
                        self.role_permission(old, input, |_| Proof::yes())
                    } else {
                        self.permission(old, input)
                    };
                    permission == Proof::yes()
                })
            })
    }

    pub(in crate::check::body) fn observation_permission(
        &self,
        held: &Position,
        accessed: &Position,
    ) -> Proof {
        if self.current_roles.contains_key(accessed.storage_role())
            && self.finite_roles(held, accessed)
        {
            self.role_permission(held, accessed, |_| Proof::yes())
        } else {
            self.permission(held, accessed)
        }
    }
}
