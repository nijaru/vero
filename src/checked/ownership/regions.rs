use super::*;
use crate::checked::regions::{check_access, definition};

pub(super) fn call_parameter<'a>(
    program: &'a CheckedProgram,
    target: &CallTarget,
    parameter: usize,
) -> Option<&'a CheckedParam> {
    match target {
        CallTarget::Function(id, _) => program.functions[id.0].params.get(parameter),
        CallTarget::TraitMethod {
            trait_id,
            method_index,
            ..
        }
        | CallTarget::DynMethod {
            trait_id,
            method_index,
            ..
        } => program.traits[trait_id.0].methods[*method_index]
            .params
            .get(parameter),
        _ => None,
    }
}

pub(super) fn call_writebacks<'a>(
    program: &'a CheckedProgram,
    target: &'a CallTarget,
    parameter: usize,
) -> (&'a [DependencySource], &'a [RegionGrant]) {
    match target {
        CallTarget::Callable { signature, .. } => (
            signature
                .effects
                .writes
                .get(&parameter)
                .map(Vec::as_slice)
                .unwrap_or_default(),
            &[],
        ),
        _ => call_parameter(program, target, parameter)
            .map(|p| (p.writeback_from.as_slice(), p.regions.as_slice()))
            .unwrap_or_default(),
    }
}

impl Builder<'_> {
    pub(super) fn acquire_argument(
        &mut self,
        arg: &mut CheckedArgument,
        borrow: bool,
        param: Option<&CheckedParam>,
    ) {
        let Some(param) = param.filter(|param| param.name == "self") else {
            self.acquire(&mut arg.value, arg.acquisition, borrow);
            return;
        };
        let accesses = receiver_accesses(&param.regions, arg.value.span);
        // A non-place expression still needs normal evaluation and temporary
        // storage. For a place, keep only the declared loans through the call.
        if arg.value.place().is_some() {
            let borrower = (borrow || !accesses.is_empty()).then_some(arg.value.id);
            self.acquire_with(&mut arg.value, arg.acquisition, borrower, &accesses, true);
        } else {
            self.acquire(&mut arg.value, arg.acquisition, borrow);
        }
    }

    // A helper or scoped callback may rebind an element through a
    // writable descriptor, even when it takes the descriptor by value.
    pub(super) fn rebind_elements(
        &mut self,
        value: &CheckedExpr,
        acquisition: Acquisition,
        grants: &[RegionGrant],
    ) {
        if !matches!(
            acquisition,
            Acquisition::Mut | Acquisition::Move | Acquisition::MutSpan
        ) {
            return;
        }
        for (path, elem) in loans::mutable_elements(self.program, self.generics, &value.ty) {
            if elem.may_carry_view(self.program, self.generics) {
                let sources = if grants.is_empty() {
                    Vec::new()
                } else {
                    let Some(grant) = grants.iter().find(|g| {
                        g.intent == ProjectionIntent::Mut
                            && paths_overlap(self.program, &[Part::Region(g.region)], &path)
                    }) else {
                        continue;
                    };
                    if grant.writeback_from.is_empty() {
                        grants.iter().map(|g| g.region).collect()
                    } else {
                        vec![grant.region]
                    }
                };
                self.emit(Event::RebindElements {
                    sources,
                    argument: value.id,
                    path,
                    elem,
                    span: value.span,
                    recurse: true,
                });
            }
        }
    }

    pub(super) fn capture_writeback(&mut self, capture: &Capture, captures: &[Capture]) {
        self.rebind_elements(&capture.value, capture.formation, &[]);
        let moved = capture.formation == Acquisition::Move;
        if (capture.formation == Acquisition::Mut || (moved && !capture.writebacks.is_empty()))
            && !matches!(capture.value.ty, Type::Callable(_) | Type::Closure(_))
        {
            let place = self.places[&capture.value.id].clone();
            let incoming = capture
                .writebacks
                .iter()
                .map(|wb| {
                    let source = &captures[wb.param].value;
                    Transfer {
                        slot: Slot::Expr(source.id),
                        component: Vec::new(),
                        mode: wb.mode.clone(),
                        place: self.places.get(&source.id).cloned(),
                        window: Some((None, None)),
                        coerced: false,
                    }
                })
                .collect();
            // The scoped callback may run before its loan is released. Account
            // for its possible writeback now, without assuming it is invoked.
            if let Some(mut event) =
                self.writeback_event(place, &capture.value, &capture.accesses, incoming, !moved)
            {
                if moved
                    && let Event::MutateArg {
                        place,
                        descriptor,
                        captured_assignment,
                        ..
                    } = &mut event
                {
                    if !*descriptor {
                        return;
                    }
                    // Only the incoming descriptor's referents survive the move.
                    *place = None;
                    *captured_assignment = Some(capture.writebacks.iter().any(|w| w.assignment));
                }
                self.emit(event);
            }
        }
    }

    pub(super) fn writeback(
        &mut self,
        place: Footprint,
        value: &CheckedExpr,
        accesses: &[CaptureAccess],
        incoming: Vec<Transfer>,
        rebind: bool,
    ) {
        if let Some(event) = self.writeback_event(place, value, accesses, incoming, rebind) {
            self.emit(event);
        }
    }

    pub(super) fn writeback_event(
        &self,
        place: Footprint,
        value: &CheckedExpr,
        accesses: &[CaptureAccess],
        incoming: Vec<Transfer>,
        rebind: bool,
    ) -> Option<Event> {
        let ty = &value.ty;
        let carriers = if accesses.is_empty() {
            carrier_paths(self.program, self.generics, ty)
        } else {
            accesses
                .iter()
                .filter(|access| access.acquisition == Acquisition::Mut)
                .flat_map(|access| {
                    writeback_carriers(self.program, self.generics, ty, &access.path)
                })
                .collect()
        };
        if !carriers.is_empty() {
            let sources = accesses.iter().map(|access| access.path.clone()).collect();
            Some(Event::MutateArg {
                captured_assignment: None,
                place: Some(place),
                argument: Slot::Expr(value.id),
                rebind: rebind.then_some(value.id),
                // Replacing a view may change its backing, but cannot publish
                // the new backing into scalar cells of the old range.
                descriptor: matches!(ty, Type::Table(TableKind::Exclusive, _))
                    || loans::mutable_elements(self.program, self.generics, ty).any(
                        |(path, elem)| {
                            elem.may_carry_view(self.program, self.generics)
                                && carriers
                                    .iter()
                                    .any(|c| paths_overlap(self.program, c, &path))
                        },
                    ),
                deref_projections: self
                    .deref_projections(value.place().expect("checked writeback place")),
                carriers,
                sources,
                incoming,
                span: value.span,
            })
        } else {
            None
        }
    }
}

