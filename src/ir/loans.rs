use super::Place;
use crate::source::Span;
use std::collections::{BTreeMap, BTreeSet};

pub(crate) type LoanId = usize;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Access {
    Shared,
    Exclusive,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Target {
    Storage(Place),
    Incoming(usize),
    Static,
    Temporary,
}

// Issuance sites are stable across control-flow fixed-point passes. Descriptor
// dependencies and implicit call-local storage access are different loans even
// when they arise from the same source expression.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Site {
    Incoming(Span),
    Literal(Span),
    Descriptor(Span),
    Argument(Span),
}

#[derive(Clone, Debug)]
pub(crate) struct Loan {
    pub access: Access,
    pub target: Option<Target>,
    pub parents: BTreeSet<LoanId>,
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
                let loan = &self.entries[id];
                assert_eq!(loan.access, access, "stable loan access");
                assert_eq!(loan.target, target, "stable loan storage");
                id
            }
            None => {
                let id = self.entries.len();
                self.entries.push(Loan {
                    access,
                    target,
                    parents: BTreeSet::new(),
                });
                self.sites.insert(site, id);
                self.revision += 1;
                id
            }
        };
        for parent in parents {
            assert!(parent < self.entries.len(), "resolved parent loan");
            // Repeated descriptors at one loop site summarize successive runtime
            // instances. Preserve earlier dependencies, not a self-parent edge.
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

    fn targets(&self, roots: &[LoanId]) -> Vec<&Target> {
        let mut pending = roots.to_vec();
        let mut seen = BTreeSet::new();
        let mut targets = Vec::new();
        while let Some(id) = pending.pop() {
            if !seen.insert(id) {
                continue;
            }
            let loan = &self.entries[id];
            if let Some(target) = &loan.target {
                targets.push(target);
            }
            pending.extend(&loan.parents);
        }
        targets
    }

    pub fn places(&self, roots: &[LoanId]) -> Vec<&Place> {
        self.targets(roots)
            .into_iter()
            .filter_map(|target| match target {
                Target::Storage(place) => Some(place),
                Target::Incoming(_) | Target::Static | Target::Temporary => None,
            })
            .collect()
    }

    pub fn temporary(&self, roots: &[LoanId]) -> bool {
        self.targets(roots)
            .iter()
            .any(|target| matches!(target, Target::Temporary))
    }

    pub fn check_roots(&self, locals: usize, parameters: usize) {
        for loan in &self.entries {
            assert!(loan.parents.iter().all(|id| *id < self.entries.len()));
            match &loan.target {
                Some(Target::Storage(place)) => assert!(place.local < locals),
                Some(Target::Incoming(parameter)) => assert!(*parameter < parameters),
                Some(Target::Static | Target::Temporary) | None => {}
            }
        }
    }
}
