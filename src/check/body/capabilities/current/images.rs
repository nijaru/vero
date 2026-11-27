//! Pointwise images and supplied inventories, not new independent choices.
//! Derivation retains its base Case, including retirement and current roles.
use super::{
    Arena, Case, Current, Value,
    diagram::{Id, Variable},
    view::{MemoKey, View},
};
use crate::ir::capabilities::Position;
use std::{
    collections::{BTreeMap, BTreeSet},
    rc::Rc,
};

// Existentially skip irrelevant coordinates using sets of existing R nodes.
// This read-only frontier is operation-local, not an interned restricted world
// or another authoritative relation. All feasible suffixes remain represented.
fn frontier(arena: &Arena, root: Id, column: Variable, memo: &mut Frontiers) -> BTreeSet<Id> {
    if root == 0 {
        return BTreeSet::new();
    }
    assert_ne!(root, 1, "every image input is defined under the relation");
    if let Some(result) = memo.get(&(root, column)) {
        return result.clone();
    }
    let node = arena.diagram.get(root);
    let result: BTreeSet<Id> = if node.position >= column {
        [root].into()
    } else {
        node.edges
            .values()
            .flat_map(|&next| frontier(arena, next, column, memo))
            .collect()
    };
    memo.insert((root, column), result.clone());
    result
}

type ImageMemo = BTreeMap<(BTreeSet<Id>, Vec<MemoKey>), Option<View>>;
type Frontiers = BTreeMap<(Id, Variable), BTreeSet<Id>>;

fn image(
    arena: &mut Arena,
    mut roots: BTreeSet<Id>,
    views: Vec<View>,
    change: &impl Fn(&[&Case]) -> Case,
    memo: &mut ImageMemo,
    frontiers: &mut Frontiers,
) -> Option<View> {
    roots.remove(&0);
    if roots.is_empty() {
        return None;
    }
    let column = views.iter().filter_map(View::column).min();
    roots = column.map_or_else(BTreeSet::new, |column| {
        roots
            .iter()
            .flat_map(|&root| frontier(arena, root, column, frontiers))
            .collect()
    });
    let key = (
        roots.clone(),
        views.iter().map(View::memo_key).collect::<Vec<_>>(),
    );
    if let Some(result) = memo.get(&key) {
        return result.clone();
    }
    let result = if let Some(column) = column {
        let mut edges = BTreeMap::<_, BTreeSet<Id>>::new();
        for root in roots {
            let node = arena.diagram.get(root);
            assert_eq!(
                node.position, column,
                "the next observed coordinate is defined"
            );
            for (&atom, &next) in &node.edges {
                edges.entry(atom).or_default().insert(next);
            }
        }
        let cases = edges
            .into_iter()
            .filter_map(|(atom, next)| {
                let residual = views.iter().map(|view| view.step(column, atom)).collect();
                image(arena, next, residual, change, memo, frontiers).map(|view| (atom, view))
            })
            .collect();
        Some(View::branch(column, cases))
    } else {
        let ids = views
            .iter()
            .map(|view| view.constant().expect("constant image inputs"))
            .collect::<Vec<_>>();
        let cases = ids
            .iter()
            .map(|&id| arena.descriptor(id))
            .collect::<Vec<_>>();
        let result = change(&cases);
        Some(View::Constant(arena.case(result)))
    };
    memo.insert(key, result.clone());
    result
}

fn supplied(cases: &[&Case], roles: Option<BTreeSet<Position>>) -> Case {
    if cases.len() == 1 {
        let mut case = cases[0].clone();
        case.roles = roles;
        return case;
    }
    let mut value = Value::supplied(&cases.iter().map(|case| &case.value).collect::<Vec<_>>());
    value.validity = crate::check::validity::Validity::alternatives(
        cases
            .iter()
            .filter(|case| !case.retired)
            .map(|case| (&case.value.validity, case.value.supply.is_absent())),
    );
    Case {
        value,
        retired: cases.iter().all(|case| case.retired),
        roles,
    }
}

impl Current {
    pub fn derive(
        &mut self,
        destination: Position,
        base: &Position,
        dependencies: &[Position],
        change: impl Fn(&mut Value, &[&Value]),
    ) {
        let sources = std::iter::once(base.clone())
            .chain(dependencies.iter().cloned())
            .collect::<Vec<_>>();
        self.image(destination, &sources, |cases| {
            let mut result = cases[0].clone();
            let dependencies = cases[1..]
                .iter()
                .map(|case| &case.value)
                .collect::<Vec<_>>();
            change(&mut result.value, &dependencies);
            result
        });
    }