pub(super) fn receiver_accesses(grants: &[RegionGrant], span: Span) -> Vec<CaptureAccess> {
    grants
        .iter()
        .map(|grant| CaptureAccess {
            path: vec![Part::Region(grant.region)],
            span,
            acquisition: match grant.intent {
                ProjectionIntent::Read => Acquisition::Read,
                ProjectionIntent::Mut => Acquisition::Mut,
            },
        })
        .collect()
}

// An exclusive view outside the grant cannot supply a backing to this access.
// For non-regional projections keep the whole-value proof.
pub(super) fn shared_access(
    program: &CheckedProgram,
    generics: &GenericParams,
    ty: &Type,
    path: &[Part],
) -> bool {
    if let [Part::Region(region)] = path
        && let Type::Struct(owner, args) = ty.normalize(program, generics)
        && owner == region.0
    {
        return definition(program, *region).fields.iter().all(|&index| {
            let field = &program.structs[owner.0].fields[index];
            loans::only_shared_backing(
                program,
                generics,
                &field.ty.substitute_and_normalize(program, generics, &args),
            )
        });
    }
    loans::only_shared_backing(program, generics, ty)
}

impl Analyzer<'_> {
    // A set of shared regions is closed under repeated visits if every
    // reachable state leaves its fields backed only by static values or
    // incoming referents from that same set. This checks direct writes,
    // indirect stores through derived spans, writeback calls, and defers
    // through one solved dataflow view.
    pub(super) fn shared_visit_fields(
        &self,
        states: &[Option<State>],
        source: usize,
        param: &CheckedParam,
        accesses: &[CaptureAccess],
        result: &[Part],
    ) -> Option<Vec<usize>> {
        let [Part::Field(field)] = result else {
            return None;
        };
        let mut fields = Vec::new();
        for access in accesses {
            let [Part::Region(region)] = access.path.as_slice() else {
                return None;
            };
            if shared_access(self.program, self.generics, &param.ty, &access.path) {
                fields.extend_from_slice(&definition(self.program, *region).fields);
            }
        }
        if !fields.contains(field) {
            return None;
        }
        let selected = |path: &[Part]| {
            fields
                .iter()
                .any(|&i| paths_overlap(self.program, path, &[Part::Field(i)]))
        };
        for (node, state) in states.iter().enumerate() {
            let Some(state) = state else { continue };
            // A projected alias writes through its own local rather than the
            // receiver's stored field facts.
            if matches!(self.graph[node].event, Event::BindProjection { .. }) {
                return None;
            }
            let mut after = state.clone();
            if self.apply(node, &mut after, None).is_err() {
                return None;
            }
            for dep in after
                .values
                .get(&Slot::Local(param.local))
                .into_iter()
                .flatten()
            {
                if dep.role != DependencyRole::Provenance || !selected(&dep.component) {
                    continue;
                }
                match dep.origin {
                    BackingOrigin::Known(Origin::Static) => {}
                    BackingOrigin::Known(Origin::Param(origin)) if origin == source => {
                        let loan = dep.loan.as_ref()?;
                        if loan.exclusive
                            || loan.backing.root != param.local
                            || !loan.backing.path.contains(&Part::Referent)
                            || !matches!(
                                loan.backing.path.first(),
                                Some(Part::Field(origin_field)) if fields.contains(origin_field)
                            )
                        {
                            return None;
                        }
                    }
                    _ => return None,
                }
            }
        }
        Some(fields)
    }
}

