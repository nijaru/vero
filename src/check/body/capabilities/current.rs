//! One current relation, with positions bound to finite views of its choices.
//! The map is a read-only marginal cache. Copies share views, not equality
//! coordinates; a whole opaque value's components share one tuple choice.
mod arena;
mod diagram;
mod images;
mod layout;
mod queries;
mod relations;
mod roles;
mod transport;
mod view;

use super::super::Initialization;
use super::{Address, Opaque, Supply, Value};
use crate::{
    check::{authority::proof::Proof, validity::Validity},
    ir::capabilities::Position,
};
use arena::Arena;
use layout::Layout;
use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet},
    rc::Rc,
};
use view::View;

// Initialization is an observable fact, not a reference descriptor or a
// capability. Both kinds share the relation's choices and tuple transport.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum FactId {
    Descriptor(usize),
    Initialized(bool),
    Discriminant(Option<usize>),
}
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Case {
    value: Value,
    // Expired storage is not a typed absent payload supplying lifetime evidence.
    retired: bool,
    // Typed observations of current canonical descriptors, never peer Q or
    // an identity inferred from equal value facts.
    roles: Option<BTreeSet<Position>>,
}

#[derive(Clone)]
pub(super) struct Current {
    arena: Rc<RefCell<Arena>>,
    // Shared alternatives describe distinct binding layouts, not predecessor
    // history. Identical layouts and constant-only alternatives are factored.
    layouts: Vec<Rc<Layout>>,
    projection: BTreeMap<Position, Value>,
    role_projection: BTreeMap<Position, roles::Projection>,
    initialization: BTreeMap<crate::ir::Place, Initialization>,
    discriminants: BTreeMap<Position, BTreeSet<Option<usize>>>,
}

impl Default for Current {
    fn default() -> Self {
        Self {
            arena: Rc::default(),
            layouts: vec![Rc::new(Layout::default())],
            projection: BTreeMap::new(),
            role_projection: BTreeMap::new(),
            initialization: BTreeMap::new(),
            discriminants: BTreeMap::new(),
        }
    }
}
impl std::fmt::Debug for Current {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Current")
            .field("projection", &self.projection)
            .field("discriminants", &self.discriminants)
            .finish_non_exhaustive()
    }
}
impl PartialEq for Current {
    fn eq(&self, other: &Self) -> bool {
        if self.projection != other.projection
            || self.initialization != other.initialization
            || self.discriminants != other.discriminants
        {
            return false;
        }
        let layouts = self.import(other);
        let mut arena = self.arena.borrow_mut();
        relations::contains(&mut arena, &self.layouts, &layouts)
            && relations::contains(&mut arena, &layouts, &self.layouts)
    }
}
impl Eq for Current {}

impl Current {
    pub fn get(&self, position: &Position) -> Option<&Value> {
        self.projection.get(position)
    }
    pub fn keys(&self) -> impl Iterator<Item = &Position> {
        self.projection.keys()
    }
    pub fn iter(&self) -> impl Iterator<Item = (&Position, &Value)> {
        self.projection.iter()
    }
    pub fn contains_key(&self, position: &Position) -> bool {
        self.projection.contains_key(position)
    }

    pub fn coordinates(&self) -> impl Iterator<Item = Position> {
        self.projection
            .keys()
            .cloned()
            .chain(
                self.initialization
                    .keys()
                    .cloned()
                    .map(Position::Initialization),
            )
            .chain(self.discriminants.keys().cloned())
    }

    pub fn discriminant_positions(&self) -> impl Iterator<Item = &Position> {
        self.discriminants.keys()
    }

    pub fn exact_discriminant(&self, position: &Position) -> Option<usize> {
        let tags = self.discriminants.get(position)?;
        if tags.len() != 1 {
            return None;
        }
        tags.first().copied().flatten()
    }

    pub fn set_discriminant(&mut self, position: Position, tag: usize) {
        self.install_fact(position, FactId::Discriminant(Some(tag)));
    }

