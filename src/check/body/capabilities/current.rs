//! Current assignments and their correlations. The map is a read-only marginal
//! projection; mutations and joins operate on the relation, never on that map.
mod diagram;

use super::{Address, Opaque, Supply, Value};
use crate::{
    check::{authority::proof::Proof, validity::Validity},
    ir::capabilities::Position,
};
use diagram::{Atom, Diagram, Id};
use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet},
    rc::Rc,
};

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Case {
    value: Value,
    // Expired storage is not a typed absent payload supplying lifetime evidence.
    retired: bool,
}

#[derive(Default)]
struct Arena {
    diagram: Diagram,
    atoms: Vec<Case>,
    interned: BTreeMap<Case, Atom>,
}

impl Arena {
    fn atom(&mut self, case: Case) -> Atom {
        if let Some(&id) = self.interned.get(&case) {
            return id;
        }
        let id = self.atoms.len();
        self.atoms.push(case.clone());
        self.interned.insert(case, id);
        id
    }

    fn import(&mut self, source: &Self, root: Id, memo: &mut BTreeMap<Id, Id>) -> Id {
        if root < 2 {
            return root;
        }
        if let Some(&id) = memo.get(&root) {
            return id;
        }
        let node = source.diagram.get(root);
        let edges = node
            .edges
            .iter()
            .map(|(&atom, &child)| {
                let atom = self.atom(source.atoms[atom].clone());
                let child = self.import(source, child, memo);
                (atom, child)
            })
            .collect();
        let id = self.diagram.node(node.position.clone(), edges);
        memo.insert(root, id);
        id
    }
}

#[derive(Clone)]
pub(super) struct Current {
    arena: Rc<RefCell<Arena>>,
    root: Id,
    projection: BTreeMap<Position, Value>,
}