pub(super) fn access_set(
    program: &CheckedProgram,
    generics: &GenericParams,
    ty: &Type,
    out: Slot,
    base: Access,
    requested: &[CaptureAccess],
) -> Event {
    let accesses = requested
        .iter()
        .map(|request| {
            let mut access = base.clone();
            access.place.path.extend_from_slice(&request.path);
            access.acquisition = request.acquisition;
            access.shared_backing = shared_access(program, generics, ty, &request.path);
            access.span = request.span;
            access.descriptor &= request.path.is_empty();
            access.loan = true;
            access
        })
        .collect();
    Event::AccessSet {
        out,
        base_len: base.place.path.len(),
        accesses,
    }
}

impl Analyzer<'_> {
    pub(super) fn apply_access_set(
        &self,
        node: Node,
        state: &mut State,
        all_states: Option<&[Option<State>]>,
        out: Slot,
        base_len: usize,
        accesses: &[Access],
    ) -> Result<()> {
        // An argument or capture can hold several loans in one pointer. All
        // borrows in the set see the incoming state, never one another.
        let mut combined = Dependencies::new();
        for access in accesses {
            debug_assert!(matches!(
                access.acquisition,
                Acquisition::Read | Acquisition::Mut
            ));
            self.apply_event(
                node,
                state,
                all_states,
                &Event::Access {
                    out,
                    access: access.clone(),
                    whole_receiver: false,
                },
            )?;
            // The environment stores the receiver address, not a tuple of
            // flattened results. Restore each subplace's path relative to
            // that address so result selectors can find the stored views.
            let relative = &access.place.path[base_len..];
            let prefix = match relative.split_last() {
                Some((Part::Region(_), fields)) => fields,
                _ => relative,
            };
            combined.extend(
                state
                    .values
                    .remove(&out)
                    .unwrap()
                    .into_iter()
                    .map(|mut dep| {
                        dep.component.splice(..0, prefix.iter().copied());
                        dep
                    }),
            );
        }
        state.values.insert(out, combined);
        Ok(())
    }
}

pub(super) fn conflict_message(
    program: &CheckedProgram,
    actual: &Footprint,
    active: &Footprint,
) -> String {
    let message = "access conflicts with a live loan";
    active
        .path
        .iter()
        .chain(&actual.path)
        .find_map(|part| match part {
            Part::Region(region) => Some(format!(
                "{message} on region {}",
                definition(program, *region).name
            )),
            _ => None,
        })
        .unwrap_or_else(|| message.into())
}