    pub fn copy_discriminant(&mut self, position: Position, source: &Position) -> bool {
        if !self.discriminants.contains_key(source) {
            return false;
        }
        if position == *source {
            return true;
        }
        for layout in &mut self.layouts {
            let layout = Rc::make_mut(layout);
            let view = layout.bindings[source].clone();
            layout.bindings.insert(position.clone(), view);
        }
        self.normalize(Some(&[position].into()));
        true
    }

    pub fn restrict_discriminant(
        &mut self,
        position: &Position,
        keep: impl Fn(usize) -> bool,
    ) -> bool {
        let Some(tags) = self.discriminants.get(position) else {
            return true;
        };
        let possible = |tag: &Option<usize>| tag.is_none_or(&keep);
        if tags.iter().all(possible) {
            return true;
        }
        if !tags.iter().any(possible) {
            return false;
        }
        self.restrict_fact(position, |_, fact| match fact {
            FactId::Discriminant(tag) => possible(&tag),
            _ => unreachable!("a discriminant is not a descriptor"),
        })
    }

    pub fn initialization(&self, local: usize) -> Initialization {
        self.node_initialization(&crate::ir::Place::binding(local))
    }

    pub fn set_initialized(&mut self, local: usize, initialized: bool) {
        self.set_node_initialized(&crate::ir::Place::binding(local), initialized);
    }

    pub fn initialization_nodes(
        &self,
    ) -> impl Iterator<Item = (&crate::ir::Place, Initialization)> {
        self.initialization
            .iter()
            .map(|(place, &state)| (place, state))
    }

    pub fn owner_initialization_nodes(
        &self,
        root: &crate::ir::PlaceRoot,
    ) -> impl Iterator<Item = (&crate::ir::Place, Initialization)> {
        let root = root.clone();
        self.initialization
            .range(
                crate::ir::Place {
                    root: root.clone(),
                    fields: vec![],
                }..,
            )
            .take_while(move |(place, _)| place.root == root)
            .map(|(place, &state)| (place, state))
    }

    fn initialization_source(&self, place: &crate::ir::Place) -> Option<crate::ir::Place> {
        let mut ancestor = place.clone();
        loop {
            if self.initialization.contains_key(&ancestor) {
                return Some(ancestor);
            }
            ancestor.fields.pop()?;
        }
    }

    pub fn node_presence(&self, place: &crate::ir::Place) -> Option<Initialization> {
        self.initialization_source(place)
            .map(|source| self.initialization[&source])
    }

    pub fn node_initialization(&self, place: &crate::ir::Place) -> Initialization {
        self.node_presence(place)
            .expect("owned storage has a presence default")
    }

    // Untouched descendants share the nearest ancestor's presence view. The
    // ancestor stays present when an explicit child override creates a hole.
    pub fn materialize_initialization(&mut self, place: &crate::ir::Place) {
        let source = self
            .initialization_source(place)
            .expect("owned presence default");
        if source == *place {
            return;
        }
        let presence = self.initialization[&source];
        let source = Position::Initialization(source);
        let destination = Position::Initialization(place.clone());
        for layout in &mut self.layouts {
            let layout = Rc::make_mut(layout);
            let view = layout.bindings[&source].clone();
            layout.bindings.insert(destination.clone(), view);
        }
        // A view alias changes no choices and has the source's exact marginal.
        // Avoid re-normalizing every binding for each newly selected path.
        self.initialization.insert(place.clone(), presence);
    }

    pub fn set_node_initialized(&mut self, place: &crate::ir::Place, initialized: bool) {
        self.set_initialized_nodes([place.clone()], initialized);
    }

    pub fn set_initialized_nodes(
        &mut self,
        places: impl IntoIterator<Item = crate::ir::Place>,
        initialized: bool,
    ) {
        let changed: BTreeSet<_> = places.into_iter().map(Position::Initialization).collect();
        for layout in &mut self.layouts {
            let layout = Rc::make_mut(layout);
            for position in &changed {
                layout.bindings.insert(
                    position.clone(),
                    View::Constant(FactId::Initialized(initialized)),
                );
            }
        }
        self.normalize(Some(&changed));
    }