impl Default for Current {
    fn default() -> Self {
        Self {
            arena: Rc::default(),
            root: 1,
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
        if Rc::ptr_eq(&self.arena, &other.arena) {
            return self.root == other.root;
        }
        fn same(a: &Arena, x: Id, b: &Arena, y: Id, seen: &mut BTreeSet<(Id, Id)>) -> bool {
            if x < 2 || y < 2 {
                return x == y;
            }
            if !seen.insert((x, y)) {
                return true;
            }
            let left = a.diagram.get(x);
            let right = b.diagram.get(y);
            left.position == right.position
                && left.edges.len() == right.edges.len()
                && left.edges.iter().all(|(&atom, &child)| {
                    right
                        .edges
                        .iter()
                        .find(|&(&other, _)| a.atoms[atom] == b.atoms[other])
                        .is_some_and(|(_, &next)| same(a, child, b, next, seen))
                })
        }
        same(
            &self.arena.borrow(),
            self.root,
            &other.arena.borrow(),
            other.root,
            &mut BTreeSet::new(),
        )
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

    fn refresh(&mut self) {
        let arena = self.arena.borrow();
        self.projection = arena
            .diagram
            .domains(self.root)
            .into_iter()
            .map(|(position, atoms)| {
                let cases: Vec<_> = atoms.iter().map(|&atom| &arena.atoms[atom]).collect();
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

    fn install(&mut self, position: Position, case: Case) {
        let mut arena = self.arena.borrow_mut();
        let root = arena.diagram.exists(self.root, &[position.clone()].into());
        let atom = arena.atom(case);
        let literal = arena.diagram.literal(position, atom);
        self.root = arena.diagram.both(root, literal);
        drop(arena);
        self.refresh();
    }

    pub fn insert(&mut self, position: Position, mut value: Value) {
        // Qualified transport requires validity whenever the descriptor exists.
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
        self.root = self.arena.borrow_mut().diagram.exists(self.root, removed);
        self.refresh();
    }

    pub fn transform(&mut self, position: &Position, change: impl Fn(&mut Value)) {
        fn walk(
            arena: &mut Arena,
            root: Id,
            position: &Position,
            change: &impl Fn(&mut Value),
            memo: &mut BTreeMap<Id, Id>,
        ) -> Id {
            if root < 2 {
                return root;
            }
            if let Some(&id) = memo.get(&root) {
                return id;
            }
            let node = arena.diagram.get(root).clone();
            let mut edges = BTreeMap::new();
            for (atom, child) in node.edges {
                let child = walk(arena, child, position, change, memo);
                let atom = if node.position == *position {
                    let mut case = arena.atoms[atom].clone();
                    change(&mut case.value);
                    arena.atom(case)
                } else {
                    atom
                };
                let previous = edges.get(&atom).copied().unwrap_or(0);
                edges.insert(atom, arena.diagram.either(previous, child));
            }
            let id = arena.diagram.node(node.position, edges);
            memo.insert(root, id);
            id
        }
        assert!(
            self.contains_key(position),
            "transformed current descriptor"
        );
        self.root = walk(
            &mut self.arena.borrow_mut(),
            self.root,
            position,
            &change,
            &mut BTreeMap::new(),
        );
        self.refresh();
    }

    pub fn copy(&mut self, position: Position, source: &Position) {
        let mut arena = self.arena.borrow_mut();
        let domains = arena.diagram.domains(self.root);
        let mut result = 0;
        for &atom in &domains[source] {
            let literal = arena.diagram.literal(source.clone(), atom);
            let branch = arena.diagram.both(self.root, literal);
            let branch = arena.diagram.exists(branch, &[position.clone()].into());
            let mut case = arena.atoms[atom].clone();
            if !case.value.supply.possible {
                case.value.places.clear();
                case.value.address = Address::Exact;
            }
            case.value.derived = case.value.derived.and(case.value.supply.when_present());
            let atom = arena.atom(case);
            let literal = arena.diagram.literal(position.clone(), atom);
            let branch = arena.diagram.both(branch, literal);
            result = arena.diagram.either(result, branch);
        }
        self.root = result;
        drop(arena);
        self.refresh();
    }

    pub fn conjunction(
        &self,
        left: &Position,
        right: &Position,
        predicate: impl Fn(&Value, &Value) -> Proof,
    ) -> Proof {
        let mut arena = self.arena.borrow_mut();
        let domains = arena.diagram.domains(self.root);
        let mut result = Proof::yes();
        let mut found = false;
        for &a in &domains[left] {
            let literal = arena.diagram.literal(left.clone(), a);
            let selected = arena.diagram.both(self.root, literal);
            for &b in &domains[right] {
                let literal = arena.diagram.literal(right.clone(), b);
                if arena.diagram.both(selected, literal) != 0 {
                    found = true;
                    result = result.and(&predicate(&arena.atoms[a].value, &arena.atoms[b].value));
                }
            }
        }
        if found { result } else { Proof::no() }
    }

    pub fn join(paths: &[&Self], absent: impl Fn(usize, &Position) -> bool) -> Self {
        let mut result = paths[0].clone();
        let positions: BTreeSet<_> = paths.iter().flat_map(|path| path.keys().cloned()).collect();
        let mut root = 0;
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
                    let retired = source.is_none_or(|value| !value.supply.is_absent());
                    let validity = source
                        .filter(|_| !retired)
                        .map_or_else(Validity::empty, |value| value.validity.clone());
                    branch.install(
                        position.clone(),
                        Case {
                            retired,
                            value: Value {
                                supply: Supply::absent(),
                                access,
                                places: BTreeSet::new(),
                                address: Address::Exact,
                                opaque: Opaque::None,
                                loans: BTreeSet::new(),
                                validity,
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
            let mut arena = result.arena.borrow_mut();
            let imported = if Rc::ptr_eq(&result.arena, &branch.arena) {
                branch.root
            } else {
                arena.import(&branch.arena.borrow(), branch.root, &mut BTreeMap::new())
            };
            root = arena.diagram.either(root, imported);
        }
        result.root = root;
        result.refresh();
        result
    }
}
