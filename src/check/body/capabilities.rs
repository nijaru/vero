mod current;
mod footprint;
mod identity;
pub(super) use footprint::{Address, Opaque};
mod invocation;
mod populations;
mod referents;
mod supply;
pub(super) use referents::{Referent, ReferentWrite};
pub(super) use supply::Supply;

use crate::check::{authority::proof::Proof, validity::Validity};
use crate::ir::{
    Place,
    capabilities::{Port, Position},
    loans::Access,
};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Value {
    // Unknown lifetime-only evidence cannot supply DATA or lineage.
    pub supply: Supply,
    pub access: Access,
    pub places: BTreeSet<Place>,
    pub address: Address,
    pub opaque: Opaque,
    // Actual descriptor roots locate validity guards independently of Q lineage.
    pub loans: BTreeSet<crate::ir::loans::LoanId>,
    // Retained ancestry is a current-value snapshot, not issuance-site history.
    pub validity: Validity,
    // Qualified incoming lineage whenever this role physically exists.
    pub derived: Proof,
}

impl Value {
    pub(super) fn incoming(
        source: crate::ir::incoming::Incoming,
        access: Access,
        loan: crate::ir::loans::LoanId,
        derived: Proof,
    ) -> Self {
        Self {
            supply: Supply::real(),
            access,
            places: [Place {
                root: crate::ir::PlaceRoot::Incoming(source.clone()),
                fields: vec![],
            }]
            .into(),
            address: Address::Exact,
            opaque: Opaque::None,
            loans: [loan].into(),
            validity: Validity::target(crate::ir::loans::Target::Incoming(source)),
            derived,
        }
    }
}

// Positions describe current values, not issuance sites. Relocation copies a
// value's relationships; replacement changes only the destination's value.
// Conditional permissions contain finite published-guarantee requirements.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Frame {
    values: current::Current,
    // Usable exposure is independent of the underlying loan access class.
    // A readonly view still retains an exclusive child's original suspension.
    readonly: BTreeSet<Position>,
    // Each implication is conditioned on BOTH current roles existing.
    permissions: BTreeMap<(Position, Position), Proof>,
    // Universal compatibility of distinct occurrences across populations. This
    // never grants ordinary Q(p,p), an exact member slot, or another owner.
    populations: BTreeMap<(Position, Position), Proof>,
    // Verified alternatives, not permission or an inference from missing DATA.
    exclusions: BTreeSet<(Position, Position)>,
    // Conditional absence of a guard conflict, independent of access Q.
    storage: BTreeSet<(Position, Position)>,
    referents: BTreeMap<Position, Referent>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum BoundaryRole {
    Declared {
        port: Port,
        joint: Option<crate::ir::origins::Origin>,
    },
    WholeFamily {
        port: Port,
        parameter: crate::ir::parameters::TypeParameter,
        suppliers: BTreeMap<crate::ir::incoming::Incoming, BTreeSet<Position>>,
    },
    // Continuing storage reached through an opaque incoming family. This is
    // holder eligibility for the same public result minimum, not a DATA port.
    Reachable(crate::ir::incoming::Incoming),
    // Every retained old alternative can hold the captured input context.
    // This certifies only holding this value while acquiring a result.
    ResultContext,
}

impl From<Port> for BoundaryRole {
    fn from(port: Port) -> Self {
        Self::Declared { port, joint: None }
    }
}

impl BoundaryRole {
    fn finite(&self) -> bool {
        match self {
            Self::Declared { port, .. } | Self::WholeFamily { port, .. } => port.finite(),
            Self::Reachable(source) => Port::Slot(source.clone()).finite(),
            Self::ResultContext => false,
        }
    }
    fn population(&self) -> bool {
        self.result() || matches!(self, Self::Declared { joint: Some(_), .. })
    }
    fn joint_with(&self, other: &Self) -> bool {
        matches!((self, other),
            (Self::Declared { joint: Some(a), .. }, Self::Declared { joint: Some(b), .. })
            if a == b)
    }

    fn result(&self) -> bool {
        matches!(
            self,
            Self::Declared {
                port: Port::Result(_),
                ..
            } | Self::WholeFamily {
                port: Port::Result(_),
                ..
            }
        )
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

struct WriteCondition<'a> {
    selector: &'a Position,
    selected: &'a dyn Fn(&Value) -> bool,
}

impl Frame {
    pub fn forget_expression(&mut self, span: crate::source::Span) {
        let removed = self
            .values
            .keys()
            .chain(self.values.discriminant_positions())
            .filter(|position| {
                let position = match *position {
                    Position::Discriminant(owner) => owner.as_ref(),
                    position => position,
                };
                matches!(position, Position::Expression(owner, _) | Position::Exchange(owner, _, _) | Position::Adjustment(owner, _) | Position::RelayReceiver(owner, _) | Position::Loaded(owner, _) | Position::Lifetime(owner, _, _) | Position::FamilyInput(owner, _, _) | Position::FamilyOutput(owner, _, _) if *owner == span) || matches!(position, Position::Effect(site, _, _) if site.span() == span)
            })
            .cloned()
            .collect::<BTreeSet<_>>();
        self.forget(&removed);
    }

    pub fn forget(&mut self, removed: &BTreeSet<Position>) {
        self.values.forget(removed);
        self.readonly.retain(|position| !removed.contains(position));
        self.populations
            .retain(|(a, b), _| !removed.contains(a) && !removed.contains(b));
        self.referents
            .retain(|position, _| !removed.contains(position));
        self.storage
            .retain(|(held, target)| !removed.contains(held) && !removed.contains(target));
        self.exclusions
            .retain(|(left, right)| !removed.contains(left) && !removed.contains(right));
        self.permissions
            .retain(|(held, exercised), _| !removed.contains(held) && !removed.contains(exercised));
        self.values.invalidate_roles(removed);
    }

    pub fn retain_current(
        &mut self,
        mut roots: BTreeSet<Position>,
        canonical: impl Fn(&Place) -> Vec<Position>,
    ) {
        let mut pending: Vec<_> = roots
            .iter()
            .filter(|position| !matches!(position, Position::Initialization(_)))
            .cloned()
            .collect();
        while let Some(position) = pending.pop() {
            if matches!(position, Position::Discriminant(_)) {
                continue;
            }
            let mut dependencies = self
                .referents
                .get(&position)
                .into_iter()
                .flat_map(|view| view.descriptors.values().flatten())
                .chain(self.storage_roles(&position))
                .chain(self.values.role_sources(&position).into_iter().flatten())
                .cloned()
                .collect::<Vec<_>>();
            let value = self.value(&position);
            if !value.supply.is_absent() {
                // A pointer can retain canonical storage after its lexical
                // owner was moved. Keep even that storage's absent schema
                // roles; identity and cached referent observations need not
                // mention them. Guards alone do not load ancestor contents.
                dependencies.extend(value.places.iter().flat_map(&canonical));
            }
            for dependency in dependencies {
                if roots.insert(dependency.clone()) {
                    pending.push(dependency);
                }
            }
        }
        let removed = self
            .values
            .coordinates()
            .filter(|position| !roots.contains(position))
            .collect();
        self.forget(&removed);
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
        self.values.observe_roles(&address, &[source]);
    }

    pub fn finish_selection(&mut self, view: &Position) {
        self.values.clear_roles(view);
    }

    pub fn append_succeeded(&self, position: &Position) -> Option<bool> {
        let tag = self.values.exact_discriminant(position)?;
        Some(tag == crate::ir::Tag::Ok.number())
    }

    pub fn set_discriminant(&mut self, position: Position, tag: usize) {
        self.values.set_discriminant(position, tag);
    }

    pub fn copy_discriminant(&mut self, position: Position, source: &Position) -> bool {
        self.values.copy_discriminant(position, source)
    }

    pub fn select_discriminant(&mut self, position: &Position, tag: usize) {
        // Written impossible arms still check. Do not manufacture a proof
        // from an empty frame in such an arm.
        self.restrict_discriminant(position, tag);
    }

    pub fn restrict_discriminant(&mut self, position: &Position, tag: usize) -> bool {
        self.values
            .restrict_discriminant(position, |actual| actual == tag)
    }

