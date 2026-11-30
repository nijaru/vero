use super::{FunctionChecker, State};
use crate::ir::{
    Place, PlaceRoot, Ty,
    borrowing::{Borrowing, Component},
    capabilities::{MemberScope, Shared},
    incoming::Incoming,
    loans::{Access, Site, Target},
};
use crate::source::{Result, Span};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, PartialEq, Eq)]
pub(super) struct Member {
    pub scope: Shared<MemberScope>,
    pub ty: Ty,
    pub borrowing: Borrowing,
}

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct PresenceWrite {
    target: Place,
    ty: Ty,
    // Keep the captured access route: coarse canonical targets do not erase
    // proven separation from another reference's current pointee observations.
    invalidation: super::capabilities::ReferentWrite,
}

#[derive(Clone, PartialEq, Eq)]
pub(super) struct Snapshot {
    pub locals: BTreeMap<usize, State>,
    pub cleanup_regions: crate::ir::cleanup::Regions<super::cleanup::Owner>,
    pub incoming: BTreeMap<Incoming, Borrowing>,
    pub temporaries: BTreeMap<Span, super::cleanup::Temporary>,
    pub members: Vec<Member>,
    pub capabilities: super::capabilities::Frame,
}

impl Snapshot {
    pub(super) fn absent_ordered_member(&self, base: &Place, ordinal: usize) -> bool {
        let Some(stored) = canonical_storage(
            &base.root,
            &self.locals,
            &self.incoming,
            &self.temporaries,
            &self.members,
        ) else {
            return false;
        };
        let order = stored.resolve_member_order(&base.fields, |outcome| {
            self.capabilities.append_succeeded(outcome)
        });
        // An absent ordinal supplies no descriptor. An unknown order,
        // however, is not evidence that any real member disappeared.
        order.map_or_else(
            || {
                let mut element = base.fields.clone();
                element.push(Component::Element);
                !stored.presence.may_contain(&element)
            },
            |members| ordinal >= members.len(),
        )
    }

    pub(super) fn retain_current(
        &mut self,
        prepared: impl IntoIterator<Item = crate::ir::capabilities::Position>,
        result: &Borrowing,
    ) {
        // Retain remaining current components and independent node presence.
        // Lexical types supply repair schemas; retired subtrees do not keep
        // historical descriptor roles alive as current owners.
        let roots = self
            .locals
            .values()
            .filter(|state| state.alive)
            .map(|state| &state.borrowing)
            .chain(self.incoming.values())
            .chain(self.temporaries.values().map(|state| &state.borrowing))
            .chain(self.members.iter().map(|member| &member.borrowing))
            .chain([result])
            .flat_map(Borrowing::observations)
            .cloned()
            .chain(prepared)
            // Presence, including borrow-free fields, shares the DATA relation.
            .chain(
                self.capabilities
                    .initialization_nodes()
                    .filter(|(place, _)| match place.root {
                        PlaceRoot::Local(local) => {
                            self.locals.get(&local).is_some_and(|state| state.alive)
                        }
                        PlaceRoot::Temporary(span) => self.temporaries.contains_key(&span),
                        _ => false,
                    })
                    .map(|(place, _)| {
                        crate::ir::capabilities::Position::Initialization(place.clone())
                    }),
            )
            .collect();
        let Self {
            locals,
            incoming,
            temporaries,
            members,
            capabilities,
            ..
        } = self;
        capabilities.retain_current(roots, |place| {
            canonical_storage(&place.root, locals, incoming, temporaries, members)
                .into_iter()
                .flat_map(|contents| {
                    let graph = contents.subtree(&place.fields);
                    graph
                        .positions()
                        .chain(graph.discriminants().map(|(_, tag)| tag))
                        .cloned()
                        .collect::<Vec<_>>()
                })
                .collect()
        });
    }
}

