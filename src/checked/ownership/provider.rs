use super::*;

// Each constructor gives a separate induction hypothesis. Partition the
// incoming carriers by whether their initial contents satisfy the bound.
// The empty (static) carrier belongs to every applicable partition.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Invariant {
    owner: StructId,
    operation: lending::Key,
    publication: Span,
    // Concrete operations reached through a default's returned self loans.
    delegates: BTreeSet<lending::Key>,
    excluded: BTreeMap<usize, Span>,
    projected: BTreeSet<usize>,
    inputs: BTreeMap<usize, BTreeSet<usize>>,
    sources: Vec<DependencySource>,
    pub(super) depth: usize,
}

fn field(path: &[Part]) -> Option<usize> {
    match path.first() {
        Some(Part::Field(i)) => Some(*i),
        _ => None,
    }
}
fn from_field(dep: &Dependency) -> Option<usize> {
    dep.loan
        .as_ref()
        .and_then(|l| field(&l.backing.path))
        .or_else(|| field(dep.via.as_deref()?))
}
fn admits(sources: &[DependencySource], index: usize, dep: &Dependency) -> bool {
    sources.iter().any(|s| {
        (s.param == index
            && (!s.inherited || dep.via.as_ref().is_some_and(|v| v.starts_with(&s.selector))))
            || s.bindings
                .iter()
                .any(|input| admits(&input.terms, index, dep))
    })
}
fn depth(s: &DependencySource) -> usize {
    s.bindings
        .iter()
        .flat_map(|input| &input.terms)
        .map(|t| 1 + depth(t))
        .max()
        .unwrap_or(0)
}

impl ProviderChecks {
    pub(in crate::checked) fn publishes_default(&self, tr: TraitId, slot: usize) -> bool {
        self.invariants
            .iter()
            .any(|inv| inv.operation.operation == LendingOperation::Method(tr, slot))
    }
}

impl Invariant {
    pub(crate) fn owner(&self) -> StructId {
        self.owner
    }

    /// Publication and exclusion sites are diagnostic evidence, not obligations.
    pub(crate) fn contract(
        &self,
        operation: impl Fn(LendingOperation) -> String,
        sources: impl Fn(&[DependencySource]) -> Vec<String>,
    ) -> impl serde::Serialize {
        let key = |k: &lending::Key| (operation(k.operation), k.path.clone());
        (
            key(&self.operation),
            self.delegates.iter().map(key).collect::<BTreeSet<_>>(),
            self.excluded.keys().collect::<Vec<_>>(),
            &self.projected,
            &self.inputs,
            sources(&self.sources),
            self.depth,
        )
    }

    // Widen only the finite sets of possible origins and obligations. A
    // replay may exclude a carrier and thus stop propagating through it;
    // that must not erase a dependency observed in an earlier round.
    pub(super) fn widen(&mut self, next: Self) {
        debug_assert_eq!(
            (self.owner, &self.operation, self.publication),
            (next.owner, &next.operation, next.publication)
        );
        self.excluded.extend(next.excluded);
        self.projected.extend(next.projected);
        for (field, sources) in next.inputs {
            self.inputs.entry(field).or_default().extend(sources);
        }
    }

    // An inherited body is checked once under Self. Follow the projections
    // on its returned loans through the implementing trait slots, imposing
    // the original publication only on the delegated payloads that escape.
    pub(super) fn resolve_defaults(
        &mut self,
        program: &CheckedProgram,
        summaries: &Summaries,
    ) -> Result<()> {
        let mut pending = vec![self.operation.clone()];
        let mut seen = BTreeSet::new();
        while let Some(key) = pending.pop() {
            if !seen.insert(key.clone()) {
                continue;
            }
            let LendingOperation::Method(tr, slot) = key.operation else {
                continue;
            };
            let method = &program.traits[tr.0].methods[slot];
            let Some(default) = method.default_body else {
                continue;
            };
            if !program.impls_for_trait(tr).iter().any(|id| {
                let imp = &program.impls[id.0];
                matches!(imp.target_ty, Type::Struct(owner, _) if owner == self.owner)
                    && !imp.methods.iter().any(|(name, _)| name == &method.name)
            }) {
                continue;
            }
            let Some(results) = summaries.get(&default) else {
                return Err(self.error(method.span, "return", self.publication));
            };
            for (component, source, span) in results {
                if !lending::key(&method.name, component).starts_with(&key.path) {
                    continue;
                }
                let Some(source) = source else {
                    return Err(self.error(*span, "return", self.publication));
                };
                if self.delegates.insert(source.clone()) {
                    pending.push(source.clone());
                }
            }
        }
        Ok(())
    }

