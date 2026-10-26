//! Closed whole-tuple bag images, preserving the joint external subrelation.
//! Observe the input views in place: copying them into a captured prefix would
//! recreate a distant equality frontier before bag extraction could remove it.
use super::{
    Arena, Current,
    diagram::{Atom, Id, Variable},
    layout::Layout,
    view::View,
};
use crate::ir::capabilities::Position;
use std::{
    collections::{BTreeMap, BTreeSet},
    rc::Rc,
};

type Bag = Vec<Atom>;
type Partial = Vec<Vec<View>>;

fn bags(arena: &mut Arena, layout: &Layout, rows: &[Vec<View>]) -> BTreeMap<Bag, Id> {
    fn walk(
        arena: &mut Arena,
        root: Id,
        partial: Partial,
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
            for fields in &mut partial {
                if fields.is_empty() {
                    continue;
                }
                for field in fields.iter_mut() {
                    *field = field.step(node.position, atom);
                }
                if fields.iter().all(|view| view.constant().is_some()) {
                    let tuple = fields
                        .iter()
                        .map(|field| field.constant().expect("completed tuple field"))
                        .collect();
                    completed.push(arena.tuple(tuple));
                    fields.clear();
                }
            }
            for (mut bag, condition) in walk(arena, next, partial, memo) {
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
        let fields = row.clone();
        if fields.iter().all(|view| view.constant().is_some()) {
            constants.push(
                arena.tuple(
                    fields
                        .into_iter()
                        .map(|field| field.constant().expect("constant tuple field"))
                        .collect(),
                ),
            );
            partial.push(vec![]);
        } else {
            partial.push(fields);
        }
    }
    walk(arena, layout.root, partial, &mut BTreeMap::new())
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
    fn transport_graphs(&mut self, inputs: &[Vec<Position>], outputs: &[Vec<Position>]) {
        let mut arena = self.arena.borrow_mut();
        let mut columns = outputs
            .iter()
            .map(|_| arena.front_column())
            .collect::<Vec<_>>();
        columns.reverse();
        // These labels distinguish simultaneous input occurrences, not runtime
        // objects. Every output field selects the same whole input occurrence.
        let ports = (0..inputs.len())
            .map(|port| arena.source_port(port))
            .collect::<Vec<_>>();
        let generated = produce(&mut arena, &columns, ports.clone(), &mut BTreeMap::new());
        for layout in &mut self.layouts {
            let rows = inputs
                .iter()
                .map(|row| {
                    row.iter()
                        .map(|position| layout.bindings[position].clone())
                        .collect::<Vec<_>>()
                })
                .collect::<Vec<_>>();
            let layout = Rc::make_mut(layout);
            layout.root = arena.diagram.both(layout.root, generated);
            for (row, &column) in outputs.iter().zip(&columns) {
                for (field, position) in row.iter().enumerate() {
                    let cases = ports
                        .iter()
                        .zip(&rows)
                        .map(|(&port, source)| (port, source[field].clone()))
                        .collect();
                    layout
                        .bindings
                        .insert(position.clone(), View::branch(column, cases));
                }
            }
        }
        drop(arena);
        self.normalize(Some(&outputs.iter().flatten().cloned().collect()));
    }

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
        if inputs.len() == 1 {
            // One mandatory opaque occurrence can only retain its descriptor
            // facts. Keep the component functions: materializing the complete
            // tuple would enumerate unrelated choices inside a nested actual T.
            for layout in &mut self.layouts {
                let bindings = inputs[0]
                    .iter()
                    .map(|position| layout.bindings[position].clone())
                    .collect::<Vec<_>>();
                std::rc::Rc::make_mut(layout)
                    .bindings
                    .extend(outputs[0].iter().cloned().zip(bindings));
            }
            self.normalize(Some(&removed));
            return;
        }
        assert!(
            inputs
                .iter()
                .flatten()
                .all(|position| !removed.contains(position)),
            "separate captured inputs and outputs"
        );
        if self.layouts.iter().any(|layout| {
            inputs.iter().any(|row| {
                row.iter()
                    .flat_map(|position| layout.bindings[position].support())
                    .collect::<BTreeSet<_>>()
                    .len()
                    > 1
            })
        }) {
            // A compound row may contain independent internal choices. Preserve
            // those functions rather than enumerating its complete tuple worlds.
            self.transport_graphs(inputs, outputs);
            return;
        }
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
        self.normalize(Some(&removed));
    }
}
