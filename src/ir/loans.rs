use super::{CheckedProgram, Place, PlaceRoot, borrowing::Component, incoming::Incoming};
use crate::source::Span;
use std::collections::{BTreeMap, BTreeSet};

pub(crate) type LoanId = usize;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Access {
    Shared,
    Exclusive,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Target {
    Storage(Place),
    Incoming(Incoming),
    Static,
    Temporary,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Site {
    Incoming(Incoming),
    Literal(Span),
    Descriptor(Span),
    Argument(Span),
    Prepared(Span),
    Borrow(Span),
    Output(Span, usize),
    Lend(Span, usize, Incoming, Vec<Component>),
    Stored(Span, usize, usize),
}

#[derive(Clone, Debug)]
pub(crate) struct Loan {
    pub access: Access,
    targets: BTreeSet<Target>,
    parents: BTreeSet<LoanId>,
}

#[derive(Default)]
pub(crate) struct Loans {
    entries: Vec<Loan>,
    sites: BTreeMap<Site, LoanId>,
    revision: usize,
}

impl Loans {
    pub fn issue(
        &mut self,
        site: Site,
        access: Access,
        target: Option<Target>,
        parents: impl IntoIterator<Item = LoanId>,
    ) -> LoanId {
        let id = match self.sites.get(&site) {
            Some(&id) => {
                assert_eq!(self.entries[id].access, access, "stable loan access");
                id
            }
            None => {
                let id = self.entries.len();
                self.entries.push(Loan {
                    access,
                    targets: BTreeSet::new(),
                    parents: BTreeSet::new(),
                });
                self.sites.insert(site, id);
                self.revision += 1;
                id
            }
        };
        if let Some(target) = target
            && self.entries[id].targets.insert(target)
        {
            self.revision += 1;
        }
        for parent in parents {
            assert!(parent < self.entries.len(), "resolved parent loan");
            // A site summarizes loop instances, not a unique runtime token.
            if parent != id && self.entries[id].parents.insert(parent) {
                self.revision += 1;
            }
        }
        id
    }

    pub fn revision(&self) -> usize {
        self.revision
    }
    pub fn access(&self, id: LoanId) -> Access {
        self.entries[id].access
    }

    fn reaches(&self, child: LoanId, parent: LoanId) -> bool {
        let mut pending = vec![child];
        let mut seen = BTreeSet::new();
        while let Some(id) = pending.pop() {
            if !seen.insert(id) {
                continue;
            }
            if id == parent {
                return true;
            }
            pending.extend(&self.entries[id].parents);
        }
        false
    }

    // Only strict, acyclic lineage can exempt a retained parent holder. Equal
    // site IDs and cycles do not prove that two runtime capabilities coincide.
    pub fn ancestor(&self, parent: LoanId, child: LoanId) -> bool {
        parent != child && self.reaches(child, parent) && !self.reaches(parent, child)
    }

    pub fn targets(&self, roots: impl IntoIterator<Item = LoanId>) -> Vec<&Target> {
        let mut pending = roots.into_iter().collect::<Vec<_>>();
        let mut seen = BTreeSet::new();
        let mut targets = Vec::new();
        while let Some(id) = pending.pop() {
            if !seen.insert(id) {
                continue;
            }
            let loan = &self.entries[id];
            for target in &loan.targets {
                targets.push(target);
                if let Target::Storage(Place {
                    root: PlaceRoot::Through { loans, .. },
                    ..
                }) = target
                {
                    pending.extend(loans);
                }
            }
            pending.extend(&loan.parents);
        }
        targets
    }

    pub fn places(&self, roots: impl IntoIterator<Item = LoanId>) -> Vec<Place> {
        let mut places = BTreeSet::new();
        for id in roots {
            self.project(id, &[], &mut BTreeSet::new(), &mut places);
        }
        places.into_iter().collect()
    }

    pub fn resolve(&self, place: &Place) -> Vec<Place> {
        match &place.root {
            PlaceRoot::Through { loans, .. } => {
                let mut places = BTreeSet::new();
                for &id in loans {
                    self.project(id, &place.fields, &mut BTreeSet::new(), &mut places);
                }
                places.into_iter().collect()
            }
            _ => vec![place.clone()],
        }
    }

    fn project(
        &self,
        id: LoanId,
        suffix: &[Component],
        visiting: &mut BTreeSet<LoanId>,
        places: &mut BTreeSet<Place>,
    ) {
        if !visiting.insert(id) {
            return;
        }
        let loan = &self.entries[id];
        // Static is one possible value, not an address-bearing projection.
        // A stable site may acquire real parents after an empty loop iteration.
        if !loan
            .targets
            .iter()
            .any(|target| matches!(target, Target::Storage(_) | Target::Incoming(_)))
        {
            for &parent in &loan.parents {
                self.project(parent, suffix, visiting, places);
            }
        }
        for target in &loan.targets {
            match target {
                Target::Storage(place) => {
                    let mut fields = place.fields.clone();
                    fields.extend_from_slice(suffix);
                    if let PlaceRoot::Through { loans, .. } = &place.root {
                        for &parent in loans {
                            self.project(parent, &fields, visiting, places);
                        }
                    } else {
                        places.insert(Place {
                            root: place.root.clone(),
                            fields,
                        });
                    }
                }
                Target::Incoming(incoming) => {
                    places.insert(Place {
                        root: PlaceRoot::Incoming(incoming.clone()),
                        fields: suffix.to_vec(),
                    });
                }
                Target::Static | Target::Temporary => {}
            }
        }
        visiting.remove(&id);
    }

    pub fn temporary(&self, roots: impl IntoIterator<Item = LoanId>) -> bool {
        self.targets(roots)
            .iter()
            .any(|target| matches!(target, Target::Temporary))
    }

    pub fn check_roots(&self, locals: usize, program: &CheckedProgram, function: usize) {
        for loan in &self.entries {
            assert!(loan.parents.iter().all(|id| *id < self.entries.len()));
            for target in &loan.targets {
                match target {
                    Target::Storage(place) => match &place.root {
                        PlaceRoot::Local(id) => assert!(*id < locals),
                        PlaceRoot::Through { loans, holder, .. } => {
                            assert!(loans.iter().all(|id| *id < self.entries.len()));
                            assert!(holder.as_ref().is_none_or(|holder| holder.local < locals));
                        }
                        PlaceRoot::Incoming(incoming) => {
                            program.incoming_type(function, incoming);
                        }
                        PlaceRoot::Temporary(_) => {}
                    },
                    Target::Incoming(incoming) => {
                        program.incoming_type(function, incoming);
                    }
                    Target::Static | Target::Temporary => {}
                }
            }
        }
    }
}
