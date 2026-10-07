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
    dependencies: BTreeSet<LoanId>,
    authority: Authority,
}

#[derive(Clone, Debug)]
enum Authority {
    Direct,
    Candidate,
    Output {
        function: usize,
        borrowed_inputs: BTreeSet<LoanId>,
    },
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
                    dependencies: BTreeSet::new(),
                    authority: match site {
                        Site::Lend(..) | Site::Stored(..) | Site::Output(..) => {
                            Authority::Candidate
                        }
                        _ => Authority::Direct,
                    },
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
            if parent != id && self.entries[id].dependencies.insert(parent) {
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
            pending.extend(&self.entries[id].dependencies);
        }
        false
    }

    pub fn issue_output(
        &mut self,
        site: Site,
        access: Access,
        target: Option<Target>,
        dependencies: impl IntoIterator<Item = LoanId>,
        function: usize,
        borrowed_inputs: impl IntoIterator<Item = LoanId>,
    ) -> LoanId {
        let id = self.issue(site, access, target, dependencies);
        let borrowed_inputs = borrowed_inputs.into_iter().collect();
        match &mut self.entries[id].authority {
            Authority::Candidate => {
                self.entries[id].authority = Authority::Output {
                    function,
                    borrowed_inputs,
                };
                self.revision += 1;
            }
            Authority::Output {
                function: previous,
                borrowed_inputs: previous_inputs,
            } => {
                assert_eq!(*previous, function, "resolved output callee");
                let before = previous_inputs.len();
                previous_inputs.extend(borrowed_inputs);
                self.revision += usize::from(previous_inputs.len() != before);
            }
            Authority::Direct => unreachable!("opaque output authority"),
        }
        id
    }

    fn candidate_sources(&self, id: LoanId) -> BTreeSet<LoanId> {
        let mut sources = BTreeSet::new();
        let mut pending = self.entries[id]
            .dependencies
            .iter()
            .copied()
            .collect::<Vec<_>>();
        let mut seen = BTreeSet::new();
        while let Some(source) = pending.pop() {
            if !seen.insert(source) {
                continue;
            }
            if matches!(self.entries[source].authority, Authority::Candidate) {
                pending.extend(&self.entries[source].dependencies);
            } else {
                sources.insert(source);
            }
        }
        sources
    }

    // Retention edges are not lineage. Opaque transport is usable only after
    // the callee proves every outgoing alternative and its own access checks.
    pub fn permits(&self, retained: LoanId, accessed: LoanId, published: Option<&[bool]>) -> bool {
        fn check(
            loans: &Loans,
            retained: LoanId,
            accessed: LoanId,
            published: Option<&[bool]>,
            visiting: &mut BTreeSet<LoanId>,
        ) -> bool {
            if retained == accessed || !visiting.insert(accessed) {
                return false;
            }
            let retained_places = loans.places([retained]);
            let overlaps = loans
                .places([accessed])
                .iter()
                .any(|place| retained_places.iter().any(|other| other.overlaps(place)));
            let permitted = if !overlaps {
                true
            } else if loans.reaches(retained, accessed) {
                // Stable sites and dependency cycles do not establish ancestry.
                false
            } else {
                match &loans.entries[accessed].authority {
                    Authority::Direct => {
                        let parents = &loans.entries[accessed].dependencies;
                        !parents.is_empty()
                            && parents.iter().all(|&parent| {
                                parent == retained
                                    || check(loans, retained, parent, published, visiting)
                            })
                    }
                    Authority::Output {
                        function,
                        borrowed_inputs,
                    } => {
                        let sources = loans.candidate_sources(accessed);
                        published.is_some_and(|facts| facts[*function])
                            && !sources.is_empty()
                            && sources.iter().all(|&source| {
                                // Borrowed root exclusive slots cannot transfer
                                // their current descriptor. Their returned
                                // authority must be a child or disjoint.
                                (source == retained && borrowed_inputs.contains(&source))
                                    || check(loans, retained, source, published, visiting)
                            })
                    }
                    Authority::Candidate => false,
                }
            };
            visiting.remove(&accessed);
            permitted
        }
        check(self, retained, accessed, published, &mut BTreeSet::new())
    }

    pub fn needs_publication(&self, root: LoanId) -> bool {
        let mut pending = vec![root];
        let mut seen = BTreeSet::new();
        while let Some(id) = pending.pop() {
            if !seen.insert(id) {
                continue;
            }
            if matches!(self.entries[id].authority, Authority::Output { .. }) {
                return true;
            }
            pending.extend(&self.entries[id].dependencies);
        }
        false
    }

    pub fn derived_from_inputs(
        &self,
        root: LoanId,
        inputs: &BTreeSet<LoanId>,
        published: &[bool],
    ) -> bool {
        let mut edges = BTreeMap::new();
        let mut pending = vec![root];
        while let Some(id) = pending.pop() {
            if edges.contains_key(&id) {
                continue;
            }
            if inputs.contains(&id) {
                edges.insert(id, BTreeSet::new());
                continue;
            }
            if self.entries[id].access != Access::Exclusive {
                return false;
            }
            let sources = match self.entries[id].authority {
                Authority::Direct => self.entries[id].dependencies.clone(),
                Authority::Output { function, .. } if published[function] => {
                    self.candidate_sources(id)
                }
                _ => return false,
            };
            if sources.is_empty() {
                return false;
            }
            pending.extend(&sources);
            edges.insert(id, sources);
        }
        // Local loop summaries may contain cycles of checked transfers. Every
        // reachable component must still be grounded in an actual input; a
        // closed cycle cannot prove transport by referring to itself.
        let mut grounded = inputs.clone();
        loop {
            let before = grounded.len();
            for (&id, sources) in &edges {
                if sources.iter().any(|source| grounded.contains(source)) {
                    grounded.insert(id);
                }
            }
            if grounded.len() == before {
                return edges.keys().all(|id| grounded.contains(id));
            }
        }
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
            pending.extend(&loan.dependencies);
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
            for &parent in &loan.dependencies {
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
            assert!(loan.dependencies.iter().all(|id| *id < self.entries.len()));
            if let Authority::Output {
                function,
                borrowed_inputs,
            } = &loan.authority
            {
                assert!(
                    *function < program.functions.len(),
                    "resolved output callee"
                );
                assert!(
                    borrowed_inputs.iter().all(|id| {
                        *id < self.entries.len() && self.access(*id) == Access::Exclusive
                    }),
                    "exclusive borrowed input authority"
                );
            }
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
