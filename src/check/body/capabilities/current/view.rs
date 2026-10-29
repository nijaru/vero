//! Pure finite observations of logical choices. A routed load or store can
//! depend on several choices without introducing equality coordinates into R.
use super::{
    Arena, FactId,
    diagram::{Atom, Id, Variable},
};
use std::{
    collections::{BTreeMap, BTreeSet},
    rc::Rc,
};

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum View {
    Constant(FactId),
    Choice {
        column: Variable,
        cases: Rc<BTreeMap<Atom, View>>,
    },
}

// Operation-local memo identities only. The original views must remain alive
// for the memo's lifetime; these keys never define observable equality or Q.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum MemoKey {
    Constant(FactId),
    Choice(Variable, *const BTreeMap<Atom, View>),
}

impl View {
    pub fn memo_key(&self) -> MemoKey {
        match self {
            Self::Constant(case) => MemoKey::Constant(*case),
            Self::Choice { column, cases } => MemoKey::Choice(*column, Rc::as_ptr(cases)),
        }
    }
    pub fn column(&self) -> Option<Variable> {
        match self {
            Self::Constant(_) => None,
            Self::Choice { column, .. } => Some(*column),
        }
    }
    pub fn constant(&self) -> Option<FactId> {
        match self {
            Self::Constant(case) => Some(*case),
            _ => None,
        }
    }
    pub fn mapped(column: Variable, cases: BTreeMap<Atom, FactId>) -> Self {
        Self::branch(
            column,
            cases
                .into_iter()
                .map(|(atom, case)| (atom, Self::Constant(case)))
                .collect(),
        )
    }
    pub fn branch(column: Variable, cases: BTreeMap<Atom, View>) -> Self {
        let first = cases.values().next().expect("nonempty fact view");
        assert!(
            cases
                .values()
                .all(|view| view.column().is_none_or(|next| next > column)),
            "ordered fact observations"
        );
        if cases.values().all(|view| view == first) {
            first.clone()
        } else {
            Self::Choice {
                column,
                cases: Rc::new(cases),
            }
        }
    }
    pub fn step(&self, column: Variable, atom: Atom) -> Self {
        match self {
            Self::Constant(_) => self.clone(),
            Self::Choice {
                column: next,
                cases,
            } => {
                assert!(*next >= column, "an observed coordinate was traversed");
                if *next == column {
                    cases[&atom].clone()
                } else {
                    self.clone()
                }
            }
        }
    }
    pub fn at(&self, atom: Atom) -> FactId {
        match self {
            Self::Constant(case) => *case,
            Self::Choice { cases, .. } => {
                cases[&atom].constant().expect("one-column row observation")
            }
        }
    }
    pub fn support(&self) -> BTreeSet<Variable> {
        fn walk(
            view: &View,
            found: &mut BTreeSet<Variable>,
            seen: &mut BTreeSet<*const BTreeMap<Atom, View>>,
        ) {
            if let View::Choice { column, cases } = view {
                if !seen.insert(Rc::as_ptr(cases)) {
                    return;
                }
                found.insert(*column);
                for view in cases.values() {
                    walk(view, found, seen);
                }
            }
        }
        let mut found = BTreeSet::new();
        walk(self, &mut found, &mut BTreeSet::new());
        found
    }
    pub fn map(&self, change: &mut impl FnMut(FactId) -> FactId) -> Self {
        fn walk(
            view: &View,
            change: &mut impl FnMut(FactId) -> FactId,
            memo: &mut BTreeMap<*const BTreeMap<Atom, View>, View>,
        ) -> View {
            match view {
                View::Constant(case) => View::Constant(change(*case)),
                View::Choice { column, cases } => {
                    let key = Rc::as_ptr(cases);
                    if let Some(mapped) = memo.get(&key) {
                        return mapped.clone();
                    }
                    let mapped = cases
                        .iter()
                        .map(|(&atom, child)| (atom, walk(child, change, memo)))
                        .collect();
                    let result = if &mapped == cases.as_ref() {
                        view.clone()
                    } else {
                        View::branch(*column, mapped)
                    };
                    memo.insert(key, result.clone());
                    result
                }
            }
        }
        walk(self, change, &mut BTreeMap::new())
    }
    pub fn select(&self, arena: &mut Arena, root: Id, case: FactId) -> Id {
        fn indicator(
            view: &View,
            arena: &mut Arena,
            case: FactId,
            memo: &mut BTreeMap<MemoKey, Id>,
        ) -> Id {
            if let Some(&root) = memo.get(&view.memo_key()) {
                return root;
            }
            let root = match view {
                View::Constant(actual) => usize::from(*actual == case),
                View::Choice { column, cases } => {
                    let edges = cases
                        .iter()
                        .map(|(&atom, view)| (atom, indicator(view, arena, case, memo)))
                        .collect();
                    arena.diagram.node(*column, edges)
                }
            };
            memo.insert(view.memo_key(), root);
            root
        }
        let selected = indicator(self, arena, case, &mut BTreeMap::new());
        arena.diagram.both(root, selected)
    }
    pub fn single_domain(
        &self,
        domains: &BTreeMap<Variable, BTreeSet<Atom>>,
    ) -> Option<BTreeSet<FactId>> {
        match self {
            Self::Constant(case) => Some([*case].into()),
            Self::Choice { column, cases } => domains[column]
                .iter()
                .map(|atom| cases[atom].constant())
                .collect(),
        }
    }

    pub fn domain(
        &self,
        arena: &Arena,
        root: Id,
        memo: &mut BTreeMap<(Id, MemoKey), BTreeSet<FactId>>,
    ) -> BTreeSet<FactId> {
        fn walk(
            view: &View,
            arena: &Arena,
            root: Id,
            memo: &mut BTreeMap<(Id, MemoKey), BTreeSet<FactId>>,
        ) -> BTreeSet<FactId> {
            if root == 0 {
                return BTreeSet::new();
            }
            if let Some(case) = view.constant() {
                return [case].into();
            }
            assert_ne!(root, 1, "every observed coordinate is in the relation");
            let key = (root, view.memo_key());
            if let Some(cases) = memo.get(&key) {
                return cases.clone();
            }
            let node = arena.diagram.get(root);
            let result: BTreeSet<FactId> = node
                .edges
                .iter()
                .flat_map(|(&atom, &next)| walk(&view.step(node.position, atom), arena, next, memo))
                .collect();
            memo.insert(key, result.clone());
            result
        }
        walk(self, arena, root, memo)
    }
}