pub(super) fn check_grants(
    program: &CheckedProgram,
    params: &[CheckedParam],
    graph: &[Instruction],
) -> Result<()> {
    if let Some((index, _)) = program.pack(params) {
        for instruction in graph {
            if let Event::Access {
                out: Slot::Expr(id),
                access,
                ..
            } = &instruction.event
                && access.place.root == params[index].local
                && !program.pack_uses.contains(id)
            {
                return Err(Diagnostic::invalid(
                    "V1010",
                    "a pack can only be spread or visited by comptime for",
                )
                .at(access.span));
            }
        }
    }
    let Some(receiver) = params.iter().find(|param| !param.regions.is_empty()) else {
        return Ok(());
    };
    let check = |place: &Footprint, acquisition, whole_receiver, span| {
        if place.root == receiver.local {
            check_access(
                program,
                receiver,
                &place.path,
                acquisition,
                whole_receiver,
                span,
            )?;
        }
        Ok(())
    };
    for instruction in graph {
        match &instruction.event {
            Event::Access {
                access,
                whole_receiver,
                ..
            } => check(
                &access.place,
                access.acquisition,
                *whole_receiver,
                access.span,
            )?,
            Event::AccessSet { accesses, .. } => {
                for access in accesses {
                    check(&access.place, access.acquisition, false, access.span)?;
                }
            }
            Event::Assign { place, span, .. } => check(place, Acquisition::Mut, false, *span)?,
            _ => {}
        }
    }
    Ok(())
}

// A mutable yield may use only the mutable portion of the receiver. Its
// activation still holds the separate read loans until the projection ends.
pub(super) fn alias_allows(origin: BackingOrigin, loan: &Loan, exclusive: bool) -> bool {
    !matches!(origin, BackingOrigin::Projection(_)) || !exclusive || loan.exclusive
}

// A regional writeback can target only members of its mutable footprint.
fn writeback_carriers(
    program: &CheckedProgram,
    generics: &GenericParams,
    ty: &Type,
    path: &[Part],
) -> Vec<Path> {
    let (fields, region) = match path.split_last() {
        Some((&Part::Region(region), fields)) => (fields, Some(region)),
        _ => (path, None),
    };
    let ty = fields.iter().fold(ty.clone(), |ty, part| match part {
        Part::Field(field) => ty.project_field(program, generics, *field),
        _ => unreachable!("a capture path contains only fields and a terminal region"),
    });
    let carriers = |member: Option<usize>| {
        let (mut prefix, ty) = (fields.to_vec(), ty.clone());
        let ty = if let Some(field) = member {
            prefix.push(Part::Field(field));
            ty.project_field(program, generics, field)
        } else {
            ty
        };
        carrier_paths(program, generics, &ty)
            .into_iter()
            .map(move |path| {
                let mut full = prefix.clone();
                full.extend(path);
                full
            })
    };
    match region {
        Some(region) => definition(program, region)
            .fields
            .iter()
            .flat_map(|&field| carriers(Some(field)))
            .collect(),
        None => carriers(None).collect(),
    }
}

pub(super) fn writeback_source(
    program: &CheckedProgram,
    place: &Footprint,
    sources: &[Path],
    component: &[Part],
) -> bool {
    if sources.is_empty() {
        paths_overlap(program, &place.path, component)
    } else {
        // Opaque dependencies on an ancestor may back any selected member.
        sources
            .iter()
            .any(|source| paths_overlap(program, source, component))
    }
}

pub(super) fn overlaps_member(
    program: &CheckedProgram,
    region: RegionId,
    field: usize,
    suffix: &[Part],
) -> bool {
    // The descriptor is a member of the region; its external backing isn't.
    definition(program, region).fields.contains(&field) && !suffix.contains(&Part::Referent)
}

pub(super) fn projected_access(
    program: &CheckedProgram,
    prior: Option<&Dependencies>,
    path: &[Part],
) -> Dependencies {
    let Some((&Part::Region(region), base)) = path.split_last() else {
        return projected(prior, path);
    };
    let mut path = base.to_vec();
    path.push(Part::Field(0));
    definition(program, region)
        .fields
        .iter()
        .flat_map(|&field| {
            *path.last_mut().unwrap() = Part::Field(field);
            // A region grants access to its fields without changing the
            // receiver-relative component named by `from value self.field`.
            projected(prior, &path).into_iter().map(move |mut dep| {
                dep.component.insert(0, Part::Field(field));
                dep
            })
        })
        .collect()
}