fn canonical_storage<'a>(
    root: &PlaceRoot,
    locals: &'a BTreeMap<usize, State>,
    incoming: &'a BTreeMap<Incoming, Borrowing>,
    temporaries: &'a BTreeMap<Span, super::cleanup::Temporary>,
    members: &'a [Member],
) -> Option<&'a Borrowing> {
    match root {
        PlaceRoot::Local(local) => locals.get(local).map(|state| &state.borrowing),
        PlaceRoot::Incoming(source) => incoming.get(source),
        PlaceRoot::Temporary(owner) => temporaries.get(owner).map(|state| &state.borrowing),
        PlaceRoot::Member(scope) => members
            .iter()
            .find(|member| member.scope == *scope)
            .map(|member| &member.borrowing),
        PlaceRoot::Through { .. } => unreachable!("canonical storage"),
    }
}

impl FunctionChecker<'_> {
    pub(super) fn context_roots(
        &self,
        arguments: usize,
        values: usize,
    ) -> Vec<crate::ir::capabilities::Position> {
        let mut roots = self.active_values[..values].to_vec();
        roots.extend(self.effect_observations.iter().cloned());
        for entry in &self.active_arguments[..arguments] {
            match entry {
                super::preparation::Preparation::Delivered => {}
                super::preparation::Preparation::Actual {
                    positions,
                    evaluated,
                } => {
                    roots.extend(positions.iter().chain(evaluated).cloned());
                }
                super::preparation::Preparation::Reservation(pending) => {
                    roots.extend(pending.address.borrowing.positions().cloned());
                    if let Some(Place {
                        root: PlaceRoot::Through { positions, .. },
                        ..
                    }) = &pending.address.place
                    {
                        roots.extend(positions.iter().cloned());
                    }
                }
            }
        }
        // Guard views are prospective bindings, not initialized locals. Their
        // shared place aliases and readonly contents must survive nested calls
        // and loops until guard completion.
        for view in self.guard_views.values() {
            roots.extend(view.borrowing.positions().cloned());
            if let PlaceRoot::Through { positions, .. } = &view.place.root {
                roots.extend(positions.iter().cloned());
            }
        }
        roots
    }

    pub(super) fn temporary_escapes(&self, contents: &Borrowing) -> bool {
        let owners = self
            .retained_places(contents.positions().cloned())
            .into_iter()
            .filter_map(|place| {
                if let PlaceRoot::Temporary(owner) = place.root {
                    Some(owner)
                } else {
                    None
                }
            })
            .collect::<BTreeSet<_>>();
        owners.iter().any(|owner| {
            // Absence means the source owner was transferred or its region
            // ended; such a borrow cannot escape this boundary either.
            self.temporary_contents
                .get(owner)
                .is_none_or(|state| state.depth >= self.depth)
        })
    }

    pub(super) fn snapshot(&self) -> Snapshot {
        Snapshot {
            locals: self.states.clone(),
            cleanup_regions: self.cleanup_regions.clone(),
            incoming: self.incoming_contents.clone(),
            temporaries: self.temporary_contents.clone(),
            members: self.members.clone(),
            capabilities: self.capabilities.clone(),
        }
    }

    pub(super) fn restore(&mut self, snapshot: Snapshot) {
        self.states = snapshot.locals;
        self.cleanup_regions = snapshot.cleanup_regions;
        self.incoming_contents = snapshot.incoming;
        self.temporary_contents = snapshot.temporaries;
        self.members = snapshot.members;
        self.capabilities = snapshot.capabilities;
    }

    pub(super) fn seed_incoming(&mut self, incoming: &Incoming) {
        if self.incoming_contents.contains_key(incoming) {
            return;
        }
        let Ty::Reference { referent, .. } = self
            .program
            .incoming_type(&self.program.signatures[self.function], incoming)
        else {
            panic!("borrowing contents belong to referenced storage");
        };
        let mut contents = Borrowing::default();
        let writable = self
            .program
            .writable_slots(&self.program.signatures[self.function]);
        for (path, leaf) in self.program.borrow_leaves(&referent) {
            let leaf = leaf.ty();
            let source = incoming.contents(&path);
            if let Ty::Parameter(parameter) = leaf {
                let exposure = if writable.contains_key(&source) {
                    crate::ir::borrowing::Exposure::Full
                } else {
                    crate::ir::borrowing::Exposure::Readonly
                };
                contents.insert_family(
                    path.clone(),
                    crate::ir::borrowing::Family::incoming(
                        parameter,
                        source,
                        exposure,
                        crate::ir::capabilities::Position::Incoming(incoming.clone(), path),
                    ),
                );
                continue;
            }
            let derived = if leaf.borrow().expect("stored descriptor").1 == Access::Exclusive
                && writable.contains_key(&source)
            {
                crate::check::authority::proof::Proof::yes()
            } else {
                crate::check::authority::proof::Proof::no()
            };
            let root = self.loans.issue(
                Site::Incoming(source.clone()),
                leaf.borrow().expect("stored descriptor").1,
                Some(Target::Incoming(source.clone())),
                [],
            );
            let position =
                crate::ir::capabilities::Position::Incoming(incoming.clone(), path.clone());
            self.capabilities.seed_input(
                position.clone(),
                super::capabilities::Value::incoming(
                    source,
                    leaf.borrow().expect("stored descriptor").1,
                    root,
                    derived,
                ),
            );
            contents.insert(path.clone(), [root]);
            contents.locate(&path, [position]);
        }
        contents.presence.complete(self.program, &referent);
        self.capabilities
            .seed_sum_shapes(self.program, &referent, &contents);
        self.incoming_contents.insert(incoming.clone(), contents);
    }

    pub(super) fn complete_projection(
        &mut self,
        ty: &Ty,
        contents: Borrowing,
        span: Span,
    ) -> Borrowing {
        self.complete_projection_at(ty, contents, span, None)
    }

    fn complete_projection_at(
        &mut self,
        ty: &Ty,
        mut contents: Borrowing,
        span: Span,
        storage: Option<&Place>,
    ) -> Borrowing {
        // Missing family evidence cannot be fabricated from a type or origin.
        // Its consumers diagnose missing whole-graph transport.
        for (path, leaf) in self.program.borrow_components(ty) {
            if !contents.at(&path).is_empty() {
                continue;
            }
            let (origin, access) = leaf.borrow().expect("descriptor schema");
            let root = self.loans.issue(
                Site::Lifetime(span, path.clone(), origin),
                access,
                Some(Target::Lifetime(origin)),
                [],
            );
            let position = storage.map_or_else(
                || crate::ir::capabilities::Position::Lifetime(span, path.clone(), origin),
                |storage| {
                    let mut fields = storage.fields.clone();
                    fields.extend_from_slice(&path);
                    Self::storage_position(&storage.root, fields)
                },
            );
            let inactive = !contents.may_contain(&path);
            let value = super::capabilities::Value {
                address: crate::check::body::capabilities::Address::Exact,
                opaque: if inactive {
                    super::capabilities::Opaque::None
                } else {
                    super::capabilities::Opaque::Unknown
                },
                loans: [root].into(),
                // Known absence supplies no DATA, but hypothetical source
                // still checks this payload's declared lifetime.
                validity: crate::check::validity::Validity::target(Target::Lifetime(origin)),
                supply: if !inactive {
                    super::capabilities::Supply::lifetime()
                } else {
                    super::capabilities::Supply::absent()
                },
                access,
                places: BTreeSet::new(),
                derived: crate::check::authority::proof::Proof::no(),
            };
            if inactive {
                self.capabilities.seed_inactive(position.clone(), value);
            } else {
                self.capabilities.seed(position.clone(), value);
            }
            contents.insert(path.clone(), [root]);
            contents.locate(&path, [position]);
        }
        contents
    }

    // Complete each current owner before selecting a payload. Completing a
    // merged read and writing it back would assign every candidate owner's
    // descriptors to all other owners, destroying their independent authority.
    pub(super) fn complete_storage_projection(&mut self, place: &Place, ty: &Ty, span: Span) {
        if !self.exact_address(place) {
            assert!(
                !self.program.contains_borrow(ty),
                "borrow-containing addresses require exact lending routes"
            );
            return;
        }
        for target in self.physical(place) {
            if let PlaceRoot::Incoming(incoming) = &target.root {
                self.seed_incoming(incoming);
            }
            let mut contents = self
                .storage(&target.root)
                .expect("available canonical storage")
                .subtree(&target.fields);
            contents.presence.complete(self.program, ty);
            let contents = self.complete_projection_at(ty, contents, span, Some(&target));
            let stored = self.storage_mut(&target.root);
            stored.complete_projection(&target.fields, &contents);
        }
    }

    pub(super) fn contents(&mut self, place: &Place, ty: &Ty, span: Span) -> Borrowing {
        let mut contents = Borrowing::default();
        if !self.exact_address(place) {
            assert!(
                !self.program.contains_borrow(ty),
                "borrow-containing addresses require exact lending routes"
            );
            contents.presence.complete(self.program, ty);
            return contents;
        }
        self.complete_storage_projection(place, ty, span);
        let targets = self.physical(place);
        let mut canonical =
            BTreeMap::<Vec<Component>, Vec<(Place, crate::ir::capabilities::Position)>>::new();
        for (index, target) in targets.iter().enumerate() {
            if let PlaceRoot::Incoming(incoming) = &target.root {
                self.seed_incoming(incoming);
            }
            let stored = self
                .storage(&target.root)
                .expect("available canonical storage");
            let loaded = stored.subtree(&target.fields);
            for (path, _) in loaded.components() {
                canonical.entry(path.to_vec()).or_default().extend(
                    loaded
                        .positions_at(path)
                        .cloned()
                        .map(|source| (target.clone(), source)),
                );
            }
            if index == 0 {
                contents = loaded;
            } else {
                contents.merge(&loaded);
            }
        }
        contents.presence.complete(self.program, ty);
        if targets.is_empty() || ty.borrow().is_some() {
            // Explicit lifetime-only descriptors have no canonical address;
            // sparse standalone loads likewise preserve their declared origin.
            contents = self.complete_projection(ty, contents, span);
        }
        let mut observed = BTreeMap::new();
        if let PlaceRoot::Through { positions, .. } = &place.root {
            let views = positions
                .iter()
                .map(|position| self.capabilities.referent(position))
                .collect::<Option<Vec<_>>>();
            if let Some(views) = views.filter(|views| !views.is_empty()) {
                for (path, _) in contents.clone().components() {
                    let mut full = place.fields.clone();
                    full.extend_from_slice(path);
                    let projected = views
                        .iter()
                        .map(|view| view.descriptors.get(&full))
                        .collect::<Option<Vec<_>>>();
                    if let Some(projected) = projected {
                        let sources = projected
                            .into_iter()
                            .flatten()
                            .cloned()
                            .collect::<BTreeSet<_>>();
                        contents.locate(path, sources.iter().cloned());
                        observed.insert(path.to_vec(), sources);
                    }
                }
            }
            let ancestor = super::capabilities::Supply::alternatives(
                positions
                    .iter()
                    .map(|position| &self.capabilities.value(position).supply),
            );
            if ancestor.when_present() != &crate::check::authority::proof::Proof::yes() {
                // Candidate addresses retain genuine storage, not proof that
                // this reference supplied a readable pointer. Qualify a view,
                // never write those obligations back into the independent owner.
                // Complete absent leaves before discarding unqualified shape so
                // their vacuity retains the ancestor's conditional obligation.
                contents = self.complete_projection(ty, contents, span);
                let mut loaded = contents.clone();
                loaded.forget_discriminants(&[]);
                loaded.presence = Default::default();
                loaded.presence.complete(self.program, ty);
                for (path, _) in contents.components() {
                    let mut qualified = BTreeSet::new();
                    for source in contents.positions_at(path) {
                        qualified.insert(self.capabilities.load_qualified(span, source, &ancestor));
                    }
                    loaded.locate(path, qualified);
                }
                contents = loaded;
            }
        }
        if let PlaceRoot::Through { positions, .. } = &place.root
            && let [parent] = positions.as_slice()
        {
            for (path, candidates) in canonical {
                let mut full = place.fields.clone();
                full.extend_from_slice(&path);
                let observation =
                    crate::ir::capabilities::Position::Referent(parent.clone().into(), full);
                self.capabilities.read_routed(
                    observation.clone(),
                    parent,
                    &place.fields,
                    &candidates,
                    observed.get(&path),
                );
                contents.locate(&path, [observation]);
            }
        }
        if matches!(
            &place.root,
            PlaceRoot::Through {
                access: Access::Shared,
                ..
            }
        ) {
            contents.readonly_families();
        }
        contents
    }

    // Reachability retains dependencies, not authority lineage. Loading an
    // inner descriptor does not make it a child of the outer reference.
    pub(super) fn retained_positions(
        &self,
        positions: impl IntoIterator<Item = crate::ir::capabilities::Position>,
    ) -> BTreeSet<crate::ir::capabilities::Position> {
        self.retained_positions_in(&self.capabilities, positions)
    }

    fn retained_positions_in(
        &self,
        frame: &super::capabilities::Frame,
        positions: impl IntoIterator<Item = crate::ir::capabilities::Position>,
    ) -> BTreeSet<crate::ir::capabilities::Position> {
        let mut pending = positions.into_iter().collect::<Vec<_>>();
        let mut retained = BTreeSet::new();
        while let Some(position) = pending.pop() {
            if !retained.insert(position.clone()) {
                continue;
            }
            let value = frame.value(&position);
            if value.supply.is_absent() {
                continue;
            }
            for place in &value.places {
                let contents = self.storage(&place.root);
                if let Some(contents) = contents {
                    pending.extend(contents.subtree(&place.fields).positions().cloned());
                }
            }
        }
        retained
    }

    pub(super) fn retained_places(
        &self,
        positions: impl IntoIterator<Item = crate::ir::capabilities::Position>,
    ) -> BTreeSet<Place> {
        self.retained_positions(positions)
            .iter()
            .map(|position| self.capabilities.value(position))
            .filter(|value| !value.supply.is_absent())
            .flat_map(|value| value.places.iter().cloned().chain(value.validity.places()))
            .collect()
    }

    pub(super) fn available_retained(
        &self,
        positions: impl IntoIterator<Item = crate::ir::capabilities::Position>,
        span: Span,
    ) -> Result<()> {
        let roots = positions.into_iter().collect::<Vec<_>>();
        for place in self.retained_places(roots.iter().cloned()) {
            if !matches!(place.root, PlaceRoot::Temporary(_)) {
                self.available(&place, span)?;
                continue;
            }
            self.available_storage_lifetime(&place, span)?;
            self.available_when_selected(&place, true, span, |frame| {
                self.retained_positions_in(frame, roots.iter().cloned())
                    .iter()
                    .map(|position| frame.value(position))
                    .filter(|value| !value.supply.is_absent())
                    .any(|value| {
                        value.places.contains(&place)
                            || value.validity.places().any(|required| required == place)
                    })
            })?;
        }
        Ok(())
    }

    // A pending store has not acquired a current descriptor position yet.
    // Traverse only its referent DATA into current canonical contents. Frozen
    // parent validity and guarded storage retain scopes, not whatever those
    // ancestors or descriptor slots happen to contain now.
    pub(super) fn retained_targets(
        &self,
        places: &BTreeSet<Place>,
        validity: &crate::check::validity::Validity,
    ) -> BTreeSet<Place> {
        let mut retained = places.clone();
        retained.extend(validity.places());
        retained.extend(self.retained_places(places.iter().flat_map(|place| {
            self.storage(&place.root).into_iter().flat_map(|contents| {
                contents
                    .subtree(&place.fields)
                    .positions()
                    .cloned()
                    .collect::<Vec<_>>()
            })
        })));
        retained
    }

    pub(super) fn position_inactive(&self, position: &crate::ir::capabilities::Position) -> bool {
        use crate::ir::capabilities::Position;
        let owner = match position {
            Position::Local(local, path) => {
                let Some(state) = self.states.get(local) else {
                    return false;
                };
                if !state.may_own(*local, &self.capabilities) {
                    return true;
                }
                Some((&state.borrowing, path))
            }
            Position::Member(scope, path) => self
                .members
                .iter()
                .find(|member| member.scope == *scope)
                .map(|member| (&member.borrowing, path)),
            Position::Incoming(root, path) => self
                .incoming_contents
                .get(root)
                .map(|contents| (contents, path)),
            Position::Temporary(root, path) => self
                .temporary_contents
                .get(root)
                .map(|state| (&state.borrowing, path)),
            // Frozen positions carry their historical implications, not the
            // current tag of storage that once supplied them.
            _ => None,
        };
        let owned_place = match position {
            Position::Local(local, path) => Some(Place {
                root: PlaceRoot::Local(*local),
                fields: path.clone(),
            }),
            Position::Temporary(span, path) => Some(Place {
                root: PlaceRoot::Temporary(*span),
                fields: path.clone(),
            }),
            _ => None,
        };
        owned_place.is_some_and(|place| !self.capabilities.may_own_place(&place))
            || owner.is_some_and(|(contents, path)| !contents.may_contain(path))
    }

    pub(super) fn select_variant(&mut self, place: &Place, variant: Component) {
        if let PlaceRoot::Through { positions, .. } = &place.root
            && super::capabilities::Supply::alternatives(
                positions
                    .iter()
                    .map(|position| &self.capabilities.value(position).supply),
            )
            .when_present()
                != &crate::check::authority::proof::Proof::yes()
        {
            // Observing a tag through an unproved pointer cannot refine or
            // discharge obligations in its independent retained owner. Payload
            // views still carry the lending descriptor's conditional evidence.
            return;
        }
        let targets = self.physical(place);
        if !self.exact_address(place) || targets.len() != 1 {
            return;
        }
        let target = targets.first().expect("one current address");
        if target.fields.contains(&Component::Element) {
            return;
        }
        let contents = self.storage_mut(&target.root).subtree(&target.fields);
        let Component::Variant(tag) = variant else {
            unreachable!("variant selection")
        };
        let witness = contents.discriminant(&[]);
        if let Some(witness) = witness {
            self.capabilities.select_discriminant(witness, tag);
        }
        let removed = contents
            .components()
            .filter(|(path, _)| path.first() != Some(&variant))
            .flat_map(|(path, _)| contents.positions_at(path).cloned())
            .collect();
        let mut selected = Borrowing::default();
        selected.embed(variant.clone(), &contents.project(variant.clone()));
        if let Some(witness) = witness {
            selected.locate_discriminant(vec![], witness.clone());
        }
        selected.presence.select(&[], tag);
        self.storage_mut(&target.root)
            .replace(&target.fields, &selected);
        // Inactive descriptors are absent, not alternative current values at a join.
        // Earlier relocated descriptors and their children have separate positions.
        self.capabilities.forget(&removed);
    }

    pub(super) fn storage(&self, root: &PlaceRoot) -> Option<&Borrowing> {
        canonical_storage(
            root,
            &self.states,
            &self.incoming_contents,
            &self.temporary_contents,
            &self.members,
        )
    }

    pub(super) fn storage_mut(&mut self, root: &PlaceRoot) -> &mut Borrowing {
        match root {
            PlaceRoot::Local(local) => {
                &mut self
                    .states
                    .get_mut(local)
                    .expect("initialized storage")
                    .borrowing
            }
            PlaceRoot::Incoming(incoming) => {
                self.seed_incoming(incoming);
                self.incoming_contents
                    .get_mut(incoming)
                    .expect("seeded storage")
            }
            PlaceRoot::Temporary(owner) => {
                &mut self
                    .temporary_contents
                    .get_mut(owner)
                    .expect("initialized temporary")
                    .borrowing
            }
            PlaceRoot::Member(scope) => {
                &mut self
                    .members
                    .iter_mut()
                    .find(|member| member.scope == *scope)
                    .expect("active cleanup member")
                    .borrowing
            }
            PlaceRoot::Through { .. } => unreachable!("canonical storage"),
        }
    }

    pub(super) fn insert_member_presence(
        &mut self,
        destination: &Place,
        ty: &Ty,
        value: &Borrowing,
    ) {
        if !self.program.contains_borrow(ty) && !self.program.has_drop_hook(ty) {
            return;
        }
        if !self.exact_address(destination) {
            self.unknown_presence(destination, ty);
            return;
        }
        for target in self.physical(destination) {
            let stored = self.storage_mut(&target.root);
            stored.forget_member_order(&target.fields);
            stored
                .presence
                .insert_member(&target.fields, &value.presence);
        }
    }

    pub(super) fn presence_writes(&self, destination: &Place, ty: &Ty) -> BTreeSet<PresenceWrite> {
        let exact = self.exact_address(destination);
        self.physical(destination)
            .into_iter()
            .map(|mut target| {
                let ty = if exact {
                    ty.clone()
                } else {
                    // Coarse lending names retention storage, not a typed subobject
                    // address. Invalidate its whole owner without inventing a tag
                    // from the smaller referent type.
                    target.fields.clear();
                    match &target.root {
                        PlaceRoot::Local(local) => self.locals[*local].ty.clone(),
                        PlaceRoot::Incoming(incoming) => {
                            let Ty::Reference { referent, .. } = self
                                .program
                                .incoming_type(&self.program.signatures[self.function], incoming)
                            else {
                                unreachable!("referent storage")
                            };
                            *referent
                        }
                        PlaceRoot::Temporary(span) => self.temporary_contents[span].ty.clone(),
                        PlaceRoot::Member(scope) => self
                            .members
                            .iter()
                            .find(|member| member.scope == *scope)
                            .expect("active cleanup member")
                            .ty
                            .clone(),
                        PlaceRoot::Through { .. } => unreachable!("canonical storage"),
                    }
                };
                PresenceWrite {
                    target,
                    ty,
                    invalidation: self.capabilities.capture_referent_write(destination),
                }
            })
            .collect()
    }

    pub(super) fn unknown_presence(&mut self, destination: &Place, ty: &Ty) {
        let writes = self.presence_writes(destination, ty);
        self.invalidate_vacancies(&writes);
        self.widen_presence(writes, &BTreeSet::new());
    }

    pub(super) fn invalidate_vacancies(&mut self, writes: &BTreeSet<PresenceWrite>) {
        for PresenceWrite { target, .. } in writes {
            self.storage_mut(&target.root)
                .forget_vacancies(&target.fields);
        }
    }

    pub(super) fn widen_presence(
        &mut self,
        writes: BTreeSet<PresenceWrite>,
        replaced: &BTreeSet<crate::ir::capabilities::Position>,
    ) {
        let invalidations = writes
            .iter()
            .map(|write| {
                let mut invalidation = write.invalidation.clone();
                invalidation.replaced(replaced);
                invalidation
            })
            .collect::<Vec<_>>();
        self.capabilities.invalidate_referent_writes(&invalidations);
        for PresenceWrite { target, ty, .. } in writes {
            let mut unknown = Borrowing::default();
            unknown.presence.complete(self.program, &ty);
            let stored = self.storage_mut(&target.root);
            let roles = stored
                .subtree(&target.fields)
                .positions()
                .cloned()
                .collect();
            stored.presence.replace(&target.fields, &unknown.presence);
            stored.forget_member_order(&target.fields);
            stored.forget_discriminants(&target.fields);
            self.capabilities.invalidate_storage_refinements(&roles);
        }
    }

    pub(super) fn store_contents(
        &mut self,
        destination: &Place,
        path: &[Component],
        value: &Borrowing,
        weak: bool,
        span: Span,
    ) -> Result<()> {
        self.store_contents_in(destination, path, value, weak, None, span)
    }

    pub(super) fn store_population(
        &mut self,
        base: &Place,
        path: &[Component],
        value: &Borrowing,
        weak: bool,
        span: Span,
        invalidation: &super::capabilities::ReferentWrite,
    ) -> Result<()> {
        if self.whole_storage_targets(base).is_none() {
            return Err(crate::source::Diagnostic::new(
                span,
                "T010",
                "population effects require an exact whole-value base",
            ));
        }
        // Replace a universally described population below this whole base,
        // not the value of a selected runtime Element address.
        self.store_contents_in(base, path, value, weak, Some(invalidation), span)
    }

    fn store_contents_in(
        &mut self,
        destination: &Place,
        path: &[Component],
        value: &Borrowing,
        weak: bool,
        population: Option<&super::capabilities::ReferentWrite>,
        span: Span,
    ) -> Result<()> {
        self.check_storage_retention(
            destination,
            self.retained_places(value.positions().cloned()),
            span,
        )?;
        if let Some(invalidation) = population {
            self.capabilities
                .invalidate_referent_writes(std::slice::from_ref(invalidation));
        } else {
            let mut write = destination.clone();
            write.fields.extend_from_slice(path);
            self.capabilities.invalidate_referents(&[write].into());
        }
        let population = population.is_some();
        if !self.exact_address(destination) {
            assert!(
                !value.has_capabilities(),
                "borrow-containing stores require exact lending routes"
            );
            // The real write is checked at its typed reference, but its enclosing
            // retention target is not the subobject receiving these value bits.
            self.unknown_presence(destination, &Ty::Unit);
            return Ok(());
        }
        let targets = self.physical(destination);
        let uncertain = weak || targets.len() != 1;
        let mut changed = BTreeSet::new();
        for target in targets {
            let mut prefix = target.fields.clone();
            prefix.extend_from_slice(path);
            // A selected descriptor can address one pointee of an incoming
            // member population. Its canonical root still represents the
            // peers as well; one source write cannot replace their contents.
            let repeated = prefix.contains(&Component::Element)
                || matches!(&target.root, PlaceRoot::Incoming(source) if source.is_repeated());
            let strong = !uncertain && (population || !repeated);
            let selection = if !population && !repeated {
                match &destination.root {
                    PlaceRoot::Through { positions, .. } if positions.len() == 1 => {
                        Some((&positions[0], destination.fields.as_slice(), &target, weak))
                    }
                    _ => None,
                }
            } else {
                None
            };
            let value = self.locate_storage(&target.root, &prefix, value, !strong, selection);
            if let PlaceRoot::Local(local) = &target.root {
                changed.insert(*local);
            }
            // A population envelope already includes every retained member.
            // A single Element write or uncertain base still keeps old values.
            let stored = self.storage_mut(&target.root);
            if strong {
                stored.replace(&prefix, &value);
                if let Some(order) = value.ordered_members(&[]) {
                    stored.set_member_order(prefix, order.to_vec());
                }
            } else {
                // Join the entire occurrence, including vacancy. An alternative
                // real write must not leave an earlier absence certificate live.
                let mut alternatives = stored.subtree(&prefix);
                if !stored.may_contain(&prefix) {
                    alternatives.vacate(&[], stored.vacancy(&prefix).cloned().unwrap_or_default());
                }
                alternatives.merge(&value);
                stored.replace(&prefix, &alternatives);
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
