mod referents;
mod supply;
pub(super) use referents::Referent;
pub(super) use supply::Supply;

use crate::check::authority::proof::Proof;
use crate::ir::{
    Place,
    capabilities::{Port, Position},
    loans::Access,
};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Value {
    // Unknown lifetime-only evidence cannot supply DATA or lineage.
    pub supply: Supply,
    pub access: Access,
    pub places: BTreeSet<Place>,
    // Actual descriptor roots locate validity guards independently of Q lineage.
    pub loans: BTreeSet<crate::ir::loans::LoanId>,
    // Frozen validity footprint; joins preserve its coexistence with targets.
    pub guards: BTreeSet<Place>,
    // Qualified incoming lineage whenever this role physically exists.
    pub derived: Proof,
}

// Positions describe current values, not issuance sites. Relocation copies a
// value's relationships; replacement changes only the destination's value.
// Conditional permissions contain finite published-guarantee requirements.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Frame {
    pub values: BTreeMap<Position, Value>,
    // Usable exposure is independent of the underlying loan access class.
    // A readonly view still retains an exclusive child's original suspension.
    readonly: BTreeSet<Position>,
    // Each implication is conditioned on BOTH current roles existing.
    permissions: BTreeMap<(Position, Position), Proof>,
    // Verified alternatives, not permission or an inference from missing DATA.
    exclusions: BTreeSet<(Position, Position)>,
    // Conditional absence of a guard conflict, independent of access Q.
    storage: BTreeSet<(Position, Position)>,
    // Current-address views retain only reflexive holder identity. Replacing a
    // source revokes it; historical views never become current holders again.
    selected_roles: BTreeMap<Position, Position>,
    pub(super) referents: BTreeMap<Position, Referent>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum BoundaryRole {
    Declared(Port),
    // Continuing storage reached through an opaque incoming family. This is
    // holder eligibility for the same public result minimum, not a DATA port.
    Reachable(crate::ir::incoming::Incoming),
}

impl From<Port> for BoundaryRole {
    fn from(port: Port) -> Self {
        Self::Declared(port)
    }
}

impl BoundaryRole {
    fn finite(&self) -> bool {
        match self {
            Self::Declared(port) => port.finite(),
            Self::Reachable(source) => Port::Slot(source.clone()).finite(),
        }
    }
    fn result(&self) -> bool {
        matches!(self, Self::Declared(Port::Result(_)))
    }
}

pub(super) struct Outgoing {
    pub position: Position,
    pub role: Option<BoundaryRole>,
    pub value: Value,
    pub sources: BTreeSet<Position>,
    // Formal transport qualification does not select a physical destination.
    pub transport: Proof,
    pub preserved: BTreeSet<Position>,
}

impl Frame {
    pub fn forget_expression(&mut self, span: crate::source::Span) {
        let removed = self
            .values
            .keys()
            .filter(|position| matches!(position, Position::Expression(owner, _) | Position::Adjustment(owner, _) | Position::Loaded(owner, _) | Position::Lifetime(owner, _, _) | Position::FamilyInput(owner, _, _) | Position::FamilyOutput(owner, _, _) if *owner == span))
            .cloned()
            .collect::<BTreeSet<_>>();
        self.forget(&removed);
    }

    pub fn forget(&mut self, removed: &BTreeSet<Position>) {
        self.values
            .retain(|position, _| !removed.contains(position));
        self.readonly.retain(|position| !removed.contains(position));
        self.referents
            .retain(|position, _| !removed.contains(position));
        self.storage
            .retain(|(held, target)| !removed.contains(held) && !removed.contains(target));
        self.exclusions
            .retain(|(left, right)| !removed.contains(left) && !removed.contains(right));
        self.permissions
            .retain(|(held, exercised), _| !removed.contains(held) && !removed.contains(exercised));
        self.selected_roles.retain(|view, source| {
            !removed.contains(view)
                && !removed.contains(source)
                && !removed.contains(source.storage_role())
        });
    }

    pub fn storage_role<'a>(&'a self, position: &'a Position) -> &'a Position {
        let role = position.storage_role();
        self.selected_roles
            .get(role)
            .map_or(role, |source| self.storage_role(source))
    }

    pub fn capture_address_role(&mut self, address: Position, source: Position) {
        // A captured route may later create a child of this exact current
        // descriptor. Keep that one-way authorization through joins where the
        // descriptor is either unchanged or rebound to disjoint data. The
        // address is not an actual held value, and reverse permission remains
        // absent: this cannot restore caller authority while a child is live.
        let role = self.storage_role(&source).clone();
        self.permissions
            .insert((source.clone(), address.clone()), Proof::yes());
        if self.values.contains_key(&role) {
            self.permissions
                .insert((role, address.clone()), Proof::yes());
        }
        self.selected_roles.insert(address, source);
    }

    pub fn finish_selection(&mut self, view: &Position) {
        self.selected_roles.remove(view);
    }

    pub fn value(&self, position: &Position) -> &Value {
        self.values.get(position).expect("current descriptor value")
    }

    pub fn is_readonly(&self, position: &Position) -> bool {
        self.readonly.contains(position)
    }

    pub fn permission(&self, held: &Position, exercised: &Position) -> Proof {
        if self.value(exercised).access == Access::Shared {
            // Checked shared descriptors retain readable authority. Argument
            // reservations are enforced separately before this permission.
            Proof::yes()
        } else if held.incompatible(exercised) {
            Proof::yes()
        } else if held == exercised {
            Proof::no()
        } else {
            self.permissions
                .get(&(held.clone(), exercised.clone()))
                .cloned()
                .unwrap_or_default()
        }
    }

    pub fn storage_permitted(&self, held: &Position, target: &Position) -> bool {
        held.incompatible(target)
            || self.storage.contains(&(held.clone(), target.clone()))
            || !self.value(held).guards.iter().any(|guard| {
                self.value(target)
                    .places
                    .iter()
                    .any(|place| guard.overlaps(place))
            })
    }

    pub(super) fn invalidate_storage_refinements(&mut self, changed: &BTreeSet<Position>) {
        self.exclusions
            .retain(|(left, right)| !changed.contains(left) && !changed.contains(right));
        self.selected_roles.retain(|view, source| {
            !changed.contains(view)
                && !changed.contains(source)
                && !changed.contains(source.storage_role())
        });
    }

    pub fn coexist(&self, left: &BTreeSet<Position>, right: &BTreeSet<Position>) -> bool {
        left.is_empty()
            || right.is_empty()
            || left.iter().any(|a| {
                right
                    .iter()
                    .any(|b| !self.exclusions.contains(&(a.clone(), b.clone())))
            })
    }

    fn copied_exclusions(
        &self,
        destination: &Position,
        sources: &BTreeSet<Position>,
    ) -> BTreeSet<Position> {
        let mut excluded = self
            .values
            .keys()
            .filter(|other| {
                *other != destination
                    && !sources.is_empty()
                    && sources.iter().all(|source| {
                        self.exclusions
                            .contains(&((*other).clone(), source.clone()))
                    })
            })
            .cloned()
            .collect::<BTreeSet<_>>();
        // A reused destination is a new value, not its own historical peer.
        // Its diagonal can be absent only when every source is verified absent.
        if !sources.is_empty()
            && sources
                .iter()
                .all(|source| self.exclusions.contains(&(source.clone(), source.clone())))
        {
            excluded.insert(destination.clone());
        }
        excluded
    }

    fn exclude(&mut self, position: &Position, others: &BTreeSet<Position>) {
        for other in others {
            self.exclusions.insert((position.clone(), other.clone()));
            self.exclusions.insert((other.clone(), position.clone()));
        }
    }

