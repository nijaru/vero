//! Observable equivalence across layouts and arena-local choice names. The
//! fallback matches complete observations under both relations; it does not
//! expand copies into positional equality columns or compare only marginals.
use super::{
    Arena,
    diagram::Id,
    layout::{Layout, View},
};
use std::{
    collections::{BTreeMap, BTreeSet},
    rc::Rc,
};

fn same_layout(arena: &Arena, a: &Layout, b: &Layout) -> bool {
    let mut columns = BTreeMap::new();
    let mut reverse = BTreeMap::new();
    if a.bindings.keys().ne(b.bindings.keys()) {
        return false;
    }
    for (x, y) in a.bindings.values().zip(b.bindings.values()) {
        match (x, y) {
            (View::Constant(a), View::Constant(b)) if a == b => {}
            (
                View::Column {
                    column: a,
                    cases: x,
                },
                View::Column {
                    column: b,
                    cases: y,
                },
            ) if x == y => {
                if columns.insert(*a, *b).is_some_and(|old| old != *b)
                    || reverse.insert(*b, *a).is_some_and(|old| old != *a)
                {
                    return false;
                }
            }
            _ => return false,
        }
    }
    fn walk(
        arena: &Arena,
        a: Id,
        b: Id,
        columns: &BTreeMap<usize, usize>,
        seen: &mut BTreeSet<(Id, Id)>,
    ) -> bool {
        if a < 2 || b < 2 {
            return a == b;
        }
        if !seen.insert((a, b)) {
            return true;
        }
        let x = arena.diagram.get(a);
        let y = arena.diagram.get(b);
        columns.get(&x.position) == Some(&y.position)
            && x.edges.keys().eq(y.edges.keys())
            && x.edges
                .values()
                .zip(y.edges.values())
                .all(|(&a, &b)| walk(arena, a, b, columns, seen))
    }
    walk(arena, a.root, b.root, &columns, &mut BTreeSet::new())
}

pub(super) fn contains(arena: &mut Arena, left: &[Rc<Layout>], right: &[Rc<Layout>]) -> bool {
    fn covered(arena: &mut Arena, a: &Layout, bs: &[Rc<Layout>]) -> bool {
        if bs.iter().any(|b| same_layout(arena, a, b)) {
            return true;
        }
        // Once every observer of a B column has matched, eliminate that column.
        // Retaining the pinned coordinate remembers ordered matching histories
        // (factorially many for a reversed permutation) instead of its residual.
        type Retirement = BTreeMap<Option<usize>, BTreeSet<usize>>;
        let retire = bs
            .iter()
            .map(|b| {
                let mut last = BTreeMap::<usize, Option<usize>>::new();
                for (position, view) in &b.bindings {
                    if let Some(column) = view.column() {
                        let after = a.bindings[position].column();
                        let previous = last.entry(column).or_default();
                        *previous = (*previous).max(after);
                    }
                }
                let mut retired = Retirement::new();
                for (column, after) in last {
                    retired.entry(after).or_default().insert(column);
                }
                retired
            })
            .collect::<Vec<_>>();
        let mut roots = bs.iter().map(|b| b.root).collect::<Vec<_>>();
        for (position, view) in &a.bindings {
            if let View::Constant(case) = view {
                for (b, root) in bs.iter().zip(&mut roots) {
                    *root = b.bindings[position].select(arena, *root, *case);
                }
            }
        }
        for (root, retire) in roots.iter_mut().zip(&retire) {
            if let Some(removed) = retire.get(&None) {
                *root = arena.diagram.exists(*root, removed);
            }
        }
        struct Coverage<'a> {
            a: &'a Layout,
            bs: &'a [Rc<Layout>],
            retire: &'a [Retirement],
            memo: BTreeMap<(Id, Vec<Id>), bool>,
        }
        impl Coverage<'_> {
            fn walk(&mut self, arena: &mut Arena, root: Id, roots: Vec<Id>) -> bool {
                if root == 0 {
                    return true;
                }
                if roots.iter().all(|&root| root == 0) {
                    return false;
                }
                if root == 1 {
                    return true;
                }
                let key = (root, roots.clone());
                if let Some(&answer) = self.memo.get(&key) {
                    return answer;
                }
                let node = arena.diagram.get(root).clone();
                let observations = self
                    .a
                    .bindings
                    .iter()
                    .filter(|(_, view)| view.column() == Some(node.position))
                    .collect::<Vec<_>>();
                let result = node.edges.into_iter().all(|(atom, next)| {
                    let mut selected = roots.clone();
                    for (position, view) in &observations {
                        let case = view.at(atom);
                        for (b, root) in self.bs.iter().zip(&mut selected) {
                            *root = b.bindings[*position].select(arena, *root, case);
                        }
                    }
                    for (root, retire) in selected.iter_mut().zip(self.retire) {
                        if let Some(removed) = retire.get(&Some(node.position)) {
                            *root = arena.diagram.exists(*root, removed);
                        }
                    }
                    self.walk(arena, next, selected)
                });
                self.memo.insert(key, result);
                result
            }
        }
        Coverage {
            a,
            bs,
            retire: &retire,
            memo: BTreeMap::new(),
        }
        .walk(arena, a.root, roots)
    }
    left.iter().all(|a| covered(arena, a, right))
}