    pub fn restrict_node_initialized(
        &mut self,
        place: &crate::ir::Place,
        initialized: bool,
    ) -> bool {
        self.materialize_initialization(place);
        self.restrict_fact(&Position::Initialization(place.clone()), |_, fact| {
            fact == FactId::Initialized(initialized)
        })
    }

    fn import(&self, other: &Self) -> Vec<Rc<Layout>> {
        if Rc::ptr_eq(&self.arena, &other.arena) {
            other.layouts.clone()
        } else {
            self.arena
                .borrow_mut()
                .import(&other.arena.borrow(), &other.layouts)
        }
    }

    fn refresh(&mut self, changed: Option<&BTreeSet<Position>>) {
        if let Some(changed) = changed {
            self.projection
                .retain(|position, _| !changed.contains(position));
            self.role_projection
                .retain(|position, _| !changed.contains(position));
            self.discriminants
                .retain(|position, _| !changed.contains(position));
            self.initialization
                .retain(|local, _| !changed.contains(&Position::Initialization(local.clone())));
        } else {
            self.projection.clear();
            self.role_projection.clear();
            self.initialization.clear();
            self.discriminants.clear();
        }
        let arena = self.arena.borrow();
        let mut domains = BTreeMap::<Position, BTreeSet<FactId>>::new();
        // All binding roots stay alive through this read-only operation, so
        // aliases can share residual-function domain queries safely.
        let mut memo = BTreeMap::new();
        for layout in &self.layouts {
            if layout.root == 0 {
                continue;
            }
            let mut choices = None;
            for (position, view) in &layout.bindings {
                if changed.is_some_and(|changed| !changed.contains(position)) {
                    continue;
                }
                domains.entry(position.clone()).or_default().extend(
                    if let Some(case) = view.constant() {
                        [case].into()
                    } else {
                        view.single_domain(
                            choices.get_or_insert_with(|| arena.diagram.domains(layout.root)),
                        )
                        .unwrap_or_else(|| view.domain(&arena, layout.root, &mut memo))
                    },
                );
            }
        }
        domains.retain(|position, ids| {
            if matches!(position, Position::Discriminant(_)) {
                let tags = ids
                    .iter()
                    .map(|fact| match *fact {
                        FactId::Discriminant(tag) => tag,
                        _ => unreachable!("a discriminant is not a descriptor"),
                    })
                    .collect();
                self.discriminants.insert(position.clone(), tags);
                return false;
            }
            let Position::Initialization(local) = position else {
                return true;
            };
            let initialization = ids
                .iter()
                .map(|fact| {
                    let FactId::Initialized(initialized) = fact else {
                        panic!("initialization observations are boolean facts");
                    };
                    if *initialized {
                        Initialization::Initialized
                    } else {
                        Initialization::Uninitialized
                    }
                })
                .reduce(Initialization::join)
                .expect("feasible initialization observation");
            self.initialization.insert(local.clone(), initialization);
            false
        });
        self.role_projection
            .extend(self.refresh_roles(&arena, &domains));
        self.projection
            .extend(domains.into_iter().map(|(position, ids)| {
                let cases: Vec<_> = ids.iter().map(|&id| arena.descriptor(id)).collect();
                let mut value = cases[0].value.clone();
                value.address = Address::Exact;
                for case in &cases {
                    if !case.value.supply.is_absent() {
                        value.address.merge(case.value.address);
                    }
                }
                for case in &cases[1..] {
                    assert_eq!(
                        value.access, case.value.access,
                        "current descriptor access class"
                    );
                    value.places.extend(case.value.places.iter().cloned());
                    value.opaque.merge(&case.value.opaque);
                    value.loans.extend(&case.value.loans);
                    value.derived = value.derived.and(&case.value.derived);
                }
                value.validity = Validity::alternatives(
                    cases
                        .iter()
                        .filter(|case| !case.retired)
                        .map(|case| (&case.value.validity, case.value.supply.is_absent())),
                );
                value.supply = Supply::alternatives(cases.iter().map(|case| &case.value.supply));
                (position, value)
            }));
    }