    fn proves(
        &self,
        term: &DependencySource,
        receiver: LocalId,
        field_index: usize,
        loan: &Loan,
        applications: &[lending::Application],
    ) -> bool {
        let supplies = |i| {
            self.inputs
                .get(&i)
                .is_some_and(|params| params.len() == 1 && params.contains(&term.param))
        };
        if term.operation.is_empty() {
            return supplies(field_index);
        }
        let Some((outer, rest)) = applications.split_last() else {
            return supplies(field_index)
                && loan.projection.as_ref().is_some_and(|(place, op)| {
                    place.root == receiver
                        && place.path == [Part::Field(field_index)]
                        && op.starts_with(&lending::Key::source(term))
                });
        };
        outer.receiver.root == receiver
            && outer.receiver.path.len() == 1
            && field(&outer.receiver.path).is_some_and(supplies)
            && outer.operation.starts_with(&lending::Key::source(term))
            && term.bindings.iter().any(|input| {
                input.param_index == outer.input
                    && input
                        .terms
                        .iter()
                        .any(|inner| self.proves(inner, receiver, field_index, loan, rest))
            })
    }

    fn covers_origin(&self, prefix: &[Part], dep: &Dependency, capture: &[usize]) -> bool {
        let Some(path) = dep
            .loan
            .as_ref()
            .map(|l| l.backing.path.as_slice())
            .or(dep.via.as_deref())
        else {
            return false;
        };
        // Both sides of a projected capture are relative to its synthetic
        // parameter. Compare them in the original provider's coordinates.
        let mut origin = capture
            .iter()
            .copied()
            .map(Part::Field)
            .chain(path.iter().copied());
        prefix.iter().all(|part| origin.next() == Some(*part))
            && matches!(origin.next(), Some(Part::Field(i)) if !self.excluded.contains_key(&i))
    }

    fn error(&self, span: Span, action: &str, publication: Span) -> Diagnostic {
        let path = self.operation.path.join(".");
        let mut err = Diagnostic::invalid(
            "V1005",
            format!("{action} exceeds the published {path} bound"),
        )
        .at(span);
        err.related
            .push((publication, format!("{path} bound published here")));
        err
    }
}

pub(super) type Summaries = BTreeMap<FnId, Vec<(Path, Option<lending::Key>, Span)>>;

pub(super) fn summarize_default(
    mir: &Body,
    body: &ProviderBody,
    states: &States,
    summaries: &mut Summaries,
) {
    let Some(id) = body.captures.function else {
        return;
    };
    let Some(receiver) = body
        .params
        .first()
        .filter(|p| p.name == "self" && matches!(p.ty, Type::Param(0)))
    else {
        return;
    };
    let results = summaries.entry(id).or_default();
    for (&bb, (exit, payload, span)) in &mir.facts().exits {
        let (Some(v), Some(state)) = (payload, states.get(&mir.end(bb))) else {
            continue;
        };
        let slot = &Slot::Value(*v);
        for dep in state.values.get(slot).into_iter().flatten() {
            if dep.role != DependencyRole::Provenance
                || dep.origin != BackingOrigin::Known(Origin::Param(0))
            {
                continue;
            }
            let source = dep
                .loan
                .as_ref()
                .and_then(|l| l.projection.as_ref())
                .and_then(|(place, key)| {
                    (place.root == receiver.local && place.path.is_empty()).then(|| key.clone())
                });
            let mut component = match exit {
                Exit::ReturnOk => payload_path(VariantId::Ok),
                Exit::Fail => payload_path(VariantId::Err),
                _ => vec![],
            };
            component.extend_from_slice(&dep.component);
            results.push((component, source, *span));
        }
    }
}

