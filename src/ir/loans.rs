mod outputs;

use super::{CheckedProgram, Place, PlaceRoot, borrowing::Component, incoming::Incoming};
use crate::{ir::origins::Origin, source::Span};
use outputs::Output;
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
    // Retains an enclosing owner without identifying the actual referent
    // subobject. Access conflicts cover that owner; shape queries do not.
    Enclosing(Place),
    Incoming(Incoming),
    Static,
    Lifetime(Origin),
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Site {
    Incoming(Incoming),
    Literal(Span),
    Descriptor(Span),
    Lifetime(Span, Vec<Component>, Origin),
    Borrow(Span),
    Adjustment(Span),
    Storage(Span, Place),
    Destruction(super::capabilities::CallSite, Place),
    Output(super::capabilities::CallSite, usize),
    Lend(
        super::capabilities::CallSite,
        usize,
        Incoming,
        Vec<Component>,
    ),
    Stored(super::capabilities::CallSite, Incoming),
    // Actual suffixes are invocation-local, not declaration paths through T.
    ReachableStored(
        super::capabilities::CallSite,
        Incoming,
        Vec<super::incoming::Step>,
    ),
    ReachableLend(
        super::capabilities::CallSite,
        usize,
        Incoming,
        Vec<super::incoming::Step>,
        Vec<Component>,
    ),
    Pattern(usize),
    GuardReferent(usize),
    GuardPlace(usize),
}