    pub fn add_guard(&mut self, position: &Position, guards: &BTreeSet<Place>) {
        // A newly loaded borrowed slot contributes an unconditional guard,
        // even if a previous value at this site had a conditional one.
        let values = &self.values;
        self.storage.retain(|(held, target)| {
            held != position
                || !guards.iter().any(|guard| {
                    values[target]
                        .places
                        .iter()
                        .any(|place| guard.overlaps(place))
                })
        });
        self.values
            .get_mut(position)
            .expect("guarded data view")
            .guards
            .extend(guards.iter().cloned());
    }

    fn disjoint(left: &Value, right: &Value) -> bool {
        left.supply.possible
            && right.supply.possible
            && !left
                .places
                .iter()
                .any(|place| right.places.iter().any(|other| place.overlaps(other)))
    }

    fn replace(
        &mut self,
        position: Position,
        mut value: Value,
        permissions: BTreeMap<Position, (Proof, Proof)>,
    ) {
        self.selected_roles.retain(|view, source| {
            *view != position && *source != position && *source.storage_role() != position
        });
        // Qualified transport requires a valid descriptor if it exists;
        // known absence remains vacuous without creating possible DATA.
        value.derived = value.derived.and(value.supply.when_present());
        self.permissions
            .retain(|(held, exercised), _| *held != position && *exercised != position);
        self.exclusions
            .retain(|(left, right)| *left != position && *right != position);
        for (other, (forward, reverse)) in permissions {
            if other != position {
                self.permissions
                    .insert((other.clone(), position.clone()), forward);
                self.permissions.insert((position.clone(), other), reverse);
            }
        }
        self.readonly.remove(&position);
        self.referents.remove(&position);
        self.storage
            .retain(|(held, target)| *held != position && *target != position);
        self.values.insert(position, value);
    }

    pub fn seed(&mut self, position: Position, value: Value) {
        let permissions = self
            .values
            .iter()
            .map(|(other, existing)| {
                let disjoint = Self::disjoint(existing, &value);
                (
                    other.clone(),
                    (
                        if disjoint || value.access == Access::Shared {
                            Proof::yes()
                        } else {
                            Proof::no()
                        },
                        if disjoint || existing.access == Access::Shared {
                            Proof::yes()
                        } else {
                            Proof::no()
                        },
                    ),
                )
            })
            .collect();
        self.replace(position, value, permissions);
    }

    pub fn seed_inactive(&mut self, position: Position, mut value: Value) {
        assert!(value.supply.is_absent(), "verified inactive schema role");
        value.derived = Proof::yes();
        self.seed(position.clone(), value);
        self.exclude(&position, &self.values.keys().cloned().collect());
        for other in self.values.keys() {
            if *other != position {
                self.permissions
                    .insert((other.clone(), position.clone()), Proof::yes());
                self.permissions
                    .insert((position.clone(), other.clone()), Proof::yes());
            }
        }
    }

    pub fn simultaneous(&self, components: &[(Access, BTreeSet<Position>)]) -> Proof {
        self.simultaneous_when(components, |_, _| true)
    }

    pub fn simultaneous_when(
        &self,
        components: &[(Access, BTreeSet<Position>)],
        coexist: impl Fn(usize, usize) -> bool,
    ) -> Proof {
        let mut proof = Proof::yes();
        for (index, (left_access, left)) in components.iter().enumerate() {
            for (other, (right_access, right)) in components[..index].iter().enumerate() {
                if !coexist(index, other) {
                    continue;
                }
                for held in left {
                    for accessed in right {
                        let a = self.value(held);
                        let b = self.value(accessed);
                        if !(*left_access == Access::Exclusive
                            || *right_access == Access::Exclusive
                            || a.access == Access::Exclusive
                            || b.access == Access::Exclusive)
                            || !a
                                .places
                                .iter()
                                .any(|place| b.places.iter().any(|other| place.overlaps(other)))
                        {
                            continue;
                        }
                        // Q targets the descriptor's full access class. A held
                        // shared child does not block a parent's shared read,
                        // even when that parent descriptor is exclusive. Held
                        // exclusive children still require directed permission.
                        let forward =
                            if *right_access == Access::Shared && a.access == Access::Shared {
                                Proof::yes()
                            } else {
                                self.permission(held, accessed)
                            };
                        let reverse =
                            if *left_access == Access::Shared && b.access == Access::Shared {
                                Proof::yes()
                            } else {
                                self.permission(accessed, held)
                            };
                        proof = proof.and(&forward).and(&reverse);
                    }
                }
            }
        }
        proof
    }

    pub(super) fn supplied_value(&self, sources: &BTreeSet<Position>) -> Value {
        let access = self
            .value(sources.first().expect("descriptor source"))
            .access;
        let mut value = Value {
            supply: Supply::lifetime(),
            access,
            places: BTreeSet::new(),
            derived: Proof::yes(),
            loans: BTreeSet::new(),
            guards: BTreeSet::new(),
        };
        for source in sources {
            let incoming = self.value(source);
            assert_eq!(incoming.access, access, "descriptor access class");
            if incoming.supply.possible {
                value.places.extend(incoming.places.iter().cloned());
            }
            // Storage validity is independent of possible DATA.
            value.loans.extend(&incoming.loans);
            value.guards.extend(incoming.guards.iter().cloned());
            value.derived = value.derived.and(&incoming.derived);
        }
        value.supply =
            Supply::alternatives(sources.iter().map(|source| &self.value(source).supply));
        value
    }

    pub fn copy(&mut self, position: Position, sources: &BTreeSet<Position>) {
        assert!(!sources.is_empty(), "relocated descriptor sources");
        let referent = self.copy_referent(sources);
        let excluded = self.copied_exclusions(&position, sources);
        let value = self.supplied_value(sources);
        let permissions = self
            .values
            .keys()
            .map(|other| {
                let mut forward = Proof::yes();
                let mut reverse = Proof::yes();
                for source in sources {
                    forward = forward.and(&self.permission(other, source));
                    reverse = reverse.and(&self.permission(source, other));
                }
                (other.clone(), (forward, reverse))
            })
            .collect();
        let storage = self
            .values
            .keys()
            .filter(|other| **other != position)
            .flat_map(|other| {
                let forward = sources
                    .iter()
                    .all(|source| self.storage_permitted(other, source));
                let reverse = sources
                    .iter()
                    .all(|source| self.storage_permitted(source, other));
                [
                    (other.clone(), position.clone(), forward),
                    (position.clone(), other.clone(), reverse),
                ]
            })
            .filter_map(|(held, target, allowed)| allowed.then_some((held, target)))
            .collect::<Vec<_>>();
        let self_storage = sources.iter().all(|held| {
            sources
                .iter()
                .all(|target| self.storage_permitted(held, target))
        });
        let readonly = sources.iter().any(|source| self.is_readonly(source));
        self.replace(position.clone(), value, permissions);
        self.exclude(&position, &excluded);
        self.storage.extend(storage);
        if self_storage {
            self.storage.insert((position.clone(), position.clone()));
        }
        if readonly {
            self.readonly.insert(position.clone());
        }
        if let Some(view) = referent {
            self.relocate_referent(&position, view);
        }
    }

