//! One current relation, with positions bound to finite views of its choices.
//! The map is a read-only marginal cache. Copies share views, not equality
//! coordinates; a whole opaque value's components share one tuple choice.
mod arena;
mod diagram;
mod layout;
mod queries;
mod relations;
mod transport;

use super::{Address, Opaque, Supply, Value};
use crate::{
    check::{authority::proof::Proof, validity::Validity},
    ir::capabilities::Position,
};
use arena::Arena;
use layout::{Layout, View};
use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet},
    rc::Rc,
};

type CaseId = usize;
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Case {
    value: Value,
    // Expired storage is not a typed absent payload supplying lifetime evidence.
    retired: bool,
}

#[derive(Clone)]
pub(super) struct Current {
    arena: Rc<RefCell<Arena>>,
    // Shared alternatives describe distinct binding layouts, not predecessor
    // history. Identical layouts and constant-only alternatives are factored.
    layouts: Vec<Rc<Layout>>,
    projection: BTreeMap<Position, Value>,
}

impl Default for Current {
    fn default() -> Self {
        Self {
            arena: Rc::default(),
            layouts: vec![Rc::new(Layout::default())],
            projection: BTreeMap::new(),
        }
    }
}
impl std::fmt::Debug for Current {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Current")
            .field("projection", &self.projection)
            .finish_non_exhaustive()
    }
}
impl PartialEq for Current {
    fn eq(&self, other: &Self) -> bool {
        if self.projection != other.projection {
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

    fn import(&self, other: &Self) -> Vec<Rc<Layout>> {
        if Rc::ptr_eq(&self.arena, &other.arena) {
            other.layouts.clone()
        } else {
            self.arena
                .borrow_mut()
                .import(&other.arena.borrow(), &other.layouts)
        }
    }

    fn refresh(&mut self) {
        let arena = self.arena.borrow();
        let mut domains = BTreeMap::<Position, BTreeSet<CaseId>>::new();
        for layout in &self.layouts {
            if layout.root == 0 {
                continue;
            }
            let choices = arena.diagram.domains(layout.root);
            for (position, view) in &layout.bindings {
                domains
                    .entry(position.clone())
                    .or_default()
                    .extend(view.domain(&choices));
            }
        }
        self.projection = domains
            .into_iter()
            .map(|(position, ids)| {
                let cases: Vec<_> = ids.iter().map(|&id| &arena.cases[id]).collect();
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
            })
            .collect();
    }

    fn normalize(&mut self) {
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
        self.refresh();
    }

    fn install(&mut self, position: Position, case: Case) {
        let id = self.arena.borrow_mut().case(case);
        for layout in &mut self.layouts {
            Rc::make_mut(layout)
                .bindings
                .insert(position.clone(), View::Constant(id));
        }
        self.normalize();
    }
    pub fn insert(&mut self, position: Position, mut value: Value) {
        value.derived = value.derived.and(value.supply.when_present());
        self.install(
            position,
            Case {
                value,
                retired: false,
            },
        );
    }
    pub fn forget(&mut self, removed: &BTreeSet<Position>) {
        for layout in &mut self.layouts {
            Rc::make_mut(layout)
                .bindings
                .retain(|position, _| !removed.contains(position));
        }
        self.normalize();
    }
    pub fn transform(&mut self, position: &Position, change: impl Fn(&mut Value)) {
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
                    let mut case = arena.cases[id].clone();
                    change(&mut case.value);
                    arena.case(case)
                })
            });
            layout.bindings.insert(position.clone(), changed);
        }
        drop(arena);
        self.normalize();
    }
    pub fn copy(&mut self, position: Position, source: &Position) {
        assert!(self.contains_key(source), "copied current descriptor");
        for layout in &mut self.layouts {
            let layout = Rc::make_mut(layout);
            let view = layout.bindings[source].clone();
            layout.bindings.insert(position.clone(), view);
        }
        self.transform(&position, |value| {
            if !value.supply.possible {
                value.places.clear();
                value.address = Address::Exact;
            }
            value.derived = value.derived.and(value.supply.when_present());
        });
    }

    pub fn join(paths: &[&Self], absent: impl Fn(usize, &Position) -> bool) -> Self {
        let mut result = paths[0].clone();
        let positions: BTreeSet<_> = paths.iter().flat_map(|path| path.keys().cloned()).collect();
        let mut alternatives = vec![];
        for (index, path) in paths.iter().enumerate() {
            let mut branch = (*path).clone();
            for position in &positions {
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
        result.normalize();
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