    pub fn initialization(&self, local: usize) -> super::Initialization {
        self.values.initialization(local)
    }

    pub fn set_initialized(&mut self, local: usize, initialized: bool) {
        self.values.set_initialized(local, initialized);
    }

    pub fn initialization_nodes(&self) -> impl Iterator<Item = (&Place, super::Initialization)> {
        self.values.initialization_nodes()
    }

    pub fn may_own_place(&self, place: &Place) -> bool {
        self.owner_initialization_nodes(&place.root)
            .filter(|(node, _)| place.fields.starts_with(&node.fields))
            .all(|(_, state)| state.may_be_initialized())
    }

    pub fn owner_initialization_nodes(
        &self,
        root: &crate::ir::PlaceRoot,
    ) -> impl Iterator<Item = (&Place, super::Initialization)> {
        self.values.owner_initialization_nodes(root)
    }

    pub fn node_initialization(&self, place: &Place) -> super::Initialization {
        self.values.node_initialization(place)
    }

    pub fn set_initialized_nodes(
        &mut self,
        places: impl IntoIterator<Item = Place>,
        initialized: bool,
    ) {
        self.values.set_initialized_nodes(places, initialized);
    }

    pub fn restrict_node_initialized(&mut self, place: &Place, initialized: bool) -> bool {
        self.values.restrict_node_initialized(place, initialized)
    }

    pub fn get(&self, position: &Position) -> Option<&Value> {
        self.values.get(position)
    }

    pub fn value(&self, position: &Position) -> &Value {
        self.get(position).expect("current descriptor value")
    }

    pub fn prepare_reference(
        &mut self,
        position: Position,
        sources: &BTreeSet<Position>,
        access: Access,
    ) {
        self.copy(position.clone(), sources);
        self.values
            .transform(&position, |value| value.access = access);
    }

    pub fn qualify(&mut self, position: &Position, supply: Supply, derived: Proof) {
        self.values.transform(position, |value| {
            value.supply = supply.clone();
            value.derived = derived.clone();
        });
    }

    pub fn mark_readonly(&mut self, position: &Position) {
        self.values
            .transform(position, |value| value.derived = Proof::no());
        self.readonly.insert(position.clone());
    }

    pub fn forget_member(&mut self, scope: &crate::ir::capabilities::MemberScope) {
        let private = self
            .values
            .keys()
            .chain(self.values.discriminant_positions())
            .filter(|position| position.within(scope))
            .cloned()
            .collect();
        self.forget(&private);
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
        } else if self.exclusions.contains(&(held.clone(), exercised.clone())) {
            Proof::yes()
        } else {
            self.permissions
                .get(&(held.clone(), exercised.clone()))
                .cloned()
                .unwrap_or_default()
        }
    }

    pub fn storage_permitted(&self, held: &Position, target: &Position) -> bool {
        held.incompatible(target)
            || (held != target && self.exclusions.contains(&(held.clone(), target.clone())))
            || self.storage.contains(&(held.clone(), target.clone()))
            || !self.value(held).validity.guards.iter().any(|guard| {
                self.value(target)
                    .places
                    .iter()
                    .any(|place| guard.overlaps(place))
            })
            || self.values.conjunction(held, target, |held, target| {
                if held
                    .validity
                    .guards
                    .iter()
                    .any(|guard| target.places.iter().any(|place| guard.overlaps(place)))
                {
                    Proof::no()
                } else {
                    Proof::yes()
                }
            }) == Proof::yes()
    }

