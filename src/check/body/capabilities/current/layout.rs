//! Position bindings are finite views of immutable fact choices. Copying a
//! binding does not introduce an equality coordinate into the decision diagram.
use super::{
    Arena,
    diagram::{Atom, Id, Variable},
    view::View,
};
use crate::ir::capabilities::Position;
use std::collections::{BTreeMap, BTreeSet};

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
        let support: BTreeSet<_> = self.bindings.values().flat_map(View::support).collect();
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
        if self.bindings.len() != other.bindings.len() {
            return None;
        }
        // Keep borrowed rows rather than cloning positions and looking up
        // their views again for each atom.
        let mut changed = Vec::new();
        let mut unchanged = Vec::new();
        let mut leading_columns = [None; 2];
        for ((position, left), (other_position, right)) in self.bindings.iter().zip(&other.bindings)
        {
            if position != other_position {
                return None;
            }
            if left == right {
                unchanged.push(left);
            } else {
                // Distinct leading columns already disqualify the pair. Check
                // before collecting the rest of the rows or walking nested views.
                for (leading, view) in leading_columns.iter_mut().zip([left, right]) {
                    if let Some(column) = view.column()
                        && leading.replace(column).is_some_and(|old| old != column)
                    {
                        return None;
                    }
                }
                changed.push((position, [left, right]));
            }
        }
        if changed.is_empty() {
            return Some(Self {
                root: arena.diagram.either(self.root, other.root),
                bindings: self.bindings.clone(),
            });
        }
        fn private_column<'a>(
            changed: impl Iterator<Item = &'a View>,
            unchanged: &[&View],
        ) -> Option<Option<Variable>> {
            let mut column = None;
            for next in changed.flat_map(View::support) {
                if column.replace(next).is_some_and(|old| old != next) {
                    return None;
                }
            }
            if let Some(column) = column
                && unchanged
                    .iter()
                    .any(|view| view.support().contains(&column))
            {
                return None;
            }
            Some(column)
        }
        let views = |side: usize| changed.iter().map(move |(_, pair)| pair[side]);
        let left = private_column(views(0), &unchanged)?;
        let right = private_column(views(1), &unchanged)?;
        let column = arena.column();
        fn rebind<'a>(
            arena: &mut Arena,
            root: Id,
            changed: impl Iterator<Item = &'a View> + Clone,
            old: Option<Variable>,
            new: Variable,
        ) -> (Id, BTreeSet<Atom>) {
            let atoms = old
                .map(|old| arena.diagram.domains(root)[&old].clone())
                .unwrap_or_else(|| [0].into());
            let mapping: BTreeMap<_, _> = atoms
                .into_iter()
                .map(|atom| {
                    let row = changed.clone().map(|view| view.at(atom)).collect();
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
                Some(old) => walk(arena, root, old, new, &mapping, &mut BTreeMap::new()),
                None => {
                    let literal = arena.diagram.literal(new, mapping[&0]);
                    arena.diagram.both(root, literal)
                }
            };
            (root, mapping.into_values().collect())
        }
        let (left, a) = rebind(arena, self.root, views(0), left, column);
        let (right, b) = rebind(arena, other.root, views(1), right, column);
        let root = arena.diagram.either(left, right);
        let atoms = a.union(&b).copied().collect::<BTreeSet<_>>();
        let mut bindings = self.bindings.clone();
        for (field, (position, _)) in changed.into_iter().enumerate() {
            let cases = atoms
                .iter()
                .map(|&atom| (atom, arena.tuple_field(atom, field)))
                .collect();
            bindings.insert(position.clone(), View::mapped(column, cases));
        }
        let mut result = Self { root, bindings };
        result.trim(arena);
        Some(result)
    }
}