    pub fn load_qualified(
        &mut self,
        span: crate::source::Span,
        source: &Position,
        ancestor: &Supply,
    ) -> Position {
        let position = Position::Loaded(span, Box::new(source.clone()));
        self.copy(position.clone(), &BTreeSet::from([source.clone()]));
        let value = self
            .values
            .get_mut(&position)
            .expect("loaded descriptor view");
        value.supply = value.supply.clone().within(ancestor);
        value.derived = value.derived.and(value.supply.when_present());
        position
    }

    pub fn select_address(
        &mut self,
        span: crate::source::Span,
        source: &Position,
        target: &Place,
    ) -> Position {
        let position = Position::Selected(span, Box::new(source.clone()), target.clone());
        self.copy(position.clone(), &BTreeSet::from([source.clone()]));
        let value = self
            .values
            .get_mut(&position)
            .expect("selected address view");
        if value.supply.possible {
            value.places = BTreeSet::from([target.clone()]);
        }
        self.selected_roles.insert(position.clone(), source.clone());
        position
    }

    pub fn borrow(
        &mut self,
        position: Position,
        loans: BTreeSet<crate::ir::loans::LoanId>,
        guards: BTreeSet<Place>,
        access: Access,
        places: BTreeSet<Place>,
        parents: &BTreeSet<Position>,
    ) {
        let excluded = self.copied_exclusions(&position, parents);
        let mut derived = if access == Access::Exclusive && !parents.is_empty() {
            Proof::yes()
        } else {
            Proof::no()
        };
        for parent in parents {
            derived = derived.and(&self.value(parent).derived);
        }
        let supply = if parents.is_empty() {
            Supply::real()
        } else {
            Supply::alternatives(parents.iter().map(|parent| &self.value(parent).supply))
        };
        let value = Value {
            supply: supply.clone(),
            access,
            places,
            derived,
            loans,
            guards,
        };
        let permissions = self
            .values
            .iter()
            .map(|(other, existing)| {
                if Self::disjoint(existing, &value) {
                    return (other.clone(), (Proof::yes(), Proof::yes()));
                }
                let mut forward = if !parents.is_empty() {
                    Proof::yes()
                } else {
                    Proof::no()
                };
                let mut reverse = forward.clone();
                for parent in parents {
                    // A selected-address or DATA-qualified view still denotes
                    // its current source holder. Retaining that parent permits
                    // its new child, without granting reverse/peer authority.
                    if self.storage_role(parent) != self.storage_role(other) {
                        forward = forward.and(&self.permission(other, parent));
                    }
                    // Only peers transport to a retained descendant. One-way
                    // ancestry cannot invent access to another parent's child.
                    reverse = reverse
                        .and(&self.permission(parent, other))
                        .and(&self.permission(other, parent));
                }
                if access == Access::Shared {
                    forward = Proof::yes();
                }
                if existing.access == Access::Shared {
                    reverse = Proof::yes();
                }
                (other.clone(), (forward, reverse))
            })
            .collect();
        let inherited = parents
            .iter()
            .flat_map(|parent| self.value(parent).guards.iter().cloned())
            .collect::<BTreeSet<_>>();
        let added = value
            .guards
            .difference(&inherited)
            .cloned()
            .collect::<BTreeSet<_>>();
        let subset = !parents.is_empty()
            && value.places.iter().all(|place| {
                parents.iter().any(|parent| {
                    self.value(parent).places.iter().any(|base| {
                        base.root == place.root && place.fields.starts_with(&base.fields)
                    })
                })
            });
        let storage = self
            .values
            .iter()
            .filter(|(other, _)| **other != position)
            .flat_map(|(other, existing)| {
                let forward = subset
                    && parents
                        .iter()
                        .all(|parent| self.storage_permitted(other, parent));
                let reverse = !parents.is_empty()
                    && parents
                        .iter()
                        .all(|parent| self.storage_permitted(parent, other))
                    && !added
                        .iter()
                        .any(|guard| existing.places.iter().any(|target| guard.overlaps(target)));
                [
                    (other.clone(), position.clone(), forward),
                    (position.clone(), other.clone(), reverse),
                ]
            })
            .filter_map(|(held, target, allowed)| allowed.then_some((held, target)))
            .collect::<Vec<_>>();
        let self_storage = subset
            && parents.iter().all(|held| {
                parents
                    .iter()
                    .all(|target| self.storage_permitted(held, target))
            })
            && !added
                .iter()
                .any(|guard| value.places.iter().any(|target| guard.overlaps(target)));
        self.replace(position.clone(), value, permissions);
        self.exclude(&position, &excluded);
        self.storage.extend(storage);
        if self_storage {
            self.storage.insert((position.clone(), position));
        }
    }

