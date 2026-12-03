//! Caller-typed descriptor effects below opaque incoming families.
//! Coordinates retain the formal anchor; actual suffixes are never Incoming routes.
use super::super::{
    FunctionChecker,
    capabilities::{BoundaryRole, Outgoing, Supply, Value},
    inputs::Input,
};
use crate::{
    check::authority::proof::Proof,
    ir::{
        Passing, Place, PlaceRoot, Ty,
        borrowing::{Borrowing, Component, Leaf},
        capabilities::{CallSite, EffectPart, EffectPort, Position},
        incoming::{Incoming, Step},
        loans::{Access, LoanId, Site, Target},
        origins::Origin,
    },
    source::{Diagnostic, Result, Span},
};
use std::collections::{BTreeMap, BTreeSet};

type Coordinate = (Incoming, Vec<Step>);

struct Descriptor {
    coordinate: Coordinate,
    parent: Option<Coordinate>,
    ty: Ty,
    roots: Vec<LoanId>,
    positions: BTreeSet<Position>,
    value: Value,
    readonly: bool,
    storage: Option<Place>,
    slot_origin: Option<Origin>,
    writable: bool,
}

struct View {
    anchor: Incoming,
    route: Vec<Step>,
    ty: Ty,
    graph: Borrowing,
    readonly: bool,
    storage: Option<Place>,
    parent: Option<Coordinate>,
    ancestor: Supply,
    slot_origin: Option<Origin>,
    writable: bool,
}

struct Candidate<'a> {
    source: &'a Descriptor,
    path: &'a [Component],
    enclosing: bool,
    guarded: bool,
}

#[derive(Default)]
pub(super) struct ReachableEffects {
    pub outgoing: Vec<Outgoing>,
    pub images: Vec<(Position, Position)>,
    pub writes: Vec<(Place, Borrowing, bool)>,
}