    // Pointwise binding updates and total transport images preserve every
    // unchanged observation's marginal. Trimming and factoring are observable
    // equivalences. World restriction or union instead requires a full refresh.
    fn normalize(&mut self, changed: Option<&BTreeSet<Position>>) {
        let mut arena = self.arena.borrow_mut();
        self.layouts.retain(|layout| layout.root != 0);
        for layout in &mut self.layouts {
            Rc::make_mut(layout).trim(&mut arena);
        }
        self.layouts.sort();
        self.layouts.dedup();
        // Factor joins without expanding views into positional equalities.
        'factor: loop {
            for index in 0..self.layouts.len() {
                for other in index + 1..self.layouts.len() {
                    if let Some(combined) =
                        self.layouts[index].combine(&self.layouts[other], &mut arena)
                    {
                        self.layouts[index] = Rc::new(combined);
                        self.layouts.remove(other);
                        continue 'factor;
                    }
                }
            }
            break;
        }
        drop(arena);
        self.refresh(changed);
    }

    fn install(&mut self, position: Position, case: Case) {
        let id = self.arena.borrow_mut().case(case);
        self.install_fact(position, id);
    }

    fn install_fact(&mut self, position: Position, id: FactId) {
        for layout in &mut self.layouts {
            Rc::make_mut(layout)
                .bindings
                .insert(position.clone(), View::Constant(id));
        }
        self.normalize(Some(&[position].into()));
    }
    pub fn insert(&mut self, position: Position, mut value: Value) {
        value.derived = value.derived.and(value.supply.when_present());
        self.install(
            position,
            Case {
                value,
                retired: false,
                roles: None,
            },
        );
    }
    pub fn forget(&mut self, removed: &BTreeSet<Position>) {
        for layout in &mut self.layouts {
            Rc::make_mut(layout)
                .bindings
                .retain(|position, _| !removed.contains(position));
        }
        self.normalize(Some(removed));
    }
    pub fn restrict(&mut self, position: &Position, keep: impl Fn(&Value) -> bool) -> bool {
        self.restrict_fact(position, |arena, fact| keep(&arena.descriptor(fact).value))
    }

    fn restrict_fact(
        &mut self,
        position: &Position,
        keep: impl Fn(&Arena, FactId) -> bool,
    ) -> bool {
        fn walk(
            arena: &mut Arena,
            root: diagram::Id,
            view: &View,
            keep: &impl Fn(&Arena, FactId) -> bool,
            memo: &mut BTreeMap<(diagram::Id, view::MemoKey), diagram::Id>,
        ) -> diagram::Id {
            if root == 0 {
                return 0;
            }
            if let Some(case) = view.constant() {
                return if keep(arena, case) { root } else { 0 };
            }
            let key = (root, view.memo_key());
            if let Some(result) = memo.get(&key) {
                return *result;
            }
            let node = arena.diagram.get(root).clone();
            let edges = node
                .edges
                .into_iter()
                .map(|(atom, next)| {
                    (
                        atom,
                        walk(arena, next, &view.step(node.position, atom), keep, memo),
                    )
                })
                .collect();
            let result = arena.diagram.node(node.position, edges);
            memo.insert(key, result);
            result
        }
        let mut arena = self.arena.borrow_mut();
        for layout in &mut self.layouts {
            let layout = Rc::make_mut(layout);
            layout.root = walk(
                &mut arena,
                layout.root,
                &layout.bindings[position],
                &keep,
                &mut BTreeMap::new(),
            );
        }
        drop(arena);
        self.normalize(None);
        !self.layouts.is_empty()
    }

    pub fn transform(&mut self, position: &Position, change: impl Fn(&mut Value)) {
        self.transform_case(position, |case| change(&mut case.value));
    }

    fn transform_case(&mut self, position: &Position, change: impl Fn(&mut Case)) {
        assert!(
            !self.layouts.is_empty()
                && self
                    .layouts
                    .iter()
                    .all(|layout| layout.bindings.contains_key(position)),
            "transformed current descriptor"
        );
        let mut arena = self.arena.borrow_mut();
        let mut mapped = BTreeMap::new();
        for layout in &mut self.layouts {
            let layout = Rc::make_mut(layout);
            let view = &layout.bindings[position];
            let changed = view.map(&mut |id| {
                *mapped.entry(id).or_insert_with(|| {
                    let mut case = arena.descriptor(id).clone();
                    change(&mut case);
                    arena.case(case)
                })
            });
            layout.bindings.insert(position.clone(), changed);
        }
        drop(arena);
        self.normalize(Some(&[position.clone()].into()));
    }
    pub fn copy(&mut self, position: Position, source: &Position) {
        assert!(self.contains_key(source), "copied current descriptor");
        for layout in &mut self.layouts {
            let layout = Rc::make_mut(layout);
            let view = layout.bindings[source].clone();
            layout.bindings.insert(position.clone(), view);
        }
        self.transform_case(&position, |case| {
            case.roles = None;
            let value = &mut case.value;
            if !value.supply.possible {
                value.places.clear();
                value.address = Address::Exact;
            }
            value.derived = value.derived.and(value.supply.when_present());
        });
    }

    pub fn join(paths: &[&Self], absent: impl Fn(usize, &Position) -> bool) -> Self {
        let mut result = paths[0].clone();
        let positions: BTreeSet<_> = paths.iter().flat_map(|path| path.coordinates()).collect();
        let mut alternatives = vec![];
        for (index, path) in paths.iter().enumerate() {
            let mut branch = (*path).clone();
            for position in &positions {
                if let Position::Initialization(local) = position {
                    if !path.initialization.contains_key(local) {
                        if branch.initialization_source(local).is_some() {
                            branch.materialize_initialization(local);
                        } else {
                            // The owner itself does not exist on this path.
                            branch.set_node_initialized(local, false);
                        }
                    }
                    continue;
                }
                if matches!(position, Position::Discriminant(_)) {
                    if !path.discriminants.contains_key(position) {
                        branch.install_fact(position.clone(), FactId::Discriminant(None));
                    }
                    continue;
                }
                let source = path.get(position);
                let access = paths
                    .iter()
                    .find_map(|path| path.get(position))
                    .expect("joined descriptor")
                    .access;
                if absent(index, position) {
                    if source.is_some_and(|value| value.supply.is_absent()) {
                        continue;
                    }
                    branch.install(
                        position.clone(),
                        Case {
                            retired: true,
                            roles: None,
                            value: Value {
                                supply: Supply::absent(),
                                access,
                                places: BTreeSet::new(),
                                address: Address::Exact,
                                opaque: Opaque::None,
                                loans: BTreeSet::new(),
                                validity: Validity::empty(),
                                derived: Proof::yes(),
                            },
                        },
                    );
                } else if source.is_none() {
                    branch.insert(
                        position.clone(),
                        Value {
                            supply: Supply::lifetime(),
                            access,
                            places: BTreeSet::new(),
                            address: Address::Exact,
                            opaque: Opaque::Unknown,
                            loans: BTreeSet::new(),
                            validity: Validity::unknown(),
                            derived: Proof::no(),
                        },
                    );
                }
            }
            alternatives.extend(result.import(&branch));
        }
        result.layouts = alternatives;
        result.normalize(None);
        // A union is a set of observable alternatives, not a list of paths.
        // Remove layouts already covered by the rest, including equivalent
        // layouts reached through different latent choices or unary views.
        let mut arena = result.arena.borrow_mut();
        let mut index = 0;
        while index < result.layouts.len() && result.layouts.len() > 1 {
            let others = result
                .layouts
                .iter()
                .enumerate()
                .filter(|(other, _)| *other != index)
                .map(|(_, layout)| layout.clone())
                .collect::<Vec<_>>();
            if relations::contains(&mut arena, &result.layouts[index..index + 1], &others) {
                result.layouts.remove(index);
            } else {
                index += 1;
            }
        }
        drop(arena);
        result
    }
}

#[cfg(test)]
mod tests;