    pub fn invoke(&mut self, outgoing: Vec<Outgoing>) {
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
                    let current = entry.get_mut();
                    assert_eq!(
                        current.value.access, output.value.access,
                        "destination descriptor class"
                    );
                    current.value.derived = current.value.derived.and(&output.value.derived);
                    if output.value.supply.possible {
                        current.value.places.extend(output.value.places);
                    }
                    current.value.loans.extend(output.value.loans);
                    current.value.guards.extend(output.value.guards);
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
        let outgoing = positions.into_values().collect::<Vec<_>>();
        // Compute relationships from before-call values. Whole transport keeps
        // existing peer facts; only the owning result's declared usability gives
        // fresh sibling permission. Private bodies supply no caller authority.
        let fresh = outgoing
            .iter()
            .map(|output| output.position.clone())
            .collect::<BTreeSet<_>>();
        self.invalidate_storage_refinements(&fresh);
        let mut pairs = BTreeMap::new();
        for output in &outgoing {
            for (old, value) in &self.values {
                if fresh.contains(old) {
                    continue;
                }
                let supplied_sources = output.sources.iter().collect::<Vec<_>>();
                let mut forward = if supplied_sources.is_empty() {
                    Proof::no()
                } else {
                    Proof::yes()
                };
                let mut reverse = forward.clone();
                for source in supplied_sources {
                    forward = forward.and(&self.permission(old, source));
                    reverse = reverse.and(&self.permission(source, old));
                    if !output.preserved.contains(source) {
                        // A fresh child needs peers; an unchanged old owner
                        // keeps its original one-way permission while retained.
                        reverse = reverse.and(&self.permission(old, source));
                    }
                }
                forward = forward.and(&output.transport);
                reverse = reverse.and(&output.transport);
                if Self::disjoint(value, &output.value) {
                    forward = Proof::yes();
                    reverse = Proof::yes();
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
                let mut permission = if Self::disjoint(&left.value, &right.value)
                    || right.value.access == Access::Shared
                {
                    Proof::yes()
                } else if !left.sources.is_empty()
                    && !right.sources.is_empty()
                    && left.sources.is_subset(&left.preserved)
                    && right.sources.is_subset(&right.preserved)
                {
                    left.sources
                        .iter()
                        .fold(left.transport.and(&right.transport), |proof, held| {
                            right.sources.iter().fold(proof, |proof, exercised| {
                                proof.and(&self.permission(held, exercised))
                            })
                        })
                } else {
                    Proof::no()
                };
                if matches!((&left.role, &right.role),
                    (Some(held), Some(exercised))
                    if held.finite() && exercised.finite() && exercised.result())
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
                    && matches!(&output.role, Some(role) if role.finite() && role.result())
            })
            .map(|output| output.position.clone())
            .collect::<BTreeSet<_>>();
        self.storage
            .retain(|(held, target)| !fresh.contains(held) && !fresh.contains(target));
        // The producer checked storage availability too, independently of Q.
        // A returned child may still guard old storage; never grant the inverse.
        for held in self.values.keys().chain(fresh.iter()) {
            for target in &ready {
                self.storage.insert((held.clone(), target.clone()));
            }
        }
        self.permissions
            .retain(|(held, exercised), _| !fresh.contains(held) && !fresh.contains(exercised));
        self.permissions.extend(pairs);
        for output in outgoing {
            self.readonly.remove(&output.position);
            self.values.insert(output.position, output.value);
        }
    }

    pub fn join(paths: &[Self], absent: impl Fn(usize, &Position) -> bool) -> Self {
        assert!(!paths.is_empty(), "continuing authority frames");
        let mut result = Self::default();
        for (view, source) in &paths[0].selected_roles {
            if paths
                .iter()
                .all(|path| path.selected_roles.get(view) == Some(source))
            {
                result.selected_roles.insert(view.clone(), source.clone());
            }
        }
        for (index, path) in paths.iter().enumerate() {
            result.readonly.extend(
                path.readonly
                    .iter()
                    .filter(|position| !absent(index, position))
                    .cloned(),
            );
            for (position, value) in &path.values {
                let joined = result
                    .values
                    .entry(position.clone())
                    .or_insert_with(|| Value {
                        access: value.access,
                        supply: Supply::absent(),
                        places: BTreeSet::new(),
                        loans: BTreeSet::new(),
                        guards: BTreeSet::new(),
                        derived: Proof::yes(),
                    });
                assert_eq!(joined.access, value.access, "joined descriptor access");
                // Expired/moved current storage contributes no physical contents.
                // Frozen values use their own owner context and remain independent.
                if !absent(index, position) {
                    joined.places.extend(value.places.iter().cloned());
                    joined.loans.extend(&value.loans);
                    joined.guards.extend(value.guards.iter().cloned());
                }
            }
        }
        result.join_referents(paths, &absent);
        let inactive = Supply::absent();
        let missing = Supply::lifetime();
        for (position, value) in &mut result.values {
            value.derived = paths
                .iter()
                .enumerate()
                .fold(Proof::yes(), |proof, (index, path)| {
                    proof.and(&if absent(index, position) {
                        Proof::yes()
                    } else {
                        path.values
                            .get(position)
                            .map_or_else(Proof::no, |v| v.derived.clone())
                    })
                });
            value.supply = Supply::alternatives(paths.iter().enumerate().map(|(index, path)| {
                if absent(index, position) {
                    &inactive
                } else {
                    path.values
                        .get(position)
                        .map_or(&missing, |value| &value.supply)
                }
            }));
        }
        for held in result.values.keys() {
            for exercised in result.values.keys() {
                if paths.iter().enumerate().all(|(index, path)| {
                    absent(index, held)
                        || absent(index, exercised)
                        || path.exclusions.contains(&(held.clone(), exercised.clone()))
                }) {
                    result.exclusions.insert((held.clone(), exercised.clone()));
                }
                if paths.iter().enumerate().all(|(index, path)| {
                    absent(index, held)
                        || absent(index, exercised)
                        || (path.values.contains_key(held)
                            && path.values.contains_key(exercised)
                            && path.storage_permitted(held, exercised))
                }) {
                    result.storage.insert((held.clone(), exercised.clone()));
                }
                if held == exercised {
                    continue;
                }
                let permission = if held.incompatible(exercised) {
                    Proof::yes()
                } else {
                    paths
                        .iter()
                        .enumerate()
                        .fold(Proof::yes(), |proof, (index, path)| {
                            let next = if absent(index, held) || absent(index, exercised) {
                                Proof::yes()
                            } else if path.values.contains_key(held)
                                && path.values.contains_key(exercised)
                            {
                                path.permission(held, exercised)
                            } else {
                                Proof::no()
                            };
                            proof.and(&next)
                        })
                };
                result
                    .permissions
                    .insert((held.clone(), exercised.clone()), permission);
            }
        }
        result
    }
}

impl super::FunctionChecker<'_> {
    pub(super) fn physical(&self, place: &Place) -> BTreeSet<Place> {
        if let crate::ir::PlaceRoot::Through { positions, .. } = &place.root {
            assert!(!positions.is_empty(), "explicit current referent values");
            positions
                .iter()
                .flat_map(|position| self.capabilities.value(position).places.iter())
                .map(|target| {
                    let mut target = target.clone();
                    if self.loans.exact_address(place) {
                        target.fields.extend_from_slice(&place.fields);
                    }
                    target
                })
                .collect()
        } else {
            BTreeSet::from([place.clone()])
        }
    }

    pub(super) fn descriptor_holder(
        &self,
        value: &crate::ir::Expr,
        component: &[crate::ir::borrowing::Component],
    ) -> Option<crate::ir::borrowing::Holder> {
        let mut storage = value.place.clone()?;
        storage.fields.extend_from_slice(component);
        self.storage_holder(
            &storage,
            &value.borrowing.positions_at(component).cloned().collect(),
        )
    }

    pub(super) fn storage_holder(
        &self,
        storage: &crate::ir::Place,
        loaded: &BTreeSet<Position>,
    ) -> Option<crate::ir::borrowing::Holder> {
        if !self.loans.exact_address(storage) {
            return None;
        }
        let targets = self.loans.resolve(storage);
        if targets.is_empty()
            || targets.iter().any(|target| {
                matches!(&target.root, crate::ir::PlaceRoot::Incoming(incoming)
                    if incoming.route.iter().any(|step| matches!(step, crate::ir::incoming::Step::Component(crate::ir::borrowing::Component::Element))))
                    || target.fields.contains(&crate::ir::borrowing::Component::Element)
            })
            || self.physical(storage) != targets.iter().cloned().collect()
        {
            return None;
        }
        let positions = targets
            .iter()
            .map(|target| Self::storage_position(&target.root, target.fields.clone()))
            .collect::<BTreeSet<_>>();
        // Frozen bits cannot waive current storage. A finite choice may load
        // any one of these exact roles; this certifies only reflexive exercise,
        // not permission between different possible holders.
        if loaded
            .iter()
            .map(Position::storage_role)
            .cloned()
            .collect::<BTreeSet<_>>()
            != positions
        {
            return None;
        }
        Some(crate::ir::borrowing::Holder(positions))
    }

    pub(super) fn storage_position(
        root: &crate::ir::PlaceRoot,
        path: Vec<crate::ir::borrowing::Component>,
    ) -> Position {
        match root {
            crate::ir::PlaceRoot::Local(local) => Position::Local(*local, path),
            crate::ir::PlaceRoot::Incoming(incoming) => Position::Incoming(incoming.clone(), path),
            crate::ir::PlaceRoot::Temporary(span) => Position::Temporary(*span, path),
            crate::ir::PlaceRoot::Through { .. } => unreachable!("canonical descriptor storage"),
        }
    }

    pub(super) fn locate_storage(
        &mut self,
        root: &crate::ir::PlaceRoot,
        prefix: &[crate::ir::borrowing::Component],
        borrowing: &crate::ir::borrowing::Borrowing,
        weak: bool,
    ) -> crate::ir::borrowing::Borrowing {
        let mut located = borrowing.clone();
        for (path, _) in borrowing.families() {
            let mut destination = prefix.to_vec();
            destination.extend_from_slice(path);
            located.locate_family(path, [Self::storage_position(root, destination)]);
        }
        for (path, _) in borrowing.components() {
            let mut destination = prefix.to_vec();
            destination.extend_from_slice(path);
            let position = Self::storage_position(root, destination);
            let mut sources = borrowing
                .positions_at(path)
                .cloned()
                .collect::<BTreeSet<_>>();
            if weak && self.capabilities.values.contains_key(&position) {
                sources.insert(position.clone());
            }
            assert!(!sources.is_empty(), "stored descriptor source value");
            self.capabilities.copy(position.clone(), &sources);
            located.locate(path, [position]);
        }
        located
    }