// Capture stable addresses, not synthetic region addresses. When one use
// requires the address of an aggregate, other uses below it share that pointer
// (and the same logical root in the closure body), but retain their own loans.
pub(super) fn capture_profile<'a>(
    graph: Vec<Instruction>,
    is_outer: impl Fn(LocalId) -> bool,
    protected: impl Iterator<Item = &'a CheckedExpr>,
    named: impl Iterator<Item = (LocalId, Span)>,
) -> Result<BTreeMap<CapturePlace, CaptureProfile>> {
    let mut groups: BTreeMap<CapturePlace, CaptureProfile> = BTreeMap::new();
    let mut record = |place: Footprint, intent, span| {
        if !is_outer(place.root) {
            return;
        }
        // Evaluate an index on invocation, not at environment formation.
        let path: Path = place
            .path
            .into_iter()
            .take_while(|part| matches!(part, Part::Field(_) | Part::Region(_)))
            .collect();
        let capture = CapturePlace {
            root: place.root,
            fields: path
                .iter()
                .map_while(|part| match part {
                    Part::Field(i) => Some(*i),
                    _ => None,
                })
                .collect(),
        };
        record_capture(&mut groups, capture, path, intent, span);
    };
    let intent = |acquisition| match acquisition {
        Acquisition::Move => ParamIntent::Take,
        Acquisition::Mut | Acquisition::MutSpan => ParamIntent::Mut,
        _ => ParamIntent::Read,
    };
    for instruction in graph {
        match instruction.event {
            Event::Access { access, .. } => {
                record(access.place, intent(access.acquisition), access.span)
            }
            Event::AccessSet { accesses, .. } => {
                for access in accesses {
                    record(access.place, intent(access.acquisition), access.span);
                }
            }
            Event::Assign { place, span, .. } => record(place, ParamIntent::Mut, span),
            _ => {}
        }
    }
    // take(x) selects storage at formation, even for an unused binding.
    // Merge field uses under x without making invocation consume it.
    for (root, span) in named {
        record(
            Footprint {
                root,
                path: Vec::new(),
            },
            ParamIntent::Read,
            span,
        );
    }
    // Pin stable exit places until dispatch. Compare against ordinary uses
    // (including defers), not against mutually exclusive exit paths.
    let mut exits = Vec::new();
    for value in protected {
        let place = value.place().expect("protected exit place");
        let capture = CapturePlace {
            root: place.root,
            fields: place
                .projections
                .iter()
                .map(|part| match part {
                    Projection::Field(i) => *i,
                    _ => unreachable!("only stable fields can be protected"),
                })
                .collect(),
        };
        let intent = if value.acquisition == Some(Acquisition::Move) {
            ParamIntent::Mut
        } else {
            ParamIntent::Read
        };
        // A pending move already pins the place exclusively. The visitor
        // can update it until ProtectExit, but cannot consume the capture.
        // A copied view only pins its source for reading.
        if groups.iter().any(|(other, profile)| {
            (other.prefix_of(&capture) || capture.prefix_of(other))
                && profile.uses.values().any(|(access, _)| *access > intent)
        }) {
            return Err(Diagnostic::invalid(
                "V1002",
                "a protected traversal exit place is also used by the visitor",
            )
            .at(value.span));
        }
        exits.push((capture, intent, value.span));
    }
    for (capture, intent, span) in exits {
        let path = capture.fields.iter().copied().map(Part::Field).collect();
        record_capture(&mut groups, capture, path, intent, span);
    }
    Ok(groups)
}

fn record_capture(
    groups: &mut BTreeMap<CapturePlace, CaptureProfile>,
    mut capture: CapturePlace,
    path: Path,
    intent: ParamIntent,
    span: Span,
) {
    if let Some(prior) = groups.keys().find(|prior| prior.prefix_of(&capture)) {
        capture = prior.clone();
    }
    let mut profile = groups.remove(&capture).unwrap_or_default();
    groups.retain(|prior, children| {
        if !capture.prefix_of(prior) {
            return true;
        }
        for (path, &(intent, span)) in &children.uses {
            profile.record(path.clone(), intent, span);
        }
        false
    });
    profile.record(path, intent, span);
    groups.insert(capture, profile);
}