    pub fn selected_sources(
        &self,
        selector: &Position,
        select: &impl Fn(&Value) -> Vec<usize>,
    ) -> std::collections::BTreeSet<usize> {
        let arena = self.arena.borrow();
        let mut cases = std::collections::BTreeSet::new();
        let mut memo = BTreeMap::new();
        for layout in &self.layouts {
            cases.extend(layout.bindings[selector].domain(&arena, layout.root, &mut memo));
        }
        cases
            .into_iter()
            .flat_map(|case| select(&arena.descriptor(case).value))
            .collect()
    }

    pub fn choose(
        &mut self,
        destination: Position,
        selector: &Position,
        sources: &[Position],
        observe: bool,
        select: impl Fn(&Value) -> Vec<usize>,
    ) {
        let inputs = std::iter::once(selector.clone())
            .chain(sources.iter().cloned())
            .collect::<Vec<_>>();
        self.image(destination, &inputs, |cases| {
            let indices = select(&cases[0].value);
            assert!(!indices.is_empty(), "a routed descriptor has suppliers");
            let selected = indices.iter().map(|&i| cases[i + 1]).collect::<Vec<_>>();
            let roles = observe.then(|| {
                indices
                    .iter()
                    .flat_map(|&i| {
                        cases[i + 1]
                            .roles
                            .clone()
                            .unwrap_or_else(|| [sources[i].clone()].into())
                    })
                    .collect()
            });
            supplied(&selected, roles)
        });
    }

    // Keep one pending outcome across an overlay of a fixed new member. The
    // two rows already exist and stay attached to that same selector; this
    // does not enumerate combinations of independent choices in a population.
    pub fn overlay_pending_member(&mut self, destination: &Position, incoming: &Position) -> bool {
        let [layout] = self.layouts.as_mut_slice() else {
            return false;
        };
        let Some(incoming) = layout.bindings[incoming].constant() else {
            return false;
        };
        let old = &layout.bindings[destination];
        let View::Choice { column, cases } = old else {
            return false;
        };
        if cases.len() != 2
            || cases.values().any(|case| case.constant().is_none())
            || !self
                .discriminants
                .keys()
                .any(|position| layout.bindings[position].column() == Some(*column))
        {
            return false;
        }
        let mut arena = self.arena.borrow_mut();
        let updated = old.map(&mut |id| {
            let mut result = supplied(&[arena.descriptor(id), arena.descriptor(incoming)], None);
            result.value.derived = result.value.derived.and(result.value.supply.when_present());
            arena.case(result)
        });
        Rc::make_mut(layout)
            .bindings
            .insert(destination.clone(), updated);
        drop(arena);
        self.normalize(Some(&[destination.clone()].into()));
        true
    }

    // Inventory aggregation is commutative. Fold reduced images rather than
    // retaining an entire supplier tuple as recursive memo state; visit related
    // supports together so independent permutations can collapse independently.
    pub fn supplied(&mut self, destination: Position, sources: &[Position]) {
        assert!(!sources.is_empty(), "a supplied inventory is nonempty");
        let mut arena = self.arena.borrow_mut();
        let mut frontiers = BTreeMap::new();
        for layout in &mut self.layouts {
            let mut views = sources
                .iter()
                .map(|source| layout.bindings[source].clone())
                .collect::<Vec<_>>();
            views.sort_by_cached_key(View::support);
            let mut result = views[0].map(&mut |id| {
                let case = supplied(&[arena.descriptor(id)], None);
                arena.case(case)
            });
            for view in &views[1..] {
                // Both original roots remain alive for this operation-local memo.
                result = image(
                    &mut arena,
                    [layout.root].into(),
                    vec![result.clone(), view.clone()],
                    &|cases| supplied(cases, None),
                    &mut BTreeMap::new(),
                    &mut frontiers,
                )
                .expect("coexisting supplied observations");
            }
            Rc::make_mut(layout)
                .bindings
                .insert(destination.clone(), result);
        }
        drop(arena);
        self.normalize(Some(&[destination].into()));
    }

    pub(super) fn image(
        &mut self,
        destination: Position,
        sources: &[Position],
        change: impl Fn(&[&Case]) -> Case,
    ) {
        let mut arena = self.arena.borrow_mut();
        let mut memo = BTreeMap::new();
        let mut frontiers = BTreeMap::new();
        // Keep the roots alive while memo keys refer to their residual nodes,
        // including when destination replaces one of its own source bindings.
        let snapshots = self
            .layouts
            .iter()
            .map(|layout| {
                sources
                    .iter()
                    .map(|source| layout.bindings[source].clone())
                    .collect::<Vec<_>>()
            })
            .collect::<Vec<_>>();
        for (layout, views) in self.layouts.iter_mut().zip(&snapshots) {
            let result = image(
                &mut arena,
                [layout.root].into(),
                views.clone(),
                &change,
                &mut memo,
                &mut frontiers,
            )
            .expect("image sources coexist in the current relation");
            Rc::make_mut(layout)
                .bindings
                .insert(destination.clone(), result);
        }
        drop(arena);
        self.normalize(Some(&[destination].into()));
    }
}
