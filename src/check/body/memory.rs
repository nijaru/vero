use super::{FunctionChecker, State};
use crate::ir::{
    Place, PlaceRoot, Ty,
    borrowing::{Borrowing, Component},
    incoming::Incoming,
    loans::{LoanId, Site, Target},
};
use crate::source::{Result, Span};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, PartialEq, Eq)]
pub(super) struct Snapshot {
    pub locals: BTreeMap<usize, State>,
    pub incoming: BTreeMap<Incoming, Borrowing>,
    pub temporaries: BTreeMap<Span, Borrowing>,
}

impl FunctionChecker<'_> {
    pub(super) fn snapshot(&self) -> Snapshot {
        Snapshot {
            locals: self.states.clone(),
            incoming: self.incoming_contents.clone(),
            temporaries: self.temporary_contents.clone(),
        }
    }

    pub(super) fn restore(&mut self, snapshot: Snapshot) {
        self.states = snapshot.locals;
        self.incoming_contents = snapshot.incoming;
        self.temporary_contents = snapshot.temporaries;
    }

    pub(super) fn seed_incoming(&mut self, incoming: &Incoming) {
        if self.incoming_contents.contains_key(incoming) {
            return;
        }
        let Ty::Reference { referent, .. } = self.program.incoming_type(self.function, incoming)
        else {
            panic!("borrowing contents belong to referenced storage");
        };
        let mut contents = Borrowing::default();
        for (path, leaf) in self.program.borrow_components(&referent) {
            let source = incoming.contents(&path);
            let root = self.loans.issue(
                Site::Incoming(source.clone()),
                leaf.borrow().expect("stored descriptor").1,
                Some(Target::Incoming(source)),
                [],
            );
            contents.insert(path, [root]);
        }
        self.incoming_contents.insert(incoming.clone(), contents);
    }

    pub(super) fn contents(&mut self, place: &Place, ty: &Ty) -> Borrowing {
        if !self.program.contains_borrow(ty) {
            return Borrowing::default();
        }
        let mut contents = Borrowing::default();
        for target in self.loans.resolve(place) {
            let stored = match &target.root {
                PlaceRoot::Local(local) => &self.states[local].borrowing,
                PlaceRoot::Incoming(incoming) => {
                    self.seed_incoming(incoming);
                    &self.incoming_contents[incoming]
                }
                PlaceRoot::Temporary(owner) => &self.temporary_contents[owner],
                PlaceRoot::Through { .. } => unreachable!("canonical memory address"),
            };
            contents.merge(&stored.subtree(&target.fields));
        }
        contents
    }

    // Reachability retains dependencies, not authority lineage. Loading an
    // inner descriptor does not make it a child of the outer reference.
    pub(super) fn retained_loans(&self, roots: impl IntoIterator<Item = LoanId>) -> Vec<LoanId> {
        let mut pending = roots.into_iter().collect::<Vec<_>>();
        let mut retained = BTreeSet::new();
        while let Some(root) = pending.pop() {
            if !retained.insert(root) {
                continue;
            }
            for target in self.loans.places([root]) {
                let contents = match &target.root {
                    PlaceRoot::Local(local) => self.states.get(local).map(|state| &state.borrowing),
                    PlaceRoot::Incoming(incoming) => self.incoming_contents.get(incoming),
                    PlaceRoot::Temporary(owner) => self.temporary_contents.get(owner),
                    PlaceRoot::Through { .. } => unreachable!("canonical memory address"),
                };
                if let Some(contents) = contents {
                    pending.extend(contents.subtree(&target.fields).loans());
                }
            }
        }
        retained.into_iter().collect()
    }

    pub(super) fn store_contents(
        &mut self,
        destination: &Place,
        path: &[Component],
        value: &Borrowing,
        weak: bool,
        span: Span,
    ) -> Result<()> {
        self.check_storage_retention(destination, self.retained_loans(value.loans()), span)?;
        let targets = self.loans.resolve(destination);
        let uncertain = weak || targets.len() != 1;
        let mut changed = BTreeSet::new();
        for target in targets {
            let mut prefix = target.fields;
            prefix.extend_from_slice(path);
            let strong = !uncertain
                && !prefix
                    .iter()
                    .any(|part| matches!(part, Component::Element | Component::Variant(_)));
            let stored = match target.root {
                PlaceRoot::Local(local) => {
                    changed.insert(local);
                    &mut self
                        .states
                        .get_mut(&local)
                        .expect("available storage")
                        .borrowing
                }
                PlaceRoot::Incoming(incoming) => {
                    self.seed_incoming(&incoming);
                    // External identities summarize possible runtime memory.
                    let stored = self
                        .incoming_contents
                        .get_mut(&incoming)
                        .expect("seeded storage");
                    for (suffix, roots) in value.components() {
                        let mut path = prefix.clone();
                        path.extend_from_slice(suffix);
                        stored.insert(path, roots.iter().copied());
                    }
                    continue;
                }
                PlaceRoot::Temporary(_) => unreachable!("temporary storage is not writable"),
                PlaceRoot::Through { .. } => unreachable!("canonical memory address"),
            };
            if strong {
                stored.replace(&prefix, value);
            } else {
                for (suffix, roots) in value.components() {
                    let mut path = prefix.clone();
                    path.extend_from_slice(suffix);
                    stored.insert(path, roots.iter().copied());
                }
            }
        }
        for local in changed {
            let ty = self.locals[local].ty.clone();
            let borrowing = self.states[&local].borrowing.clone();
            self.retain_origin_evidence(&ty, &borrowing, false);
            self.require_type(&ty, span)?;
        }
        self.validate_inference(span)
    }
}
