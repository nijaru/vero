//! Joint queries fold the existing relation. Restricting and interning a fresh
//! full relation for every candidate pair needlessly retains large query worlds.
use super::{Arena, CaseId, Current, Value, diagram::Id, layout::View};
use crate::{check::authority::proof::Proof, ir::capabilities::Position};
use std::collections::BTreeMap;

impl Current {
    pub fn conjunction(
        &self,
        left: &Position,
        right: &Position,
        predicate: impl Fn(&Value, &Value) -> Proof,
    ) -> Proof {
        fn walk(
            arena: &Arena,
            root: Id,
            views: [&View; 2],
            selected: [Option<CaseId>; 2],
            predicate: &impl Fn(&Value, &Value) -> Proof,
            memo: &mut BTreeMap<(Id, [Option<CaseId>; 2]), Proof>,
        ) -> Proof {
            let [a, b] = views;
            let [x, y] = selected;
            assert_ne!(root, 0, "joint queries visit feasible worlds");
            if let (Some(x), Some(y)) = (x, y) {
                return predicate(&arena.cases[x].value, &arena.cases[y].value);
            }
            assert_ne!(root, 1, "every observed choice is in the relation");
            let key = (root, selected);
            if let Some(proof) = memo.get(&key) {
                return proof.clone();
            }
            let node = arena.diagram.get(root);
            let mut proof = Proof::yes();
            for (&atom, &child) in &node.edges {
                let x = if a.column() == Some(node.position) {
                    Some(a.at(atom))
                } else {
                    x
                };
                let y = if b.column() == Some(node.position) {
                    Some(b.at(atom))
                } else {
                    y
                };
                proof = proof.and(&walk(arena, child, views, [x, y], predicate, memo));
                if proof == Proof::no() {
                    break;
                }
            }
            memo.insert(key, proof.clone());
            proof
        }
        let arena = self.arena.borrow();
        let mut proof = Proof::yes();
        let mut found = false;
        for layout in &self.layouts {
            if layout.root == 0 {
                continue;
            }
            let a = &layout.bindings[left];
            let b = &layout.bindings[right];
            let constant = |view: &View| match view {
                View::Constant(case) => Some(*case),
                _ => None,
            };
            found = true;
            proof = proof.and(&walk(
                &arena,
                layout.root,
                [a, b],
                [constant(a), constant(b)],
                &predicate,
                &mut BTreeMap::new(),
            ));
            if proof == Proof::no() {
                break;
            }
        }
        if found { proof } else { Proof::no() }
    }
}