    pub(super) fn invalidate_storage_refinements(&mut self, changed: &BTreeSet<Position>) {
        self.exclusions
            .retain(|(left, right)| !changed.contains(left) && !changed.contains(right));
        self.values.invalidate_roles(changed);
        // These refinements describe current addresses. Population compatibility
        // belongs to retained values; replacing a value revokes it separately.
        // Forgetting a tag must not erase a newly transported member envelope.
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

    fn revoke_guard_permissions(&mut self, position: &Position, validity: &Validity) {
        let values = &self.values;
        self.storage.retain(|(held, target)| {
            held != position
                || !validity.guards.iter().any(|guard| {
                    values
                        .get(target)
                        .expect("current guard target")
                        .places
                        .iter()
                        .any(|place| guard.overlaps(place))
                })
        });
    }

    pub fn add_guard(&mut self, position: &Position, validity: &Validity) {
        self.revoke_guard_permissions(position, validity);
        self.values.transform(position, |value| {
            value.validity.merge(validity);
        });
    }

    pub fn guard_region(&mut self, position: &Position, region: &Place) {
        let parents = match &region.root {
            crate::ir::PlaceRoot::Through { positions, .. } => {
                positions.iter().cloned().collect::<BTreeSet<_>>()
            }
            _ => BTreeSet::new(),
        };
        let mut validity = if parents.is_empty() {
            Validity::target(crate::ir::loans::Target::Storage(region.clone()))
        } else {
            self.validity(&parents)
        };
        validity.retain_storage(self.physical(region));
        // The new slot guard is inside the selected referent region. Current
        // joint-access evidence can separate it from a peer even when Element
        // footprints share a backing owner. Keep all pre-existing guard checks:
        // peer Q about data never waives an inherited storage dependency.
        let available = self
            .values
            .keys()
            .filter(|target| {
                !parents.is_empty()
                    && self.storage_permitted(position, target)
                    && parents.iter().all(|parent| {
                        self.storage_permitted(parent, target)
                            && (self
                                .permission(parent, target)
                                .and(&self.permission(target, parent))
                                == Proof::yes()
                                || self.separation_between(parent, target) == Proof::yes())
                    })
            })
            .cloned()
            .collect::<Vec<_>>();
        if let [parent] = parents.iter().collect::<Vec<_>>().as_slice() {
            self.revoke_guard_permissions(position, &validity);
            let projection = if self.exact_address(region) {
                region.fields.clone()
            } else {
                vec![]
            };
            self.values.derive(
                position.clone(),
                position,
                &[(*parent).clone()],
                |value, sources| {
                    let parent = sources[0];
                    let mut validity = parent.validity.clone();
                    validity.retain_storage(parent.places.iter().map(|place| {
                        let mut place = place.clone();
                        place.fields.extend_from_slice(&projection);
                        place
                    }));
                    value.validity.merge(&validity);
                },
            );
        } else {
            // Multiple positions can be coexisting inventory, not one selector.
            self.add_guard(position, &validity);
        }
        self.storage.extend(
            available
                .into_iter()
                .map(|target| (position.clone(), target)),
        );
    }

    pub(super) fn separation(left: &Value, right: &Value) -> Proof {
        if !right.qualified_footprint() {
            return Proof::no();
        }
        left.separation_from(&right.places, &right.opaque)
    }

    pub fn separation_between(&self, left: &Position, right: &Position) -> Proof {
        let marginal = Self::separation(self.value(left), self.value(right));
        if marginal == Proof::yes() {
            return marginal;
        }
        self.values.conjunction(left, right, Self::separation)
    }

    fn replace(
        &mut self,
        position: Position,
        permissions: BTreeMap<Position, (Proof, Proof)>,
        write_when: Option<WriteCondition<'_>>,
        install: impl FnOnce(&mut current::Current, Position),
    ) {
        if let Some(condition) = write_when {
            self.values
                .invalidate_roles_when(&position, condition.selector, condition.selected);
        } else {
            self.values.invalidate_roles(&[position.clone()].into());
        }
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
        self.populations
            .retain(|(a, b), _| *a != position && *b != position);
        self.referents.remove(&position);
        self.storage
            .retain(|(held, target)| *held != position && *target != position);
        install(&mut self.values, position);
    }

    pub fn seed(&mut self, position: Position, value: Value) {
        let permissions = self
            .values
            .iter()
            .map(|(other, existing)| {
                let disjoint = Self::separation(existing, &value);
                (
                    other.clone(),
                    (
                        if value.access == Access::Shared {
                            Proof::yes()
                        } else {
                            disjoint.clone()
                        },
                        if existing.access == Access::Shared {
                            Proof::yes()
                        } else {
                            disjoint
                        },
                    ),
                )
            })
            .collect();
        self.replace(position, permissions, None, |current, position| {
            current.insert(position, value)
        });
    }

    // Fresh symbolic storage has unknown tags, not simultaneous payloads.
    // Give its descriptor observations shared typed alternatives at seeding;
    // later tag selection can restrict these worlds just like a concrete join.
    // Element routes summarize coexistent members and must never be split.
    pub fn seed_sum_shapes(
        &mut self,
        program: &crate::ir::CheckedProgram,
        ty: &crate::ir::Ty,
        graph: &crate::ir::borrowing::Borrowing,
    ) {
        let mut sums = BTreeSet::new();
        // Walk the declaration schema, not hidden components of an actual T.
        // Those internal choices already travel with the whole opaque graph.
        for (path, _) in program.borrow_leaves(ty) {
            for (index, component) in path.iter().enumerate() {
                if *component == crate::ir::borrowing::Component::Element {
                    break;
                }
                if matches!(component, crate::ir::borrowing::Component::Variant(_)) {
                    sums.insert(path[..index].to_vec());
                }
            }
        }
        for path in sums {
            let ty = program.component_type(ty, &path);
            let tags = program
                .variant_tags(&ty)
                .into_iter()
                .filter(|tag| {
                    program
                        .payload_type(&ty, *tag)
                        .is_none_or(|payload| program.inhabited(&payload))
                        && graph.presence.may_contain(
                            &path
                                .iter()
                                .cloned()
                                .chain([tag.component()])
                                .collect::<Vec<_>>(),
                        )
                })
                .collect::<Vec<_>>();
            let tags = tags
                .into_iter()
                .map(crate::ir::Tag::number)
                .collect::<Vec<_>>();
            self.seed_sum_at(graph, &path, &tags);
        }
    }

    pub fn seed_sum_at(
        &mut self,
        graph: &crate::ir::borrowing::Borrowing,
        path: &[crate::ir::borrowing::Component],
        tags: &[usize],
    ) {
        if tags.is_empty() {
            return;
        }
        let branches = tags.iter().map(|_| &self.values).collect::<Vec<_>>();
        self.values = current::Current::join(&branches, |branch, position| {
            graph.components().any(|(component, _)| {
                component.starts_with(path)
                    && matches!(component.get(path.len()), Some(crate::ir::borrowing::Component::Variant(tag)) if *tag != tags[branch])
                    && graph.positions_at(component).any(|source| source == position)
            })
        });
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
                        {
                            continue;
                        }
                        // Q targets the descriptor's full access class. A held
                        // shared child does not block a parent's shared read,
                        // even when that parent descriptor is exclusive. Held
                        // exclusive children still require directed permission.
                        let forward = if *right_access == Access::Shared
                            && a.access == Access::Shared
                        {
                            Proof::yes()
                        } else if *left_access == Access::Shared && *right_access == Access::Shared
                        {
                            self.shared_permission(held, accessed)
                        } else {
                            self.permission(held, accessed)
                        };
                        let reverse = if *left_access == Access::Shared
                            && b.access == Access::Shared
                        {
                            Proof::yes()
                        } else if *left_access == Access::Shared && *right_access == Access::Shared
                        {
                            self.shared_permission(accessed, held)
                        } else {
                            self.permission(accessed, held)
                        };
                        // Published Q already certifies joint use. Only fold
                        // the full relation when spatial evidence can discharge
                        // an otherwise unmet premise.
                        if forward.and(&reverse) == Proof::yes()
                            || self.separation_between(held, accessed) == Proof::yes()
                        {
                            continue;
                        }
                        proof = proof.and(&forward).and(&reverse);
                    }
                }
            }
        }
        proof
    }

    pub(super) fn validity(&self, sources: &BTreeSet<Position>) -> Validity {
        Validity::alternatives(sources.iter().map(|source| {
            let value = self.value(source);
            (&value.validity, value.supply.is_absent())
        }))
    }

    pub(super) fn supplied_value(&self, sources: &BTreeSet<Position>) -> Value {
        Value::supplied(
            &sources
                .iter()
                .map(|source| self.value(source))
                .collect::<Vec<_>>(),
        )
    }

    pub fn transport_values(&mut self, inputs: &[Vec<Position>], outputs: &[Vec<Position>]) {
        self.values.transport(inputs, outputs);
    }

    pub fn copy(&mut self, position: Position, sources: &BTreeSet<Position>) {
        let aggregate = (sources.len() != 1).then(|| self.supplied_value(sources));
        let overlay = if position.is_repeated() && sources.len() == 2 && sources.contains(&position)
        {
            sources.iter().find(|source| **source != position)
        } else {
            None
        };
        self.copy_with(position, sources, None, |current, position| {
            if let Some(incoming) = overlay
                && current.overlay_pending_member(&position, incoming)
            {
                return;
            }
            if let Some(value) = aggregate {
                current.insert(position, value);
            } else {
                current.copy(
                    position,
                    sources.first().expect("relocated descriptor source"),
                );
            }
        });
    }

    // Capture a prospective effect without flattening its source functions.
    pub fn capture_value(
        &mut self,
        position: Position,
        sources: &BTreeSet<Position>,
        change: impl Fn(&mut Value),
    ) {
        assert!(!sources.is_empty(), "a captured inventory has suppliers");
        let inputs = sources.iter().cloned().collect::<Vec<_>>();
        self.copy_with(position.clone(), sources, None, |current, position| {
            current.supplied(position, &inputs);
        });
        self.values.transform(&position, |value| {
            change(value);
            value.derived = value.derived.and(value.supply.when_present());
        });
    }

    pub fn write_selected(
        &mut self,
        position: Position,
        selector: &Position,
        sources: &[Position],
        select: impl Fn(&Value) -> Vec<usize>,
    ) {
        assert_eq!(
            sources.first(),
            Some(&position),
            "the first supplier retains the unselected canonical value"
        );
        let selected = self.values.selected_sources(selector, &select);
        let inventory = selected.into_iter().map(|i| sources[i].clone()).collect();
        let replaced = |value: &Value| select(value).as_slice() != [0];
        self.copy_with(
            position,
            &inventory,
            Some(WriteCondition {
                selector,
                selected: &replaced,
            }),
            |current, position| {
                current.choose(position, selector, sources, false, &select);
            },
        );
    }

    fn copy_observation(&mut self, position: Position, sources: &BTreeSet<Position>) {
        let inputs = sources.iter().cloned().collect::<Vec<_>>();
        self.copy_with(position, sources, None, |current, position| {
            current.choose(position, &inputs[0], &inputs, true, |_| {
                (0..inputs.len()).collect()
            });
        });
    }

    fn copy_with(
        &mut self,
        position: Position,
        sources: &BTreeSet<Position>,
        write_when: Option<WriteCondition<'_>>,
        install: impl FnOnce(&mut current::Current, Position),
    ) {
        assert!(!sources.is_empty(), "relocated descriptor sources");
        let population = self.combined_population(sources);
        let population_pairs = self
            .values
            .keys()
            .filter(|other| **other != position)
            .map(|other| {
                let proof = sources.iter().fold(Proof::yes(), |proof, source| {
                    proof.and(&self.distinct_member_permission(other, source))
                });
                (Self::population_pair(other, &position), proof)
            })
            .collect::<BTreeMap<_, _>>();
        let referent = self.copy_referent(sources);
        let excluded = self.copied_exclusions(&position, sources);
        // Freeze checked nonreflexive current-role evidence before copying
        // clears observation roles. Equal roles are still aliases, not Ex peers.
        let permissions = self
            .values
            .keys()
            .map(|other| {
                let mut forward = Proof::yes();
                let mut reverse = Proof::yes();
                for source in sources {
                    forward = forward.and(&self.transported_observation_permission(other, source));
                    reverse = reverse.and(&self.transported_observation_permission(source, other));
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
        // Supplier permissions remain conservative even when the observation
        // image selects their values case by case.
        self.replace(position.clone(), permissions, write_when, install);
        for ((a, b), proof) in population_pairs {
            self.set_population(&a, &b, proof);
        }
        self.set_population(&position, &position, population);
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

    pub fn read_routed(
        &mut self,
        destination: Position,
        parent: &Position,
        fields: &[crate::ir::borrowing::Component],
        candidates: &[(Place, Position)],
        observation: Option<&BTreeSet<Position>>,
    ) {
        let sources = candidates
            .iter()
            .map(|(_, source)| source.clone())
            .collect::<Vec<_>>();
        let excluded = self.copied_exclusions(&destination, &[parent.clone()].into());
        let select = |selector: &Value| {
            let selected = candidates
                .iter()
                .enumerate()
                .filter_map(|(i, (target, _))| {
                    selector
                        .places
                        .iter()
                        .any(|base| {
                            let mut place = base.clone();
                            place.fields.extend_from_slice(fields);
                            place == *target
                        })
                        .then_some(i)
                })
                .collect::<Vec<_>>();
            // No physical supplier is not DATA or verified absence. Retain
            // the declared candidates with the ancestor's unmet obligation.
            if selected.is_empty() {
                (0..sources.len()).collect()
            } else {
                selected
            }
        };
        let selected = self.values.selected_sources(parent, &select);
        let inventory = selected.into_iter().map(|i| sources[i].clone()).collect();
        self.copy_with(
            destination.clone(),
            // Valid current observations retain checked boundary Q, even
            // when their DATA functions are refined by a canonical routed read.
            // Canonical writes invalidate those observations before reuse.
            observation.unwrap_or(&inventory),
            None,
            |current, position| {
                current.choose(position, parent, &sources, true, select);
            },
        );
        self.values.derive(
            destination.clone(),
            &destination,
            std::slice::from_ref(parent),
            |value, parents| {
                value.supply = value.supply.clone().within(&parents[0].supply);
                value.derived = value.derived.and(value.supply.when_present());
            },
        );
        self.exclude(&destination, &excluded);
    }

    pub fn load_qualified(
        &mut self,
        span: crate::source::Span,
        source: &Position,
        ancestor: &Supply,
    ) -> Position {
        let position = Position::Loaded(span, source.clone().into());
        self.project(position.clone(), &BTreeSet::from([source.clone()]));
        self.values.transform(&position, |value| {
            value.supply = value.supply.clone().within(ancestor);
            value.derived = value.derived.and(value.supply.when_present());
        });
        position
    }

    pub fn restrict_absent(&mut self, source: &Position) -> bool {
        self.values
            .restrict(source, |value| value.supply.is_absent())
    }

    pub fn restrict_address(&mut self, source: &Position, target: &Place) -> bool {
        // Selecting an address constrains existing tuple choices too. Retargeting
        // an incompatible Case would detach a pointer from its whole-value data.
        self.values
            .restrict(source, |value| value.places.contains(target))
    }

    pub fn select_address(
        &mut self,
        span: crate::source::Span,
        source: &Position,
        target: &Place,
    ) -> Position {
        let position = Position::Selected(span, source.clone().into(), target.clone());
        self.copy(position.clone(), &BTreeSet::from([source.clone()]));
        self.values
            .observe_roles(&position, std::slice::from_ref(source));
        self.narrow_address(&position, target);
        position
    }

    fn narrow_address(&mut self, position: &Position, target: &Place) {
        self.values.transform(position, |value| {
            if value.supply.possible {
                value.places = BTreeSet::from([target.clone()]);
            }
        });
        // Select an actual descriptor's address without retargeting its frozen
        // DATA/loan footprint. Existing observations narrow only their current
        // role, never their retained validity or ancestry.
        if let Some(view) = self.referents.get(position) {
            for (path, observations) in &view.descriptors {
                let mut fields = target.fields.clone();
                fields.extend_from_slice(path);
                let selected = super::FunctionChecker::storage_position(&target.root, fields);
                for observation in observations {
                    self.values.narrow_roles(observation, &selected);
                }
            }
        }
    }

    pub fn exact_address(&self, place: &Place) -> bool {
        match &place.root {
            crate::ir::PlaceRoot::Through { positions, .. } => positions
                .iter()
                .all(|position| self.value(position).address == Address::Exact),
            _ => true,
        }
    }

    pub fn physical(&self, place: &Place) -> BTreeSet<Place> {
        if let crate::ir::PlaceRoot::Through { positions, .. } = &place.root {
            assert!(!positions.is_empty(), "explicit current referent values");
            positions
                .iter()
                .flat_map(|position| self.value(position).places.iter())
                .map(|target| {
                    let mut target = target.clone();
                    if self.exact_address(place) {
                        target.fields.extend_from_slice(&place.fields);
                    }
                    target
                })
                .collect()
        } else {
            [place.clone()].into()
        }
    }

    pub fn borrow(
        &mut self,
        position: Position,
        loans: BTreeSet<crate::ir::loans::LoanId>,
        access: Access,
        region: &Place,
    ) {
        let parents = match &region.root {
            crate::ir::PlaceRoot::Through { positions, .. } => positions.iter().cloned().collect(),
            _ => BTreeSet::new(),
        };
        let parents = &parents;
        let mut validity = if parents.is_empty() {
            Validity::target(crate::ir::loans::Target::Storage(region.clone()))
        } else {
            self.validity(parents)
        };
        let places = self.physical(region);
        let projection = if self.exact_address(region) {
            region.fields.clone()
        } else {
            vec![]
        };
        let unary = (parents.len() == 1).then(|| parents.first().expect("one parent").clone());
        let site_loans = loans.clone();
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
        for parent in parents {
            validity.merge(&self.value(parent).validity);
        }
        let value = Value {
            opaque: parents.iter().fold(Opaque::None, |mut opaque, parent| {
                opaque.merge(&self.value(parent).opaque);
                opaque
            }),
            supply: supply.clone(),
            access,
            places,
            address: parents.iter().fold(Address::Exact, |mut address, parent| {
                address.merge(self.value(parent).address);
                address
            }),
            derived,
            loans,
            validity,
        };
        let permissions = self
            .values
            .iter()
            .map(|(other, existing)| {
                let apart = Self::separation(existing, &value);
                if apart != Proof::no() {
                    return (other.clone(), (apart.clone(), apart));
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
                    forward = forward.and(&self.role_permission(other, parent, |_| Proof::yes()));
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
            .flat_map(|parent| self.value(parent).validity.guards.iter().cloned())
            .collect::<BTreeSet<_>>();
        let added = value
            .validity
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
        self.replace(position.clone(), permissions, None, |current, position| {
            if let Some(parent) = unary {
                current.derive(position.clone(), &parent, &[], |value, _| {
                    value.places = value
                        .places
                        .iter()
                        .map(|place| {
                            let mut place = place.clone();
                            place.fields.extend_from_slice(&projection);
                            place
                        })
                        .collect();
                    value.loans = site_loans.clone();
                    value.access = access;
                    if access != Access::Exclusive {
                        value.derived = Proof::no();
                    }
                });
                current.clear_roles(&position);
            } else {
                current.insert(position, value);
            }
        });
        self.exclude(&position, &excluded);
        self.storage.extend(storage);
        if self_storage {
            self.storage.insert((position.clone(), position));
        }
    }

    // Trusted split supplies ONLY sibling access. DATA, grounding, ancestry and
    // storage availability were derived from the actual captured input by borrow.
    // Equal physical addresses (empty regions and ZSTs) do not affect this proof.
    pub fn partition(&mut self, left: &Position, right: &Position) {
        assert_ne!(left, right);
        assert_eq!(self.value(left).access, Access::Exclusive);
        assert_eq!(self.value(right).access, Access::Exclusive);
        self.permissions
            .insert((left.clone(), right.clone()), Proof::yes());
        self.permissions
            .insert((right.clone(), left.clone()), Proof::yes());
    }

    pub fn join(paths: &[Self], absent: impl Fn(usize, &Position) -> bool) -> Self {
        assert!(!paths.is_empty(), "continuing authority frames");
        let mut result = Self::default();
        for (index, path) in paths.iter().enumerate() {
            result.readonly.extend(
                path.readonly
                    .iter()
                    .filter(|position| !absent(index, position))
                    .cloned(),
            );
        }
        result.values = current::Current::join(
            &paths.iter().map(|path| &path.values).collect::<Vec<_>>(),
            &absent,
        );
        result.join_referents(paths, &absent);
        let population_pairs = paths
            .iter()
            .flat_map(|path| path.populations.keys().cloned())
            .collect::<BTreeSet<_>>();
        for (a, b) in population_pairs {
            if !result.values.contains_key(&a) || !result.values.contains_key(&b) {
                continue;
            }
            let proof = paths
                .iter()
                .enumerate()
                .fold(Proof::yes(), |proof, (index, path)| {
                    proof.and(&if absent(index, &a) || absent(index, &b) {
                        Proof::yes()
                    } else if path.values.contains_key(&a) && path.values.contains_key(&b) {
                        path.distinct_member_permission(&a, &b)
                    } else {
                        Proof::no()
                    })
                });
            if proof != Proof::no() {
                result.populations.insert((a, b), proof);
            }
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
    pub(super) fn access_provenance(&self, place: &Place) -> Opaque {
        let mut opaque = Opaque::None;
        if let crate::ir::PlaceRoot::Through { positions, .. } = &place.root {
            for position in positions {
                opaque.merge(&self.capabilities.value(position).opaque);
            }
        }
        opaque
    }

    pub(super) fn place_separation(&self, left: &Place, right: &Place) -> Proof {
        footprint::separation(
            &self.physical(left),
            &self.access_provenance(left),
            &self.physical(right),
            &self.access_provenance(right),
        )
    }

    // Joint access can establish logical separation even when physical
    // footprints summarize the same sequence. Storage guards check separately.
    pub(super) fn joint_place_access(&self, left: &Place, right: &Place) -> Proof {
        let apart = self.place_separation(left, right);
        if apart != Proof::no() {
            return apart;
        }
        let positions = |place: &Place| match &place.root {
            crate::ir::PlaceRoot::Through { positions, .. } => {
                positions.iter().cloned().collect::<BTreeSet<_>>()
            }
            _ => BTreeSet::new(),
        };
        let left = positions(left);
        let right = positions(right);
        if left.is_empty() || right.is_empty() {
            Proof::no()
        } else {
            self.capabilities
                .simultaneous(&[(Access::Exclusive, left), (Access::Exclusive, right)])
        }
    }

    pub(super) fn exact_address(&self, place: &Place) -> bool {
        self.capabilities.exact_address(place)
    }

    pub(super) fn physical(&self, place: &Place) -> BTreeSet<Place> {
        self.capabilities.physical(place)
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

    fn resolved_storage_targets(
        &self,
        storage: &crate::ir::Place,
    ) -> Option<Vec<crate::ir::Place>> {
        if !self.exact_address(storage) {
            return None;
        }
        let targets = self.physical(storage);
        (!targets.is_empty()).then(|| targets.into_iter().collect())
    }

    pub(super) fn whole_storage_targets(
        &self,
        storage: &crate::ir::Place,
    ) -> Option<Vec<crate::ir::Place>> {
        let targets = self.resolved_storage_targets(storage)?;
        (!targets.iter().any(|target| {
            matches!(&target.root, crate::ir::PlaceRoot::Incoming(incoming)
                if incoming.is_repeated())
                || target
                    .fields
                    .contains(&crate::ir::borrowing::Component::Element)
        }))
        .then_some(targets)
    }

    pub(super) fn storage_holder(
        &self,
        storage: &crate::ir::Place,
        loaded: &BTreeSet<Position>,
    ) -> Option<crate::ir::borrowing::Holder> {
        let positions = self
            .whole_storage_targets(storage)?
            .into_iter()
            .map(|target| Self::storage_position(&target.root, target.fields))
            .collect::<BTreeSet<_>>();
        // Frozen bits cannot waive current storage. A finite choice may load
        // any one of these exact roles; this certifies only reflexive exercise,
        // not permission between different possible holders.
        if loaded
            .iter()
            .flat_map(|position| self.capabilities.storage_roles(position))
            .cloned()
            .collect::<BTreeSet<_>>()
            != positions
        {
            return None;
        }
        Some(crate::ir::borrowing::Holder::Exact(positions))
    }

    pub(super) fn population_holder(
        &self,
        input: &super::inputs::Input,
    ) -> Option<crate::ir::borrowing::Holder> {
        let storage = input.storage.as_ref()?;
        let targets = if input
            .source
            .storage()
            .is_some_and(|(parent, _)| parent.is_repeated())
            || self.member_pointer(&storage.destination)
        {
            // The typed schema opens the captured population's pointees. An
            // actual owned member may also observe its current pointee through
            // its own metadata descriptor. Population Q accounts for the other
            // occurrences; neither case identifies a source-level element.
            self.resolved_storage_targets(&storage.descriptor())?
        } else {
            if !storage
                .component
                .contains(&crate::ir::borrowing::Component::Element)
            {
                return None;
            }
            // A selected index or frozen descriptor cannot certify this base.
            self.whole_storage_targets(&storage.destination)?
                .into_iter()
                .map(|mut target| {
                    target.fields.extend_from_slice(&storage.component);
                    target
                })
                .collect()
        };
        let positions = targets
            .into_iter()
            .map(|target| Self::storage_position(&target.root, target.fields))
            .collect::<BTreeSet<_>>();
        let roles = input
            .positions
            .iter()
            .flat_map(|position| self.capabilities.storage_roles(position))
            .cloned()
            .collect::<BTreeSet<_>>();
        (roles == positions).then_some(crate::ir::borrowing::Holder::Population(positions))
    }

    pub(super) fn storage_position(
        root: &crate::ir::PlaceRoot,
        path: Vec<crate::ir::borrowing::Component>,
    ) -> Position {
        match root {
            crate::ir::PlaceRoot::Local(local) => Position::Local(*local, path),
            crate::ir::PlaceRoot::Incoming(incoming) => Position::Incoming(incoming.clone(), path),
            crate::ir::PlaceRoot::Temporary(span) => Position::Temporary(*span, path),
            crate::ir::PlaceRoot::Member(scope) => Position::Member(scope.clone(), path),
            crate::ir::PlaceRoot::Through { .. } => unreachable!("canonical descriptor storage"),
        }
    }

    pub(super) fn locate_storage(
        &mut self,
        root: &crate::ir::PlaceRoot,
        prefix: &[crate::ir::borrowing::Component],
        borrowing: &crate::ir::borrowing::Borrowing,
        weak: bool,
        selection: Option<(&Position, &[crate::ir::borrowing::Component], &Place, bool)>,
    ) -> crate::ir::borrowing::Borrowing {
        let mut located = borrowing.clone();
        located.forget_member_order(&[]);
        located.forget_discriminants(&[]);
        if !weak && selection.is_none() {
            // Transfer the bounded observation of a whole List, not the
            // ordinal coordinates of the source or any selected Element.
            use crate::ir::{PlaceRoot, borrowing::Component};
            if matches!(root, PlaceRoot::Local(_) | PlaceRoot::Temporary(_))
                && !prefix.contains(&Component::Element)
                && let Some(members) = borrowing.ordered_members(&[])
                && let Some(order) = self.relocate_list_order(
                    &Place {
                        root: root.clone(),
                        fields: prefix.to_vec(),
                    },
                    members,
                )
            {
                located.set_member_order(vec![], order);
            }
            for (path, source) in borrowing.discriminants() {
                let mut fields = prefix.to_vec();
                fields.extend_from_slice(path);
                let target = Self::storage_position(root, fields);
                if !target.is_repeated() {
                    let position = Position::Discriminant(target.into());
                    if self
                        .capabilities
                        .copy_discriminant(position.clone(), source)
                    {
                        located.locate_discriminant(path.to_vec(), position);
                    }
                }
            }
        }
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
            assert!(!sources.is_empty(), "stored descriptor source value");
            if let Some((selector, projection, target, retain_old)) = selection {
                assert!(
                    self.capabilities.get(&position).is_some(),
                    "typed canonical storage is completed before a selected write"
                );
                let sources = std::iter::once(position.clone())
                    .chain(sources)
                    .collect::<Vec<_>>();
                self.capabilities
                    .write_selected(position.clone(), selector, &sources, |value| {
                        let selected = value.places.iter().any(|base| {
                            let mut place = base.clone();
                            place.fields.extend_from_slice(projection);
                            place == *target
                        });
                        if selected {
                            // A Case may itself retain a MAY address set.
                            // Selecting a possible target is not proof that
                            // this particular canonical descriptor was written.
                            let definite = value.opaque == Opaque::None
                                && value.places.iter().all(|base| {
                                    let mut place = base.clone();
                                    place.fields.extend_from_slice(projection);
                                    place == *target
                                });
                            let start = if retain_old || !definite { 0 } else { 1 };
                            (start..sources.len()).collect()
                        } else {
                            vec![0]
                        }
                    });
            } else {
                if weak && self.capabilities.get(&position).is_some() {
                    sources.insert(position.clone());
                }
                self.capabilities.copy(position.clone(), &sources);
            }
            located.locate(path, [position]);
        }
        located
    }

    pub(super) fn freeze_address(&mut self, value: &mut crate::ir::Expr) {
        if let Some(place) = &mut value.place {
            self.freeze_place_address(place, value.span);
        }
    }

    pub(super) fn freeze_place_address(&mut self, place: &mut Place, span: crate::source::Span) {
        if let crate::ir::PlaceRoot::Through {
            positions, holder, ..
        } = &mut place.root
        {
            let prepared = Position::Address(span);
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
        self.freeze_current_value(borrowing, |path| Position::Expression(span, path))
    }

    pub(super) fn freeze_current_value(
        &mut self,
        borrowing: &crate::ir::borrowing::Borrowing,
        position: impl Fn(Vec<crate::ir::borrowing::Component>) -> Position,
    ) -> crate::ir::borrowing::Borrowing {
        let mut frozen = self.freeze_positions(borrowing, &position);
        for (path, source) in borrowing.discriminants() {
            let position =
                Position::Discriminant(self.member_position(position(path.to_vec())).into());
            if self
                .capabilities
                .copy_discriminant(position.clone(), source)
            {
                frozen.locate_discriminant(path.to_vec(), position);
            }
        }
        frozen
    }

    pub(super) fn freeze_exchange(
        &mut self,
        borrowing: &crate::ir::borrowing::Borrowing,
        span: crate::source::Span,
        side: crate::ir::capabilities::ExchangeSide,
    ) -> crate::ir::borrowing::Borrowing {
        self.freeze_positions(borrowing, |path| Position::Exchange(span, side, path))
    }

    pub(super) fn capture_effect_input(
        &mut self,
        borrowing: &crate::ir::borrowing::Borrowing,
        site: &crate::ir::capabilities::CallSite,
        source: &crate::ir::incoming::Incoming,
    ) -> crate::ir::borrowing::Borrowing {
        self.freeze_positions(borrowing, |path| {
            Position::Effect(
                site.clone(),
                crate::ir::capabilities::EffectPort::Declared(Port::Slot(source.clone()), path),
                crate::ir::capabilities::EffectPart::Captured,
            )
        })
    }

    pub(super) fn freeze_family_input(
        &mut self,
        borrowing: &crate::ir::borrowing::Borrowing,
        span: crate::source::Span,
        source: &crate::ir::incoming::Incoming,
    ) -> crate::ir::borrowing::Borrowing {
        self.freeze_positions(borrowing, |path| {
            Position::FamilyInput(span, source.clone(), path)
        })
    }

    pub(super) fn readonly_graph(
        &mut self,
        borrowing: &crate::ir::borrowing::Borrowing,
        span: crate::source::Span,
        source: &crate::ir::incoming::Incoming,
    ) -> crate::ir::borrowing::Borrowing {
        let mut readonly = self.freeze_family_input(borrowing, span, source);
        readonly.readonly_families();
        for position in readonly.positions() {
            self.capabilities.mark_readonly(position);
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

    pub(super) fn freeze_positions(
        &mut self,
        borrowing: &crate::ir::borrowing::Borrowing,
        position: impl Fn(Vec<crate::ir::borrowing::Component>) -> Position,
    ) -> crate::ir::borrowing::Borrowing {
        let mut located = borrowing.clone();
        located.forget_member_order(&[]);
        // Interface/effect images do not promise a current discriminant.
        located.forget_discriminants(&[]);
        for (path, _) in borrowing.families() {
            located.locate_family(path, [self.member_position(position(path.to_vec()))]);
        }
        for (path, _) in borrowing.components() {
            let position = self.member_position(position(path.to_vec()));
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
            self.members
                .iter()
                .flat_map(|member| member.borrowing.positions())
                .cloned()
                .chain(
                    self.active_values.iter().cloned().chain(
                        self.incoming_contents
                            .values()
                            .flat_map(crate::ir::borrowing::Borrowing::positions)
                            .cloned(),
                    ),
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
            if !state.may_own(local, &self.capabilities) {
                continue;
            }
            let cleanup = self.cleanup_borrowing(&self.locals[local].ty, &state.borrowing);
            retained.extend(
                self.retained_positions(
                    self.live
                        .positions(local, &state.borrowing)
                        .chain(cleanup.positions())
                        .cloned(),
                ),
            );
        }
        for (span, temporary) in &self.temporary_contents {
            if self.inspected_heads.contains(span) {
                retained.extend(self.retained_positions(temporary.borrowing.positions().cloned()));
                continue;
            }
            // A completed scalar call may leave its owning receiver pending
            // cleanup, without any further use of its plain borrow descriptors.
            let contents = self.cleanup_borrowing(&temporary.ty, &temporary.borrowing);
            retained.extend(self.retained_positions(contents.positions().cloned()));
        }
        retained
    }
}

#[cfg(test)]
pub(super) fn test_referent(position: Position) -> Place {
    Place {
        root: crate::ir::PlaceRoot::Through {
            positions: vec![position],
            loans: vec![],
            storage: vec![],
            access: Access::Exclusive,
            holder: None,
        },
        fields: vec![],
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
            address: crate::check::body::capabilities::Address::Exact,
            opaque: Opaque::None,
            loans: Default::default(),
            validity: crate::check::validity::Validity::unknown(),
            supply: Supply::real(),
            access: Access::Exclusive,
            places,
            derived: Proof::yes(),
        }
    }
    #[test]
    fn slot_guards_use_logical_region_peers_but_never_waive_inherited_guards() {
        let mut frame = Frame::default();
        let left = local(0);
        let right = local(1);
        let child = local(2);
        let inherited = local(3);
        frame.seed(left.clone(), value([place(10)].into()));
        frame.seed(right.clone(), value([place(10)].into()));
        frame.partition(&left, &right);
        frame.seed(child.clone(), value([place(20)].into()));
        let mut slot = test_referent(left.clone());
        slot.fields = vec![Component::Element, Component::Field(0)];
        frame.guard_region(&child, &slot);
        assert!(
            frame
                .value(&child)
                .validity
                .guards
                .iter()
                .any(|guard| guard.overlaps(&place(10)))
        );
        assert!(frame.storage_permitted(&child, &right));
        assert!(!frame.storage_permitted(&child, &left));

        let mut guarded = value([place(20)].into());
        guarded.validity.retain_storage([place(10)]);
        frame.seed(inherited.clone(), guarded);
        frame.guard_region(&inherited, &slot);
        assert!(!frame.storage_permitted(&inherited, &right));
        assert!(!frame.storage_permitted(&inherited, &left));

        // A weak update retains untouched old alternatives. Q between their
        // data regions cannot close that context past an inherited slot guard.
        frame.partition(&inherited, &right);
        assert!(!frame.current_group_closed(&[inherited].into(), &[right].into()));
    }

    #[test]
    fn selecting_an_address_preserves_correlated_whole_value_data() {
        let pointer = local(0);
        let payload = local(1);
        let mut first = Frame::default();
        first.seed(pointer.clone(), value([place(10)].into()));
        first.seed(payload.clone(), value([place(20)].into()));
        let mut second = Frame::default();
        second.seed(pointer.clone(), value([place(11)].into()));
        second.seed(payload.clone(), value([place(21)].into()));
        let mut third = Frame::default();
        third.seed(pointer.clone(), value([place(10)].into()));
        third.seed(payload.clone(), value([place(22)].into()));
        let mut joined = Frame::join(&[first, second, third], |_, _| false);
        assert!(joined.restrict_address(&pointer, &place(10)));
        // Equal addresses do not identify one whole-value supplier.
        assert_eq!(joined.value(&payload).places, [place(20), place(22)].into());
        assert!(!joined.restrict_address(&pointer, &place(11)));
    }

    #[test]
    fn joint_current_copies_keep_cases_after_sources_are_replaced_or_retired() {
        let mut first = Frame::default();
        first.seed(local(0), value([place(100)].into()));
        first.seed(local(1), value([place(101)].into()));
        let mut second = Frame::default();
        second.seed(local(0), value([place(101)].into()));
        second.seed(local(1), value([place(100)].into()));
        let mut joined = Frame::join(&[first, second], |_, _| false);
        assert_eq!(
            Frame::separation(joined.value(&local(0)), joined.value(&local(1))),
            Proof::no()
        );
        assert_eq!(
            joined.separation_between(&local(0), &local(1)),
            Proof::yes()
        );
        // This prunes an impossible collision, not ordinary reflexive Q.
        assert_eq!(joined.permission(&local(0), &local(0)), Proof::no());
        joined.copy(local(2), &[local(0)].into());
        joined.seed(local(0), value([place(102)].into()));
        joined.retain_current([local(1), local(2)].into(), |_| vec![]);
        assert_eq!(
            joined.separation_between(&local(2), &local(1)),
            Proof::yes()
        );
        // A real new collision cannot inherit the old correlation.
        joined.seed(local(1), value([place(100)].into()));
        assert_eq!(joined.separation_between(&local(2), &local(1)), Proof::no());
    }

    #[test]
    fn source_inventories_do_not_become_individual_address_choices() {
        let mut frame = Frame::default();
        frame.seed(local(0), value([place(100)].into()));
        frame.seed(local(1), value([place(101)].into()));
        frame.copy(local(2), &[local(0), local(1)].into());
        // Such a source set may describe coexisting List members. Every case
        // must retain both footprints until an explicit selector says otherwise.
        for source in [local(0), local(1)] {
            assert_eq!(
                frame
                    .values
                    .conjunction(&local(2), &source, |inventory, member| {
                        if inventory.places.is_superset(&member.places) {
                            Proof::yes()
                        } else {
                            Proof::no()
                        }
                    }),
                Proof::yes()
            );
        }
    }

    #[test]
    fn loop_equality_uses_current_cases_not_marginals_or_arena_growth() {
        let mut first = Frame::default();
        first.seed(local(0), value([place(100)].into()));
        first.seed(local(1), value([place(101)].into()));
        let mut second = Frame::default();
        second.seed(local(0), value([place(101)].into()));
        second.seed(local(1), value([place(100)].into()));
        let joined = Frame::join(&[first, second], |_, _| false);
        let mut independent = Frame::default();
        independent.seed(local(0), joined.value(&local(0)).clone());
        independent.seed(local(1), joined.value(&local(1)).clone());
        assert!(joined.values.iter().eq(independent.values.iter()));
        assert_ne!(joined.values, independent.values);
        let original = joined.clone();
        let mut temporary = joined.clone();
        temporary.seed(local(2), value([place(102)].into()));
        temporary.forget(&[local(2)].into());
        assert_eq!(temporary, original);
        assert_eq!(
            Frame::join(&[joined.clone(), joined.clone()], |_, _| false),
            joined
        );
    }

    #[test]
    fn selected_current_identity_is_not_a_frozen_value_or_exclusive_diagonal() {
        let a = local(10);
        let b = local(20);
        let parent = local(30);
        let observation = Position::Referent(parent.clone().into(), vec![]);
        let mut left = Frame::default();
        left.seed(a.clone(), value([place(100)].into()));
        left.seed(b.clone(), value([place(200)].into()));
        left.seed(parent.clone(), value([place(10)].into()));
        let mut right = left.clone();
        right.seed(parent.clone(), value([place(20)].into()));
        let mut frame = Frame::join(&[left, right], |_, _| false);
        frame.read_routed(
            observation.clone(),
            &parent,
            &[],
            &[(place(10), a.clone()), (place(20), b.clone())],
            None,
        );
        let holder = crate::ir::borrowing::Holder::Exact([a.clone(), b.clone()].into());
        assert_eq!(
            frame.holder_permission(&a, &observation, &holder),
            Proof::yes()
        );
        assert_eq!(frame.permission(&observation, &observation), Proof::no());
        assert_eq!(
            frame.transported_observation_permission(&a, &observation),
            Proof::no()
        );
        let frozen = local(40);
        frame.copy(frozen.clone(), &[observation.clone()].into());
        assert_eq!(frame.holder_permission(&a, &frozen, &holder), Proof::no());

        // Even equal DATA is a new current descriptor. The old observation
        // keeps its DATA and still observes b, but cannot identify the new a.
        let old = frame.value(&observation).clone();
        frame.seed(a.clone(), frame.value(&a).clone());
        assert_eq!(frame.value(&observation), &old);
        assert_eq!(
            frame.holder_permission(&a, &observation, &holder),
            Proof::no()
        );
        assert_eq!(
            frame.holder_permission(&b, &observation, &holder),
            Proof::yes()
        );
        frame.retain_current([observation.clone()].into(), |_| vec![]);
        assert!(
            frame.get(&b).is_some(),
            "partially invalidated observations retain every remaining role dependency"
        );
        assert_eq!(
            frame.holder_permission(&b, &observation, &holder),
            Proof::yes()
        );
    }

    #[test]
    fn equal_fact_selected_writes_revoke_only_the_changed_current_role() {
        let a = local(10);
        let b = local(20);
        let parent = local(30);
        let replacement = local(40);
        let observation = Position::Referent(local(50).into(), vec![]);
        let mut left = Frame::default();
        left.seed(a.clone(), value([place(100)].into()));
        left.seed(b.clone(), value([place(200)].into()));
        left.seed(replacement.clone(), value([place(100)].into()));
        left.seed(parent.clone(), value([place(10)].into()));
        left.project(observation.clone(), &[a.clone()].into());
        let mut right = left.clone();
        right.seed(parent.clone(), value([place(20)].into()));
        let mut frame = Frame::join(&[left, right], |_, _| false);
        let suppliers = [a.clone(), replacement];
        let select = |value: &Value| {
            if value.places.contains(&place(10)) {
                vec![1]
            } else {
                vec![0]
            }
        };
        frame.write_selected(a.clone(), &parent, &suppliers, select);
        assert_eq!(
            frame
                .values
                .roles_conjunction(&parent, &observation, |selector, _, _, roles| {
                    let expected = !selector.places.contains(&place(10));
                    if roles.is_some_and(|roles| roles == &[a.clone()].into()) == expected {
                        Proof::yes()
                    } else {
                        Proof::no()
                    }
                }),
            Proof::yes()
        );
        let stable = frame.values.clone();
        frame.write_selected(a, &parent, &suppliers, select);
        assert_eq!(
            frame.values, stable,
            "loop convergence includes conditional role revocation, not allocation history"
        );
    }

    #[test]
    fn revoked_loaded_observations_cannot_recover_roles_from_their_names() {
        for replacement in [200, 100] {
            let mut frame = Frame::default();
            let slot = local(0);
            let old = local(1);
            frame.seed(slot.clone(), value([place(100)].into()));
            let loaded = frame.load_qualified(
                crate::source::Span {
                    source: 0,
                    start: 0,
                    end: 1,
                },
                &slot,
                &Supply::real(),
            );
            frame.copy(old.clone(), &[slot.clone()].into());
            frame.seed(slot.clone(), value([place(replacement)].into()));
            assert_eq!(
                frame.transported_observation_permission(&loaded, &old),
                Proof::no(),
                "the loaded name cannot substitute the replacement's peer Q"
            );
            assert_eq!(frame.storage_role(&loaded), &loaded);
            if replacement == 100 {
                let holder = crate::ir::borrowing::Holder::Exact([slot.clone()].into());
                assert_eq!(
                    frame.holder_permission(&slot, &loaded, &holder),
                    Proof::no(),
                    "even equal replacement facts revoke current identity"
                );
            }
        }
    }

    #[test]
    fn retained_slot_closure_requires_every_current_role_and_direction() {
        let mut frame = Frame::default();
        let a = local(0);
        let b = local(1);
        frame.seed(a.clone(), value([place(10)].into()));
        frame.seed(b.clone(), value([place(20)].into()));
        let view = Position::Referent(local(2).into(), vec![]);
        frame.project(view.clone(), &[a.clone(), b.clone()].into());
        let group = [a.clone(), b.clone()].into();
        let exposed = [view.clone()].into();
        // Observation-relative permissions can be stronger than the Cartesian
        // product of the canonical roles that they may observe.
        frame
            .permissions
            .insert((a.clone(), view.clone()), Proof::yes());
        frame
            .permissions
            .insert((view.clone(), a.clone()), Proof::yes());
        assert!(frame.current_group_closed(&group, &exposed));
        assert_eq!(frame.permission(&a, &a), Proof::no());

        // A summary's own inherited Q cannot hide an incompatible unequal
        // underlying pair, even when it names the same current-role set.
        frame
            .permissions
            .insert((a.clone(), b.clone()), Proof::no());
        assert!(!frame.current_group_closed(&[a.clone()].into(), &exposed));
        frame
            .permissions
            .insert((a.clone(), b.clone()), Proof::yes());
        frame.permissions.insert(
            (b.clone(), a.clone()),
            Proof::fact(Fact::Data(0, Port::Result(vec![]))),
        );
        assert!(!frame.current_group_closed(&group, &exposed));
        frame
            .permissions
            .insert((b.clone(), a.clone()), Proof::yes());

        let child = local(3);
        frame.borrow(
            child.clone(),
            BTreeSet::new(),
            Access::Exclusive,
            &crate::check::body::capabilities::test_referent(b.clone()),
        );
        assert!(!frame.current_group_closed(&group, &[child].into()));
        let saved = local(4);
        frame.copy(saved.clone(), &[b.clone()].into());
        frame.seed(b.clone(), value([place(20)].into()));
        assert!(!frame.current_group_closed(&[b].into(), &[saved].into()));
    }

    #[test]
    fn current_closure_ignores_absent_roles_but_not_missing_data() {
        let old = local(0);
        let view = Position::Referent(local(1).into(), vec![]);
        let mut present = Frame::default();
        present.seed(old.clone(), value([place(10)].into()));
        present.project(view.clone(), &[old.clone()].into());
        let group = [old.clone()].into();
        let exposed = [view.clone()].into();
        assert!(present.current_group_closed(&group, &exposed));

        let paths = [present, Frame::default()];
        let absent = Frame::join(&paths, |branch, _| branch == 1);
        assert!(absent.current_group_closed(&group, &exposed));
        assert_eq!(absent.permission(&old, &view), Proof::no());
        assert_eq!(absent.permission(&old, &old), Proof::no());

        let unknown = Frame::join(&paths, |_, _| false);
        assert!(!unknown.current_group_closed(&group, &exposed));
    }

    #[test]
    fn population_closure_is_not_an_exclusive_identity_or_child_waiver() {
        let mut frame = Frame::default();
        let population = Position::Incoming(Incoming::new(0, vec![Component::Element]), vec![]);
        frame.seed(population.clone(), value([place(10)].into()));
        let view = Position::Referent(local(2).into(), vec![]);
        frame.project(view.clone(), &[population.clone()].into());
        let group = [population.clone()].into();
        assert!(!frame.current_group_closed(&group, &[view.clone()].into()));
        frame.set_population(&population, &population, Proof::yes());
        assert!(frame.current_group_closed(&group, &[view.clone()].into()));
        assert_eq!(frame.permission(&population, &population), Proof::no());
        assert_eq!(
            frame.observation_permission(&population, &view),
            Proof::no()
        );
        let child = local(3);
        frame.borrow(
            child.clone(),
            BTreeSet::new(),
            Access::Exclusive,
            &test_referent(view),
        );
        assert!(!frame.current_group_closed(&group, &[child].into()));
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
        let mut guard_validity = Validity::empty();
        guard_validity.retain_storage([place(20)]);
        right.add_guard(&holder, &guard_validity);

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
        copied_frame.add_guard(&copied, &guard_validity);
        assert!(!copied_frame.storage_permitted(&copied, &target_copy));
        assert!(copied_frame.storage_permitted(&holder, &target_copy));

        let coexistent = Frame::join(&[left, right], |_, _| false);
        assert_eq!(coexistent.permission(&holder, &target), Proof::yes());
        assert!(!coexistent.storage_permitted(&holder, &target));

        // Missing DATA is not absence and must not shed a storage guard.
        let mut missing = value([place(10)].into());
        missing.supply = Supply::lifetime();
        missing.validity.retain_storage([place(20)]);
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
        guarded.validity.retain_storage([place(20)]);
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
        guarded.validity.retain_storage([place(20)]);
        second.seed(holder.clone(), guarded);
        let mut joined = Frame::join(&[first, second], |_, _| false);
        assert!(joined.storage_permitted(&holder, &holder));
        joined.copy(copied.clone(), &[holder].into());
        assert!(joined.storage_permitted(&copied, &copied));
        joined.add_guard(&copied, &guard_validity);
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
        frame.invoke(
            &BTreeSet::new(),
            vec![Outgoing {
                position: source.clone(),
                transport: Proof::no(),
                preserved: BTreeSet::new(),
                role: None,
                value: original,
                sources: BTreeSet::from([source.clone()]),
            }],
            vec![],
        );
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
            &Proof::fact(Fact::Data(0, port.clone())),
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
                Access::Exclusive,
                &crate::check::body::capabilities::test_referent(moved),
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
                    &Proof::fact(Fact::Data(0, port.clone())),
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
        frame.invoke(&BTreeSet::new(), outgoing, vec![]);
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
            Access::Exclusive,
            &crate::check::body::capabilities::test_referent(parent.clone()),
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
    fn transport_and_lending_keep_direction_without_fabricating_peers() {
        for (fresh, duplicate, transport, merged_fresh) in [
            (false, false, true, false),
            (true, false, true, false),
            (true, true, true, false),
            (false, true, true, false),
            (false, false, false, false),
            (false, false, true, true),
        ] {
            let mut frame = Frame::default();
            let sources = [local(0), local(1)];
            // A checked result can establish peers even when physical source
            // summaries enclose the same owner. The next call must use Q.
            frame.invoke(
                &BTreeSet::new(),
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
                vec![],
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
            frame.invoke(&BTreeSet::new(), outputs, vec![]);
            let expected = if !fresh && !duplicate && transport && !merged_fresh {
                Proof::yes()
            } else {
                Proof::no()
            };
            assert_eq!(
                frame.permission(&destinations[0], &destinations[1]),
                expected
            );
            let toward_child = if transport && (!duplicate || fresh || merged_fresh) {
                Proof::yes()
            } else {
                Proof::no()
            };
            assert_eq!(
                frame.permission(&destinations[1], &destinations[0]),
                toward_child
            );
            assert_eq!(
                frame.simultaneous(&[
                    (Access::Exclusive, [destinations[0].clone()].into()),
                    (Access::Exclusive, [destinations[1].clone()].into()),
                ]),
                expected,
                "a current parent permitting a child is not a peer guarantee",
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
        frame.invoke(&BTreeSet::new(), outgoing, vec![]);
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
        frame.invoke(
            &BTreeSet::new(),
            vec![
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
            ],
            vec![],
        );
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
            Access::Exclusive,
            &crate::ir::Place {
                fields: vec![Component::Field(0)],
                ..crate::check::body::capabilities::test_referent(old_result.clone())
            },
        );
        frame.seed(incoming_b.clone(), value(BTreeSet::from([b.clone()])));
        frame.invoke(
            &BTreeSet::new(),
            vec![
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
            ],
            vec![],
        );
        assert!(
            !frame.permission(&p, &old_result).evaluate(&published),
            "new p is a child of old result, not its TT peer"
        );
        assert!(!frame.permission(&old_result, &p).evaluate(&published));
        assert!(frame.permission(&p, &call).evaluate(&published));
        assert!(!frame.permission(&call, &p).evaluate(&published));
    }
}
