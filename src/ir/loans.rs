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
    Destruction(super::capabilities::CallSite, Place),
    Output(super::capabilities::CallSite, usize),
    Lend(
        super::capabilities::CallSite,
        usize,
        Incoming,
        Vec<Component>,
    ),
    Stored(super::capabilities::CallSite, Incoming),
    Pattern(usize),
}

#[derive(Clone, Debug)]
pub(crate) struct Loan {
    pub access: Access,
    targets: BTreeSet<Target>,
    dependencies: BTreeSet<LoanId>,
    output: Option<Output>,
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

    pub fn revision(&self) -> usize {
        self.revision
    }
    pub fn access(&self, id: LoanId) -> Access {
        self.entries[id].access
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
                if let Target::Storage(place) | Target::Enclosing(place) = target
                    && let PlaceRoot::Through { loans, .. } = &place.root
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

    pub fn temporary(&self, roots: impl IntoIterator<Item = LoanId>) -> bool {
        self.targets(roots).iter().any(|target| {
            matches!(
                target,
                Target::Storage(Place {
                    root: PlaceRoot::Temporary(_),
                    ..
                }) | Target::Enclosing(Place {
                    root: PlaceRoot::Temporary(_),
                    ..
                })
            )
        })
    }

    pub fn check_roots(&self, locals: usize, program: &CheckedProgram, function: usize) {
        self.check_outputs(program);
        program.functions[function]
            .capabilities
            .check_schema(program, function);
        for loan in &self.entries {
            assert!(loan.dependencies.iter().all(|id| *id < self.entries.len()));
            for target in &loan.targets {
                match target {
                    Target::Storage(place) | Target::Enclosing(place) => match &place.root {
                        PlaceRoot::Local(id) => assert!(*id < locals),
                        PlaceRoot::Through { loans, holder, .. } => {
                            assert!(loans.iter().all(|id| *id < self.entries.len()));
                            if let Some(holder) = holder {
                                assert!(!holder.0.is_empty(), "current descriptor holders");
                                for position in &holder.0 {
                                    match position {
                                        super::capabilities::Position::Local(id, _) => {
                                            assert!(*id < locals)
                                        }
                                        super::capabilities::Position::Incoming(incoming, _) => {
                                            program.incoming_type(function, incoming);
                                        }
                                        super::capabilities::Position::Temporary(_, _) => {}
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
