//! Closed whole-tuple bag images, preserving the joint external subrelation.
//! Observe the input views in place: copying them into a captured prefix would
//! recreate a distant equality frontier before bag extraction could remove it.
use super::{
    Arena, CaseId, Current,
    diagram::{Atom, Id, Variable},
    layout::{Layout, View},
};
use crate::ir::capabilities::Position;
use std::{
    collections::{BTreeMap, BTreeSet},
    rc::Rc,
};

type Bag = Vec<Atom>;
type Partial = Vec<Vec<Option<CaseId>>>;

fn bags(arena: &mut Arena, layout: &Layout, rows: &[Vec<View>]) -> BTreeMap<Bag, Id> {
    fn walk(
        arena: &mut Arena,
        root: Id,
        partial: Partial,
        rows: &[Vec<View>],
        memo: &mut BTreeMap<(Id, Partial), BTreeMap<Bag, Id>>,
    ) -> BTreeMap<Bag, Id> {
        if root == 0 {
            return BTreeMap::new();
        }
        if partial.iter().all(Vec::is_empty) {
            return [(vec![], root)].into();
        }
        assert_ne!(root, 1, "all input tuple fields observed");
        let key = (root, partial.clone());
        if let Some(result) = memo.get(&key) {
            return result.clone();
        }
        let node = arena.diagram.get(root).clone();
        let mut grouped = BTreeMap::<Bag, BTreeMap<Atom, Id>>::new();
        for (atom, next) in node.edges {
            let mut partial = partial.clone();
            let mut completed = vec![];
            for (fields, views) in partial.iter_mut().zip(rows) {
                if fields.is_empty() {
                    continue;
                }
                for (field, view) in fields.iter_mut().zip(views) {
                    if view.column() == Some(node.position) {
                        *field = Some(view.at(atom));
                    }
                }
                if fields.iter().all(Option::is_some) {
                    let tuple = fields
                        .iter()
                        .map(|field| field.expect("completed tuple field"))
                        .collect();
                    completed.push(arena.tuple(tuple));
                    fields.clear();
                }
            }
            for (mut bag, condition) in walk(arena, next, partial, rows, memo) {
                bag.extend(&completed);
                bag.sort();
                // Inputs remain in E when old holders still observe them. Only
                // their bag is abstracted, not their relationship to those holders.
                // Assemble all edges before interning: a fixed bag should
                // reuse the original node, not retain every edge-prefix union.
                let previous = grouped.entry(bag).or_default().insert(atom, condition);
                assert!(
                    previous.is_none(),
                    "adding one fixed tuple bag is injective"
                );
            }
        }
        let result = grouped
            .into_iter()
            .map(|(bag, edges)| (bag, arena.diagram.node(node.position, edges)))
            .collect::<BTreeMap<_, _>>();
        memo.insert(key, result.clone());
        result
    }
    let mut partial = vec![];
    let mut constants = vec![];
    for row in rows {
        let fields: Vec<_> = row
            .iter()
            .map(|view| match view {
                View::Constant(case) => Some(*case),
                _ => None,
            })
            .collect();
        if fields.iter().all(Option::is_some) {
            constants.push(
                arena.tuple(
                    fields
                        .into_iter()
                        .map(|field| field.expect("constant tuple field"))
                        .collect(),
                ),
            );
            partial.push(vec![]);
        } else {
            partial.push(fields);
        }
    }
    walk(arena, layout.root, partial, rows, &mut BTreeMap::new())
        .into_iter()
        .map(|(mut bag, root)| {
            bag.extend(&constants);
            bag.sort();
            (bag, root)
        })
        .collect()
}

fn produce(
    arena: &mut Arena,
    columns: &[Variable],
    bag: Bag,
    memo: &mut BTreeMap<(usize, Bag), Id>,
) -> Id {
    fn walk(
        arena: &mut Arena,
        columns: &[Variable],
        index: usize,
        remaining: Bag,
        memo: &mut BTreeMap<(usize, Bag), Id>,
    ) -> Id {
        if index == columns.len() {
            return usize::from(remaining.is_empty());
        }
        let key = (index, remaining.clone());
        if let Some(&root) = memo.get(&key) {
            return root;
        }
        let mut edges = BTreeMap::new();
        for &tuple in remaining.iter().collect::<BTreeSet<_>>() {
            let mut rest = remaining.clone();
            rest.remove(
                rest.iter()
                    .position(|&x| x == tuple)
                    .expect("whole tuple occurrence"),
            );
            edges.insert(tuple, walk(arena, columns, index + 1, rest, memo));
        }
        let root = arena.diagram.node(columns[index], edges);
        memo.insert(key, root);
        root
    }
    walk(arena, columns, 0, bag, memo)
}

impl Current {
    pub fn transport(&mut self, inputs: &[Vec<Position>], outputs: &[Vec<Position>]) {
        assert!(!inputs.is_empty(), "nonempty fixed transport inventory");
        assert_eq!(inputs.len(), outputs.len(), "closed whole-value inventory");
        let width = inputs[0].len();
        assert!(
            inputs.iter().chain(outputs).all(|row| row.len() == width),
            "fixed tuple schema"
        );
        if width == 0 {
            return;
        }
        let removed: BTreeSet<_> = outputs.iter().flatten().cloned().collect();
        assert!(
            inputs
                .iter()
                .flatten()
                .all(|position| !removed.contains(position)),
            "separate captured inputs and outputs"
        );
        let mut arena = self.arena.borrow_mut();
        let columns: Vec<_> = outputs.iter().map(|_| arena.column()).collect();
        let mut captured = vec![];
        let mut tuples = BTreeSet::new();
        for layout in &self.layouts {
            let mut layout = (**layout).clone();
            let rows = inputs
                .iter()
                .map(|row| {
                    row.iter()
                        .map(|position| layout.bindings[position].clone())
                        .collect()
                })
                .collect::<Vec<Vec<_>>>();
            layout
                .bindings
                .retain(|position, _| !removed.contains(position));
            layout.trim(&mut arena);
            let bags = bags(&mut arena, &layout, &rows);
            tuples.extend(bags.keys().flatten().copied());
            captured.push((layout, bags));
        }
        let mut views = BTreeMap::new();
        for (row, &column) in outputs.iter().zip(&columns) {
            for (field, position) in row.iter().enumerate() {
                let cases = tuples
                    .iter()
                    .map(|&tuple| (tuple, arena.tuple_field(tuple, field)))
                    .collect();
                views.insert(position.clone(), View::mapped(column, cases));
            }
        }
        let mut memo = BTreeMap::new();
        let mut layouts = vec![];
        for (mut layout, bags) in captured {
            let mut root = 0;
            for (bag, condition) in bags {
                let generated = produce(&mut arena, &columns, bag, &mut memo);
                let branch = arena.diagram.both(condition, generated);
                root = arena.diagram.either(root, branch);
            }
            layout.root = root;
            layout.bindings.extend(
                views
                    .iter()
                    .map(|(position, view)| (position.clone(), view.clone())),
            );
            layouts.push(Rc::new(layout));
        }
        self.layouts = layouts;
        drop(arena);
        self.normalize();
    }
}
