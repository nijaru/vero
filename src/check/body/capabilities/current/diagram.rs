use std::collections::{BTreeMap, BTreeSet};

pub(super) type Id = usize;
pub(super) type Atom = usize;
// Logical choices, not object identities. Current equality observes their values,
// never these arena-local names or the allocator's history.
pub(super) type Variable = usize;

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Node {
    pub position: Variable,
    pub edges: BTreeMap<Atom, Id>,
}

// Zero is false; one is the single empty assignment. Coordinates are explicit:
// equal children do not justify removing a coordinate and admitting future atoms.
#[derive(Default)]
pub(super) struct Diagram {
    nodes: Vec<Node>,
    interned: BTreeMap<Node, Id>,
    products: BTreeMap<(Id, Id), Id>,
    unions: BTreeMap<(Id, Id), Id>,
}

impl Diagram {
    pub fn get(&self, root: Id) -> &Node {
        &self.nodes[root - 2]
    }

    pub fn node(&mut self, position: Variable, mut edges: BTreeMap<Atom, Id>) -> Id {
        edges.retain(|_, child| *child != 0);
        if edges.is_empty() {
            return 0;
        }
        let node = Node { position, edges };
        if let Some(&id) = self.interned.get(&node) {
            return id;
        }
        let id = self.nodes.len() + 2;
        self.nodes.push(node.clone());
        self.interned.insert(node, id);
        id
    }

    pub fn literal(&mut self, position: Variable, atom: Atom) -> Id {
        self.node(position, [(atom, 1)].into())
    }

    pub fn either(&mut self, a: Id, b: Id) -> Id {
        if a == 0 || a == b {
            return b;
        }
        if b == 0 {
            return a;
        }
        let key = (a.min(b), a.max(b));
        if let Some(&result) = self.unions.get(&key) {
            return result;
        }
        assert!(
            a >= 2 && b >= 2,
            "union operands have the same live coordinates"
        );
        let first = self.get(a).clone();
        let second = self.get(b).clone();
        assert_eq!(first.position, second.position, "union live coordinates");
        let mut edges = first.edges;
        for (atom, next) in second.edges {
            let previous = edges.get(&atom).copied().unwrap_or(0);
            edges.insert(atom, self.either(previous, next));
        }
        let result = self.node(first.position, edges);
        self.unions.insert(key, result);
        result
    }

    pub fn both(&mut self, a: Id, b: Id) -> Id {
        if a == 0 || b == 0 {
            return 0;
        }
        if a == 1 || a == b {
            return b;
        }
        if b == 1 {
            return a;
        }
        let key = (a.min(b), a.max(b));
        if let Some(&result) = self.products.get(&key) {
            return result;
        }
        let mut first = self.get(a).clone();
        let mut second = self.get(b).clone();
        let mut other_root = b;
        if first.position > second.position {
            std::mem::swap(&mut first, &mut second);
            other_root = a;
        }
        let edges = first
            .edges
            .into_iter()
            .filter_map(|(atom, next)| {
                let other = if first.position == second.position {
                    second.edges.get(&atom).copied().unwrap_or(0)
                } else {
                    other_root
                };
                let child = self.both(next, other);
                (child != 0).then_some((atom, child))
            })
            .collect();
        let result = self.node(first.position, edges);
        self.products.insert(key, result);
        result
    }

    pub fn exists(&mut self, root: Id, removed: &BTreeSet<Variable>) -> Id {
        fn walk(
            d: &mut Diagram,
            root: Id,
            removed: &BTreeSet<Variable>,
            memo: &mut BTreeMap<Id, Id>,
        ) -> Id {
            if root < 2 {
                return root;
            }
            if let Some(&result) = memo.get(&root) {
                return result;
            }
            let node = d.get(root).clone();
            let edges: BTreeMap<_, _> = node
                .edges
                .into_iter()
                .map(|(atom, child)| (atom, walk(d, child, removed, memo)))
                .collect();
            let result = if removed.contains(&node.position) {
                edges
                    .into_values()
                    .fold(0, |root, child| d.either(root, child))
            } else {
                d.node(node.position, edges)
            };
            memo.insert(root, result);
            result
        }
        if removed.is_empty() {
            root
        } else {
            walk(self, root, removed, &mut BTreeMap::new())
        }
    }

    pub fn restrict(&mut self, root: Id, position: Variable, allowed: &BTreeSet<Atom>) -> Id {
        fn walk(
            d: &mut Diagram,
            root: Id,
            position: Variable,
            allowed: &BTreeSet<Atom>,
            memo: &mut BTreeMap<Id, Id>,
        ) -> Id {
            if root < 2 {
                return root;
            }
            if let Some(&result) = memo.get(&root) {
                return result;
            }
            let node = d.get(root).clone();
            let result = if node.position > position {
                root
            } else {
                let edges = node
                    .edges
                    .into_iter()
                    .filter_map(|(atom, child)| {
                        if node.position == position {
                            allowed.contains(&atom).then_some((atom, child))
                        } else {
                            Some((atom, walk(d, child, position, allowed, memo)))
                        }
                    })
                    .collect();
                d.node(node.position, edges)
            };
            memo.insert(root, result);
            result
        }
        walk(self, root, position, allowed, &mut BTreeMap::new())
    }

    pub fn domains(&self, root: Id) -> BTreeMap<Variable, BTreeSet<Atom>> {
        let mut pending = vec![root];
        let mut seen = BTreeSet::new();
        let mut domains = BTreeMap::<_, BTreeSet<_>>::new();
        while let Some(id) = pending.pop() {
            if id < 2 || !seen.insert(id) {
                continue;
            }
            let node = self.get(id);
            domains
                .entry(node.position)
                .or_default()
                .extend(node.edges.keys().copied());
            pending.extend(node.edges.values().copied());
        }
        domains
    }
}