    pub(super) fn freeze_address(&mut self, value: &mut crate::ir::Expr) {
        if let Some(crate::ir::Place {
            root:
                crate::ir::PlaceRoot::Through {
                    positions, holder, ..
                },
            ..
        }) = &mut value.place
        {
            let prepared = Position::Address(value.span);
            self.capabilities
                .copy(prepared.clone(), &positions.iter().cloned().collect());
            *positions = vec![prepared];
            // A frozen address does not prove an exact current descriptor holder.
            *holder = None;
        }
    }

    pub(super) fn freeze_value(
        &mut self,
        borrowing: &crate::ir::borrowing::Borrowing,
        span: crate::source::Span,
    ) -> crate::ir::borrowing::Borrowing {
        self.freeze_positions(borrowing, |path| Position::Expression(span, path))
    }

    pub(super) fn readonly_graph(
        &mut self,
        borrowing: &crate::ir::borrowing::Borrowing,
        span: crate::source::Span,
        source: &crate::ir::incoming::Incoming,
    ) -> crate::ir::borrowing::Borrowing {
        let mut readonly = self.freeze_positions(borrowing, |path| {
            Position::FamilyInput(span, source.clone(), path)
        });
        readonly.readonly_families();
        for position in readonly.positions() {
            let value = self
                .capabilities
                .values
                .get_mut(position)
                .expect("frozen descriptor");
            value.derived = Proof::no();
            self.capabilities.readonly.insert(position.clone());
        }
        readonly
    }

    pub(super) fn freeze_family_output(
        &mut self,
        borrowing: &crate::ir::borrowing::Borrowing,
        span: crate::source::Span,
        port: &Port,
    ) -> crate::ir::borrowing::Borrowing {
        self.freeze_positions(borrowing, |path| {
            Position::FamilyOutput(span, port.clone(), path)
        })
    }

    pub(super) fn freeze_exit(
        &mut self,
        borrowing: &crate::ir::borrowing::Borrowing,
        span: crate::source::Span,
    ) -> crate::ir::borrowing::Borrowing {
        self.freeze_positions(borrowing, |path| Position::Exit(span, path))
    }

    fn freeze_positions(
        &mut self,
        borrowing: &crate::ir::borrowing::Borrowing,
        position: impl Fn(Vec<crate::ir::borrowing::Component>) -> Position,
    ) -> crate::ir::borrowing::Borrowing {
        let mut located = borrowing.clone();
        for (path, _) in borrowing.families() {
            located.locate_family(path, [position(path.to_vec())]);
        }
        for (path, _) in borrowing.components() {
            let position = position(path.to_vec());
            let sources = borrowing
                .positions_at(path)
                .cloned()
                .collect::<BTreeSet<_>>();
            assert!(!sources.is_empty(), "acquired descriptor source value");
            self.capabilities.copy(position.clone(), &sources);
            located.locate(path, [position]);
        }
        located
    }

    pub(super) fn locate_constants(
        &mut self,
        borrowing: &mut crate::ir::borrowing::Borrowing,
        span: crate::source::Span,
    ) {
        let unlocated = borrowing
            .components()
            .filter(|(path, _)| borrowing.positions_at(path).next().is_none())
            .map(|(path, roots)| (path.to_vec(), roots.to_vec()))
            .collect::<Vec<_>>();
        for (path, roots) in unlocated {
            assert!(
                roots
                    .iter()
                    .all(|&root| self.loans.access(root) == Access::Shared),
                "exclusive descriptors require checked value transitions"
            );
            let position = Position::Expression(span, path.clone());
            self.capabilities.seed(
                position.clone(),
                Value {
                    loans: roots.iter().copied().collect(),
                    guards: self
                        .loans
                        .places(self.loans.storage_guards(roots.iter().copied()))
                        .into_iter()
                        .collect(),
                    supply: Supply::real(),
                    access: Access::Shared,
                    places: self.loans.places(roots).into_iter().collect(),
                    derived: Proof::no(),
                },
            );
            borrowing.locate(&path, [position]);
        }
    }
    pub(super) fn descriptor_guard_conflict(
        &self,
        accessed: &BTreeSet<Position>,
        held: &BTreeSet<Position>,
    ) -> bool {
        accessed.iter().any(|target| {
            held.iter()
                .any(|holder| !self.capabilities.storage_permitted(holder, target))
        })
    }

    pub(super) fn held_positions(&self) -> BTreeSet<Position> {
        let mut retained = self.retained_positions(
            self.active_values.iter().cloned().chain(
                self.incoming_contents
                    .values()
                    .flat_map(crate::ir::borrowing::Borrowing::positions)
                    .cloned(),
            ),
        );
        // Pure Shared schema paths need not be expanded. Their concrete
        // descendants remain held through prepared roots; filter out underlying
        // Ex roles, whose usable exposure is established by explicit schemas.
        retained.extend(
            self.retained_positions(self.actual_arguments().cloned())
                .into_iter()
                .filter(|position| self.capabilities.value(position).access == Access::Shared),
        );
        for (&local, state) in &self.states {
            if !state.may_own() {
                continue;
            }
            let cleanup;
            let contents = if self.live.contains(&local) {
                &state.borrowing
            } else {
                cleanup = self.cleanup_borrowing(&self.locals[local].ty, &state.borrowing);
                &cleanup
            };
            retained.extend(self.retained_positions(contents.positions().cloned()));
        }
        for temporary in self.temporary_contents.values() {
            // A completed scalar call may leave its owning receiver pending
            // cleanup, without any further use of its plain borrow descriptors.
            let contents = self.cleanup_borrowing(&temporary.ty, &temporary.borrowing);
            retained.extend(self.retained_positions(contents.positions().cloned()));
        }
        retained
    }