impl Site {
    pub fn span(&self) -> Option<Span> {
        match self {
            Site::Incoming(_) => None,
            Site::Literal(span)
            | Site::Descriptor(span)
            | Site::Borrow(span)
            | Site::Adjustment(span) => Some(*span),
            Site::Lifetime(span, ..) | Site::Storage(span, ..) => Some(*span),
            Site::Destruction(site, ..)
            | Site::Output(site, ..)
            | Site::Lend(site, ..)
            | Site::Stored(site, ..)
            | Site::ReachableStored(site, ..)
            | Site::ReachableLend(site, ..) => Some(site.span()),
            Site::Pattern(_) | Site::GuardReferent(_) | Site::GuardPlace(_) => None,
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Loan {
    pub access: Access,
    targets: BTreeSet<Target>,
    dependencies: BTreeSet<LoanId>,
    // These retain borrowed descriptor storage, never referent access lineage.
    storage: BTreeSet<LoanId>,
    output: Option<Output>,
}

#[derive(Default)]
pub(crate) struct Loans {
    entries: Vec<Loan>,
    sites: BTreeMap<(Vec<(Span, usize)>, Site), LoanId>,
    choices: Vec<(Span, usize)>,
    revision: usize,
}

impl Loans {
    pub fn enter_candidate(&mut self, group: Span, candidate: usize) {
        self.choices.push((group, candidate));
    }

    pub fn leave_candidate(&mut self) {
        self.choices.pop().expect("active pattern candidate");
    }

    pub fn issue(
        &mut self,
        site: Site,
        access: Access,
        target: Option<Target>,
        parents: impl IntoIterator<Item = LoanId>,
    ) -> LoanId {
        // Distinct complete candidates must not widen one another's issuance
        // sites. A stable path still summarizes loop instances to a fixed point.
        let site = (self.choices.clone(), site);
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
                    storage: BTreeSet::new(),
                    output: None,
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

    pub fn origin(&self, id: LoanId) -> Option<Span> {
        self.sites
            .iter()
            .find_map(|((_, site), &loan)| (loan == id).then(|| site.span()).flatten())
    }

    pub fn retain_storage(&mut self, id: LoanId, storage: impl IntoIterator<Item = LoanId>) {
        for guard in storage {
            assert!(guard < self.entries.len(), "resolved storage guard");
            assert_eq!(
                self.entries[guard].access,
                Access::Shared,
                "storage guards grant no exclusive access"
            );
            if guard != id && self.entries[id].storage.insert(guard) {
                self.revision += 1;
            }
        }
    }

    pub fn storage_guards(&self, roots: impl IntoIterator<Item = LoanId>) -> BTreeSet<LoanId> {
        let mut pending = roots.into_iter().collect::<Vec<_>>();
        let mut seen = BTreeSet::new();
        let mut guards = BTreeSet::new();
        while let Some(id) = pending.pop() {
            if seen.insert(id) {
                guards.extend(&self.entries[id].storage);
                pending.extend(&self.entries[id].storage);
                pending.extend(&self.entries[id].dependencies);
            }
        }
        guards
    }

    pub fn revision(&self) -> usize {
        self.revision
    }
    pub fn access(&self, id: LoanId) -> Access {
        self.entries[id].access
    }

    pub fn targets(&self, roots: impl IntoIterator<Item = LoanId>) -> Vec<&Target> {
        self.walk_targets(roots, false)
    }

    pub fn validity_targets(&self, roots: impl IntoIterator<Item = LoanId>) -> Vec<&Target> {
        self.walk_targets(roots, true)
    }

    fn walk_targets(&self, roots: impl IntoIterator<Item = LoanId>, storage: bool) -> Vec<&Target> {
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
                if let Target::Storage(place) | Target::Enclosing(place) = target
                    && let PlaceRoot::Through { loans, .. } = &place.root
                {
                    pending.extend(loans);
                }
            }
            pending.extend(&loan.dependencies);
            if storage {
                pending.extend(&loan.storage);
            }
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
        // A checked transaction captures one address, not one immutable global
        // loan graph. Replayed issuance may grow those roots' retention.
        if let Some(target) = place.selected_target() {
            return vec![target];
        }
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
        if !loan.targets.iter().any(|target| {
            matches!(
                target,
                Target::Storage(_) | Target::Enclosing(_) | Target::Incoming(_)
            )
        }) {
            for &parent in &loan.dependencies {
                self.project(parent, suffix, visiting, places);
            }
        }
        for target in &loan.targets {
            match target {
                Target::Storage(place) => {
                    let selected = place.selected_target();
                    let place = selected.as_ref().unwrap_or(place);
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
                Target::Enclosing(place) => {
                    let selected = place.selected_target();
                    let place = selected.as_ref().unwrap_or(place);
                    // A subobject address is unknown. Reserve/retain its whole
                    // owner, rather than append a suffix of another type.
                    if let PlaceRoot::Through { loans, .. } = &place.root {
                        for &parent in loans {
                            self.project(parent, &place.fields, visiting, places);
                        }
                    } else {
                        places.insert(place.clone());
                    }
                }
                Target::Incoming(incoming) => {
                    places.insert(Place {
                        root: PlaceRoot::Incoming(incoming.clone()),
                        fields: suffix.to_vec(),
                    });
                }
                Target::Static | Target::Lifetime(_) => {}
            }
        }
        visiting.remove(&id);
    }

    pub fn exact_address(&self, place: &Place) -> bool {
        if place.selected_target().is_some() {
            return true;
        }
        match &place.root {
            PlaceRoot::Through { loans, .. } => !self
                .targets(loans.iter().copied())
                .iter()
                .any(|target| matches!(target, Target::Enclosing(_))),
            _ => true,
        }
    }

    pub fn has_data(&self, roots: impl IntoIterator<Item = LoanId>) -> bool {
        self.targets(roots).iter().any(|target| match target {
            Target::Static | Target::Incoming(_) => true,
            Target::Storage(place) | Target::Enclosing(place) => !self.resolve(place).is_empty(),
            Target::Lifetime(_) => false,
        })
    }

    pub fn check_roots(&self, locals: usize, program: &CheckedProgram, function: usize) {
        self.check_outputs(program);
        program.functions[function]
            .capabilities
            .check_schema(program, function);
        for loan in &self.entries {
            assert!(
                loan.dependencies
                    .iter()
                    .chain(&loan.storage)
                    .all(|id| *id < self.entries.len())
            );
            for target in &loan.targets {
                match target {
                    Target::Storage(place) | Target::Enclosing(place) => match &place.root {
                        PlaceRoot::Local(id) => assert!(*id < locals),
                        PlaceRoot::Through {
                            loans,
                            storage,
                            holder,
                            ..
                        } => {
                            assert!(
                                loans
                                    .iter()
                                    .chain(storage)
                                    .all(|id| *id < self.entries.len())
                            );
                            if let Some(
                                super::borrowing::Holder::Exact(roles)
                                | super::borrowing::Holder::Population(roles),
                            ) = holder
                            {
                                assert!(!roles.is_empty(), "current descriptor holders");
                                for position in roles {
                                    match position {
                                        super::capabilities::Position::Local(id, _) => {
                                            assert!(*id < locals)
                                        }
                                        super::capabilities::Position::Incoming(incoming, _) => {
                                            program.incoming_type(function, incoming);
                                        }
                                        super::capabilities::Position::Temporary(_, _)
                                        | super::capabilities::Position::Member(_, _) => {}
                                        _ => panic!(
                                            "descriptor holders must name canonical current storage"
                                        ),
                                    }
                                }
                            }
                        }
                        PlaceRoot::Incoming(incoming) => {
                            program.incoming_type(function, incoming);
                        }
                        PlaceRoot::Temporary(_) => {}
                        PlaceRoot::Member(scope) => {
                            let mut population = &scope.population;
                            loop {
                                assert!(
                                    !population
                                        .fields
                                        .contains(&super::borrowing::Component::Element),
                                    "finite captured population base"
                                );
                                match &population.root {
                                    PlaceRoot::Member(parent) => population = &parent.population,
                                    PlaceRoot::Local(id) => {
                                        assert!(*id < locals);
                                        break;
                                    }
                                    PlaceRoot::Incoming(incoming) => {
                                        program.incoming_type(function, incoming);
                                        break;
                                    }
                                    PlaceRoot::Temporary(_) => break,
                                    PlaceRoot::Through { .. } => {
                                        panic!("canonical member population")
                                    }
                                }
                            }
                        }
                    },
                    Target::Incoming(incoming) => {
                        program.incoming_type(function, incoming);
                    }
                    Target::Static | Target::Lifetime(_) => {}
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ir::capabilities::Position;

    #[test]
    fn candidate_sites_are_separate_but_replay_within_one_path_converges() {
        let span = Span {
            source: 0,
            start: 1,
            end: 2,
        };
        let mut loans = Loans::default();
        let place = |id| Place {
            root: PlaceRoot::Local(id),
            fields: vec![],
        };
        loans.enter_candidate(span, 0);
        let a = loans.issue(
            Site::Pattern(3),
            Access::Shared,
            Some(Target::Storage(place(0))),
            [],
        );
        loans.leave_candidate();
        loans.enter_candidate(span, 1);
        let b = loans.issue(
            Site::Pattern(3),
            Access::Shared,
            Some(Target::Storage(place(1))),
            [],
        );
        loans.leave_candidate();
        assert_ne!(a, b);
        assert_eq!(loans.places([a]), vec![place(0)]);
        assert_eq!(loans.places([b]), vec![place(1)]);
        loans.enter_candidate(span, 0);
        assert_eq!(
            loans.issue(
                Site::Pattern(3),
                Access::Shared,
                Some(Target::Storage(place(2))),
                []
            ),
            a
        );
        loans.leave_candidate();
        assert_eq!(loans.places([a]), vec![place(0), place(2)]);
        assert_eq!(loans.places([b]), vec![place(1)]);
    }

    #[test]
    fn storage_guards_retain_validity_without_supplying_data_or_referent_addresses() {
        let span = Span {
            source: 0,
            start: 1,
            end: 2,
        };
        let slot = Place {
            root: PlaceRoot::Local(0),
            fields: vec![],
        };
        let mut loans = Loans::default();
        let guard = loans.issue(
            Site::Storage(span, slot.clone()),
            Access::Shared,
            Some(Target::Storage(slot.clone())),
            [],
        );
        let absent = loans.issue(
            Site::Literal(span),
            Access::Exclusive,
            Some(Target::Lifetime(Origin::Static)),
            [],
        );
        loans.retain_storage(absent, [guard]);
        assert_eq!(loans.storage_guards([absent]), BTreeSet::from([guard]));
        assert!(
            loans
                .validity_targets([absent])
                .contains(&&Target::Storage(slot.clone()))
        );
        assert!(!loans.targets([absent]).contains(&&Target::Storage(slot)));
        assert!(loans.places([absent]).is_empty());
        assert!(
            !loans.has_data([absent]),
            "storage is not a pointer supplier"
        );
        let copied = loans.issue(Site::Descriptor(span), Access::Shared, None, [absent]);
        assert_eq!(loans.storage_guards([copied]), BTreeSet::from([guard]));
        assert!(!loans.has_data([copied]));
    }

    #[test]
    fn selected_projection_survives_root_growth_without_narrowing_retention() {
        let span = Span {
            source: 0,
            start: 1,
            end: 2,
        };
        let base = |local| Place {
            root: PlaceRoot::Local(local),
            fields: vec![Component::Field(0)],
        };
        let mut loans = Loans::default();
        let parent = loans.issue(
            Site::Borrow(span),
            Access::Exclusive,
            Some(Target::Storage(base(0))),
            [],
        );
        let selected = Place {
            root: PlaceRoot::Through {
                storage: vec![],
                loans: vec![parent],
                positions: vec![Position::Selected(
                    span,
                    Box::new(Position::Local(2, vec![])),
                    base(0),
                )],
                access: Access::Exclusive,
                holder: None,
            },
            fields: vec![Component::Field(1)],
        };
        let child = loans.issue(
            Site::Descriptor(span),
            Access::Exclusive,
            Some(Target::Storage(selected.clone())),
            [parent],
        );
        loans.issue(
            Site::Borrow(span),
            Access::Exclusive,
            Some(Target::Storage(base(1))),
            [],
        );
        assert_eq!(loans.places([parent]), vec![base(0), base(1)]);
        let expected = Place {
            root: PlaceRoot::Local(0),
            fields: vec![Component::Field(0), Component::Field(1)],
        };
        assert_eq!(loans.resolve(&selected), vec![expected.clone()]);
        assert_eq!(loans.places([child]), vec![expected]);
        let nested = Place {
            root: PlaceRoot::Through {
                storage: vec![],
                loans: vec![child],
                positions: vec![],
                access: Access::Exclusive,
                holder: None,
            },
            fields: vec![Component::Field(2)],
        };
        assert_eq!(
            loans.resolve(&nested),
            vec![Place {
                root: PlaceRoot::Local(0),
                fields: vec![
                    Component::Field(0),
                    Component::Field(1),
                    Component::Field(2)
                ],
            }]
        );
        assert!(
            loans.targets([child]).contains(&&Target::Storage(base(1))),
            "the original parent's retention remains conservative"
        );
    }
}
