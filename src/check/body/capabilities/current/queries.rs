//! Joint queries fold the relation and residual observation functions together.
//! No restricted full worlds are interned just to ask a predicate.
use super::{
    Arena, Case, Current, Value,
    diagram::Id,
    view::{MemoKey, View},
};
use crate::{check::authority::proof::Proof, ir::capabilities::Position};
use std::collections::{BTreeMap, BTreeSet};

impl Current {
    pub fn conjunction(
        &self,
        left: &Position,
        right: &Position,
        predicate: impl Fn(&Value, &Value) -> Proof,
    ) -> Proof {
        self.conjunction_cases(left, right, |a, b| predicate(&a.value, &b.value))
    }

    pub fn roles_conjunction(
        &self,
        left: &Position,
        right: &Position,
        predicate: impl Fn(
            &Value,
            Option<&BTreeSet<Position>>,
            &Value,
            Option<&BTreeSet<Position>>,
        ) -> Proof,
    ) -> Proof {
        self.conjunction_cases(left, right, |a, b| {
            predicate(&a.value, a.roles.as_ref(), &b.value, b.roles.as_ref())
        })
    }

    fn conjunction_cases(
        &self,
        left: &Position,
        right: &Position,
        predicate: impl Fn(&Case, &Case) -> Proof,
    ) -> Proof {
        fn walk(
            arena: &Arena,
            root: Id,
            views: [View; 2],
            predicate: &impl Fn(&Case, &Case) -> Proof,
            memo: &mut BTreeMap<(Id, [MemoKey; 2]), Proof>,
        ) -> Proof {
            assert_ne!(root, 0, "joint queries visit feasible worlds");
            if let (Some(a), Some(b)) = (views[0].constant(), views[1].constant()) {
                return predicate(arena.descriptor(a), arena.descriptor(b));
            }
            assert_ne!(root, 1, "every observed choice is in the relation");
            let key = (root, views.each_ref().map(View::memo_key));
            if let Some(proof) = memo.get(&key) {
                return proof.clone();
            }
            let node = arena.diagram.get(root);
            let mut proof = Proof::yes();
            for (&atom, &next) in &node.edges {
                let residual = views.each_ref().map(|view| view.step(node.position, atom));
                proof = proof.and(&walk(arena, next, residual, predicate, memo));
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
            found = true;
            proof = proof.and(&walk(
                &arena,
                layout.root,
                [
                    layout.bindings[left].clone(),
                    layout.bindings[right].clone(),
                ],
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
