use super::{Access, LoanId, Loans, Site, Target};
use crate::ir::{
    CheckedProgram,
    capabilities::{Capabilities, Port},
};
use crate::source::Span;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug)]
pub(super) enum Authority {
    Direct,
    Candidate,
    Joined {
        span: Span,
        alternatives: Vec<BTreeSet<LoanId>>,
    },
    Output {
        function: usize,
        port: Port,
        borrowed_inputs: BTreeSet<LoanId>,
    },
}

impl Authority {
    pub(super) fn for_site(site: &Site) -> Self {
        match site {
            Site::Lend(..) | Site::Stored(..) | Site::Output(..) | Site::Join(..) => {
                Self::Candidate
            }
            _ => Self::Direct,
        }
    }
}

impl Loans {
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
        interface: (usize, Port),
        borrowed_inputs: impl IntoIterator<Item = LoanId>,
    ) -> LoanId {
        let (function, port) = interface;
        let id = self.issue(site, access, target, dependencies);
        let borrowed_inputs = borrowed_inputs.into_iter().collect();
        match &mut self.entries[id].authority {
            Authority::Candidate => {
                self.entries[id].authority = Authority::Output {
                    function,
                    port,
                    borrowed_inputs,
                };
                self.revision += 1;
            }
            Authority::Output {
                function: previous,
                port: previous_port,
                borrowed_inputs: previous_inputs,
            } => {
                assert_eq!(*previous, function, "resolved output callee");
                assert_eq!(*previous_port, port, "resolved outgoing port");
                let before = previous_inputs.len();
                previous_inputs.extend(borrowed_inputs);
                self.revision += usize::from(previous_inputs.len() != before);
            }
            Authority::Direct | Authority::Joined { .. } => unreachable!("opaque output authority"),
        }
        id
    }

    pub fn issue_join(
        &mut self,
        span: Span,
        local: Option<usize>,
        alternatives: Vec<BTreeSet<LoanId>>,
    ) -> LoanId {
        // These witnesses describe one evaluation within a function frame.
        // Repeated control-flow sites must not use this correlated authority.
        assert!(alternatives.len() > 1);
        assert!(alternatives.iter().all(|roots| !roots.is_empty()
            && roots.iter().all(|&id| self.access(id) == Access::Exclusive)));
        let site = Site::Join(span, local);
        assert!(
            !self.sites.contains_key(&site),
            "single-evaluation join witness"
        );
        let id = self.issue(
            site,
            Access::Exclusive,
            None,
            alternatives.iter().flat_map(|roots| roots.iter().copied()),
        );
        self.entries[id].authority = Authority::Joined { span, alternatives };
        self.revision += 1;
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
    pub fn permits(
        &self,
        retained: LoanId,
        accessed: LoanId,
        published: Option<&[Capabilities]>,
    ) -> bool {
        fn check(
            loans: &Loans,
            retained: LoanId,
            accessed: LoanId,
            published: Option<&[Capabilities]>,
            visiting: &mut BTreeSet<(LoanId, LoanId)>,
        ) -> bool {
            if retained == accessed || !visiting.insert((retained, accessed)) {
                return false;
            }
            let retained_places = loans.places([retained]);
            let overlaps = loans
                .places([accessed])
                .iter()
                .any(|place| retained_places.iter().any(|other| other.overlaps(place)));
            let permitted = if !overlaps {
                true
            } else if let (
                Authority::Joined {
                    span: left,
                    alternatives: held,
                },
                Authority::Joined {
                    span: right,
                    alternatives: exercised,
                },
            ) = (
                &loans.entries[retained].authority,
                &loans.entries[accessed].authority,
            ) && left == right
            {
                assert_eq!(held.len(), exercised.len(), "synchronized predecessors");
                held.iter().zip(exercised).all(|(held, exercised)| {
                    held.iter().all(|&retained| {
                        exercised
                            .iter()
                            .all(|&accessed| check(loans, retained, accessed, published, visiting))
                    })
                })
            } else if (matches!(loans.entries[accessed].authority, Authority::Direct)
                && !loans.reaches(retained, accessed)
                && !loans.entries[accessed].dependencies.is_empty()
                && loans.entries[accessed].dependencies.iter().all(|&parent| {
                    parent == retained || check(loans, retained, parent, published, visiting)
                }))
                || (matches!(loans.entries[retained].authority, Authority::Direct)
                    && !loans.entries[retained].dependencies.is_empty()
                    && loans.entries[retained].dependencies.iter().all(|&parent| {
                        // Only disjointness transports to retained descendants:
                        // one-way child permission would invent sibling access.
                        check(loans, parent, accessed, published, visiting)
                            && check(loans, accessed, parent, published, visiting)
                    }))
                || match &loans.entries[retained].authority {
                    Authority::Output { function, port, .. }
                        if published
                            .is_some_and(|facts| facts[*function].derived.contains(port)) =>
                    {
                        // Checked transport preserves disjointness from every
                        // eligible source, including a correlated joined input.
                        let sources = loans.candidate_sources(retained);
                        !sources.is_empty()
                            && sources.iter().all(|&source| {
                                check(loans, source, accessed, published, visiting)
                                    && check(loans, accessed, source, published, visiting)
                            })
                    }
                    _ => false,
                }
            {
                true
            } else if let Authority::Joined { alternatives, .. } =
                &loans.entries[retained].authority
            {
                alternatives
                    .iter()
                    .flatten()
                    .all(|&retained| check(loans, retained, accessed, published, visiting))
            } else if let Authority::Joined { alternatives, .. } =
                &loans.entries[accessed].authority
            {
                alternatives
                    .iter()
                    .flatten()
                    .all(|&accessed| check(loans, retained, accessed, published, visiting))
            } else if loans.reaches(retained, accessed) {
                // Stable sites and dependency cycles do not establish ancestry.
                false
            } else {
                match &loans.entries[accessed].authority {
                    Authority::Direct => false,
                    Authority::Output {
                        function,
                        port,
                        borrowed_inputs,
                    } => {
                        let sources = loans.candidate_sources(accessed);
                        published.is_some_and(|facts| facts[*function].derived.contains(port))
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
                    Authority::Joined { .. } => unreachable!("joined authority handled above"),
                }
            };
            visiting.remove(&(retained, accessed));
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
        published: &[Capabilities],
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
            let sources = match &self.entries[id].authority {
                Authority::Direct | Authority::Joined { .. } => {
                    self.entries[id].dependencies.clone()
                }
                Authority::Output { function, port, .. }
                    if published[*function].derived.contains(port) =>
                {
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

    pub(super) fn check_authority_roots(
        &self,
        locals: usize,
        program: &CheckedProgram,
        function: usize,
    ) {
        for (site, &id) in &self.sites {
            if let Site::Join(span, local) = site {
                let Authority::Joined {
                    span: witness,
                    alternatives,
                } = &self.entries[id].authority
                else {
                    unreachable!("joined capability witness");
                };
                assert_eq!(span, witness, "resolved join witness");
                assert!(
                    alternatives.len() > 1
                        && alternatives.iter().all(|roots| {
                            !roots.is_empty()
                                && roots.iter().all(|&source| {
                                    source < id && self.access(source) == Access::Exclusive
                                })
                        }),
                    "earlier exclusive predecessor capabilities"
                );
                if let Some(local) = local {
                    assert!(*local < locals);
                    assert!(
                        program.functions[function].locals[*local]
                            .ty
                            .borrow()
                            .is_some_and(|(_, access)| access == Access::Exclusive)
                    );
                }
            }
        }
        for loan in &self.entries {
            if let Authority::Output {
                function,
                port,
                borrowed_inputs,
            } = &loan.authority
            {
                assert!(
                    *function < program.functions.len(),
                    "resolved output callee"
                );
                let leaf = match port {
                    Port::Result(path) => program
                        .borrow_components(&program.signatures[*function].result)
                        .into_iter()
                        .find_map(|(component, leaf)| (component == *path).then_some(leaf)),
                    Port::Slot(incoming) => Some(program.incoming_type(*function, incoming)),
                }
                .expect("resolved outgoing descriptor port");
                assert_eq!(
                    leaf.borrow().expect("outgoing descriptor").1,
                    loan.access,
                    "outgoing port access"
                );
                assert!(
                    borrowed_inputs.iter().all(|id| {
                        *id < self.entries.len() && self.access(*id) == Access::Exclusive
                    }),
                    "exclusive borrowed input authority"
                );
            }
        }
    }
}