    pub(super) fn retained_positions(
        &self,
        positions: impl IntoIterator<Item = Position>,
    ) -> BTreeSet<Position> {
        let mut pending = positions.into_iter().collect::<Vec<_>>();
        let mut retained = BTreeSet::new();
        while let Some(position) = pending.pop() {
            if !retained.insert(position.clone()) {
                continue;
            }
            for place in &self.capabilities.value(&position).places {
                let contents = match &place.root {
                    crate::ir::PlaceRoot::Local(local) => {
                        self.states.get(local).map(|state| &state.borrowing)
                    }
                    crate::ir::PlaceRoot::Incoming(incoming) => {
                        self.incoming_contents.get(incoming)
                    }
                    crate::ir::PlaceRoot::Temporary(owner) => self
                        .temporary_contents
                        .get(owner)
                        .map(|state| &state.borrowing),
                    crate::ir::PlaceRoot::Through { .. } => {
                        unreachable!("frozen canonical data region")
                    }
                };
                if let Some(contents) = contents {
                    pending.extend(contents.subtree(&place.fields).positions().cloned());
                }
            }
        }
        retained
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::check::authority::proof::Fact;
    use crate::{
        ir::{PlaceRoot, borrowing::Component, capabilities::Capabilities, incoming::Incoming},
        source::Span,
    };
    fn local(n: usize) -> Position {
        Position::Local(n, vec![])
    }
    fn place(n: usize) -> Place {
        Place {
            root: PlaceRoot::Local(n),
            fields: vec![],
        }
    }
    fn value(places: BTreeSet<Place>) -> Value {
        Value {
            loans: Default::default(),
            guards: Default::default(),
            supply: Supply::real(),
            access: Access::Exclusive,
            places,
            derived: Proof::yes(),
        }
    }
    #[test]
    fn frontier_exclusions_survive_transport_without_granting_authority() {
        let parent = local(0);
        let frontier = local(1);
        let descendant = local(2);
        let mut frame = Frame::default();
        frame.seed(parent.clone(), value([place(10)].into()));
        let mut shared = value([place(20)].into());
        shared.access = Access::Shared;
        frame.seed(frontier.clone(), shared.clone());
        shared.places = [place(10)].into();
        frame.seed(descendant.clone(), shared);
        let mut joined = Frame::join(&[frame.clone(), frame], |index, position| {
            (index == 0 && *position == frontier) || (index == 1 && *position == parent)
        });
        assert!(!joined.coexist(&[parent.clone()].into(), &[frontier.clone()].into()));
        assert_eq!(joined.permission(&descendant, &parent), Proof::no());
        let frozen = local(3);
        joined.copy(frozen.clone(), &[frontier.clone()].into());
        assert!(!joined.coexist(&[parent.clone()].into(), &[frozen.clone()].into()));
        let reused = local(5);
        joined.copy(reused.clone(), &[parent.clone()].into());
        joined.copy(reused.clone(), &[frozen.clone()].into());
        assert!(joined.coexist(&[reused.clone()].into(), &[reused].into()));
        joined.seed(frontier.clone(), value([place(20)].into()));
        assert!(joined.coexist(&[parent.clone()].into(), &[frontier].into()));
        assert!(!joined.coexist(&[parent.clone()].into(), &[frozen].into()));
        let ghost = local(4);
        let mut lifetime = value([place(10)].into());
        lifetime.supply = Supply::lifetime();
        joined.seed(ghost.clone(), lifetime);
        assert!(joined.coexist(&[parent].into(), &[ghost].into()));
    }

    #[test]
    fn storage_availability_preserves_worlds_without_granting_access() {
        let holder = local(0);
        let target = local(1);
        let mut left = Frame::default();
        left.seed(holder.clone(), value([place(10)].into()));
        left.seed(target.clone(), value([place(20)].into()));
        let mut right = left.clone();
        right.add_guard(&holder, &[place(20)].into());

        let joined = Frame::join(&[left.clone(), right.clone()], |index, position| {
            index == 1 && *position == target
        });
        assert!(joined.storage_permitted(&holder, &target));
        let copied = local(2);
        let target_copy = local(3);
        let mut copied_frame = joined.clone();
        copied_frame.copy(copied.clone(), &[holder.clone()].into());
        copied_frame.copy(target_copy.clone(), &[target.clone()].into());
        assert!(copied_frame.storage_permitted(&copied, &target_copy));
        copied_frame.add_guard(&copied, &[place(20)].into());
        assert!(!copied_frame.storage_permitted(&copied, &target_copy));
        assert!(copied_frame.storage_permitted(&holder, &target_copy));

        let coexistent = Frame::join(&[left, right], |_, _| false);
        assert_eq!(coexistent.permission(&holder, &target), Proof::yes());
        assert!(!coexistent.storage_permitted(&holder, &target));

        // Missing DATA is not absence and must not shed a storage guard.
        let mut missing = value([place(10)].into());
        missing.supply = Supply::lifetime();
        missing.guards.insert(place(20));
        let mut frame = Frame::default();
        frame.seed(holder.clone(), missing);
        frame.seed(target.clone(), value([place(20)].into()));
        frame.copy(copied.clone(), &[holder.clone()].into());
        assert!(!frame.storage_permitted(&copied, &target));
        let frame = Frame::join(&[frame.clone(), frame], |_, _| false);
        assert!(!frame.storage_permitted(&copied, &target));

        // Reused destinations cannot contribute the old diagonal.
        let mut frame = Frame::default();
        let mut guarded = value([place(10)].into());
        guarded.guards.insert(place(20));
        frame.seed(holder.clone(), guarded);
        frame.seed(target.clone(), value([place(20)].into()));
        frame.seed(copied.clone(), value([place(10)].into()));
        frame.copy(copied.clone(), &[holder.clone(), target].into());
        assert!(!frame.storage_permitted(&copied, &copied));

        // Even one descriptor can have different guards and targets by world.
        let mut first = Frame::default();
        first.seed(holder.clone(), value([place(20)].into()));
        let mut second = Frame::default();
        let mut guarded = value([place(10)].into());
        guarded.guards.insert(place(20));
        second.seed(holder.clone(), guarded);
        let mut joined = Frame::join(&[first, second], |_, _| false);
        assert!(joined.storage_permitted(&holder, &holder));
        joined.copy(copied.clone(), &[holder].into());
        assert!(joined.storage_permitted(&copied, &copied));
        joined.add_guard(&copied, &[place(20)].into());
        assert!(!joined.storage_permitted(&copied, &copied));
    }

    #[test]
    fn selected_address_holders_expire_on_source_writes_or_transaction_end() {
        let span = Span {
            source: 0,
            start: 1,
            end: 2,
        };
        let source = local(0);
        let original = value(BTreeSet::from([place(100), place(101)]));
        let mut frame = Frame::default();
        frame.seed(source.clone(), original.clone());
        let selected = frame.select_address(span, &source, &place(100));
        assert_eq!(frame.storage_role(&selected), &source);
        assert_eq!(frame.value(&selected).supply, frame.value(&source).supply);
        assert_eq!(
            frame.permission(&source, &selected),
            Proof::no(),
            "holder identity is not a peer permission"
        );

        let mut finished = frame.clone();
        let nested = finished.select_address(span, &selected, &place(100));
        finished.finish_selection(&nested);
        assert_eq!(finished.storage_role(&selected), &source);
        assert_eq!(finished.storage_role(&nested), &nested);
        finished.finish_selection(&selected);
        assert_eq!(finished.storage_role(&selected), &selected);
        let mut written = frame.clone();
        // Equal metadata does not identify the same current runtime value.
        written.seed(source.clone(), original.clone());
        assert_eq!(written.storage_role(&selected), &selected);
        let joined = Frame::join(&[frame.clone(), written], |_, _| false);
        assert_eq!(joined.storage_role(&selected), &selected);
        frame.invoke(vec![Outgoing {
            position: source.clone(),
            transport: Proof::no(),
            preserved: BTreeSet::new(),
            role: None,
            value: original,
            sources: BTreeSet::from([source.clone()]),
        }]);
        assert_eq!(frame.storage_role(&selected), &selected);

        let mut ghost = Frame::default();
        let mut absent_data = value(BTreeSet::from([place(100), place(101)]));
        absent_data.supply = Supply::lifetime();
        ghost.seed(source.clone(), absent_data);
        let selected = ghost.select_address(span, &source, &place(100));
        assert_eq!(ghost.value(&selected).supply.when_present(), &Proof::no());
        assert!(ghost.value(&selected).places.is_empty());
    }

    #[test]
    fn data_guarantees_survive_relocation_but_require_all_alternatives() {
        let parent = local(0);
        let mut real = Frame::default();
        real.seed(parent.clone(), value(BTreeSet::from([place(100)])));
        let mut lifetime = real.clone();
        let mut ghost = value(BTreeSet::new());
        ghost.supply = Supply::lifetime();
        lifetime.seed(parent.clone(), ghost);
        let mut unverified = Frame::default();
        let port = Port::Result(vec![]);
        let mut pending = value(BTreeSet::from([place(100)]));
        pending.supply = Supply::real().called(
            &Proof::fact(Fact::Data(0, port.clone())),
            &Proof::fact(Fact::DataWhenPresent(0, port.clone())),
            &Proof::yes(),
        );
        pending.derived = Proof::fact(Fact::Derived(0, port));
        unverified.seed(parent.clone(), pending);
        for paths in [
            vec![real.clone(), lifetime.clone()],
            vec![lifetime.clone(), real.clone()],
            vec![real.clone(), Frame::default()],
            vec![lifetime, unverified, real.clone()],
        ] {
            let mut joined = Frame::join(&paths, |_, _| false);
            assert!(joined.value(&parent).supply.possible);
            assert_eq!(joined.value(&parent).supply.guarantee(), &Proof::no());
            assert_eq!(joined.value(&parent).supply.when_present(), &Proof::no());
            assert_eq!(joined.value(&parent).derived, Proof::no());
            assert!(joined.value(&parent).places.contains(&place(100)));
            let moved = local(1);
            joined.copy(moved.clone(), &BTreeSet::from([parent.clone()]));
            assert_eq!(joined.value(&moved).supply.guarantee(), &Proof::no());
            let child = local(2);
            joined.borrow(
                child.clone(),
                BTreeSet::new(),
                BTreeSet::new(),
                Access::Exclusive,
                BTreeSet::from([place(100)]),
                &BTreeSet::from([moved]),
            );
            assert_eq!(joined.value(&child).supply.guarantee(), &Proof::no());
        }
        let guaranteed = Frame::join(&[real.clone(), real], |_, _| false);
        assert_eq!(guaranteed.value(&parent).supply.guarantee(), &Proof::yes());
    }

    #[test]
    fn correlated_absence_survives_relocation_without_claiming_disjoint_parents() {
        let left = Position::Local(0, vec![Component::Variant(1)]);
        let right = Position::Local(1, vec![Component::Variant(1)]);
        let mut a = Frame::default();
        a.seed(left.clone(), value(BTreeSet::from([place(100)])));
        let mut inactive = value(BTreeSet::new());
        inactive.supply = Supply::absent();
        a.seed_inactive(right.clone(), inactive.clone());
        let mut b = Frame::default();
        b.seed_inactive(left.clone(), inactive);
        b.seed(right.clone(), value(BTreeSet::from([place(100)])));
        // Same enum labels in DIFFERENT owners prove no structural conflict.
        assert!(!left.incompatible(&right));
        let absent =
            |index: usize, p: &Position| (index == 0 && p == &right) || (index == 1 && p == &left);
        let mut joined = Frame::join(&[a.clone(), b.clone()], absent);
        assert_eq!(joined.permission(&left, &right), Proof::yes());
        assert_eq!(joined.permission(&right, &left), Proof::yes());
        assert_eq!(joined.value(&left).derived, Proof::yes());
        assert_eq!(joined.value(&right).derived, Proof::yes());
        assert_eq!(joined.value(&left).supply.guarantee(), &Proof::no());
        // Relocated initialized roles keep the proved implication, not guessed
        // tags or physical disjointness of their overlapping parent sets.
        joined.copy(local(2), &BTreeSet::from([left.clone()]));
        joined.copy(local(3), &BTreeSet::from([right.clone()]));
        assert_eq!(joined.permission(&local(2), &local(3)), Proof::yes());
        assert_eq!(joined.permission(&local(3), &local(2)), Proof::yes());
        let mut overlapping = Frame::default();
        overlapping.seed(left.clone(), value(BTreeSet::from([place(100)])));
        overlapping.seed(right.clone(), value(BTreeSet::from([place(100)])));
        let mixed = Frame::join(&[a, b, overlapping], absent);
        assert_eq!(mixed.permission(&left, &right), Proof::no());
        assert_eq!(mixed.permission(&right, &left), Proof::no());
        assert_eq!(
            Frame::join(&[joined.clone(), joined.clone()], |_, _| false),
            joined
        );
    }

    #[test]
    fn verified_inactive_roles_do_not_discharge_missing_frozen_roles() {
        let current = local(0);
        let frozen = Position::Expression(
            Span {
                source: 0,
                start: 10,
                end: 11,
            },
            vec![],
        );
        let mut real = Frame::default();
        real.seed(current.clone(), value(BTreeSet::from([place(100)])));
        real.copy(frozen.clone(), &BTreeSet::from([current.clone()]));
        let joined = Frame::join(&[real, Frame::default()], |index, position| {
            index == 1 && position == &current
        });
        assert!(joined.value(&current).supply.possible);
        assert_eq!(joined.value(&current).supply.guarantee(), &Proof::no());
        assert_eq!(joined.value(&current).supply.when_present(), &Proof::yes());
        assert_eq!(joined.value(&frozen).supply.when_present(), &Proof::no());
        let mut lifetime = joined.clone();
        let mut missing = value(BTreeSet::new());
        missing.supply = Supply::lifetime();
        lifetime.seed(current.clone(), missing);
        let mixed = Frame::join(&[joined, lifetime], |_, _| false);
        assert!(mixed.value(&current).supply.possible);
        assert_eq!(mixed.value(&current).supply.when_present(), &Proof::no());
    }

    #[test]
    fn ambiguous_call_writes_conjoin_data_without_inventing_peer_authority() {
        let mut frame = Frame::default();
        let source = local(0);
        let target = local(1);
        frame.seed(source.clone(), value(BTreeSet::from([place(100)])));
        let a = Port::Slot(Incoming::new(0, vec![]));
        let b = Port::Slot(Incoming::new(1, vec![]));
        let outgoing = [a.clone(), b.clone()]
            .into_iter()
            .map(|port| {
                let mut v = value(BTreeSet::from([place(100)]));
                v.supply = v.supply.called(
                    &Proof::fact(Fact::Data(0, port.clone())),
                    &Proof::fact(Fact::DataWhenPresent(0, port.clone())),
                    &Proof::yes(),
                );
                Outgoing {
                    position: target.clone(),
                    transport: Proof::fact(Fact::Derived(0, port.clone())),
                    preserved: BTreeSet::new(),
                    role: Some(port.into()),
                    value: v,
                    sources: BTreeSet::from([source.clone()]),
                }
            })
            .collect();
        frame.invoke(outgoing);
        let mut published = [Capabilities::default()];
        assert!(!frame.value(&target).supply.guarantee().evaluate(&published));
        published[0].data.insert(a);
        assert!(!frame.value(&target).supply.guarantee().evaluate(&published));
        published[0].data.insert(b);
        assert!(frame.value(&target).supply.guarantee().evaluate(&published));
        assert!(!frame.permission(&source, &target).evaluate(&published));
    }

    #[test]
    fn relocation_preserves_suspension_without_granting_simultaneous_data() {
        let mut frame = Frame::default();
        let parent = local(0);
        let child = local(1);
        let moved_parent = Position::Local(2, vec![Component::Field(0)]);
        let moved_child = Position::Local(2, vec![Component::Field(1)]);
        frame.seed(parent.clone(), value(BTreeSet::from([place(100)])));
        frame.borrow(
            child.clone(),
            BTreeSet::new(),
            BTreeSet::new(),
            Access::Exclusive,
            BTreeSet::from([place(100)]),
            &BTreeSet::from([parent.clone()]),
        );
        frame.copy(moved_parent.clone(), &BTreeSet::from([parent]));
        frame.copy(moved_child.clone(), &BTreeSet::from([child]));
        assert_eq!(frame.permission(&moved_parent, &moved_child), Proof::yes());
        assert_eq!(frame.permission(&moved_child, &moved_parent), Proof::no());
        for access in [Access::Shared, Access::Exclusive] {
            assert_eq!(
                frame.simultaneous(&[
                    (access, BTreeSet::from([moved_parent.clone()])),
                    (access, BTreeSet::from([moved_child.clone()]))
                ]),
                Proof::no()
            );
        }
        let other = local(3);
        frame.seed(other.clone(), value(BTreeSet::from([place(101)])));
        assert_eq!(
            frame.simultaneous(&[
                (Access::Exclusive, BTreeSet::from([moved_child])),
                (Access::Exclusive, BTreeSet::from([other]))
            ]),
            Proof::yes()
        );
    }

    #[test]
    fn whole_transport_keeps_peers_without_duplicating_or_refreshing_authority() {
        for (fresh, duplicate, transport, merged_fresh) in [
            (false, false, true, false),
            (true, false, true, false),
            (false, true, true, false),
            (false, false, false, false),
            (false, false, true, true),
        ] {
            let mut frame = Frame::default();
            let sources = [local(0), local(1)];
            // A checked result can establish peers even when physical source
            // summaries enclose the same owner. The next call must use Q.
            frame.invoke(
                sources
                    .iter()
                    .enumerate()
                    .map(|(index, position)| Outgoing {
                        position: position.clone(),
                        transport: Proof::yes(),
                        preserved: BTreeSet::new(),
                        role: Some(Port::Result(vec![Component::Field(index)]).into()),
                        value: value(BTreeSet::from([place(100)])),
                        sources: BTreeSet::new(),
                    })
                    .collect(),
            );
            let destinations = [local(2), local(3)];
            let mut outputs: Vec<Outgoing> = destinations
                .iter()
                .enumerate()
                .map(|(index, position)| {
                    let source = sources[if duplicate { 0 } else { index }].clone();
                    Outgoing {
                        position: position.clone(),
                        transport: if transport { Proof::yes() } else { Proof::no() },
                        preserved: if fresh && index == 0 {
                            BTreeSet::new()
                        } else {
                            BTreeSet::from([source.clone()])
                        },
                        role: Some(Port::Slot(Incoming::new(index, vec![])).into()),
                        value: frame.value(&source).clone(),
                        sources: BTreeSet::from([source]),
                    }
                })
                .collect();
            if merged_fresh {
                outputs.push(Outgoing {
                    position: destinations[0].clone(),
                    transport: Proof::yes(),
                    preserved: BTreeSet::new(),
                    role: Some(Port::Slot(Incoming::new(0, vec![])).into()),
                    value: frame.value(&sources[0]).clone(),
                    sources: BTreeSet::from([sources[0].clone()]),
                });
            }
            frame.invoke(outputs);
            let expected = if !fresh && !duplicate && transport && !merged_fresh {
                Proof::yes()
            } else {
                Proof::no()
            };
            assert_eq!(
                frame.permission(&destinations[0], &destinations[1]),
                expected
            );
            assert_eq!(
                frame.permission(&destinations[1], &destinations[0]),
                expected
            );
        }
    }

    #[test]
    fn overlapping_weak_effects_preserve_every_candidate() {
        let mut frame = Frame::default();
        let a = local(0);
        let b = local(1);
        let current = Position::Local(2, vec![Component::Field(0)]);
        frame.seed(a.clone(), value(BTreeSet::from([place(100)])));
        frame.seed(b.clone(), value(BTreeSet::from([place(101)])));
        let outgoing = [a.clone(), b.clone()]
            .into_iter()
            .map(|source| {
                let mut contents = frame.value(&source).clone();
                contents.access = Access::Shared;
                Outgoing {
                    position: current.clone(),
                    transport: Proof::no(),
                    preserved: BTreeSet::new(),
                    role: None,
                    value: contents,
                    sources: BTreeSet::from([source]),
                }
            })
            .collect();
        frame.invoke(outgoing);
        assert_eq!(
            frame.value(&current).places,
            BTreeSet::from([place(100), place(101)])
        );
        assert_eq!(frame.permission(&current, &a), Proof::no());
        assert_eq!(frame.permission(&current, &b), Proof::no());
    }

    #[test]
    fn repeated_call_peers_do_not_retarget_previous_results() {
        let mut frame = Frame::default();
        let call = Position::Expression(
            Span {
                source: 0,
                start: 40,
                end: 60,
            },
            vec![],
        );
        let p = local(0);
        let old_result = local(1);
        let incoming_a = local(2);
        let scalar = local(3);
        let rep = local(4);
        let incoming_b = local(5);
        let a = place(100);
        let b = place(101);
        let scalar_place = place(102);
        frame.seed(incoming_a.clone(), value(BTreeSet::from([a.clone()])));
        frame.seed(
            scalar.clone(),
            value(BTreeSet::from([scalar_place.clone()])),
        );
        let slot = Port::Slot(Incoming::new(0, vec![]));
        let result = Port::Result(vec![]);
        let mut published = [Capabilities::default()];
        published[0].derived.extend([slot.clone(), result.clone()]);
        frame.invoke(vec![
            Outgoing {
                position: p.clone(),
                transport: Proof::fact(Fact::Derived(0, slot.clone())),
                preserved: BTreeSet::new(),
                role: Some(slot.clone().into()),
                value: value(BTreeSet::from([a.clone(), scalar_place.clone()])),
                sources: BTreeSet::from([incoming_a.clone(), scalar.clone()]),
            },
            Outgoing {
                position: call.clone(),
                transport: Proof::fact(Fact::Derived(0, result.clone())),
                preserved: BTreeSet::new(),
                role: Some(result.clone().into()),
                value: value(BTreeSet::from([a.clone()])),
                sources: BTreeSet::from([incoming_a.clone()]),
            },
        ]);
        frame.copy(old_result.clone(), &BTreeSet::from([call.clone()]));
        assert!(frame.permission(&p, &old_result).evaluate(&published));
        // A usable result does not promise the unknown slot remains usable.
        assert!(!frame.permission(&old_result, &p).evaluate(&published));
        frame.forget_expression(Span {
            source: 0,
            start: 40,
            end: 60,
        });
        let mut left = a.clone();
        left.fields.push(Component::Field(0));
        frame.borrow(
            rep.clone(),
            BTreeSet::new(),
            BTreeSet::new(),
            Access::Exclusive,
            BTreeSet::from([left.clone()]),
            &BTreeSet::from([old_result.clone()]),
        );
        frame.seed(incoming_b.clone(), value(BTreeSet::from([b.clone()])));
        frame.invoke(vec![
            Outgoing {
                position: p.clone(),
                transport: Proof::fact(Fact::Derived(0, slot.clone())),
                preserved: BTreeSet::new(),
                role: Some(slot.clone().into()),
                value: value(BTreeSet::from([a, scalar_place, left, b.clone()])),
                sources: BTreeSet::from([p.clone(), rep, incoming_b.clone()]),
            },
            Outgoing {
                position: call.clone(),
                transport: Proof::fact(Fact::Derived(0, result.clone())),
                preserved: BTreeSet::new(),
                role: Some(result.into()),
                value: value(BTreeSet::from([b])),
                sources: BTreeSet::from([incoming_b]),
            },
        ]);
        assert!(
            !frame.permission(&p, &old_result).evaluate(&published),
            "new p is a child of old result, not its TT peer"
        );
        assert!(!frame.permission(&old_result, &p).evaluate(&published));
        assert!(frame.permission(&p, &call).evaluate(&published));
        assert!(!frame.permission(&call, &p).evaluate(&published));
    }
}