pub(super) type Records = BTreeMap<Slot, (StructId, BTreeMap<usize, Span>)>;

pub(super) fn records(body: &Body, captures: &CaptureBindings) -> Records {
    if captures.is_closure || captures.lending.bounds(None).is_empty() {
        return Records::new();
    }
    body.facts()
        .flows
        .iter()
        .filter_map(|(&id, f)| Some((Slot::Value(id), f.record.clone()?)))
        .collect()
}
pub(super) fn establish(
    body: &Body,
    captures: &CaptureBindings,
    records: &Records,
    states: &States,
) -> Result<Vec<Invariant>> {
    let mut result = Vec::new();
    for bound in captures.lending.bounds(None) {
        let key = lending::Key::bound(bound);
        for (&bb, (_, payload, span)) in &body.facts().exits {
            let (Some(v), Some(state)) = (payload, states.get(&body.end(bb))) else {
                continue;
            };
            let payload = &Slot::Value(*v);
            let mut excluded = BTreeMap::new();
            let mut inputs = BTreeMap::<usize, BTreeSet<usize>>::new();
            // A contextual closure can forward a witness, but cannot install
            // a new module-wide representation invariant during invocation.
            let record = records.get(payload);
            let deps = state.values.get(payload).into_iter().flatten();
            let mut projected = BTreeSet::new();
            let witnessed = deps.clone().any(|d| d.publishes(&[], &key));
            let step = record.is_none()
                && deps.clone().any(|d| {
                    d.component.is_empty()
                        && d.lent.as_ref().is_some_and(|b| b.path == key && b.step)
                });
            if (!witnessed && record.is_none())
                || (step && bound.sources.iter().all(|s| s.inherited))
            {
                let path = bound.path.join(".");
                let mut err = Diagnostic::invalid(
                    "V1005",
                    format!("construction exceeds the published {path} bound"),
                )
                .at(*span);
                err.related
                    .push((bound.span, format!("{path} bound published here")));
                return Err(err);
            }
            for dep in deps {
                if dep.role != DependencyRole::Provenance {
                    continue;
                }
                if let Some((_, sites)) = record
                    && let Some(i) = field(&dep.component)
                    && dep.lent.as_ref().is_some_and(|b| b.path == key && b.step)
                    && bound.sources.iter().all(|s| s.inherited)
                {
                    excluded.insert(i, sites.get(&i).copied().unwrap_or(*span));
                }
                let BackingOrigin::Known(Origin::Param(index)) = dep.origin else {
                    continue;
                };
                if let Some(i) = field(&dep.component) {
                    inputs.entry(i).or_default().insert(index);
                }
                // A sibling publication is not evidence for this operation.
                // Only a retained origin of the publishing call itself may
                // defer to its separately checked operation facts.
                if dep
                    .lent
                    .as_ref()
                    .is_some_and(|b| b.path != key || !dep.component.is_empty())
                {
                    continue;
                }
                // Nested terms partition constructor inputs only. They are
                // never independent alternatives for a forwarded result.
                let allowed = if record.is_some() {
                    admits(&bound.sources, index, dep)
                } else {
                    bound.sources.iter().any(|s| {
                        s.param == index
                            && s.operation.is_empty()
                            && (!s.inherited
                                || dep.via.as_ref().is_some_and(|v| v.starts_with(&s.selector)))
                    })
                };
                if !allowed {
                    if dep.lent.is_none()
                        && dep
                            .loan
                            .as_ref()
                            .is_some_and(|l| l.retained_for.contains(&key))
                    {
                        if let Some(i) = field(&dep.component) {
                            projected.insert(i);
                        }
                        continue;
                    }
                    if let Some((_, sites)) = record
                        && let Some(i) = field(&dep.component)
                    {
                        excluded.insert(i, sites.get(&i).copied().unwrap_or(*span));
                    } else {
                        return Err(Diagnostic::invalid(
                            "V1005",
                            format!(
                                "construction exceeds the published {} bound",
                                bound.path.join(".")
                            ),
                        )
                        .at(*span));
                    }
                }
            }
            if let Some((owner, _)) = record {
                result.push(Invariant {
                    owner: *owner,
                    operation: key.clone(),
                    publication: bound.span,
                    delegates: BTreeSet::new(),
                    inputs,
                    projected,
                    sources: bound.sources.clone(),
                    depth: bound.sources.iter().map(depth).max().unwrap_or(0),
                    excluded,
                });
            }
        }
    }
    Ok(result)
}

