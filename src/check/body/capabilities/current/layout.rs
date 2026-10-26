//! Position bindings are finite views of immutable fact choices. Copying a
//! binding does not introduce an equality coordinate into the decision diagram.
use super::{
    Arena, CaseId,
    diagram::{Atom, Id, Variable},
};
use crate::ir::capabilities::Position;
use std::{
    collections::{BTreeMap, BTreeSet},
    rc::Rc,
};

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum View {
    Constant(CaseId),
    Column {
        column: Variable,
        cases: Rc<BTreeMap<Atom, CaseId>>,
    },
}

impl View {
    pub fn column(&self) -> Option<Variable> {
        match self {
            Self::Constant(_) => None,
            Self::Column { column, .. } => Some(*column),
        }
    }

    pub fn mapped(column: Variable, cases: BTreeMap<Atom, CaseId>) -> Self {
        let first = *cases.values().next().expect("nonempty fact view");
        if cases.values().all(|&case| case == first) {
            Self::Constant(first)
        } else {
            Self::Column {
                column,
                cases: Rc::new(cases),
            }
        }
    }

    pub fn at(&self, atom: Atom) -> CaseId {
        match self {
            Self::Constant(case) => *case,
            Self::Column { cases, .. } => cases[&atom],
        }
    }

    pub fn map(&self, change: &mut impl FnMut(CaseId) -> CaseId) -> Self {
        match self {
            Self::Constant(case) => Self::Constant(change(*case)),
            Self::Column { column, cases } => {
                let mapped: BTreeMap<_, _> = cases
                    .iter()
                    .map(|(&atom, &case)| (atom, change(case)))
                    .collect();
                if &mapped == cases.as_ref() {
                    self.clone()
                } else {
                    Self::mapped(*column, mapped)
                }
            }
        }
    }

    pub fn select(&self, arena: &mut Arena, root: Id, case: CaseId) -> Id {
        match self {
            Self::Constant(actual) => {
                if *actual == case {
                    root
                } else {
                    0
                }
            }
            Self::Column { column, cases } => {
                let allowed = cases
                    .iter()
                    .filter_map(|(&atom, &actual)| (actual == case).then_some(atom))
                    .collect();
                arena.diagram.restrict(root, *column, &allowed)
            }
        }
    }

    pub fn domain(&self, domains: &BTreeMap<Variable, BTreeSet<Atom>>) -> BTreeSet<CaseId> {
        match self {
            Self::Constant(case) => [*case].into(),
            Self::Column { column, cases } => {
                domains[column].iter().map(|atom| cases[atom]).collect()
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Layout {
    pub root: Id,
    pub bindings: BTreeMap<Position, View>,
}

impl Default for Layout {
    fn default() -> Self {
        Self {
            root: 1,
            bindings: BTreeMap::new(),
        }
    }
}

impl Layout {
    pub fn trim(&mut self, arena: &mut Arena) {
        let support: BTreeSet<_> = self.bindings.values().filter_map(View::column).collect();
        let removed = arena
            .diagram
            .domains(self.root)
            .into_keys()
            .filter(|column| !support.contains(column))
            .collect();
        self.root = arena.diagram.exists(self.root, &removed);
    }

    // Factor a complete varying row, including a previously factored row plus
    // another alternative. A private row column has no other observers; retaining
    // it would turn independent three-way choices into predecessor partitions.
    pub fn combine(&self, other: &Self, arena: &mut Arena) -> Option<Self> {
        if self.bindings.keys().ne(other.bindings.keys()) {
            return None;
        }
        let changed = self
            .bindings
            .iter()
            .filter_map(|(position, view)| {
                (view != &other.bindings[position]).then_some(position.clone())
            })
            .collect::<BTreeSet<_>>();
        if changed.is_empty() {
            return Some(Self {
                root: arena.diagram.either(self.root, other.root),
                bindings: self.bindings.clone(),
            });
        }
        fn private_column(
            layout: &Layout,
            changed: &BTreeSet<Position>,
        ) -> Option<Option<Variable>> {
            let columns = changed
                .iter()
                .filter_map(|position| layout.bindings[position].column())
                .collect::<BTreeSet<_>>();
            if columns.len() > 1 {
                return None;
            }
            let column = columns.first().copied();
            if let Some(column) = column
                && layout.bindings.iter().any(|(position, view)| {
                    !changed.contains(position) && view.column() == Some(column)
                })
            {
                return None;
            }
            Some(column)
        }
        let left = private_column(self, &changed)?;
        let right = private_column(other, &changed)?;
        let column = arena.column();
        fn rebind(
            arena: &mut Arena,
            layout: &Layout,
            changed: &BTreeSet<Position>,
            old: Option<Variable>,
            new: Variable,
        ) -> (Id, BTreeSet<Atom>) {
            let atoms = old
                .map(|old| arena.diagram.domains(layout.root)[&old].clone())
                .unwrap_or_else(|| [0].into());
            let mapping: BTreeMap<_, _> = atoms
                .into_iter()
                .map(|atom| {
                    let row = changed
                        .iter()
                        .map(|position| layout.bindings[position].at(atom))
                        .collect();
                    (atom, arena.tuple(row))
                })
                .collect();
            fn walk(
                arena: &mut Arena,
                root: Id,
                old: Variable,
                new: Variable,
                mapping: &BTreeMap<Atom, Atom>,
                memo: &mut BTreeMap<Id, Id>,
            ) -> Id {
                if root < 2 {
                    return root;
                }
                if let Some(&id) = memo.get(&root) {
                    return id;
                }
                let node = arena.diagram.get(root).clone();
                let result = if node.position == old {
                    node.edges.into_iter().fold(0, |result, (atom, next)| {
                        let literal = arena.diagram.literal(new, mapping[&atom]);
                        let branch = arena.diagram.both(next, literal);
                        arena.diagram.either(result, branch)
                    })
                } else {
                    let edges = node
                        .edges
                        .into_iter()
                        .map(|(atom, next)| (atom, walk(arena, next, old, new, mapping, memo)))
                        .collect();
                    arena.diagram.node(node.position, edges)
                };
                memo.insert(root, result);
                result
            }
            let root = match old {
                Some(old) => walk(arena, layout.root, old, new, &mapping, &mut BTreeMap::new()),
                None => {
                    let literal = arena.diagram.literal(new, mapping[&0]);
                    arena.diagram.both(layout.root, literal)
                }
            };
            (root, mapping.into_values().collect())
        }
        let (left, a) = rebind(arena, self, &changed, left, column);
        let (right, b) = rebind(arena, other, &changed, right, column);
        let root = arena.diagram.either(left, right);
        let atoms = a.union(&b).copied().collect::<BTreeSet<_>>();
        let mut bindings = self.bindings.clone();
        for (field, position) in changed.into_iter().enumerate() {
            let cases = atoms
                .iter()
                .map(|&atom| (atom, arena.tuple_field(atom, field)))
                .collect();
            bindings.insert(position, View::mapped(column, cases));
        }
        let mut result = Self { root, bindings };
        result.trim(arena);
        Some(result)
    }
}