impl FunctionChecker<'_> {
    pub(super) fn reachable_effects<'a>(
        &mut self,
        inputs: impl IntoIterator<Item = &'a Input> + Clone,
        site: &CallSite,
        isolate_occurrences: bool,
        open_slot: Option<&Incoming>,
    ) -> Result<ReachableEffects> {
        let span = site.span();
        let destinations = self
            .reachable_descriptors(inputs.clone(), span, true, open_slot)
            .into_iter()
            .filter(|d| d.writable && !d.readonly && d.storage.is_some())
            .collect::<Vec<_>>();
        let mut effects = ReachableEffects::default();
        // Do not expand a pure-Shared actual schema just to discover no writes.
        if destinations.is_empty() {
            return Ok(effects);
        }
        let sources = self.reachable_descriptors(inputs, span, false, open_slot);
        let bounds = self.program.signatures[self.function].bounds.clone();
        for (index, destination) in destinations.into_iter().enumerate() {
            let storage = destination
                .storage
                .as_ref()
                .expect("captured descriptor destination");
            let targets = self.physical(storage);
            if !self.exact_address(storage)
                || targets.is_empty()
                || targets
                    .iter()
                    .any(|p| p.fields.contains(&crate::ir::borrowing::Component::Element))
            {
                return Err(Diagnostic::new(
                    span,
                    "T010",
                    "hidden descriptor effects require finite exact caller storage",
                ));
            }
            let (origin, access) = destination.ty.borrow().expect("actual descriptor type");
            let mut roots = destination.roots.iter().copied().collect::<BTreeSet<_>>();
            let mut suppliers = destination.positions.clone();
            let preserved = destination.positions.clone();
            let mut candidates = BTreeSet::from([self.capture_publication_candidate(
                site,
                &destination.coordinate,
                0,
                access,
                Candidate {
                    source: &destination,
                    path: &[],
                    enclosing: false,
                    guarded: false,
                },
            )]);
            for source in &sources {
                // Consumed owners keep their exact occurrence. A direct
                // bound receiver may use its own reachable contents, but the
                // wrapper's independent inputs are not passed to its scalar
                // invocation. Equal caller origins cannot add such a route.
                if (isolate_occurrences && source.coordinate.0 != destination.coordinate.0)
                    || (open_slot == Some(&destination.coordinate.0)
                        && source.coordinate.0.parameter != destination.coordinate.0.parameter)
                {
                    continue;
                }
                if source.value.supply.is_absent() {
                    continue;
                }
                let (incoming, capability) = source.ty.borrow().expect("actual source descriptor");
                if access == Access::Exclusive
                    && (capability != Access::Exclusive || source.readonly)
                {
                    continue;
                }
                let incoming = self.inference.resolve(incoming);
                let origin = self.inference.resolve(origin);
                // Caller declarations prove rigid relations. An unresolved
                // destination may still acquire a later demand; roots, not a
                // speculative origin equation, enforce actual storage validity.
                if !bounds.outlives(incoming, origin) && !matches!(origin, Origin::Inferred { .. })
                {
                    continue;
                }
                let direct = match (&source.ty, &destination.ty) {
                    (Ty::ByteView(_) | Ty::TextView(_), Ty::ByteView(_) | Ty::TextView(_)) => true,
                    (Ty::Reference { referent: a, .. }, Ty::Reference { referent: b, .. }) => self
                        .inference
                        .potential_applications(self.program, a, b, true, &bounds),
                    _ => false,
                };
                let borrowed_readonly_ex = capability == Access::Exclusive && source.readonly;
                let guarded_lending = source.slot_origin.is_some_and(|slot| {
                    bounds.outlives(self.inference.resolve(slot), origin)
                        || matches!(origin, Origin::Inferred { .. })
                });
                // Readonly exposure cannot displace an Ex owner. Its child
                // therefore needs the continuing descriptor slot's region.
                if borrowed_readonly_ex && source.storage.is_some() && !guarded_lending {
                    continue;
                }
                let mut candidate_roots = vec![];
                if direct {
                    if borrowed_readonly_ex && let Some(storage) = &source.storage {
                        let Ty::Reference { .. } = &source.ty else {
                            unreachable!()
                        };
                        let place = Place {
                            root: PlaceRoot::Through {
                                storage: vec![],
                                loans: source.roots.clone(),
                                positions: source.positions.iter().cloned().collect(),
                                access,
                                holder: None,
                            },
                            fields: vec![],
                        };
                        if !source.roots.is_empty() {
                            let root = self.loans.issue(
                                Site::ReachableLend(
                                    site.clone(),
                                    index,
                                    source.coordinate.0.clone(),
                                    source.coordinate.1.clone(),
                                    vec![],
                                ),
                                access,
                                Some(Target::Storage(place)),
                                source.roots.iter().copied(),
                            );
                            if let Some(guard) = self.descriptor_storage(storage, span) {
                                self.loans.retain_storage(root, [guard.loan]);
                            }
                            candidate_roots.push(root);
                        }
                    } else {
                        candidate_roots.extend(&source.roots);
                    }
                } else if let Ty::Reference { referent, .. } = &source.ty {
                    if destination.parent.as_ref() == Some(&source.coordinate) {
                        continue;
                    }
                    let wanted =
                        super::super::inputs::LendingTarget::of_descriptor(&destination.ty);
                    for (path, exact) in self.lending_paths(referent, wanted, &bounds) {
                        if source.roots.is_empty() {
                            continue;
                        }
                        let place = Place {
                            root: PlaceRoot::Through {
                                storage: vec![],
                                loans: source.roots.clone(),
                                positions: source.positions.iter().cloned().collect(),
                                access,
                                holder: None,
                            },
                            fields: path.clone(),
                        };
                        let root = self.loans.issue(
                            Site::ReachableLend(
                                site.clone(),
                                index,
                                source.coordinate.0.clone(),
                                source.coordinate.1.clone(),
                                path.clone(),
                            ),
                            access,
                            Some(if exact {
                                Target::Storage(place)
                            } else {
                                Target::Enclosing(place)
                            }),
                            source.roots.iter().copied(),
                        );
                        if capability == Access::Exclusive
                            && guarded_lending
                            && let Some(storage) = &source.storage
                            && let Some(guard) = self.descriptor_storage(storage, span)
                        {
                            self.loans.retain_storage(root, [guard.loan]);
                        }
                        candidate_roots.push(root);
                        candidates.insert(self.capture_publication_candidate(
                            site,
                            &destination.coordinate,
                            candidates.len(),
                            access,
                            Candidate {
                                source,
                                path: &path,
                                enclosing: !exact,
                                guarded: capability == Access::Exclusive && guarded_lending,
                            },
                        ));
                    }
                }
                if direct {
                    candidates.insert(self.capture_publication_candidate(
                        site,
                        &destination.coordinate,
                        candidates.len(),
                        access,
                        Candidate {
                            source,
                            path: &[],
                            enclosing: false,
                            guarded: borrowed_readonly_ex,
                        },
                    ));
                }
                if !direct && candidate_roots.is_empty() {
                    continue;
                }
                roots.extend(candidate_roots);
                suppliers.extend(source.positions.iter().cloned());
            }
            let root = self.loans.issue(
                Site::ReachableStored(
                    site.clone(),
                    destination.coordinate.0.clone(),
                    destination.coordinate.1.clone(),
                ),
                access,
                roots.is_empty().then_some(Target::Lifetime(origin)),
                roots,
            );
            let position = |part| {
                Position::Effect(
                    site.clone(),
                    EffectPort::Reachable(
                        destination.coordinate.0.clone(),
                        destination.coordinate.1.clone(),
                    ),
                    part,
                )
            };
            let image = position(EffectPart::Image);
            self.capabilities
                .capture_value(image.clone(), &candidates, |value| {
                    // An unknown write can populate an initially absent slot;
                    // missing suppliers cannot prove its continued absence.
                    if !value.supply.possible {
                        value.supply = Supply::lifetime();
                        value.opaque = super::super::capabilities::Opaque::Unknown;
                    }
                    value.loans = BTreeSet::from([root]);
                    if value.validity.is_empty() {
                        value.validity =
                            crate::check::validity::Validity::target(Target::Lifetime(origin));
                    }
                });
            let value = self.capabilities.value(&image).clone();
            self.check_storage_retention(
                storage,
                self.retained_targets(&value.places, &value.validity),
                span,
            )?;
            let outgoing = position(EffectPart::Outgoing);
            effects.outgoing.push(Outgoing {
                position: outgoing.clone(),
                role: Some(BoundaryRole::Reachable(destination.coordinate.0.clone())),
                value,
                sources: suppliers,
                transport: Proof::yes(),
                preserved,
            });
            effects.images.push((outgoing.clone(), image));
            let mut graph = Borrowing::default();
            graph.insert(vec![], [root]);
            graph.locate(&[], [outgoing]);
            // Keep the logical selector. Expanding it into physical MAY targets
            // here would detach the destination from its payload's choices.
            effects.writes.push((storage.clone(), graph, false));
        }
        Ok(effects)
    }

    fn capture_publication_candidate(
        &mut self,
        site: &CallSite,
        destination: &Coordinate,
        ordinal: usize,
        access: Access,
        candidate: Candidate<'_>,
    ) -> Position {
        let source = candidate.source;
        let position = Position::Effect(
            site.clone(),
            EffectPort::Reachable(destination.0.clone(), destination.1.clone()),
            EffectPart::Candidate(ordinal),
        );
        let change = |value: &mut Value| {
            value.access = access;
            value.supply = value.supply.clone().within(&source.value.supply);
            value.derived = value.derived.and(&source.value.derived);
            if value.supply.possible {
                value.places = value
                    .places
                    .iter()
                    .map(|place| {
                        let mut place = place.clone();
                        place.fields.extend_from_slice(candidate.path);
                        place
                    })
                    .collect();
                if candidate.enclosing {
                    value.address = super::super::capabilities::Address::Enclosing;
                }
            } else {
                value.places.clear();
            }
        };
        if source.positions.is_empty() {
            // A typed obligation or verified vacancy, not an invented supplier.
            let mut value = source.value.clone();
            change(&mut value);
            self.capabilities.seed(position.clone(), value);
        } else {
            self.capabilities
                .capture_value(position.clone(), &source.positions, change);
        }
        if candidate.guarded
            && let Some(storage) = &source.storage
        {
            self.capabilities.guard_region(&position, storage);
        }
        position
    }

    fn reachable_descriptors<'a>(
        &mut self,
        inputs: impl IntoIterator<Item = &'a Input> + Clone,
        span: Span,
        writable_only: bool,
        open_slot: Option<&Incoming>,
    ) -> Vec<Descriptor> {
        let mut descriptors = vec![];
        let mut pending = vec![];
        for input in inputs.clone() {
            if input.inactive {
                continue;
            }
            let container = input.source.storage().map(|(parent, _)| parent);
            let slot_origin = container.as_ref().and_then(|parent| {
                inputs
                    .clone()
                    .into_iter()
                    .find(|i| &i.source == parent)?
                    .actual
                    .borrow()
                    .map(|(origin, _)| origin)
            });
            let borrowed_storage = container
                .as_ref()
                .and_then(|_| input.storage.as_ref().map(|s| s.descriptor()));
            if let Some(graph) = &input.family_graph {
                if writable_only && input.passing == Passing::Shared {
                    continue;
                }
                pending.push(View {
                    anchor: input.source.clone(),
                    route: vec![],
                    ty: input.actual.clone(),
                    graph: graph.clone(),
                    readonly: input.passing == Passing::Shared,
                    storage: borrowed_storage,
                    parent: None,
                    ancestor: input.supply.clone(),
                    slot_origin,
                    writable: open_slot == Some(&input.source),
                });
            } else if !writable_only {
                let (_, access) = input.actual.borrow().expect("ordinary descriptor input");
                let mut value = if input.positions.is_empty() {
                    Value {
                        address: crate::check::body::capabilities::Address::Exact,
                        opaque: super::super::capabilities::Opaque::Unknown,
                        access,
                        supply: input.supply.clone(),
                        derived: input.derived.clone(),
                        loans: input.roots.iter().copied().collect(),
                        validity: crate::check::validity::Validity::target(Target::Lifetime(
                            input.actual.borrow().expect("descriptor").0,
                        )),
                        places: BTreeSet::new(),
                    }
                } else {
                    self.capabilities.supplied_value(&input.positions)
                };
                value.supply = input.supply.clone();
                value.derived = input.derived.clone();
                descriptors.push(Descriptor {
                    coordinate: (input.source.clone(), vec![]),
                    parent: None,
                    ty: input.actual.clone(),
                    roots: input.roots.clone(),
                    positions: input.positions.clone(),
                    value,
                    readonly: input.passing == Passing::Shared
                        || input
                            .positions
                            .iter()
                            .any(|p| self.capabilities.is_readonly(p)),
                    storage: borrowed_storage,
                    slot_origin,
                    writable: false,
                });
            }
        }
        let mut observed = BTreeMap::<_, Vec<Value>>::new();
        while let Some(view) = pending.pop() {
            for (path, leaf) in self.program.borrow_leaves(&view.ty) {
                let Leaf::Descriptor(ty) = leaf else {
                    continue;
                };
                let (_, access) = ty.borrow().expect("actual borrow leaf");
                let mut roots = view.graph.at(&path).to_vec();
                let mut positions = view
                    .graph
                    .positions_at(&path)
                    .cloned()
                    .collect::<BTreeSet<_>>();
                let mut value = if positions.is_empty() {
                    Value {
                        address: crate::check::body::capabilities::Address::Exact,
                        opaque: if view.graph.may_contain(&path) {
                            super::super::capabilities::Opaque::Unknown
                        } else {
                            super::super::capabilities::Opaque::None
                        },
                        access,
                        supply: if view.graph.may_contain(&path) {
                            Supply::lifetime()
                        } else {
                            Supply::absent()
                        },
                        derived: Proof::no(),
                        loans: roots.iter().copied().collect(),
                        validity: if view.graph.may_contain(&path) {
                            crate::check::validity::Validity::target(Target::Lifetime(
                                ty.borrow().expect("descriptor").0,
                            ))
                        } else {
                            crate::check::validity::Validity::empty()
                        },
                        places: BTreeSet::new(),
                    }
                } else {
                    self.capabilities.supplied_value(&positions)
                };
                if !view.graph.may_contain(&path) {
                    value.supply = Supply::absent();
                    value.derived = Proof::yes();
                    value.places.clear();
                    value.opaque = super::super::capabilities::Opaque::None;
                }
                value.supply = value.supply.within(&view.ancestor);
                if !view.graph.contains_always(&path) {
                    value.supply = value.supply.without_universal();
                }
                // Typed absence, including an absent ancestor, is not a
                // callable path through old LoanSite targets. Keep historical
                // copies in the Frame, but not as this current occurrence.
                if value.supply.is_absent() {
                    roots.clear();
                    positions.clear();
                    value.loans.clear();
                    value.validity = crate::check::validity::Validity::empty();
                    value.places.clear();
                    value.opaque = super::super::capabilities::Opaque::None;
                    value.derived = Proof::yes();
                }
                let readonly =
                    view.readonly || positions.iter().any(|p| self.capabilities.is_readonly(p));
                let mut route = view.route.clone();
                route.extend(path.iter().cloned().map(Step::Component));
                let coordinate = (view.anchor.clone(), route.clone());
                let storage = view.storage.as_ref().map(|p| {
                    let mut p = p.clone();
                    p.fields.extend_from_slice(&path);
                    p
                });
                if let Ty::Reference {
                    referent, access, ..
                } = &ty
                    && !roots.is_empty()
                    && (!writable_only || (*access == Access::Exclusive && !readonly))
                {
                    let place = Place {
                        root: PlaceRoot::Through {
                            storage: vec![],
                            loans: roots.clone(),
                            positions: positions.iter().cloned().collect(),
                            access: if readonly { Access::Shared } else { *access },
                            holder: None,
                        },
                        fields: vec![],
                    };
                    let identity = (
                        view.anchor.clone(),
                        referent.clone(),
                        positions.clone(),
                        self.physical(&place),
                        readonly,
                    );
                    let alternatives = observed.entry(identity).or_default();
                    if !alternatives.contains(&value) && self.program.contains_borrow(referent) {
                        alternatives.push(value.clone());
                        let graph = self.contents(&place, referent, span);
                        route.push(Step::Dereference);
                        pending.push(View {
                            anchor: view.anchor.clone(),
                            route,
                            ty: *referent.clone(),
                            graph,
                            readonly: readonly || *access == Access::Shared,
                            storage: Some(place),
                            parent: Some(coordinate.clone()),
                            ancestor: value.supply.clone(),
                            slot_origin: ty.borrow().map(|(origin, _)| origin),
                            writable: true,
                        });
                    }
                }
                descriptors.push(Descriptor {
                    coordinate,
                    parent: view.parent.clone(),
                    ty,
                    roots,
                    positions,
                    value,
                    readonly,
                    storage,
                    slot_origin: view.slot_origin,
                    writable: view.writable,
                });
            }
        }
        descriptors
    }
}