impl Analyzer<'_> {
    // A field store can widen the publication at each enclosing provider.
    pub(super) fn widen_publications(
        &self,
        place: &Footprint,
        target: &mut Dependencies,
        incoming: &Dependencies,
        weak: bool,
    ) {
        if !target.iter().any(|d| d.lent.is_some()) {
            return;
        }
        // A call's growth transfers already partition origins by operation.
        // Extend the receiver's own witness, regardless of whether its
        // representation is concrete, generic, opaque or erased. Never create
        // a new publication from growth alone.
        let growth = weak && incoming.iter().any(|d| d.lent.is_some());
        if growth {
            for dep in incoming {
                let Some(bound) = &dep.lent else { continue };
                if target
                    .iter()
                    .any(|prior| prior.publishes(&place.path, &bound.path))
                {
                    let mut tagged = dep.clone();
                    tagged.component.clone_from(&place.path);
                    target.insert(tagged);
                }
            }
        }
        let mut ty = self.locals[place.root.0].ty.clone();
        for n in 0..=place.path.len() {
            if let Type::Struct(owner, _) = ty
                && ((weak && !growth) || n < place.path.len())
            {
                for inv in self
                    .program
                    .provider_invariants
                    .iter()
                    .filter(|inv| inv.owner == owner)
                {
                    if field(&place.path[n..]).is_some_and(|i| inv.excluded.contains_key(&i)) {
                        continue;
                    }
                    // Replacing a projected provider may also introduce a
                    // receiver step, even when it retains no external owner.
                    let step =
                        n < place.path.len() && inv.sources.iter().any(|s| !s.operation.is_empty());
                    let owner_path = &place.path[..n];
                    if !target
                        .iter()
                        .any(|d| d.publishes(owner_path, &inv.operation))
                    {
                        continue;
                    }
                    if step {
                        let mut marker = lending::marker(inv.operation.clone(), true);
                        marker.component = owner_path.to_vec();
                        target.insert(marker);
                    }
                    for dep in incoming
                        .iter()
                        .filter(|d| d.role == DependencyRole::Provenance && d.lent.is_none())
                    {
                        let mut tagged = dep.clone();
                        tagged.component = owner_path.to_vec();
                        tagged.lent = Some(lending::BoundFact {
                            path: inv.operation.clone(),
                            step: false,
                        });
                        target.insert(tagged);
                    }
                }
            }
            if let Some(part) = place.path.get(n) {
                ty = self.step_type(&ty, part);
            }
        }
    }

    fn captured_place(&self, local: LocalId) -> Option<&CapturePlace> {
        self.captures
            .locals
            .iter()
            .find_map(|(place, &id)| (id == local).then_some(place))
    }

    pub(super) fn preserve(
        &self,
        index: usize,
        path: &[Part],
        incoming: &Dependencies,
        span: Span,
        call: bool,
    ) -> Result<()> {
        let param = &self.params[index];
        let captured = self.captured_place(param.local);
        let mut ty = captured
            .map_or(&param.ty, |c| &self.captures.root_types[&c.root])
            .clone();
        let full: Path = captured
            .into_iter()
            .flat_map(|c| c.fields.iter().copied().map(Part::Field))
            .chain(path.iter().cloned())
            .collect();
        let growth = call && incoming.iter().any(|d| d.lent.is_some());
        for n in 0..=full.len() {
            if let Type::Struct(id, _) = &ty
                && !(growth && n == full.len())
            {
                self.preserve_carrier(index, *id, &full[..n], field(&full[n..]), incoming, span)?;
            }
            if let Some(part) = full.get(n) {
                ty = self.step_type(&ty, part);
            }
        }
        // A whole store also replaces providers below the destination. Walk
        // the same typed paths used to seed incoming views, once per provider.
        // An ancestor-only writeback can affect every child, but its operation
        // tag is not a publication by that child. Keep its original backing.
        if !incoming.is_empty() && !self.program.provider_invariants.is_empty() {
            let mut seen = BTreeSet::new();
            for leaf in carrier_paths(self.program, self.generics, &ty) {
                let mut child = ty.clone();
                for (i, part) in leaf.iter().enumerate() {
                    child = self.step_type(&child, part);
                    let Type::Struct(id, _) = &child else {
                        continue;
                    };
                    let path = &leaf[..=i];
                    if !seen.insert(path.to_vec()) {
                        continue;
                    }
                    let mut prefix = full.clone();
                    prefix.extend_from_slice(path);
                    let components = incoming
                        .iter()
                        .filter_map(|d| {
                            let mut dep = d.clone();
                            if starts_with(&dep.component, path) {
                                dep.component.drain(..path.len());
                            } else if starts_with(path, &dep.component) {
                                dep.component.clear();
                                dep.lent = None;
                            } else {
                                return None;
                            }
                            Some(dep)
                        })
                        .collect();
                    self.preserve_carrier(index, *id, &prefix, None, &components, span)?;
                }
            }
        }
        // Growth is an effect of the called interface, including when the
        // implementation and its representation are abstract.
        if call {
            for dep in incoming {
                let (Some(fact), BackingOrigin::Known(Origin::Param(source))) =
                    (&dep.lent, dep.origin)
                else {
                    continue;
                };
                if self.declares_growth(index, &fact.path, source, dep) {
                    continue;
                }
                if source == index
                    && let Type::Struct(id, _) = &ty
                {
                    let mut matched = false;
                    for inv in self
                        .program
                        .provider_invariants
                        .iter()
                        .filter(|inv| inv.owner == *id && inv.operation == fact.path)
                    {
                        if !inv.covers_origin(
                            &full,
                            dep,
                            captured.map_or(&[], |c| c.fields.as_slice()),
                        ) {
                            return Err(inv.error(span, "write", inv.publication));
                        }
                        matched = true;
                    }
                    if matched {
                        continue;
                    }
                }
                if source == index || param.writeback_sources().any(|s| s.param == source) {
                    let path = fact.path.path.join(".");
                    let mut err = Diagnostic::invalid(
                        "V1005",
                        format!("write exceeds the published {path} bound"),
                    )
                    .at(span);
                    err.related
                        .push((param.span, format!("{path} bound published here")));
                    return Err(err);
                }
            }
        }
        Ok(())
    }

    fn declares_growth(
        &self,
        index: usize,
        path: &lending::Key,
        source: usize,
        dep: &Dependency,
    ) -> bool {
        self.captures
            .lending
            .bounds(Some(index))
            .iter()
            .any(|b| b.growth && lending::Key::bound(b) == *path && admits(&b.sources, source, dep))
    }

    fn preserve_carrier(
        &self,
        index: usize,
        id: StructId,
        prefix: &[Part],
        destination: Option<usize>,
        incoming: &Dependencies,
        span: Span,
    ) -> Result<()> {
        let param = &self.params[index];
        let capture = self
            .captured_place(param.local)
            .map_or(&[][..], |c| c.fields.as_slice());
        for inv in self
            .program
            .provider_invariants
            .iter()
            .filter(|inv| inv.owner == id)
        {
            for dep in incoming {
                if dep.role != DependencyRole::Provenance {
                    continue;
                }
                // A whole-place store replaces all carriers. A checked
                // replacement can supply a component proof directly; a
                // plain aggregate still has to establish each carrier.
                if destination.is_none()
                    && incoming.iter().any(|d| d.publishes(&[], &inv.operation))
                {
                    if !dep.publishes(&[], &inv.operation) {
                        continue;
                    }
                } else if destination
                    .or_else(|| field(&dep.component))
                    .is_some_and(|i| inv.excluded.contains_key(&i))
                {
                    continue;
                }
                let BackingOrigin::Known(Origin::Param(source)) = dep.origin else {
                    continue;
                };
                if source == index {
                    if !inv.covers_origin(prefix, dep, capture)
                        && !self.declares_growth(index, &inv.operation, source, dep)
                    {
                        return Err(inv.error(span, "write", inv.publication));
                    }
                } else if self.captures.params.contains(&index) {
                    return Err(inv.error(span, "write", inv.publication));
                } else if incoming
                    .iter()
                    .any(|d| d.component.is_empty() && d.lent.is_some())
                    && !incoming
                        .iter()
                        .any(|d| d.publishes(&[], &inv.operation) && d.origin == dep.origin)
                {
                    // A nested operation grows only its published components.
                    continue;
                } else if param.writeback_sources().any(|s| s.param == source)
                    && !self.declares_growth(index, &inv.operation, source, dep)
                {
                    return Err(inv.error(span, "write", param.span));
                }
            }
        }
        Ok(())
    }
    pub(super) fn verify_lent_result(&self, dep: &Dependency, span: Span) -> Result<()> {
        let Some(id) = self.captures.function else {
            return Ok(());
        };
        let BackingOrigin::Known(Origin::Param(index)) = dep.origin else {
            return Ok(());
        };
        let Some(p) = self.params.get(index) else {
            return Ok(());
        };
        let Type::Struct(owner, _) = p.ty else {
            return Ok(());
        };
        let method = lending::Key::method(self.program, id, &dep.component);
        for inv in &self.program.provider_invariants {
            if inv.owner != owner {
                continue;
            }
            let implementation = index == 0
                && p.name == "self"
                && (method.starts_with(&inv.operation)
                    || inv.delegates.iter().any(|key| method.starts_with(key)));
            let declared = self.from.iter().any(|s| {
                s.param == index
                    && starts_with(&dep.component, &s.component)
                    && s.resolved == Some(inv.operation.operation)
                    && s.operation.starts_with(&inv.operation.path)
            });
            if !implementation && !declared {
                continue;
            }
            if dep
                .loan
                .as_ref()
                .and_then(|l| l.projection.as_ref())
                .is_some_and(|(r, op)| {
                    r.root == p.local && r.path.is_empty() && op.starts_with(&inv.operation)
                })
            {
                continue;
            }
            if let Some(i) = from_field(dep) {
                if let Some(site) = inv.excluded.get(&i) {
                    return Err(inv.error(*site, "construction", inv.publication));
                }
                if inv.projected.contains(&i) {
                    if dep
                        .loan
                        .as_ref()
                        .and_then(|l| l.projection.as_ref())
                        .is_some_and(|(r, op)| {
                            r.root == p.local
                                && r.path == [Part::Field(i)]
                                && op.starts_with(&inv.operation)
                        })
                    {
                        continue;
                    }
                    return Err(inv.error(span, "return", inv.publication));
                }
                if inv.inputs.contains_key(&i)
                    && inv.sources.iter().any(|s| !s.operation.is_empty())
                {
                    if dep.loan.as_ref().is_some_and(|l| {
                        inv.sources
                            .iter()
                            .any(|s| inv.proves(s, p.local, i, l, &l.applications))
                    }) {
                        continue;
                    }
                    return Err(inv.error(span, "return", inv.publication));
                }
            }
            if dep.via.is_none()
                && dep
                    .loan
                    .as_ref()
                    .is_some_and(|l| !l.backing.path.contains(&Part::Referent))
            {
                return Err(inv.error(span, "return", inv.publication));
            }
        }
        Ok(())
    }
}
