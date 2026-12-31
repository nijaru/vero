use super::*;
use crate::checked::regions::{check_access, definition};

pub(crate) fn call_parameter<'a>(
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
) -> (&'a [DependencySource], &'a [RegionGrant], bool) {
    match target {
        CallTarget::Callable { signature, .. } => (
            signature
                .effects
                .writes
                .get(&parameter)
                .map(Vec::as_slice)
                .unwrap_or_default(),
            &[],
            matches!(
                signature.params.get(parameter),
                Some((ParamIntent::RangeMut, _))
            ),
        ),
        _ => call_parameter(program, target, parameter)
            .map(|p| {
                (
                    p.writeback_from.as_slice(),
                    p.regions.as_slice(),
                    p.intent == ParamIntent::RangeMut,
                )
            })
            .unwrap_or_default(),
    }
}

pub(crate) fn receiver_accesses(grants: &[RegionGrant], span: Span) -> Vec<CaptureAccess> {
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
pub(crate) fn shared_access(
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
        states: &States,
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
        for (&node, state) in states {
            if matches!(
                self.body.inst(node).map(|i| &i.kind),
                Some(InstKind::Effect(ObligationOp::BindProjection { .. }))
            ) {
                return None;
            }
            let mut after = state.clone();
            if self.apply(node, &mut after, Pass::Propagate).is_err() {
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

// Grant checking is structural. Keep the exact MIR acquisitions where they
// exist and supplement them at the checked-body boundary, before discarding
// statements and defers which have no executable expansion.
pub(in crate::checked) fn record_grants(
    program: &CheckedProgram,
    params: &[CheckedParam],
    block: &mut CheckedBlock,
    body: &mut Body,
) {
    let Some(receiver) = params.iter().find(|p| !p.regions.is_empty()) else {
        return;
    };
    record_omitted(program, block, body, &|id| id == receiver.local);
}

pub(super) fn record_omitted(
    program: &CheckedProgram,
    block: &mut CheckedBlock,
    body: &mut Body,
    include: &dyn Fn(LocalId) -> bool,
) {
    struct Grants<'a> {
        program: &'a CheckedProgram,
        include: &'a dyn Fn(LocalId) -> bool,
        seen: BTreeSet<ExprId>,
        stores: BTreeSet<ExprId>,
        omitted: &'a mut Vec<(LocalId, CaptureAccess, bool)>,
    }
    impl Grants<'_> {
        fn record(
            &mut self,
            place: &CheckedPlace,
            mode: Acquisition,
            receiver: bool,
            requests: &[CaptureAccess],
        ) {
            if !(self.include)(place.root) {
                return;
            }
            let path: Path = place
                .projections
                .iter()
                .map(|p| part(self.program, p))
                .collect();
            let out = &mut self.omitted;
            if requests.is_empty() {
                out.push((
                    place.root,
                    CaptureAccess {
                        path,
                        acquisition: mode,
                        span: place.span,
                    },
                    receiver,
                ));
            } else {
                for request in requests {
                    let mut access = request.clone();
                    access.path.splice(..0, path.iter().copied());
                    out.push((place.root, access, false));
                }
            }
        }
        fn place_expr(
            &mut self,
            e: &CheckedExpr,
            mode: Acquisition,
            receiver: bool,
            requests: &[CaptureAccess],
        ) {
            if let CheckedExprKind::Place(p) = &e.kind
                && self.seen.insert(e.id)
            {
                self.record(p, mode, receiver, requests);
            }
        }
        fn argument(&mut self, arg: &CheckedArgument, param: Option<&CheckedParam>) {
            let receiver = param.filter(|p| p.name == "self");
            let requests = receiver
                .map(|p| receiver_accesses(&p.regions, arg.value.span))
                .unwrap_or_default();
            self.place_expr(&arg.value, arg.acquisition, receiver.is_some(), &requests);
        }
    }
    impl walk::Visitor for Grants<'_> {
        fn expression(&mut self, e: &mut CheckedExpr) {
            match &e.kind {
                CheckedExprKind::Call(target, args) => {
                    for arg in args {
                        self.argument(arg, call_parameter(self.program, target, arg.parameter));
                    }
                }
                CheckedExprKind::WithProjection { accessor, args, .. } => {
                    for arg in args {
                        self.argument(
                            arg,
                            self.program.functions[accessor.0].params.get(arg.parameter),
                        );
                    }
                }
                CheckedExprKind::Closure(captures) => {
                    for c in captures {
                        self.place_expr(&c.value, c.formation, false, &c.accesses);
                    }
                }
                CheckedExprKind::Place(_) => {
                    self.place_expr(e, e.acquisition.unwrap_or(Acquisition::Read), false, &[])
                }
                _ => (),
            }
        }
        fn assignment(&mut self, place: &CheckedPlace, value: ExprId) {
            if !self.stores.contains(&value) {
                self.record(place, Acquisition::Mut, false, &[]);
            }
        }
    }
    let facts = body.semantics.ownership.as_mut().unwrap();
    let mut grants = Grants {
        program,
        include,
        seen: facts.accesses.values().map(|g| g.expr).collect(),
        stores: facts.stores.values().map(|s| s.expr).collect(),
        omitted: &mut facts.omitted_grants,
    };
    walk::walk_block(block, &mut grants);
}

pub(super) fn check_grants(
    program: &CheckedProgram,
    params: &[CheckedParam],
    body: &crate::mir::Body<Type, crate::mir::Generic>,
) -> Result<()> {
    if let Some((index, _)) = program.pack(params) {
        for (place, _, _, span, id) in uses(body) {
            if let Some(id) = id
                && place.root == params[index].local
                && !program.pack_uses.contains(&id)
            {
                return Err(Diagnostic::invalid(
                    "V1010",
                    "a pack can only be spread or visited by comptime for",
                )
                .at(span));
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
    for (place, mode, whole, span, _) in uses(body) {
        check(&place, mode, whole, span)?;
    }
    for (_, a, whole) in &body.facts().omitted_grants {
        check_access(program, receiver, &a.path, a.acquisition, *whole, a.span)?;
    }
    Ok(())
}

// A mutable yield may use only the mutable portion of the receiver. Its
// activation still holds the separate read loans until the projection ends.
pub(super) fn alias_allows(origin: BackingOrigin, loan: &Loan, exclusive: bool) -> bool {
    !matches!(origin, BackingOrigin::Projection(_)) || !exclusive || loan.exclusive
}

// A regional writeback can target only members of its mutable footprint.
pub(super) fn writeback_carriers(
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
        Part::Index(Some(_)) => {
            let Type::Array { elem, .. } = ty else {
                unreachable!("indexed array capture")
            };
            *elem
        }
        _ => unreachable!("invalid capture path"),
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
fn uses(
    body: &crate::mir::Body<Type, crate::mir::Generic>,
) -> impl Iterator<Item = (Footprint, Acquisition, bool, Span, Option<ExprId>)> {
    let facts = body.semantics.ownership.as_deref().unwrap();
    let root = |local: crate::mir::LocalId| body.locals[local].checked_local.unwrap();
    body.blocks
        .iter()
        .flat_map(|b| &b.instructions)
        .flat_map(move |inst| {
            let reads = inst
                .result
                .and_then(|v| facts.accesses.get(&v))
                .into_iter()
                .flat_map(move |group| {
                    group.accesses.iter().map(move |a| {
                        (
                            Footprint {
                                root: root(group.root),
                                path: a.path.clone(),
                            },
                            a.acquisition,
                            group.whole_receiver,
                            a.span,
                            Some(group.expr),
                        )
                    })
                });
            let write = facts.stores.get(&inst.id).map(|s| {
                (
                    Footprint {
                        root: root(s.root),
                        path: s.path.clone(),
                    },
                    Acquisition::Mut,
                    false,
                    s.span,
                    None,
                )
            });
            reads.chain(write)
        })
}

pub(super) fn capture_profile<'a>(
    body: &crate::mir::Body<Type, crate::mir::Generic>,
    is_outer: impl Fn(LocalId) -> bool,
    protected: impl Iterator<Item = &'a CheckedExpr>,
    named: impl Iterator<Item = (LocalId, Span)>,
) -> Result<BTreeMap<CapturePlace, CaptureProfile>> {
    let mut groups: BTreeMap<CapturePlace, CaptureProfile> = BTreeMap::new();
    let mut record = |place: Footprint, intent, span| {
        if !is_outer(place.root) {
            return;
        }
        // Capture the stable address. A known index can narrow which array
        // element is used without evaluating an index at formation.
        let mut path = Vec::new();
        for part in place.path {
            match part {
                Part::Field(_) | Part::Region(_) => path.push(part),
                Part::Index(Some(_)) => {
                    path.push(part);
                    break;
                }
                _ => break,
            }
        }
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
    for (place, mode, _, span, _) in uses(body) {
        record(place, intent(mode), span);
    }
    for (root, a, _) in &body.facts().omitted_grants {
        record(
            Footprint {
                root: *root,
                path: a.path.clone(),
            },
            intent(a.acquisition),
            a.span,
        );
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
        // The visitor can update the owner until ProtectPlace, but cannot
        // consume it before dispatch moves it out of the enclosing frame.
        let intent = ParamIntent::Mut;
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
        array_visitor: bool,
    ) -> (ParamIntent, Span, Vec<CaptureAccess>) {
        let &(intent, span) = self
            .uses
            .values()
            .max_by_key(|(intent, _)| *intent)
            .unwrap();
        // A whole or dynamic use defeats the single-cell proof. Keep the
        // array as the physical capture, just as for a regional receiver.
        let single_cell = array_visitor
            && self.uses.len() == 1
            && self
                .uses
                .keys()
                .any(|p| matches!(&p[capture.fields.len()..], [Part::Index(Some(_))]));
        let regional = self
            .uses
            .keys()
            .any(|p| matches!(p.last(), Some(Part::Region(_))));
        let accesses = if intent != ParamIntent::Take && (single_cell || regional) {
            self.uses
                .into_iter()
                .map(|(path, (intent, span))| CaptureAccess {
                    path: path[capture.fields.len()..]
                        .iter()
                        .take_while(|p| single_cell || !matches!(p, Part::Index(_)))
                        .copied()
                        .collect(),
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