impl CapturePlace {
    fn prefix_of(&self, other: &Self) -> bool {
        self.root == other.root && other.fields.starts_with(&self.fields)
    }
}

#[derive(Default)]
pub(in super::super) struct CaptureProfile {
    uses: BTreeMap<Path, (ParamIntent, Span)>,
}

impl CaptureProfile {
    fn record(&mut self, path: Path, intent: ParamIntent, span: Span) {
        let prior = self.uses.entry(path).or_insert((intent, span));
        if prior.0 < intent {
            *prior = (intent, span);
        }
    }

    pub(in super::super) fn finish(
        self,
        capture: &CapturePlace,
    ) -> (ParamIntent, Span, Vec<CaptureAccess>) {
        let &(intent, span) = self
            .uses
            .values()
            .max_by_key(|(intent, _)| *intent)
            .unwrap();
        // Keep the ordinary capture path for groups that don't need a regional
        // footprint. By-value formation also always acquires actual storage.
        let accesses = if intent != ParamIntent::Take
            && self
                .uses
                .keys()
                .any(|p| matches!(p.last(), Some(Part::Region(_))))
        {
            self.uses
                .into_iter()
                .map(|(path, (intent, span))| CaptureAccess {
                    path: path[capture.fields.len()..].to_vec(),
                    span,
                    acquisition: if intent.access() == ParamIntent::Mut {
                        Acquisition::Mut
                    } else {
                        Acquisition::Read
                    },
                })
                .collect()
        } else {
            Vec::new()
        };
        (intent, span, accesses)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn regional_footprints_overlap_only_their_members_and_ancestors() {
        let program = CheckedProgram {
            structs: vec![CheckedStruct {
                name: "Ledger".into(),
                is_pub: false,
                is_view: false,
                repr_c: false,
                is_hash: false,
                is_copy: false,
                is_clone: false,
                is_equal: false,
                is_debug: false,
                is_order: false,
                generics: GenericParams::default(),
                fields: ["balance", "limit", "pending", "marker"]
                    .into_iter()
                    .map(|name| CheckedField {
                        name: name.into(),
                        is_pub: false,
                        ty: Type::Int,
                        span: Span {
                            file: FileId(0),
                            start: 0,
                            end: 0,
                        },
                    })
                    .collect(),
                regions: vec![
                    CheckedRegion {
                        name: "accounting".into(),
                        fields: vec![0, 2],
                        span: Span {
                            file: FileId(0),
                            start: 0,
                            end: 0,
                        },
                    },
                    CheckedRegion {
                        name: "policy".into(),
                        fields: vec![1],
                        span: Span {
                            file: FileId(0),
                            start: 0,
                            end: 0,
                        },
                    },
                ],
                span: Span {
                    file: FileId(0),
                    start: 0,
                    end: 0,
                },
            }],
            ..CheckedProgram::default()
        };
        let accounting = Part::Region(RegionId(StructId(0), 0));
        let policy = Part::Region(RegionId(StructId(0), 1));
        let place = |path| Footprint {
            root: LocalId(0),
            path,
        };
        let nested = place(vec![Part::Field(3), accounting]);
        for (path, expected) in [
            (vec![], true),
            (vec![Part::Field(3)], true),
            (vec![Part::Field(3), accounting], true),
            (vec![Part::Field(3), policy], false),
            (vec![Part::Field(3), Part::Field(0), Part::Field(1)], true),
            (vec![Part::Field(3), Part::Field(2)], true),
            (vec![Part::Field(3), Part::Field(2), Part::Referent], false),
            (vec![Part::Field(3), Part::Field(1)], false),
            (vec![Part::Field(3), Part::Field(3)], false),
            (vec![Part::Field(4), accounting], false),
        ] {
            let other = place(path);
            assert_eq!(overlaps(&program, &nested, &other), expected, "{other:?}");
            assert_eq!(overlaps(&program, &other, &nested), expected, "{other:?}");
        }
    }
}
