//! Before-call writable reachability, including references hidden by formal T.
use super::super::{FunctionChecker, inputs::Input};
use crate::{
    ir::{
        Passing, Place, PlaceRoot, Ty,
        borrowing::{Borrowing, Leaf},
        loans::Access,
    },
    source::Span,
};
use std::collections::BTreeSet;

impl FunctionChecker<'_> {
    pub(super) fn mutation_shapes<'a>(
        &mut self,
        inputs: impl IntoIterator<Item = &'a Input>,
        span: Span,
    ) -> BTreeSet<super::super::memory::PresenceWrite> {
        let mut writes = BTreeSet::new();
        let mut pending = Vec::new();
        let mut observed = BTreeSet::new();
        for input in inputs {
            if input.inactive || input.passing == Passing::Shared {
                continue;
            }
            if let Some(graph) = &input.family_graph {
                pending.push((input.actual.clone(), graph.clone()));
            } else if let Ty::Reference {
                access: Access::Exclusive,
                referent,
                ..
            } = &input.actual
            {
                let place = Place {
                    root: PlaceRoot::Through {
                        storage: vec![],
                        loans: input.roots.clone(),
                        positions: input.positions.iter().cloned().collect(),
                        access: Access::Exclusive,
                        holder: None,
                    },
                    fields: vec![],
                };
                writes.extend(self.presence_writes(&place, referent));
            }
        }
        // Owned fields are visited once per captured graph. A Shared edge is a
        // clamp, not permission to search for writable references below it.
        while let Some((ty, graph)) = pending.pop() {
            for (path, leaf) in self.program.borrow_leaves(&ty) {
                let Leaf::Descriptor(Ty::Reference {
                    access: Access::Exclusive,
                    referent,
                    ..
                }) = leaf
                else {
                    continue;
                };
                if !graph.may_contain(&path) {
                    continue;
                }
                let roots = graph.at(&path).to_vec();
                let positions = graph.positions_at(&path).cloned().collect::<Vec<_>>();
                if roots.is_empty() || positions.iter().any(|p| self.capabilities.is_readonly(p)) {
                    continue;
                }
                let place = Place {
                    root: PlaceRoot::Through {
                        storage: vec![],
                        loans: roots,
                        positions,
                        access: Access::Exclusive,
                        holder: None,
                    },
                    fields: vec![],
                };
                // Equal target regions may have different conditional views.
                // Deduplicate observation identities, not just write regions.
                let identity = (
                    referent.clone(),
                    graph.positions_at(&path).cloned().collect::<BTreeSet<_>>(),
                    self.physical(&place),
                );
                if !observed.insert(identity) {
                    continue;
                }
                writes.extend(self.presence_writes(&place, &referent));
                if self.program.contains_borrow(&referent) {
                    let contents: Borrowing = self.contents(&place, &referent, span);
                    pending.push((*referent, contents));
                }
            }
        }
        writes
    }
}
