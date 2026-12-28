use super::*;
use std::collections::VecDeque;

impl Analyzer<'_> {
    fn parameter(&self, local: LocalId) -> Option<(usize, &CheckedParam)> {
        self.params
            .iter()
            .enumerate()
            .find(|(_, p)| p.local == local)
    }

    // Rebinding a shared descriptor changes the cursor, not its backing.
    // Captures have no external writeback sources, so each visit can only
    // forward the capture's incoming dependencies or static values. Never
    // use that proof for a fresh borrow of the changing place itself.
    pub(super) fn visit_source_mode(
        &self,
        states: &[Option<State>],
        source: usize,
        dep: &Dependency,
    ) -> Option<TransferMode> {
        let accesses = self.captures.exit_inputs.get(&source)?;
        let param = &self.params[source];
        match param.intent {
            ParamIntent::Read | ParamIntent::RangeRead => Some(match &dep.via {
                Some(path) if path.is_empty() => TransferMode::WholeValue,
                Some(path) => TransferMode::Selector(path.clone()),
                None => {
                    borrowed_region(dep, param).map_or(TransferMode::Whole, TransferMode::Region)
                }
            }),
            ParamIntent::Mut if !accesses.is_empty() => {
                let shared_access = |a: &CaptureAccess| {
                    regions::shared_access(self.program, self.generics, &param.ty, &a.path)
                };
                let shared = accesses.iter().all(shared_access);
                let loan = dep.loan.as_ref()?;
                if !loan.exclusive
                    && loan.backing.root == param.local
                    && let Some(path) = loan.backing.path.strip_suffix(&[Part::Referent])
                    && carrier_paths(self.program, self.generics, &param.ty)
                        .iter()
                        .any(|p| p == path)
                    && accesses
                        .iter()
                        .any(|a| paths_overlap(self.program, path, &a.path))
                {
                    // A read-only carrier cannot have been rebound on a
                    // previous visit. Keep its exact selector even when
                    // another region lends exclusive access.
                    if dep.via.as_deref() == Some(path)
                        && matches!(path, [Part::Field(_)])
                        && accesses
                            .iter()
                            .filter(|a| paths_overlap(self.program, path, &a.path))
                            .all(|a| a.acquisition == Acquisition::Read && shared_access(a))
                    {
                        return Some(TransferMode::Selector(path.to_vec()));
                    }
                    // A previous visit can copy a descriptor from any
                    // captured region into a mutable field.
                    if shared {
                        return Some(TransferMode::VisitBacking);
                    }
                    return self
                        .shared_visit_fields(states, source, param, accesses, path)
                        .map(TransferMode::VisitFields);
                }
                // Earlier visits may change owned storage before it is borrowed.
                // Ordinary liveness protects the loan up to publication, then
                // protect_exit keeps the slot live through cleanup. Stop ends
                // traversal. Stored views still need the incoming backing proof.
                let region = borrowed_region(dep, param)?;
                let mode = TransferMode::Region(region);
                let path = [Part::Region(region)];
                if !accesses.iter().any(|a| a.path == path) {
                    return None;
                }
                if shared
                    || !accesses.iter().any(|a| {
                        a.acquisition == Acquisition::Mut
                            && paths_overlap(self.program, &path, &a.path)
                    })
                {
                    return Some(mode);
                }
                let Type::Struct(owner, args) = param.ty.normalize(self.program, self.generics)
                else {
                    return None;
                };
                (owner == region.0
                    && crate::checked::regions::definition(self.program, region)
                        .fields
                        .iter()
                        .all(|&index| {
                            !self.program.structs[owner.0].fields[index]
                                .ty
                                .substitute(&args)
                                .may_carry_view(self.program, self.generics)
                        }))
                .then_some(mode)
            }
            ParamIntent::Mut | ParamIntent::RangeMut => {
                (dep.via.as_ref().is_some_and(|path| {
                    carrier_paths(self.program, self.generics, &param.ty).contains(path)
                }) && dep.loan.as_ref().is_some_and(|loan| {
                    !loan.exclusive
                        && loan.backing.root == param.local
                        && loan.backing.path.contains(&Part::Referent)
                }) && loans::only_shared_backing(self.program, self.generics, &param.ty))
                .then_some(TransferMode::WholeValue)
            }
            ParamIntent::Take => None,
        }
    }

    fn param_decl_span(&self, param: &CheckedParam) -> Span {
        self.captures
            .decl_spans
            .get(&param.local)
            .copied()
            .unwrap_or(param.span)
    }

    fn writeback_violation(
        &self,
        index: usize,
        dep: &Dependency,
        span: Span,
        message: &str,
    ) -> Diagnostic {
        let target = &self.params[index];
        let target_is_capture = self.captures.params.contains(&index);
        let target_span = self.param_decl_span(target);
        let target_note = if target_is_capture {
            format!("captured binding '{}' is declared here", target.name)
        } else {
            format!("writeback target '{}' declared here", target.name)
        };
        let mut error = Diagnostic::invalid("V1005", message).at(span);
        match dep.origin {
            BackingOrigin::Known(Origin::Param(source)) if source == index => {
                let kind = if target_is_capture {
                    "captured binding"
                } else {
                    "parameter"
                };
                error.related.push((
                    target_span,
                    format!(
                        "{kind} '{}' cannot store a self-referential view of its own storage",
                        target.name
                    ),
                ));
            }
            BackingOrigin::Known(Origin::Param(source)) => {
                if let Some(source_param) = self.params.get(source) {
                    let source_span = self.param_decl_span(source_param);
                    if target_is_capture {
                        let label = if !self.captures.params.contains(&source) {
                            error.message = format!(
                                "cannot retain a view of '{}' in '{}' after the callback returns",
                                source_param.name, target.name
                            );
                            format!(
                                "stored view depends on callback parameter '{}', which cannot escape the closure",
                                source_param.name
                            )
                        } else if source_param.intent.access() == ParamIntent::Mut {
                            format!(
                                "stored view depends on mutable capture '{}', which can be modified across invocations",
                                source_param.name
                            )
                        } else {
                            format!(
                                "captured binding '{}' cannot retain a view from '{}'",
                                target.name, source_param.name
                            )
                        };
                        error.related.push((source_span, label));
                    } else if self.captures.params.contains(&source) {
                        error.related.push((
                            source_span,
                            format!(
                                "stored view depends on captured binding '{}', which cannot be published through parameter '{}'",
                                source_param.name, target.name
                            ),
                        ));
                    } else if target.writeback_sources().any(|s| s.param == source) {
                        error.related.push((
                            source_span,
                            format!(
                                "the declared writeback dependency on '{}' does not cover this stored view",
                                source_param.name
                            ),
                        ));
                    } else {
                        let qualifier = if dep.via.is_some() { "value " } else { "" };
                        error.related.push((
                            source_span,
                            format!(
                                "stored view depends on '{}'; include '{qualifier}{}' in the <= clause of '{}'",
                                source_param.name, source_param.name, target.name
                            ),
                        ));
                    }
                }
                error.related.push((target_span, target_note));
            }
            BackingOrigin::Known(Origin::Local(id)) => {
                error.related.push((
                    self.locals[id.0].span,
                    "local backing storage is declared here".into(),
                ));
                error.related.push((target_span, target_note));
            }
            BackingOrigin::Temporary(_, site) => {
                error
                    .related
                    .push((site, "temporary backing storage is acquired here".into()));
                error.related.push((target_span, target_note));
            }
            _ => {}
        }
        error
    }

    fn temporary_writeback_violation(&self, dep: &Dependency, span: Span) -> Diagnostic {
        let mut error = Diagnostic::invalid(
            "V1005",
            "writeback would retain a view of temporary storage",
        )
        .at(span);
        if let BackingOrigin::Temporary(_, site) = dep.origin {
            error
                .related
                .push((site, "temporary backing storage is acquired here".into()));
        }
        error
    }

    pub(super) fn origin_related(&self, origin: BackingOrigin) -> Option<(Span, String)> {
        match origin {
            BackingOrigin::Known(Origin::Local(id)) => Some((
                self.locals[id.0].span,
                "local backing storage is declared here".into(),
            )),
            BackingOrigin::Temporary(_, site) => {
                Some((site, "temporary backing storage is acquired here".into()))
            }
            BackingOrigin::Projection(local) => {
                Some((self.locals[local.0].span, "projection is bound here".into()))
            }
            BackingOrigin::AdapterFrame(file, start, end) => Some((
                Span { file, start, end },
                "adapter borrows this call's storage here".into(),
            )),
            BackingOrigin::GpuScope(_, file, start, end) => {
                Some((Span { file, start, end }, "GPU work admitted here".into()))
            }
            BackingOrigin::Known(Origin::Param(source)) => self.params.get(source).map(|param| {
                let span = self.param_decl_span(param);
                let label = if self.captures.params.contains(&source) {
                    format!("captured binding '{}' is declared here", param.name)
                } else {
                    format!("parameter '{}' is declared here", param.name)
                };
                (span, label)
            }),
            BackingOrigin::Known(Origin::Static) => None,
        }
    }

    fn dependency_violation(&self, dep: &Dependency, span: Span, message: &str) -> Diagnostic {
        let mut error = Diagnostic::invalid("V1005", message).at(span);
        if let Some(related) = self.origin_related(dep.origin) {
            error.related.push(related);
        }
        error
    }

    fn check_visit_result(
        &self,
        states: &[Option<State>],
        incoming: &Dependencies,
        span: Span,
    ) -> Result<()> {
        for dep in incoming {
            let message = match dep.origin {
                BackingOrigin::Known(Origin::Static) => continue,
                BackingOrigin::Known(Origin::Param(source))
                    if self.visit_source_mode(states, source, dep).is_some() =>
                {
                    continue;
                }
                BackingOrigin::Known(Origin::Param(source))
                    if self.captures.params.contains(&source) =>
                {
                    "cannot prove that the loop exit's view dependency survives changes to this capture"
                }
                _ => "loop exit carries a view dependency that cannot outlive the visit",
            };
            return Err(self.dependency_violation(dep, span, message));
        }
        Ok(())
    }

    fn read_only_capture_source(&self, source: usize, dep: &Dependency) -> bool {
        let Some(accesses) = self.captures.capture_accesses.get(&source) else {
            return false;
        };
        let param = &self.params[source];
        if let Some(region) = borrowed_region(dep, param) {
            let target = [Part::Region(region)];
            return accesses
                .iter()
                .any(|a| a.path == target && a.acquisition == Acquisition::Read)
                && accesses.iter().all(|a| {
                    !paths_overlap(self.program, &target, &a.path)
                        || a.acquisition == Acquisition::Read
                });
        }
        if let Some(loan) = &dep.loan
            && !loan.exclusive
            && loan.backing.root == param.local
            && let Some(path) = loan.backing.path.strip_suffix(&[Part::Referent])
            && !path.is_empty()
        {
            return accesses.iter().any(|a| {
                paths_overlap(self.program, path, &a.path) && a.acquisition == Acquisition::Read
            }) && accesses.iter().all(|a| {
                !paths_overlap(self.program, path, &a.path) || a.acquisition == Acquisition::Read
            });
        }
        false
    }

    fn guards_surviving_storage(&self) -> bool {
        self.is_drop
            || self
                .captures
                .function
                .is_some_and(|id| self.program.functions[id.0].accessor.is_some())
    }

    fn surviving_storage(&self, dest: &Footprint, resolved_or_direct: bool) -> Option<usize> {
        if !self.guards_surviving_storage() {
            return None;
        }
        let (index, _) = self.parameter(dest.root)?;
        if dest.path.contains(&Part::Referent) || !resolved_or_direct {
            Some(index)
        } else {
            None
        }
    }

    // Parameter identity alone cannot justify moving backing between
    // cells behind one descriptor. Cross-parameter accessor writes still
    // go through the ordinary <= checks; Drop has no such publication.
    fn check_external_write<'a>(
        &self,
        index: usize,
        incoming: impl IntoIterator<Item = &'a Dependency>,
        span: Span,
    ) -> Result<()> {
        for dep in incoming {
            if matches!(dep.origin, BackingOrigin::Known(Origin::Static)) {
                continue;
            }
            if self.is_drop {
                return Err(self.writeback_violation(
                    index,
                    dep,
                    span,
                    "Drop cannot publish a view dependency into surviving storage",
                ));
            }
            if dep.origin == BackingOrigin::Known(Origin::Param(index)) {
                return Err(self.redistribute_violation(index, span));
            }
        }
        Ok(())
    }

    fn redistribute_violation(&self, index: usize, span: Span) -> Diagnostic {
        let param = &self.params[index];
        let message = if self.is_drop {
            "Drop cannot call an operation that may redistribute view dependencies in surviving storage"
        } else {
            "accessor cleanup cannot redistribute view dependencies in surviving storage"
        };
        let mut error = Diagnostic::invalid("V1005", message).at(span);
        error.related.push((
            param.span,
            format!(
                "surviving storage reached through '{}' declared here",
                param.name
            ),
        ));
        error
    }

    fn allowed_for_param(&self, dep: &Dependency, index: usize, _descriptor: bool) -> bool {
        match dep.origin {
            BackingOrigin::Known(Origin::Static) => true,
            BackingOrigin::Known(Origin::Param(source)) if source == index => dep
                .loan
                .as_ref()
                .is_none_or(|loan| loan.backing.path.contains(&Part::Referent)),
            BackingOrigin::Known(Origin::Param(source)) => {
                self.params[index].writeback_sources().any(|s| {
                    s.param == source
                        && lending::covers(s, dep, self.params[source].local)
                        && (!s.inherited
                            || dep
                                .via
                                .as_ref()
                                .is_some_and(|via| starts_with(via, &s.selector)))
                }) || (self.captures.params.contains(&index)
                    && self.captures.params.contains(&source)
                    && !self.captures.exit_slots.contains(&self.params[index].local)
                    && self.read_only_capture_source(source, dep))
            }
            _ => false,
        }
    }

    // Validate the resolved destinations, including cells reached indirectly and
    // dependencies redistributed by a helper without any explicit sources.
    fn check_regional_writes(
        &self,
        receiver: &CheckedParam,
        state: &State,
        span: Span,
    ) -> Result<()> {
        let Some(stored) = state.values.get(&Slot::Local(receiver.local)) else {
            return Ok(());
        };
        for grant in &receiver.regions {
            if grant.intent != ProjectionIntent::Mut {
                continue;
            }
            let region = crate::checked::regions::definition(self.program, grant.region);
            for dep in stored {
                if dep.role != DependencyRole::Provenance
                    || matches!(dep.component.first(), Some(Part::Field(f)) if !region.fields.contains(f))
                {
                    continue;
                }
                let allowed = match dep.origin {
                    BackingOrigin::Known(Origin::Static) => true,
                    // The stored component can change. The parameter loan still
                    // names the original field, even after a copy or reborrow.
                    BackingOrigin::Known(Origin::Param(0)) => grant.writeback_from.is_empty()
                        || dep.loan.as_ref().is_some_and(|loan| {
                            loan.backing.root == receiver.local
                                && loan.backing.path.contains(&Part::Referent)
                                && matches!(loan.backing.path.first(), Some(Part::Field(f)) if region.fields.contains(f))
                        }),
                    _ => self.source_covers(&grant.writeback_from, dep),
                };
                if !allowed {
                    let mut error = Diagnostic::invalid(
                        "V1005",
                        format!(
                            "writeback to region '{}' would retain an undeclared backing",
                            region.name
                        ),
                    )
                    .at(span);
                    error.related.push((
                        receiver.span,
                        format!("receiver grant for '{}' declared here", region.name),
                    ));
                    if let BackingOrigin::Known(Origin::Param(source)) = dep.origin
                        && source != 0
                    {
                        let p = &self.params[source];
                        error
                            .related
                            .push((p.span, format!("stored view depends on '{}'", p.name)));
                    }
                    return Err(error);
                }
            }
        }
        Ok(())
    }

    /// Whether a declared source covers a dependency fact: broad sources
    /// cover any fact from their parameter; inherited sources cover facts
    /// loaded through a selector at or below the declared selector.
    fn source_covers(&self, sources: &[DependencySource], dep: &Dependency) -> bool {
        let BackingOrigin::Known(Origin::Param(param)) = dep.origin else {
            return false;
        };
        sources.iter().any(|source| {
            source.param == param
                && lending::covers(source, dep, self.params[param].local)
                && starts_with(&dep.component, &source.component)
                && (!source.inherited
                    || dep
                        .via
                        .as_ref()
                        .is_some_and(|via| starts_with(via, &source.selector)))
        })
    }

    fn incoming_carrier<'a>(&self, dep: &'a Dependency) -> Option<&'a [Part]> {
        let BackingOrigin::Known(Origin::Param(source)) = dep.origin else {
            return None;
        };
        let loan = dep.loan.as_ref()?;
        if loan.backing.root != self.params[source].local {
            return None;
        }
        loan.backing.path.strip_suffix(&[Part::Referent])
    }

    // A position after writeback is not an incoming selector. A field
    // load or method can see a descriptor copied from another field.
    // Element selectors additionally describe loads through the referent.
    fn field_origin(&self, dep: &Dependency, via: Path) -> Path {
        if let Some(existing) = &dep.via {
            return existing.clone();
        }
        if let Some(path) = self.incoming_carrier(dep)
            && !path.is_empty()
            && !starts_with(&via, path)
        {
            return normalize_selector(path);
        }
        via
    }

    /// Annotate param-origin facts loaded through `place`.
    fn annotate_loaded(
        &self,
        prior: Option<&Dependencies>,
        place: &Footprint,
        values: &mut Dependencies,
    ) {
        let Some((param_index, _)) = self.parameter(place.root) else {
            return;
        };
        let mut annotations: BTreeMap<(BackingOrigin, Option<(LoanId, Footprint)>), Path> =
            BTreeMap::new();
        for dep in prior.into_iter().flatten() {
            if dep.origin != BackingOrigin::Known(Origin::Param(param_index)) {
                continue;
            }
            let annotation = if starts_with(&place.path, &dep.component) {
                let mut path = dep.component.clone();
                path.extend_from_slice(&place.path[dep.component.len()..]);
                normalize_selector(&path)
            } else if starts_with(&dep.component, &place.path) {
                normalize_selector(&dep.component)
            } else {
                continue;
            };
            let key = (
                dep.origin,
                dep.loan
                    .as_ref()
                    .map(|loan| (loan.id, loan.backing.clone())),
            );
            annotations.entry(key).or_insert(annotation);
        }
        if annotations.is_empty() {
            return;
        }
        let taken = std::mem::take(values);
        for mut dep in taken {
            let key = (
                dep.origin,
                dep.loan
                    .as_ref()
                    .map(|loan| (loan.id, loan.backing.clone())),
            );
            if let Some(annotation) = annotations.get(&key) {
                dep.via = Some(self.field_origin(&dep, annotation.clone()));
            }
            values.insert(dep);
        }
    }

    pub(super) fn propagate(&self, entry: Node, initial: State) -> Result<Vec<Option<State>>> {
        let mut states = vec![None; self.graph.len()];
        states[entry] = Some(initial);
        let mut pending = VecDeque::from([entry]);
        let mut queued = vec![false; self.graph.len()];
        while let Some(node) = pending.pop_front() {
            queued[node] = false;
            let mut state = states[node].clone().unwrap();
            self.apply(node, &mut state, None)?;
            let nexts = &self.graph[node].next;
            let last_idx = nexts.len().saturating_sub(1);
            let mut state_opt = Some(state);
            for (idx, &next) in nexts.iter().enumerate() {
                let mut incoming = if idx == last_idx {
                    state_opt.take().unwrap()
                } else {
                    state_opt.as_ref().unwrap().clone()
                };
                // A live view reaches its backing cell: retain backing slots
                // transitively so later reads and invalidation checks still
                // see provenance written through another alias.
                if !incoming.values.is_empty() {
                    let live_next = &self.live[next];
                    if !incoming
                        .values
                        .keys()
                        .all(|slot| live_next.contains_key(slot))
                    {
                        let mut retained: BTreeSet<Slot> = incoming
                            .values
                            .keys()
                            .copied()
                            .filter(|slot| live_next.contains_key(slot))
                            .collect();
                        let mut work: Vec<Slot> = retained.iter().copied().collect();
                        while let Some(slot) = work.pop() {
                            if let Some(deps) = incoming.values.get(&slot) {
                                for dep in deps {
                                    if let Some(loan) = &dep.loan {
                                        let backing = Slot::Local(loan.backing.root);
                                        if incoming.values.contains_key(&backing)
                                            && retained.insert(backing)
                                        {
                                            work.push(backing);
                                        }
                                    }
                                }
                            }
                        }
                        incoming.values.retain(|slot, _| retained.contains(slot));
                    }
                }
                let changed = match &mut states[next] {
                    Some(prior) => prior.merge(incoming),
                    slot @ None => {
                        *slot = Some(incoming);
                        true
                    }
                };
                if changed && !std::mem::replace(&mut queued[next], true) {
                    pending.push_back(next);
                }
            }
        }
        Ok(states)
    }

    pub(super) fn solve(&self, entry: Node, initial: State) -> Result<Vec<Option<State>>> {
        let states = self.propagate(entry, initial)?;
        let bounded_receiver = self
            .params
            .first()
            .filter(|p| p.regions.iter().any(|g| !g.writeback_from.is_empty()));
        for (node, state) in states.iter().enumerate() {
            if let Some(state) = state {
                if let Event::ComptimeBackEdge { entry } = self.graph[node].event {
                    let initial = states[entry].as_ref().expect("loop back edge has an entry");
                    if let Some((_, span)) = state.moved.iter().find(|(moved, _)| {
                        !initial.moved.keys().any(|prior| {
                            prior.root == moved.root && definite_prefix(&moved.path, &prior.path)
                        })
                    }) {
                        return Err(Diagnostic::invalid(
                            "V1002",
                            "comptime for back edge carries a moved-out place",
                        )
                        .at(*span));
                    }
                }
                let mut after = state.clone();
                self.apply(node, &mut after, Some(&states))?;
                if let Some(receiver) = bounded_receiver
                    && let Event::Assign { span, .. }
                    | Event::MutateArg { span, .. }
                    | Event::RebindElements { span, .. } = self.graph[node].event
                {
                    self.check_regional_writes(receiver, &after, span)?;
                }
            }
        }
        Ok(states)
    }

    pub(super) fn apply(
        &self,
        node: Node,
        state: &mut State,
        all_states: Option<&[Option<State>]>,
    ) -> Result<()> {
        self.apply_event(node, state, all_states, &self.graph[node].event)
    }

    pub(super) fn apply_event(
        &self,
        node: Node,
        state: &mut State,
        all_states: Option<&[Option<State>]>,
        event: &Event,
    ) -> Result<()> {
        let validate = all_states.is_some();
        match event {
            Event::Nop | Event::ComptimeBackEdge { .. } | Event::Use(_) => {}
            Event::Require {
                allowed,
                argument,
                span,
                bound,
                projection,
            } => {
                if validate {
                    let permitted: Dependencies = allowed
                        .iter()
                        .flat_map(|t| {
                            self.transfer_deps(state, state.values.get(&t.slot), t, ExprId(0))
                        })
                        .collect();
                    let values = state.values.get(argument).into_iter().flatten();
                    let key = lending::Key::bound(bound);
                    let mut facts = values
                        .clone()
                        .filter_map(|d| Some((d, d.lent.as_ref()?)))
                        .filter(|(d, b)| d.component.is_empty() && b.path == key)
                        .peekable();
                    let uncovered = values.filter_map(|d| d.carrier.as_ref()).any(|carrier| {
                        !facts
                            .clone()
                            .any(|(d, _)| d.carrier.as_ref() == Some(carrier))
                    });
                    if uncovered
                        || facts.peek().is_none()
                        || facts.any(|(d, b)| {
                            (b.step && bound.sources.iter().all(|s| s.inherited))
                                || (d.origin != BackingOrigin::Known(Origin::Static)
                                    && !permitted.iter().any(|p| {
                                        p.origin == d.origin
                                            && match (&p.loan, &d.loan) {
                                                (Some(parent), Some(child)) => {
                                                    parent.backing == child.backing
                                                        && (!child.exclusive || parent.exclusive)
                                                }
                                                (None, None) => true,
                                                _ => false,
                                            }
                                    }))
                        })
                    {
                        let path = bound.path.join(".");
                        let mut err = Diagnostic::invalid(
                            if *projection { "V1005" } else { "V1010" },
                            format!("argument does not satisfy required {path} bound"),
                        )
                        .at(*span);
                        err.related
                            .push((bound.span, format!("{path} bound required here")));
                        return Err(err);
                    }
                }
            }
            Event::ProtectExit { place, span } => {
                // The producer still owns the call frame, but cleanup must
                // observe the place as moved from this point onward.
                if validate {
                    self.ready(state, place, *span)?;
                    self.conflict(
                        node,
                        state,
                        place,
                        *span,
                        true,
                        &BTreeSet::new(),
                        Via::Direct,
                    )?;
                }
                state.protected.insert(place.clone(), *span);
            }
            Event::Value { out, inputs, fixed } => {
                if let [(into, source, from)] = inputs.as_slice()
                    && into.is_empty()
                    && from.is_empty()
                    && fixed.is_empty()
                    && let Some(&receiver) = state.receivers.get(source)
                {
                    state.receivers.insert(*out, receiver);
                } else {
                    state.receivers.remove(out);
                }
                let mut values = fixed.clone();
                for (into, source, from) in inputs {
                    for mut value in projected(state.values.get(source), from) {
                        value.component.splice(..0, into.iter().copied());
                        values.insert(value);
                    }
                }
                if validate
                    && let Slot::Local(id) = out
                    && let Some(dep) = values
                        .iter()
                        .find(|dep| matches!(dep.origin, BackingOrigin::Temporary(..)))
                {
                    let mut error = Diagnostic::invalid(
                        "V1005",
                        "view of temporary storage cannot be stored in a local",
                    )
                    .at(self.locals[id.0].span);
                    if let Some(related) = self.origin_related(dep.origin) {
                        error.related.push(related);
                    }
                    return Err(error);
                }
                state.values.insert(*out, values);
                if let Slot::Local(id) = out {
                    state.moved.retain(|place, _| place.root != *id);
                }
            }
            Event::Environment {
                out,
                captures,
                dependent,
                frame,
            } => {
                let mut values = Dependencies::new();
                if let Some(span) = frame {
                    values.insert(Dependency {
                        carrier: None,
                        lent: None,
                        origin: BackingOrigin::AdapterFrame(span.file, span.start, span.end),
                        loan: None,
                        component: vec![],
                        role: DependencyRole::Provenance,
                        via: None,
                    });
                }
                for (slot, formation, span) in captures {
                    let deps = state.values.get(slot).into_iter().flatten();
                    if *dependent || matches!(formation, Acquisition::Read | Acquisition::Mut) {
                        values.extend(deps.cloned().map(|mut dep| {
                            // Only the captured place, not any loans carried
                            // inside it, gets the capture's access permission.
                            if *dependent
                                && *formation == Acquisition::Read
                                && let Some(loan) = &mut dep.loan
                                && loan.parents.is_empty()
                                && let Slot::Expr(id) = slot
                                && loan.id == LoanId::Argument(*id)
                            {
                                loan.shared_capture = true;
                            }
                            dep
                        }));
                    } else if validate
                        && let Some(dep) = deps
                            .clone()
                            .find(|dep| dep.origin != BackingOrigin::Known(Origin::Static))
                    {
                        let mut error = Diagnostic::invalid(
                            "V1005",
                            "owning capture requires program-long view backing",
                        )
                        .at(*span);
                        if let Some(related) = self.origin_related(dep.origin) {
                            error.related.push(related);
                        }
                        return Err(error);
                    }
                }
                state.values.insert(*out, values);
            }
            Event::Spawn(spawn) => self.admit_task(state, spawn, validate)?,
            Event::GpuAdmit {
                out,
                scope,
                inputs,
                span,
            } => gpu::admit(self, state, *out, *scope, inputs, *span, validate)?,
            Event::DrainGpu(scope, span) => {
                if validate
                    && let Some(dep) = self.live[node]
                        .keys()
                        .flat_map(|slot| state.values.get(slot).into_iter().flatten())
                        .find(|dep| matches!(dep.origin, BackingOrigin::GpuScope(s, ..) if s == *scope))
                {
                    let mut error = Diagnostic::invalid(
                        "V1005",
                        "GPU completion cannot outlive its lexical admission scope",
                    )
                    .at(*span);
                    if let Some(related) = self.origin_related(dep.origin) {
                        error.related.push(related);
                    }
                    return Err(error);
                }
                state.gpu.retain(|job| job.scope != *scope);
            }
            Event::GpuWait { out, handle } => gpu::wait(state, *out, *handle),
            Event::JoinTask { out, handle } => scope::join_task(state, *out, *handle),
            Event::DrainScope(registrar) => self.drain_scope(node, state, *registrar, validate)?,
            Event::Refine {
                source,
                place,
                tag,
                matches,
            } => {
                scope::refine_admission(state, *source, place.as_ref(), *tag, *matches);
                gpu::refine(state, *source, place.as_ref(), *tag, *matches);
                if let Some(values) = state.values.get_mut(source) {
                    refine_variant(values, &[], *tag, *matches);
                }
                if let Some(place) = place
                    && let Some(values) = state.values.get_mut(&Slot::Local(place.root))
                {
                    refine_variant(values, &place.path, *tag, *matches);
                }
            }
            Event::BindProjection {
                local,
                receiver,
                map,
            } => {
                let mut values: Dependencies = state
                    .values
                    .get(receiver)
                    .into_iter()
                    .flatten()
                    .filter(|dep| {
                        map.as_ref().is_none_or(|(place, _)| {
                            dep.role == DependencyRole::IndirectStorage
                                || dep.loan.as_ref().is_some_and(|l| &l.backing == place)
                        })
                    })
                    .cloned()
                    .map(|mut dep| {
                        // Use the exported footprint, not the private field path.
                        dep.origin = BackingOrigin::Projection(*local);
                        dep.role = DependencyRole::Alias;
                        dep
                    })
                    .collect();
                if let Some((place, derefs)) = map {
                    let prior = state.values.get(&Slot::Local(place.root));
                    let resolved = self.load_through(state, prior, &place.path, derefs);
                    values.extend(self.loaded_values(prior, place, &resolved));
                } else {
                    // A projection can expose a descriptor without revealing
                    // its backing. Even a copy must end with the activation.
                    let binding = &self.locals[local.0];
                    if binding.ty.may_carry_view(self.program, self.generics) {
                        values.extend(incoming_views(
                            self.program,
                            self.generics,
                            &binding.ty,
                            *local,
                            binding.span,
                            BackingOrigin::Projection(*local),
                            LoanId::Projection(*local),
                        ));
                    }
                }
                state.values.insert(Slot::Local(*local), values);
            }
            Event::EndProjection(local) => {
                if validate {
                    if let Some(task) = state
                        .tasks
                        .iter()
                        .find(|task| task.origin == BackingOrigin::Projection(*local))
                    {
                        let (file, start, end) = task.loan.span;
                        return Err(self.projection_escape(Span { file, start, end }, *local));
                    }
                    for slot in self.live[node].keys() {
                        if let Some(dep) = state
                            .values
                            .get(slot)
                            .into_iter()
                            .flatten()
                            .find(|d| d.origin == BackingOrigin::Projection(*local))
                        {
                            let (file, start, end) = dep.loan.as_ref().unwrap().span;
                            return Err(self.projection_escape(Span { file, start, end }, *local));
                        }
                    }
                }
                state.values.remove(&Slot::Local(*local));
            }
            Event::BindAlias {
                local,
                source,
                from,
            } => {
                let prior = state.values.get(source);
                let mut values = projected(prior, from);
                values.extend(
                    prior
                        .into_iter()
                        .flatten()
                        .filter(|dep| dep.role == DependencyRole::PatternSource)
                        .cloned()
                        .map(|mut dep| {
                            dep.role = DependencyRole::Alias;
                            if let Some(loan) = &mut dep.loan {
                                loan.backing = alias_backing(dep.origin, loan, from);
                                loan.span = span_key(self.locals[local.0].span);
                            }
                            dep
                        }),
                );
                state.values.insert(Slot::Local(*local), values);
                state.moved.retain(|place, _| place.root != *local);
            }
            Event::AccessSet {
                out,
                base_len,
                accesses,
            } => {
                self.apply_access_set(node, state, all_states, *out, *base_len, accesses)?;
            }
            Event::Access {
                out,
                access:
                    Access {
                        place,
                        deref_projections,
                        acquisition,
                        span,
                        carry,
                        descriptor,
                        shared_backing,
                        lifetime_only,
                        loan,
                    },
                ..
            } => {
                let id = match *out {
                    Slot::Expr(id) => LoanId::Argument(id),
                    Slot::IndexBase(id) => LoanId::IndexBase(id),
                    Slot::Update(id) => LoanId::Update(id),
                    Slot::Local(_) => unreachable!(),
                };
                let exclusive = matches!(acquisition, Acquisition::Mut | Acquisition::MutSpan);
                let moving = *acquisition == Acquisition::Move;
                let slot = Slot::Local(place.root);
                let prior = state.values.get(&slot);
                // An indirect load materializes the current stored facts of
                // the landed cell; the descriptor snapshot is only the
                // fallback for unresolved or externally symbolic targets.
                let resolved_load = self.load_through(state, prior, &place.path, deref_projections);
                let mut values = if *carry {
                    self.loaded_values(prior, place, &resolved_load)
                } else {
                    Dependencies::new()
                };
                let aliases: Vec<_> = prior
                    .into_iter()
                    .flatten()
                    .filter(|dep| dep.role == DependencyRole::Alias)
                    .filter_map(|dep| Some((dep.origin, dep.loan.as_ref()?)))
                    .collect();
                let mut dereference =
                    dereferenced(prior, &place.path, deref_projections.iter().copied());
                if let Some((_, targets, _)) = &resolved_load {
                    for target in targets {
                        if !dereference.contains(target) {
                            dereference.push(target.clone());
                        }
                    }
                }
                let invalidated = exclusive.then(|| {
                    std::iter::once(place.clone())
                        .chain(
                            aliases
                                .iter()
                                .map(|(origin, loan)| alias_backing(*origin, loan, &place.path)),
                        )
                        .chain(dereference.iter().map(|(place, _)| place.clone()))
                        .collect::<Vec<_>>()
                });
                if validate {
                    self.ready(state, place, *span)?;
                    if moving {
                        let mut ty = self.locals[place.root.0].ty.clone();
                        for part in &place.path {
                            if matches!(
                                ty.normalize(self.program, self.generics),
                                Type::ArenaVal(_)
                            ) || may_have_custom_drop(self.program, self.generics, &ty)
                            {
                                return Err(partial_drop_move(*span));
                            }
                            ty = match (part, ty.normalize(self.program, self.generics)) {
                                (Part::Field(i), Type::Struct(id, args)) => self.program.structs
                                    [id.0]
                                    .fields[*i]
                                    .ty
                                    .substitute_and_normalize(self.program, self.generics, &args),
                                (Part::Field(i), Type::Tuple(fields)) => fields[*i].clone(),
                                (Part::Index(_) | Part::Column(_) | Part::BoxPayload, _) => break, // Not movable.
                                _ => unreachable!("checked place projection"),
                            };
                        }
                    }
                    if moving
                        && let Some((index, param)) = self.parameter(place.root)
                        && param.intent != ParamIntent::Take
                    {
                        let mut error =
                            Diagnostic::invalid("V1002", "cannot move out of a borrowed parameter")
                                .at(*span);
                        if let Some(site) =
                            self.origin_related(BackingOrigin::Known(Origin::Param(index)))
                        {
                            error.related.push(site);
                        }
                        if param.intent.access() == ParamIntent::Mut
                            && !self.captures.params.contains(&index)
                        {
                            error = error.hint("A `mut` parameter must stay initialized even on failure. Use `take` if the caller should give up ownership.");
                        }
                        return Err(error);
                    }
                    if moving && self.locals[place.root.0].borrowed {
                        return Err(Diagnostic::invalid(
                            "V1002",
                            "cannot move out of a borrowed pattern binding",
                        )
                        .at(*span));
                    }
                    for (origin, loan) in &aliases {
                        if !regions::alias_allows(*origin, loan, exclusive) {
                            continue;
                        }
                        let backing = alias_backing(*origin, loan, &place.path);
                        let mut authority = loan.parents.clone();
                        authority.insert(loan.id);
                        self.conflict(
                            node,
                            state,
                            &backing,
                            *span,
                            exclusive,
                            &authority,
                            Via::Direct,
                        )?;
                    }
                    if moving && place.path.iter().any(|part| matches!(part, Part::Index(_))) {
                        return Err(Diagnostic::invalid(
                            "V1002",
                            "cannot move out of an indexed element",
                        )
                        .at(*span));
                    }
                    self.conflict(
                        node,
                        state,
                        place,
                        *span,
                        exclusive || moving,
                        &BTreeSet::new(),
                        Via::Direct,
                    )?;
                    for (actual, authority) in &dereference {
                        self.conflict(
                            node,
                            state,
                            actual,
                            *span,
                            exclusive || moving,
                            authority,
                            Via::Deref(place, deref_projections),
                        )?;
                    }
                    if moving {
                        for dep in &values {
                            if let Some(loan) = &dep.loan
                                && !loan.lifetime_only
                                && !dep.component.contains(&Part::TaskResult)
                            {
                                let mut authority = loan.parents.clone();
                                authority.insert(loan.id);
                                // A live loan copied out of this very
                                // dependency (its parent chain names the
                                // origin loan) stays valid across the move,
                                // matching a direct field read.
                                for other in state.values.values().flatten() {
                                    if let Some(other_loan) = &other.loan
                                        && other_loan.parents.contains(&loan.id)
                                    {
                                        authority.insert(other_loan.id);
                                    }
                                }
                                // Moving the descriptor is exclusive on its place,
                                // not on storage it can only read.
                                self.conflict(
                                    node,
                                    state,
                                    &loan.backing,
                                    *span,
                                    loan.exclusive || (!*shared_backing && !loan.shared_capture),
                                    &authority,
                                    Via::Value(place, &dep.component),
                                )?;
                            }
                        }
                    }
                }
                if *loan && !moving {
                    // These loans protect the actual backing through evaluation of
                    // later arguments. Retaining the result retains only its
                    // declared dependencies, never a view's temporary descriptor.
                    values = values
                        .into_iter()
                        .map(|mut dependency| {
                            if let Some(parent) = &mut dependency.loan
                                && !parent.lifetime_only
                                && parent.id != id
                                && dependency.lent.is_none()
                            {
                                parent.parents.insert(parent.id);
                                parent.id = id;
                                if parent.shared_capture {
                                    parent.inherited_span.get_or_insert(parent.span);
                                }
                                parent.span = span_key(*span);
                                parent.exclusive =
                                    exclusive && !*shared_backing && !parent.shared_capture;
                                parent.shared_capture |= !exclusive || *shared_backing;
                            }
                            dependency
                        })
                        .collect();
                    if validate {
                        for dep in &values {
                            if let Some(borrow) = &dep.loan
                                && borrow.id == id
                                && !borrow.parents.is_empty()
                            {
                                self.conflict(
                                    node,
                                    state,
                                    &borrow.backing,
                                    *span,
                                    borrow.exclusive,
                                    &borrow.parents,
                                    Via::Value(place, &dep.component),
                                )?;
                            }
                        }
                    }
                    let role = if *acquisition == Acquisition::MatchRead {
                        DependencyRole::PatternSource
                    } else if *descriptor || !dereference.is_empty() {
                        DependencyRole::CallAccess
                    } else {
                        DependencyRole::Provenance
                    };
                    if aliases.is_empty() {
                        values.insert(Dependency {
                            carrier: None,
                            lent: None,
                            origin: BackingOrigin::Known(self.backing_origin(place.root)),
                            loan: Some(Loan {
                                projection: None,
                                retained_for: BTreeSet::new(),
                                applications: vec![],
                                forwarded: None,
                                inherited_span: None,
                                id,
                                backing: place.clone(),
                                exclusive,
                                shared_capture: !exclusive,
                                lifetime_only: *lifetime_only,
                                span: span_key(*span),
                                parents: BTreeSet::new(),
                            }),
                            component: Vec::new(),
                            role,
                            via: None,
                        });
                    } else {
                        for (origin, parent) in aliases {
                            if !regions::alias_allows(origin, parent, exclusive) {
                                continue;
                            }
                            let backing = alias_backing(origin, parent, &place.path);
                            let mut parents = parent.parents.clone();
                            parents.insert(parent.id);
                            values.insert(Dependency {
                                carrier: None,
                                lent: None,
                                origin,
                                loan: Some(Loan {
                                    projection: None,
                                    retained_for: BTreeSet::new(),
                                    applications: vec![],
                                    forwarded: None,
                                    inherited_span: None,
                                    id,
                                    backing,
                                    exclusive,
                                    shared_capture: !exclusive || parent.shared_capture,
                                    lifetime_only: *lifetime_only,
                                    span: span_key(*span),
                                    parents,
                                }),
                                component: Vec::new(),
                                role,
                                via: None,
                            });
                        }
                    }
                    for (actual, parents) in dereference {
                        // Reading a descriptor forwards its referent. Borrowing
                        // an owner through it (e.g. words[i].str()) also needs
                        // the storage of the element, not just value words[*].
                        let storage = !*descriptor && *acquisition != Acquisition::MatchRead;
                        let via = if storage && actual.root == place.root {
                            deref_projections
                                .first()
                                .map(|i| normalize_selector(&place.path[..*i]))
                        } else {
                            None
                        };
                        values.insert(Dependency {
                            carrier: None,
                            lent: None,
                            origin: BackingOrigin::Known(self.backing_origin(actual.root)),
                            loan: Some(Loan {
                                projection: None,
                                retained_for: BTreeSet::new(),
                                applications: vec![],
                                forwarded: None,
                                inherited_span: None,
                                id,
                                backing: actual,
                                exclusive,
                                shared_capture: !exclusive,
                                lifetime_only: *lifetime_only,
                                span: span_key(*span),
                                parents,
                            }),
                            component: Vec::new(),
                            role: if storage {
                                DependencyRole::IndirectStorage
                            } else {
                                DependencyRole::CallAccess
                            },
                            via,
                        });
                    }
                }
                if let Some(places) = invalidated {
                    values.retain(|dep| !dep.role.is_token());
                    for place in places {
                        if let Some(values) = state.values.get_mut(&Slot::Local(place.root)) {
                            scope::invalidate_admissions(self.program, values, &place.path);
                        }
                    }
                }
                state.values.insert(*out, values);
                if moving && place.path.is_empty() {
                    let receiver = state.receivers.get(&slot).copied().unwrap_or(place.root);
                    state.receivers.insert(*out, receiver);
                }
                if moving {
                    state.moved.insert(place.clone(), *span);
                    if let Some(values) = state.values.get_mut(&slot) {
                        values.retain(|dep| {
                            !place.path.is_empty() && !starts_with(&dep.component, &place.path)
                        });
                    }
                }
            }
            Event::Assign {
                place,
                deref_projections,
                value,
                value_span,
                span,
                requires_live,
                identity_store,
                alias,
                replaced,
            } => {
                let slot = Slot::Local(place.root);
                let resolved = self.resolve_deref(
                    state,
                    state.values.get(&slot),
                    &place.path,
                    deref_projections,
                );
                let legacy = dereferenced(
                    state.values.get(&slot),
                    &place.path,
                    deref_projections.iter().copied(),
                );
                let mut dereference = legacy.clone();
                if let Some((_, all, _)) = &resolved {
                    for target in all {
                        if !dereference.contains(target) {
                            dereference.push(target.clone());
                        }
                    }
                }
                if validate {
                    if *requires_live
                        || !dereference.is_empty()
                        || place.path.iter().any(|part| matches!(part, Part::Index(_)))
                    {
                        self.ready(state, place, *span)?;
                    }
                    self.check_field_restoration(state, place, *span)?;
                    self.conflict(
                        node,
                        state,
                        place,
                        *span,
                        true,
                        &BTreeSet::new(),
                        Via::Direct,
                    )?;
                    for (actual, authority) in &dereference {
                        self.conflict(
                            node,
                            state,
                            actual,
                            *span,
                            true,
                            authority,
                            Via::Deref(place, deref_projections),
                        )?;
                    }
                    if *alias {
                        for dep in state
                            .values
                            .get(&slot)
                            .into_iter()
                            .flatten()
                            .filter(|d| d.role == DependencyRole::Alias)
                        {
                            if let Some(parent) = &dep.loan
                                && regions::alias_allows(dep.origin, parent, true)
                            {
                                let mut authority = parent.parents.clone();
                                authority.insert(parent.id);
                                let backing = alias_backing(dep.origin, parent, &place.path);
                                self.conflict(
                                    node,
                                    state,
                                    &backing,
                                    *span,
                                    true,
                                    &authority,
                                    Via::Direct,
                                )?;
                            }
                        }
                    }
                }
                if let Some(out) = replaced {
                    // Load the stored value, not the temporary reborrow of
                    // the destination or a cross product of result carriers.
                    let prior = state.values.get(&slot);
                    let loaded = self.load_through(state, prior, &place.path, deref_projections);
                    let old = self.loaded_values(prior, place, &loaded);
                    state.values.insert(*out, old);
                }
                let incoming = state.values.get(value).cloned().unwrap_or_default();
                if validate
                    && let Some(dep) = incoming
                        .iter()
                        .find(|dep| matches!(dep.origin, BackingOrigin::Temporary(..)))
                {
                    let mut error = Diagnostic::invalid(
                        "V1005",
                        "view of temporary storage cannot be assigned to a place",
                    )
                    .at(*span);
                    if let BackingOrigin::Temporary(_, site) = dep.origin {
                        error
                            .related
                            .push((site, "temporary backing storage is acquired here".into()));
                    }
                    if let Some((index, _)) = self.parameter(place.root) {
                        let param = &self.params[index];
                        error.related.push((
                            param.span,
                            format!("writeback target '{}' declared here", param.name),
                        ));
                    }
                    return Err(error);
                }

                let direct = deref_projections.is_empty();
                let resolved_complete = matches!(&resolved, Some((_, _, true)));
                let destinations: Vec<Footprint> = if direct {
                    vec![place.clone()]
                } else if let Some((finals, _, _)) = &resolved {
                    finals.iter().map(|(fp, _, _)| fp.clone()).collect()
                } else {
                    let first = deref_projections[0];
                    if legacy.is_empty() {
                        let mut path = place.path[..first].to_vec();
                        path.push(Part::Index(None));
                        path.extend_from_slice(&place.path[first + 1..]);
                        vec![Footprint {
                            root: place.root,
                            path,
                        }]
                    } else {
                        legacy
                            .iter()
                            .map(|(fp, _)| {
                                let mut dest = self.translate_rel(fp, &Part::Index(None));
                                dest.path.extend_from_slice(&place.path[first + 1..]);
                                dest
                            })
                            .collect()
                    }
                };
                let mut canonicals: Vec<Footprint> = destinations
                    .iter()
                    .map(|dest| self.canonical_footprint(dest))
                    .collect();
                canonicals.sort();
                canonicals.dedup();
                let exact = (direct || resolved_complete)
                    && canonicals.len() == 1
                    && Self::is_exact_path(&canonicals[0].path);
                if let Some(all_states) = all_states {
                    if *alias && self.guards_surviving_storage() {
                        let external_alias = state
                            .values
                            .get(&slot)
                            .into_iter()
                            .flatten()
                            .filter(|d| d.role == DependencyRole::Alias)
                            .find_map(|d| {
                                let backing = &d.loan.as_ref()?.backing;
                                let (index, _) = self.parameter(backing.root)?;
                                backing.path.contains(&Part::Referent).then_some(index)
                            });
                        if let Some(index) = external_alias {
                            self.check_external_write(index, &incoming, *span)?;
                        }
                    }
                    for canonical in &canonicals {
                        if let Some(index) =
                            self.surviving_storage(canonical, direct || resolved_complete)
                        {
                            self.check_external_write(index, &incoming, *span)?;
                        }
                        if let Some((index, param)) = self.parameter(canonical.root) {
                            if direct && self.captures.exit_slots.contains(&param.local) {
                                self.check_visit_result(all_states, &incoming, *span)?;
                                continue;
                            }
                            self.preserve(index, &canonical.path, &incoming, *span, false)?;
                            let violation = incoming.iter().find(|dep| {
                                if direct {
                                    param.intent.access() == ParamIntent::Mut
                                        && !self.allowed_for_param(dep, index, true)
                                } else {
                                    !self.allowed_for_param(dep, index, false)
                                }
                            });
                            if let Some(dep) = violation {
                                let message = if direct {
                                    "assignment would publish an undeclared or self-referential view dependency through a mut parameter"
                                } else {
                                    "assignment through a range would publish an undeclared view dependency"
                                };
                                return Err(self.writeback_violation(index, dep, *span, message));
                            }
                        }
                    }
                }
                for canonical in &canonicals {
                    let target = state.values.entry(Slot::Local(canonical.root)).or_default();
                    target.retain(|dep| match dep.role {
                        DependencyRole::Alias => true,
                        DependencyRole::Admission(_) | DependencyRole::GpuTicket(_) => {
                            !paths_overlap(self.program, &dep.component, &canonical.path)
                        }
                        DependencyRole::Provenance => {
                            !(exact
                                && self.dep_covered(
                                    canonical.root,
                                    &dep.component,
                                    &canonical.path,
                                ))
                        }
                        _ => {
                            !canonical.path.is_empty()
                                && !definite_prefix(&dep.component, &canonical.path)
                        }
                    });
                    state.receivers.remove(&Slot::Local(canonical.root));
                    if !identity_store {
                        self.widen_publications(canonical, target, &incoming, false);
                    }
                    for dep in &incoming {
                        // Temporary access authority is not a stored fact.
                        if dep.role == DependencyRole::CallAccess {
                            continue;
                        }
                        if dep.role.is_token()
                            && (!direct || *alias || canonical.path.contains(&Part::Index(None)))
                        {
                            continue;
                        }
                        let mut forwarded = dep.clone();
                        if let Some(loan) = &mut forwarded.loan {
                            loan.forwarded = Some(*value_span);
                        }
                        forwarded
                            .component
                            .splice(..0, canonical.path.iter().copied());
                        target.insert(forwarded);
                    }
                }
                if direct && let Some(canonical) = canonicals.first() {
                    self.reinitialize(&mut state.moved, canonical);
                }
            }
            Event::EndLocal(id) => {
                // Live ticket provenance still rejects escaping past its backing.
                // An abandoned ticket has already drained in lexical cleanup.
                state.gpu.retain(|job| job.loan.backing.root != *id);
                if validate {
                    self.conflict(
                        node,
                        state,
                        &Footprint {
                            root: *id,
                            path: Vec::new(),
                        },
                        self.locals[id.0].span,
                        true,
                        &BTreeSet::new(),
                        Via::Direct,
                    )?;
                }
                state.values.remove(&Slot::Local(*id));
                state.moved.retain(|place, _| place.root != *id);
            }
            Event::Exit {
                exit,
                payload,
                span,
            } if validate => {
                if let Some(payload) = payload {
                    let mut payload_deps: Vec<Dependency> = state
                        .values
                        .get(payload)
                        .into_iter()
                        .flatten()
                        .cloned()
                        .collect();
                    let wrapper = match exit {
                        Exit::ReturnOk => Some(VariantId::Ok),
                        Exit::Fail => Some(VariantId::Err),
                        _ => None,
                    };
                    if let Some(tag) = wrapper {
                        for dep in &mut payload_deps {
                            dep.component.splice(..0, payload_path(tag));
                        }
                    }
                    let covered_keys: BTreeSet<_> = payload_deps
                        .iter()
                        .filter(|dep| {
                            matches!(dep.origin, BackingOrigin::Known(Origin::Static))
                                || self.source_covers(self.from, dep)
                        })
                        .map(|dep| {
                            (
                                dep.component.clone(),
                                dep.origin,
                                dep.loan
                                    .as_ref()
                                    .map(|loan| (loan.id, loan.backing.clone())),
                            )
                        })
                        .collect();
                    for dep in &payload_deps {
                        if self.source_covers(self.from, dep) {
                            self.verify_lent_result(dep, *span)?;
                        }
                        if dep.role.is_token() {
                            continue;
                        }
                        let cause = match dep.origin {
                            BackingOrigin::Projection(local) => {
                                return Err(self.projection_escape(*span, local));
                            }
                            BackingOrigin::AdapterFrame(..) => {
                                return Err(self.dependency_violation(
                                    dep,
                                    *span,
                                    "a scoped traversal adapter cannot escape its defining call",
                                ));
                            }
                            BackingOrigin::GpuScope(..) => {
                                return Err(self.dependency_violation(
                                    dep,
                                    *span,
                                    "GPU completion cannot escape its lexical admission scope",
                                ));
                            }
                            BackingOrigin::Known(Origin::Static) => continue,
                            BackingOrigin::Known(Origin::Param(_))
                                if (self.source_covers(self.from, dep)
                                    || !self.from.iter().any(|s| !s.operation.is_empty()))
                                    && covered_keys.contains(&(
                                        dep.component.clone(),
                                        dep.origin,
                                        dep.loan
                                            .as_ref()
                                            .map(|loan| (loan.id, loan.backing.clone())),
                                    )) =>
                            {
                                continue;
                            }
                            BackingOrigin::Known(Origin::Param(index)) => {
                                let param = &self.params[index];
                                let name = &param.name;
                                let label = if param.intent == ParamIntent::Take
                                    && dep.via.is_none()
                                {
                                    format!(
                                        "the storage of taken parameter '{name}' cannot back a returned view"
                                    )
                                } else if self.from.iter().any(|s| s.param == index) {
                                    format!(
                                        "the declared dependency on '{name}' does not cover this returned view"
                                    )
                                } else if self.captures.is_closure {
                                    format!(
                                        "the callback signature does not allow its result to borrow from '{name}'"
                                    )
                                } else {
                                    let source = if dep.via.is_some() { "value " } else { "" };
                                    format!(
                                        "the result depends on '{name}'; include '{source}{name}' in its from clause"
                                    )
                                };
                                Some((param.span, label))
                            }
                            BackingOrigin::Known(Origin::Local(id)) => Some((
                                self.locals[id.0].span,
                                "local backing storage is declared here".to_owned(),
                            )),
                            BackingOrigin::Temporary(_, site) => Some((
                                site,
                                "temporary backing storage is acquired here".to_owned(),
                            )),
                        };
                        let mut error = Diagnostic::invalid(
                            "V1005",
                            "returned view would escape its permitted backing storage",
                        )
                        .at(*span);
                        if let Some((span, label)) = cause {
                            error.related.push((span, label));
                        }
                        return Err(error);
                    }
                }
                for p in self
                    .params
                    .iter()
                    .filter(|p| p.intent.access() == ParamIntent::Mut)
                {
                    self.ready(
                        state,
                        &Footprint {
                            root: p.local,
                            path: Vec::new(),
                        },
                        *span,
                    )?;
                }
            }
            Event::ReadIndex {
                source,
                single_descriptor,
                span,
                part,
            } => {
                let via = if *single_descriptor {
                    Via::Span(*source)
                } else {
                    Via::Direct
                };
                // A non-place element load materializes the landed cell's
                // current facts into the descriptor slot (prefixed by the
                // index part, which the following projection strips), so
                // later projections see the stored value, not the snapshot.
                let loaded = self.load_through(state, state.values.get(source), &[*part], &[0]);
                if validate {
                    for (place, authority) in
                        dereferenced(state.values.get(source), &[Part::Index(None)], [0])
                    {
                        self.conflict(node, state, &place, *span, false, &authority, via)?;
                    }
                    if let Some((_, targets, _)) = &loaded {
                        for (place, authority) in targets {
                            self.conflict(node, state, place, *span, false, authority, via)?;
                        }
                    }
                }
                let via_map: BTreeMap<(BackingOrigin, Option<(LoanId, Footprint)>), Path> = state
                    .values
                    .get(source)
                    .into_iter()
                    .flatten()
                    .filter_map(|dep| {
                        let mut via = dep.via.clone()?;
                        via.push(Part::Index(None));
                        Some((
                            (
                                dep.origin,
                                dep.loan
                                    .as_ref()
                                    .map(|loan| (loan.id, loan.backing.clone())),
                            ),
                            via,
                        ))
                    })
                    .collect();
                if let Some((mut values, _, complete)) = loaded {
                    let taken = std::mem::take(&mut values);
                    for mut dep in taken {
                        if dep.via.is_none()
                            && matches!(dep.origin, BackingOrigin::Known(Origin::Param(_)))
                        {
                            let key = (
                                dep.origin,
                                dep.loan
                                    .as_ref()
                                    .map(|loan| (loan.id, loan.backing.clone())),
                            );
                            dep.via = via_map.get(&key).cloned();
                        }
                        values.insert(dep);
                    }
                    if let Some(slot) = state.values.get_mut(source) {
                        if complete {
                            slot.retain(|dep| {
                                dep.role != DependencyRole::Provenance
                                    || !starts_with(&dep.component, &[*part])
                            });
                        }
                        for mut dep in values {
                            dep.component.splice(..0, [*part]);
                            slot.insert(dep);
                        }
                    }
                }
            }
            Event::Exit { .. } => {}
            Event::VisitResult {
                out,
                operation,
                sources,
            } => {
                let mut deps = Dependencies::new();
                for source in sources {
                    let captured = state.values.get(&source.slot);
                    for mut dep in self.transfer_deps(state, captured, source, *operation) {
                        if dep.role == DependencyRole::Provenance {
                            dep.component.clone_from(&source.component);
                            deps.insert(dep);
                        }
                    }
                }
                state.values.insert(*out, deps);
            }
            Event::CallResult {
                out,
                sources,
                carriers,
            } => {
                let mut deps = Dependencies::new();
                let operation = match *out {
                    Slot::Expr(id) => id,
                    _ => ExprId(0),
                };
                let siblings = carriers
                    .iter()
                    .filter(|(_, exclusive)| *exclusive)
                    .take(2)
                    .count()
                    == 2;
                for transfer in sources {
                    let values = self.transfer_deps(
                        state,
                        state.values.get(&transfer.slot),
                        transfer,
                        operation,
                    );
                    for value in values {
                        if value.role != DependencyRole::Provenance {
                            continue;
                        }
                        // A publication belongs to the provider itself. Only ordinary
                        // retention is distributed over its representation carriers.
                        if value.lent.is_some() {
                            let mut fact = value;
                            fact.component.clone_from(&transfer.component);
                            deps.insert(fact);
                            continue;
                        }
                        for (index, (path, exclusive)) in carriers.iter().enumerate() {
                            if !starts_with(path, &transfer.component) {
                                continue;
                            }
                            let mut dependency = value.clone();
                            dependency.component.clone_from(path);
                            if let Some(loan) = &mut dependency.loan {
                                loan.retained_for = sources
                                    .iter()
                                    .filter_map(|s| match &s.mode {
                                        TransferMode::Publish(op, _)
                                            if starts_with(path, &s.component) =>
                                        {
                                            Some(op.clone())
                                        }
                                        _ => None,
                                    })
                                    .collect();
                            }
                            if siblings
                                && *exclusive
                                && let Some(loan) = &mut dependency.loan
                            {
                                loan.parents.insert(loan.id);
                                loan.id = LoanId::Split(operation, index);
                            }
                            deps.insert(dependency);
                        }
                    }
                }
                state.values.insert(*out, deps);
            }
            Event::Split {
                out,
                source,
                id,
                at,
            } => {
                let mut values = Dependencies::new();
                for side in [false, true] {
                    for mut dep in state.values.get(source).into_iter().flatten().cloned() {
                        if dep.role != DependencyRole::Provenance {
                            continue;
                        }
                        dep.component.insert(0, Part::Field(usize::from(side)));
                        if matches!(dep.origin, BackingOrigin::Known(Origin::Param(_)))
                            && let Some(via) = &mut dep.via
                        {
                            via.push(Part::Index(None));
                        }
                        if let Some(loan) = &mut dep.loan
                            && !loan.backing.path.iter().any(|part| {
                                matches!(part, Part::SpanWindow { operation, .. } if operation == id)
                            })
                        {
                            loan.parents.insert(loan.id);
                            loan.id = LoanId::Split(*id, usize::from(side));
                            let (rel_start, rel_len) = if side {
                                (*at, None)
                            } else {
                                (Some(0), *at)
                            };
                            loan.backing =
                                Self::compose_window(&loan.backing, *id, rel_start, rel_len);
                        }
                        values.insert(dep);
                    }
                }
                state.values.insert(*out, values);
            }
            Event::RebindElements {
                argument,
                sources,
                path,
                elem,
                span,
                recurse,
            } => {
                // Follow writable descriptors through the caller's actual store.
                // Recursive view types need only visit each backing cell once.
                // Exclude the argument's own bare address loan so resolution
                // follows stored descriptors rather than the argument place
                // itself. Propagate sibling views from both the acquired
                // argument and intermediate referent cells into every reachable
                // writable cell.
                let arg_deps: Dependencies = state
                    .values
                    .get(&Slot::Expr(*argument))
                    .into_iter()
                    .flatten()
                    .filter(|dep| {
                        dep.loan.as_ref().is_none_or(|loan| {
                            !(loan.id == LoanId::Argument(*argument) && loan.parents.is_empty())
                        })
                    })
                    .cloned()
                    .collect();
                let top_views: Vec<Dependency> = arg_deps
                    .iter()
                    .filter(|dep| {
                        dep.role == DependencyRole::Provenance
                            && (sources.is_empty()
                                || sources.iter().any(|&region| {
                                    paths_overlap(
                                        self.program,
                                        &[Part::Region(region)],
                                        &dep.component,
                                    )
                                }))
                    })
                    .cloned()
                    .collect();
                let mut pending = vec![(arg_deps, path.clone(), (**elem).clone(), top_views)];
                let mut seen = BTreeSet::new();
                while let Some((slot_deps, mut path, elem, incoming)) = pending.pop() {
                    let index = path.len();
                    path.push(Part::Index(None));
                    let Some((targets, _, _)) =
                        self.resolve_deref(state, Some(&slot_deps), &path, &[index])
                    else {
                        continue;
                    };
                    let descriptor_path = &path[..index];
                    for (dest, _, exact_step) in targets {
                        let dest = self.canonical_footprint(&dest);
                        if !seen.insert(dest.clone()) {
                            continue;
                        }
                        let actual_ty = self.footprint_type(&dest);
                        let dest_ty = if exact_step {
                            elem.clone()
                        } else {
                            actual_ty.clone()
                        };
                        let dest_carriers: Vec<Path> = if exact_step {
                            carrier_paths(self.program, self.generics, &dest_ty)
                        } else {
                            vec![Vec::new()]
                        };
                        let nested_targets: Vec<_> = if *recurse {
                            loans::mutable_elements(self.program, self.generics, &dest_ty).collect()
                        } else {
                            Vec::new()
                        };
                        let exact_descriptor = !descriptor_path
                            .iter()
                            .any(|part| matches!(part, Part::Index(None)));
                        let is_traversed = |dep: &Dependency| {
                            (exact_descriptor && dep.component == descriptor_path)
                                || (paths_overlap(self.program, &dep.component, descriptor_path)
                                    && dep.loan.as_ref().is_some_and(|loan| {
                                        overlaps(self.program, &dest, &loan.backing)
                                    }))
                        };
                        let forwarded: Vec<Dependency> = incoming
                            .iter()
                            .filter(|dep| !is_traversed(dep))
                            .cloned()
                            .collect();
                        // Snapshot the intermediate cell's pre-widening
                        // descriptors and sibling views before widening it,
                        // so nested resolution preserves pre-call slice bounds.
                        let (nested_deps, nested_views) = if nested_targets.is_empty() {
                            (Dependencies::new(), Vec::new())
                        } else {
                            let cell_deps = state
                                .values
                                .get(&Slot::Local(dest.root))
                                .cloned()
                                .unwrap_or_default();
                            let mut views = forwarded.clone();
                            for dep in &cell_deps {
                                if dep.role == DependencyRole::Provenance
                                    && paths_overlap(self.program, &dep.component, &dest.path)
                                    && !views.contains(dep)
                                {
                                    views.push(dep.clone());
                                }
                            }
                            (cell_deps, views)
                        };
                        self.widen_carriers(state, &dest, &[], &dest_carriers, Some(*argument));
                        if validate && let Some(index) = self.surviving_storage(&dest, true) {
                            self.check_external_write(index, &forwarded, *span)?;
                            return Err(self.redistribute_violation(index, *span));
                        }
                        let shared_dest =
                            loans::only_shared_backing(self.program, self.generics, &elem)
                                || loans::only_shared_backing(
                                    self.program,
                                    self.generics,
                                    &actual_ty,
                                );
                        if !forwarded.is_empty() {
                            if validate {
                                if let Some(dep) = forwarded
                                    .iter()
                                    .find(|dep| matches!(dep.origin, BackingOrigin::Temporary(..)))
                                {
                                    return Err(
                                        if let Some((index, _)) = self.parameter(dest.root) {
                                            self.writeback_violation(
                                                index,
                                                dep,
                                                *span,
                                                "writeback would retain a view of temporary storage",
                                            )
                                        } else {
                                            self.temporary_writeback_violation(dep, *span)
                                        },
                                    );
                                }
                                if let Some((index, _)) = self.parameter(dest.root)
                                    && let Some(dep) = forwarded
                                        .iter()
                                        .find(|dep| !self.allowed_for_param(dep, index, false))
                                {
                                    return Err(self.writeback_violation(
                                        index,
                                        dep,
                                        *span,
                                        "call would publish an undeclared or self-referential writeback dependency",
                                    ));
                                }
                            }
                            let target = state.values.entry(Slot::Local(dest.root)).or_default();
                            for dep in &forwarded {
                                for carrier in &dest_carriers {
                                    let mut entry = dep.clone();
                                    entry.component.clone_from(&dest.path);
                                    entry.component.extend_from_slice(carrier);
                                    // A shared-only element cell cannot store
                                    // an exclusive descriptor loan; retain its
                                    // backing as shared so reads stay legal
                                    // while mutations still conflict.
                                    if shared_dest && let Some(loan) = &mut entry.loan {
                                        loan.exclusive = false;
                                        loan.shared_capture = true;
                                    }
                                    target.insert(entry);
                                }
                            }
                        }
                        for (suffix, inner) in nested_targets {
                            let mut member = dest.path.clone();
                            member.extend(suffix);
                            pending.push((
                                nested_deps.clone(),
                                member,
                                *inner,
                                nested_views.clone(),
                            ));
                        }
                    }
                }
            }
            Event::MutateArg {
                captured_assignment,
                place,
                argument,
                deref_projections,
                carriers,
                sources,
                incoming,
                rebind,
                descriptor,
                span,
            } => {
                let published: Dependencies = incoming
                    .iter()
                    .flat_map(|transfer| {
                        self.transfer_deps(
                            state,
                            state.values.get(&transfer.slot),
                            transfer,
                            ExprId(0),
                        )
                        .into_iter()
                        .filter(|dep| dep.role == DependencyRole::Provenance)
                    })
                    .collect();
                if !published.is_empty() {
                    if validate
                        && let Some(dep) = published
                            .iter()
                            .find(|dep| matches!(dep.origin, BackingOrigin::Temporary(..)))
                    {
                        return Err(self.temporary_writeback_violation(dep, *span));
                    }
                    let backing = place
                        .as_ref()
                        .map(|place| {
                            dereferenced(
                                state.values.get(&Slot::Local(place.root)),
                                &place.path,
                                deref_projections.iter().copied(),
                            )
                        })
                        .unwrap_or_default();
                    let direct = deref_projections.is_empty();
                    // May-writeback: destinations keep the full typed suffix
                    // after the dereference, but union weakly (no kill).
                    let strip_carriers = |prefix: &[Part], exact_step: bool| -> Vec<Path> {
                        if !exact_step {
                            return vec![Vec::new()];
                        }
                        let stripped: Vec<Path> = carriers
                            .iter()
                            .filter(|carrier| starts_with(carrier, prefix))
                            .map(|carrier| carrier[prefix.len()..].to_vec())
                            .collect();
                        if stripped.is_empty() {
                            vec![Vec::new()]
                        } else {
                            stripped
                        }
                    };
                    let mut resolved_complete = direct;
                    let mut destinations: Vec<(Footprint, Vec<Path>)> = match place {
                        Some(place) if direct => vec![(place.clone(), carriers.clone())],
                        Some(place) => {
                            if let Some((finals, _, complete)) = self.resolve_deref(
                                state,
                                state.values.get(&Slot::Local(place.root)),
                                &place.path,
                                deref_projections,
                            ) {
                                resolved_complete = complete;
                                finals
                                    .into_iter()
                                    .map(|(fp, _, exact_step)| {
                                        let dest_carriers = if exact_step {
                                            carriers.clone()
                                        } else {
                                            vec![Vec::new()]
                                        };
                                        (fp, dest_carriers)
                                    })
                                    .collect()
                            } else {
                                resolved_complete = false;
                                let first = deref_projections[0];
                                backing
                                    .into_iter()
                                    .map(|(backing, _)| {
                                        let mut dest =
                                            self.translate_rel(&backing, &Part::Index(None));
                                        dest.path.extend_from_slice(&place.path[first + 1..]);
                                        (dest, carriers.clone())
                                    })
                                    .collect()
                            }
                        }
                        None => vec![],
                    };
                    if *descriptor {
                        let mut resolved_bare = false;
                        // A wrapper is not itself a descriptor. Its local slot
                        // may already contain widened post-call dependencies;
                        // resolve its fields from the incoming argument below.
                        if let Some(place) = place
                            && carriers.iter().any(Vec::is_empty)
                        {
                            let mut ext_path = place.path.clone();
                            ext_path.push(Part::Index(None));
                            let mut ext_derefs = deref_projections.clone();
                            ext_derefs.push(place.path.len());
                            if let Some((finals, _, _)) = self.resolve_deref(
                                state,
                                state.values.get(&Slot::Local(place.root)),
                                &ext_path,
                                &ext_derefs,
                            ) {
                                let prefix = [Part::Index(None)];
                                destinations.extend(finals.into_iter().map(
                                    |(fp, _, exact_step)| (fp, strip_carriers(&prefix, exact_step)),
                                ));
                                resolved_bare = true;
                            }
                        }
                        // A temporary or place-backed descriptor may be wrapped
                        // in an aggregate (`Holder { s: mut ms[1..] }`):
                        // resolve through each stored component prefix of the
                        // argument value that overlaps the mutated carriers.
                        let mut candidates: Vec<Path> = Vec::new();
                        if !resolved_bare {
                            candidates.push(vec![Part::Index(None)]);
                        }
                        if let Some(deps) = state.values.get(argument) {
                            for dep in deps {
                                if dep.role != DependencyRole::Provenance {
                                    continue;
                                }
                                if place.is_some()
                                    && !carriers.iter().any(|carrier| {
                                        paths_overlap(self.program, &dep.component, carrier)
                                    })
                                {
                                    continue;
                                }
                                let mut path = dep.component.clone();
                                path.push(Part::Index(None));
                                if !candidates.contains(&path) {
                                    candidates.push(path);
                                }
                            }
                        }
                        let arg_deps: Dependencies = state
                            .values
                            .get(argument)
                            .into_iter()
                            .flatten()
                            .filter(|dep| {
                                !matches!(
                                    (*argument, &dep.loan),
                                    (Slot::Expr(id), Some(loan))
                                        if loan.id == LoanId::Argument(id)
                                            && loan.parents.is_empty()
                                )
                            })
                            .cloned()
                            .collect();
                        for path in candidates {
                            // Indices in the component select inline array
                            // elements. Only the appended index dereferences it.
                            let derefs = [path.len() - 1];
                            if let Some((finals, _, _)) =
                                self.resolve_deref(state, Some(&arg_deps), &path, &derefs)
                            {
                                destinations.extend(finals.into_iter().map(
                                    |(fp, _, exact_step)| (fp, strip_carriers(&path, exact_step)),
                                ));
                            }
                        }
                        // Follow nested writable descriptors (such as
                        // `view mut [Wrap]` or `view mut [view mut [Str]]`) through
                        // the caller's store so writes through inner spans
                        // reach their actual backing cells.
                        let mut expanded = BTreeSet::new();
                        let mut cursor = 0;
                        while cursor < destinations.len() {
                            let (dest, dest_carriers) = destinations[cursor].clone();
                            cursor += 1;
                            let dest = self.canonical_footprint(&dest);
                            if !expanded.insert(dest.clone()) {
                                continue;
                            }
                            let dest_ty = self.footprint_type(&dest);
                            for (suffix, _) in
                                loans::mutable_elements(self.program, self.generics, &dest_ty)
                            {
                                if !dest_carriers.iter().any(|carrier| {
                                    carrier.is_empty()
                                        || paths_overlap(self.program, &suffix, carrier)
                                }) {
                                    continue;
                                }
                                let mut next_path = dest.path.clone();
                                next_path.extend(&suffix);
                                next_path.push(Part::Index(None));
                                let derefs = [next_path.len() - 1];
                                if let Some((finals, _, _)) = self.resolve_deref(
                                    state,
                                    state.values.get(&Slot::Local(dest.root)),
                                    &next_path,
                                    &derefs,
                                ) {
                                    for (fp, _, exact_step) in finals {
                                        let next_carriers = if exact_step {
                                            let canonical = self.canonical_footprint(&fp);
                                            let fp_ty = self.footprint_type(&canonical);
                                            let paths =
                                                carrier_paths(self.program, self.generics, &fp_ty);
                                            if paths.is_empty() {
                                                vec![Vec::new()]
                                            } else {
                                                paths
                                            }
                                        } else {
                                            vec![Vec::new()]
                                        };
                                        destinations.push((fp, next_carriers));
                                    }
                                }
                            }
                        }
                    }
                    for (destination, dest_carriers) in destinations {
                        let destination = self.canonical_footprint(&destination);
                        if validate {
                            if let Some(index) =
                                self.surviving_storage(&destination, resolved_complete)
                            {
                                self.check_external_write(index, &published, *span)?;
                            }
                            if let Some((index, _)) = self.parameter(destination.root) {
                                self.preserve(index, &destination.path, &published, *span, true)?;
                            }
                            if let Some((index, _)) = self.parameter(destination.root)
                                && let Some(dep) = published
                                    .iter()
                                    .find(|dep| !self.allowed_for_param(dep, index, direct))
                            {
                                return Err(self.writeback_violation(
                                    index,
                                    dep,
                                    *span,
                                    match captured_assignment {
                                        Some(true) => "assignment through a range would publish an undeclared view dependency",
                                        Some(false) => "call through a range would publish an undeclared view dependency",
                                        None => "call would publish an undeclared or self-referential writeback dependency",
                                    },
                                ));
                            }
                        }
                        let target = state
                            .values
                            .entry(Slot::Local(destination.root))
                            .or_default();
                        self.widen_publications(&destination, target, &published, true);
                        for carrier in &dest_carriers {
                            for dep in &published {
                                // Tagged growth was applied to existing publications above.
                                if dep.lent.is_some() {
                                    continue;
                                }
                                let mut dep = dep.clone();
                                dep.component.clone_from(&destination.path);
                                dep.component.extend_from_slice(carrier);
                                target.insert(dep);
                            }
                        }
                    }
                }
                let Some(place) = place else {
                    return Ok(());
                };
                let slot = Slot::Local(place.root);
                if let Some(values) = state.values.get_mut(&slot) {
                    scope::invalidate_admissions(self.program, values, &place.path);
                }
                // Rebinding a descriptor does not require a new backing.
                // Keep the original possibility and a shifted one, including
                // when the descriptor itself lives in an indirectly named cell.
                let mut slots = vec![(place.clone(), true, deref_projections.is_empty())];
                if rebind.is_some()
                    && !deref_projections.is_empty()
                    && let Some((targets, _, complete)) = self.resolve_deref(
                        state,
                        state.values.get(&slot),
                        &place.path,
                        deref_projections,
                    )
                {
                    slots.extend(
                        targets
                            .into_iter()
                            .map(|(fp, _, exact)| (fp, exact, complete)),
                    );
                }
                let multi_cell =
                    carriers.len() > 1 || carriers.iter().any(|c| !Self::is_exact_path(c));
                for (dest, exact, resolved_or_direct) in slots {
                    // Sources and carriers are relative to the receiver, not
                    // the descriptor used to reach it. A coarse target may
                    // cover an enclosing aggregate instead.
                    let selected = if exact { sources.as_slice() } else { &[] };
                    if validate
                        && rebind.is_some()
                        && (!exact || multi_cell)
                        && let Some(index) = self.surviving_storage(&dest, resolved_or_direct)
                    {
                        return Err(self.redistribute_violation(index, *span));
                    }
                    self.widen_carriers(state, &dest, selected, carriers, *rebind);
                }
            }
        }
        Ok(())
    }

    fn projection_escape(&self, span: Span, local: LocalId) -> Diagnostic {
        let mut error = Diagnostic::invalid(
            "V1005",
            "view of a yielded place would escape its accessor body",
        )
        .at(span);
        error
            .related
            .push((self.locals[local.0].span, "projection is bound here".into()));
        error
    }

    fn reinitialize(&self, moved: &mut BTreeMap<Footprint, Span>, place: &Footprint) {
        if place.path.contains(&Part::Index(None)) {
            return;
        }
        let mut residual = Vec::new();
        moved.retain(|prior, site| {
            if prior.root != place.root {
                return true;
            }
            if definite_prefix(&prior.path, &place.path) {
                return false;
            }
            if !place.path.starts_with(&prior.path) {
                return true;
            }

            let mut ty = self.locals[place.root.0].ty.clone();
            let mut prefix = Vec::new();
            for (index, part) in place.path.iter().enumerate() {
                let children: Vec<Type> = match (&ty, part) {
                    (Type::Struct(id, args), Part::Field(_)) => self.program.structs[id.0]
                        .fields
                        .iter()
                        .map(|f| {
                            f.ty.substitute_and_normalize(self.program, self.generics, args)
                        })
                        .collect(),
                    (Type::Tuple(types), Part::Field(_)) => types.clone(),
                    // Indexed parts cannot be moved independently in this slice.
                    _ => return true,
                };
                let Part::Field(field) = *part else {
                    unreachable!()
                };
                if index >= prior.path.len() {
                    for sibling in 0..children.len() {
                        if sibling != field {
                            let mut path = prefix.clone();
                            path.push(Part::Field(sibling));
                            residual.push((
                                Footprint {
                                    root: place.root,
                                    path,
                                },
                                *site,
                            ));
                        }
                    }
                }
                prefix.push(*part);
                ty = children[field].clone();
            }
            false
        });
        moved.extend(residual);
    }

    /// The type below one projection part, or `Void` when the checked type
    /// structure does not determine it (unknown is never exact).
    fn footprint_type(&self, footprint: &Footprint) -> Type {
        footprint
            .path
            .iter()
            .fold(self.locals[footprint.root.0].ty.clone(), |ty, part| {
                if matches!(part, Part::Referent) {
                    ty
                } else {
                    self.step_type(&ty, part)
                }
            })
    }

    pub(super) fn step_type(&self, ty: &Type, part: &Part) -> Type {
        let ty = ty.normalize(self.program, self.generics);
        match (part, &ty) {
            (Part::Field(i), Type::Struct(id, args)) => self.program.structs[id.0]
                .fields
                .get(*i)
                .map(|f| {
                    f.ty.substitute_and_normalize(self.program, self.generics, args)
                })
                .unwrap_or(Type::Void),
            (Part::Field(i), Type::Tuple(fields)) => fields.get(*i).cloned().unwrap_or(Type::Void),
            (Part::Field(i), Type::ArenaVal(elem) | Type::Pool(PoolKind::PoolView, elem)) => {
                self.step_type(elem, &Part::Field(*i))
            }
            // A span window or split marker does not step into the
            // container's element; the translated index after it does.
            (Part::SpanWindow { .. } | Part::Split { .. }, _) => ty.clone(),
            (
                Part::Index(_),
                Type::Array { elem, .. }
                | Type::Span(elem)
                | Type::MutSpan(elem)
                | Type::List(elem),
            ) => (**elem).clone(),
            (Part::Index(_), Type::Table(_, elem)) => (**elem).clone(),
            (Part::Column(i), Type::Table(_, elem)) => self.step_type(elem, &Part::Field(*i)),
            (Part::BoxPayload, Type::Box(elem)) => (**elem).clone(),
            // Payload paths always include a field after the case tag,
            // even for a single-field wrapper.
            (Part::Variant(VariantId::Some), Type::Option(elem)) => {
                Type::Tuple(vec![(**elem).clone()])
            }
            (Part::Variant(VariantId::Ok), Type::Result { ok, .. }) => {
                Type::Tuple(vec![(**ok).clone()])
            }
            (Part::Variant(VariantId::Err), Type::Result { err, .. }) => {
                Type::Tuple(vec![(**err).clone()])
            }
            (Part::Variant(VariantId::Enum(id, variant)), Type::Enum(owner, args))
                if id == owner =>
            {
                Type::Tuple(
                    check::payload_types(&self.program.enums[id.0].variants[*variant].payload)
                        .into_iter()
                        .map(|ty| ty.substitute_and_normalize(self.program, self.generics, args))
                        .collect(),
                )
            }
            _ => Type::Void,
        }
    }

    /// Canonicalize a stored-cell path in its root's checked type structure:
    /// an index into a one-element array projection is exactly element zero
    /// at that projection (never at an enclosing root).
    fn canonical_path(&self, root: LocalId, path: &[Part]) -> Path {
        let mut ty = self.locals[root.0].ty.clone();
        let mut out = Vec::with_capacity(path.len());
        for part in path {
            let part = match part {
                Part::Index(None)
                    if !matches!(out.last(), Some(Part::SpanWindow { .. }))
                        && matches!(
                            ty.normalize(self.program, self.generics),
                            Type::Array { len, .. } if len.as_const_integer() == Some(1)
                        ) =>
                {
                    Part::Index(Some(0))
                }
                other => *other,
            };
            ty = self.step_type(&ty, &part);
            out.push(part);
        }
        out
    }

    fn canonical_footprint(&self, footprint: &Footprint) -> Footprint {
        Footprint {
            root: footprint.root,
            path: self.canonical_path(footprint.root, &footprint.path),
        }
    }

    fn is_exact_path(path: &[Part]) -> bool {
        path.iter().all(|part| {
            matches!(
                part,
                Part::Field(_) | Part::Index(Some(_)) | Part::Variant(_) | Part::BoxPayload
            )
        })
    }

    /// Whether a stored dependency at `component` is entirely covered by a
    /// definite write to the exact destination `dest` in `root`'s slot.
    /// A wildcard summary covering sibling cells is not covered, except at
    /// a projection whose checked extent is a single element.
    fn dep_covered(&self, root: LocalId, component: &[Part], dest: &[Part]) -> bool {
        if !Self::is_exact_path(dest) || component.len() < dest.len() {
            return false;
        }
        let mut ty = self.locals[root.0].ty.clone();
        for (dep, want) in component.iter().zip(dest) {
            let normalized = ty.normalize(self.program, self.generics);
            match (dep, want) {
                (a, b) if a == b => {}
                (Part::Index(None), Part::Index(Some(_))) if matches!(&normalized, Type::Array { len, .. } if len.as_const_integer() == Some(1)) =>
                    {}
                (Part::Region(region), Part::Field(field))
                    if crate::checked::regions::definition(self.program, *region).fields
                        == [*field] => {}
                (
                    Part::SpanWindow {
                        start: Some(start),
                        len: Some(1),
                        ..
                    },
                    Part::Index(Some(k)),
                ) if k == start => {}
                // An open-ended window (`slice(1..)`) over a checked
                // container whose length is exactly `start + 1` covers
                // only that one physical cell.
                (
                    Part::SpanWindow {
                        start: Some(start),
                        len: None,
                        ..
                    },
                    Part::Index(Some(k)),
                ) if k == start
                    && matches!(
                        &normalized,
                        Type::Array { len, .. }
                            if len.as_const_integer() == Some(start + 1)
                    ) => {}
                _ => return false,
            }
            ty = self.step_type(&normalized, want);
        }
        true
    }

    /// Compose a slice/split window over a descriptor backing: pop any
    /// existing window (before a trailing `Referent`) and push one marker
    /// with absolute coordinates in the same container.
    fn compose_window(
        backing: &Footprint,
        operation: ExprId,
        rel_start: Option<i128>,
        rel_len: Option<i128>,
    ) -> Footprint {
        let (mut container, base, suffix) = split_window(&backing.path);
        let (base_start, base_len) = match &base {
            Some((_, s, l)) => (*s, *l),
            None => (Some(0), None),
        };
        let start = match rel_start {
            Some(rs) => base_start.map(|bs| bs + rs),
            None => None,
        };
        let len = rel_len.or(match (rel_start, base_len) {
            (Some(rs), Some(bl)) => Some(bl - rs),
            _ => None,
        });
        container.push(Part::SpanWindow {
            operation,
            start,
            len,
        });
        container.extend(suffix);
        Footprint {
            root: backing.root,
            path: container,
        }
    }

    /// Translate one descriptor-relative projection into the backing
    /// container coordinates recorded by the loan's window, if any.
    fn translate_rel(&self, backing: &Footprint, rel: &Part) -> Footprint {
        match rel {
            Part::Column(_) => {
                let mut footprint = backing.clone();
                footprint.path.push(*rel);
                footprint
            }
            _ => {
                let (mut container, window, suffix) = split_window(&backing.path);
                let idx = match rel {
                    Part::Index(Some(k)) => match &window {
                        Some((_, Some(start), _)) => Some(start + k),
                        Some(_) => None,
                        None => Some(*k),
                    },
                    Part::Index(None) => None,
                    other => {
                        container.extend(suffix);
                        container.push(*other);
                        return Footprint {
                            root: backing.root,
                            path: container,
                        };
                    }
                };
                // Keep a wildcard tied to this loan's physical window, not
                // another index (or another loan) on the same backing root.
                if idx.is_none()
                    && let Some((operation, start, len)) = window
                    && (start.is_some() || len.is_some())
                {
                    container.push(Part::SpanWindow {
                        operation,
                        start,
                        len,
                    });
                }
                container.push(Part::Index(idx));
                container.extend(suffix);
                Footprint {
                    root: backing.root,
                    path: container,
                }
            }
        }
    }

    /// Resolve one dereference step `rel` on `backing`.
    /// Returns `(targets, exact_step)`:
    /// - `exact_step == true` when `rel` applies directly to `backing`
    ///   (an indexable container, table column, or symbolic parameter referent).
    /// - `exact_step == false` when `backing` is a coarse region or enclosing
    ///   aggregate; the returned footprints cover the entire container/region
    ///   members and must not receive element-relative suffixes or strong updates.
    fn translate_targets(&self, backing: &Footprint, rel: &Part) -> (Vec<Footprint>, bool) {
        if backing.path.contains(&Part::Referent) {
            return (vec![self.translate_rel(backing, rel)], true);
        }
        let (container, _window, suffix) = split_window(&backing.path);
        if let Some(pos) = container
            .iter()
            .rposition(|part| matches!(part, Part::Region(_)))
            && let Part::Region(region) = container[pos]
        {
            let fields = &crate::checked::regions::definition(self.program, region).fields;
            if fields.is_empty() {
                return (
                    vec![Footprint {
                        root: backing.root,
                        path: container[..=pos].to_vec(),
                    }],
                    false,
                );
            }
            let base = &container[..pos];
            let expanded = fields
                .iter()
                .map(|&field| {
                    let mut path = base.to_vec();
                    path.push(Part::Field(field));
                    Footprint {
                        root: backing.root,
                        path,
                    }
                })
                .collect();
            return (expanded, false);
        }
        let mut ty = self.locals[backing.root.0].ty.clone();
        for part in container.iter().chain(&suffix) {
            ty = self.step_type(&ty, part);
        }
        let ty = ty.normalize(self.program, self.generics);
        let direct = match rel {
            Part::Index(_) => matches!(
                ty,
                Type::Array { .. }
                    | Type::List(_)
                    | Type::Span(_)
                    | Type::MutSpan(_)
                    | Type::Table(_, _)
            ),
            Part::Column(_) => matches!(ty, Type::Table(_, _)),
            _ => true,
        };
        if direct {
            (vec![self.translate_rel(backing, rel)], true)
        } else {
            let mut path = container;
            path.extend(suffix);
            (
                vec![Footprint {
                    root: backing.root,
                    path,
                }],
                false,
            )
        }
    }

    /// Resolve descriptor dereferences in `path` left to right against the
    /// current store: at each level the descriptor value loaded at that
    /// prefix supplies the next referent targets, translated through any
    /// recorded span window. Returns final footprints, every intermediate
    /// footprint for conflict checks, and whether resolution was complete
    /// (every descriptor fact accounted for by a target or static storage).
    /// `None` when no descriptor loan resolves at some level.
    fn resolve_deref(
        &self,
        state: &State,
        root_deps: Option<&Dependencies>,
        path: &[Part],
        derefs: &[usize],
    ) -> Option<(FinalTargets, ResolvedTargets, bool)> {
        if derefs.is_empty() {
            return None;
        }
        let mut descriptor_deps: Dependencies = projected(root_deps, &path[..derefs[0]])
            .into_iter()
            .filter(|dep| dep.role == DependencyRole::Provenance && dep.component.is_empty())
            .collect();
        let mut all: ResolvedTargets = Vec::new();
        let mut targets: FinalTargets = Vec::new();
        let mut complete = true;
        for (level, &d) in derefs.iter().enumerate() {
            targets.clear();
            for dep in &descriptor_deps {
                let Some(loan) = &dep.loan else {
                    if matches!(dep.origin, BackingOrigin::Known(Origin::Static)) {
                        continue;
                    }
                    complete = false;
                    match dep.origin {
                        BackingOrigin::Known(Origin::Local(id)) => {
                            targets.push((
                                Footprint {
                                    root: id,
                                    path: Vec::new(),
                                },
                                BTreeSet::new(),
                                false,
                            ));
                        }
                        BackingOrigin::Known(Origin::Param(param)) if param < self.params.len() => {
                            targets.push((
                                Footprint {
                                    root: self.params[param].local,
                                    path: vec![Part::Referent],
                                },
                                BTreeSet::new(),
                                false,
                            ));
                        }
                        _ => {}
                    }
                    continue;
                };
                if loan.lifetime_only {
                    continue;
                }
                let mut authority = loan.parents.clone();
                authority.insert(loan.id);
                let (translated, exact_step) = self.translate_targets(&loan.backing, &path[d]);
                if !exact_step || loan.backing.path.contains(&Part::Referent) {
                    complete = false;
                }
                for footprint in translated {
                    targets.push((footprint, authority.clone(), exact_step));
                }
            }
            if targets.is_empty() {
                return None;
            }
            targets.sort_by(|a, b| a.0.cmp(&b.0));
            targets.dedup_by(|a, b| {
                if a.0 == b.0 {
                    let mut merged = std::mem::take(&mut a.1);
                    merged.append(&mut b.1);
                    a.1 = merged.clone();
                    b.1 = merged;
                    b.2 &= a.2;
                    true
                } else {
                    false
                }
            });
            all.extend(
                targets
                    .iter()
                    .map(|(fp, auth, _)| (fp.clone(), auth.clone())),
            );
            if level + 1 < derefs.len() {
                let next = derefs[level + 1];
                let mut loaded = Dependencies::new();
                for (footprint, _, exact_step) in &targets {
                    let mut suffix = footprint.path.clone();
                    if *exact_step {
                        suffix.extend_from_slice(&path[d + 1..next]);
                    }
                    loaded.extend(projected(
                        state.values.get(&Slot::Local(footprint.root)),
                        &suffix,
                    ));
                }
                descriptor_deps = loaded
                    .into_iter()
                    .filter(|dep| {
                        dep.role == DependencyRole::Provenance && dep.component.is_empty()
                    })
                    .collect();
            }
        }
        let last = *derefs.last().unwrap();
        let finals = targets
            .iter()
            .map(|(footprint, authority, exact_step)| {
                let mut footprint = footprint.clone();
                if *exact_step {
                    footprint.path.extend_from_slice(&path[last + 1..]);
                }
                (footprint, authority.clone(), *exact_step)
            })
            .collect::<Vec<_>>();
        all.extend(
            finals
                .iter()
                .map(|(fp, auth, _)| (fp.clone(), auth.clone())),
        );
        Some((finals, all, complete))
    }

    /// Prefer landed cell facts. Keep descriptor facts for unresolved targets
    /// and preserve ownership tokens even when the target is known.
    fn loaded_values(
        &self,
        prior: Option<&Dependencies>,
        place: &Footprint,
        resolved: &Option<(Dependencies, ResolvedTargets, bool)>,
    ) -> Dependencies {
        let mut values = regions::projected_access(self.program, prior, &place.path);
        if let Some((loaded, _, complete)) = resolved
            && !loaded.is_empty()
        {
            if *complete {
                values.retain(|dep| dep.role.is_token());
            }
            values.extend(loaded.iter().cloned());
        }
        // An element with no retained origins (e.g. a zero-argument
        // constructor) can still lend its inline storage. Represent the
        // missing alternatives once, without enumerating large arrays.
        if place.path.contains(&Part::Index(None)) && values.iter().any(|d| d.lent.is_some()) {
            let mut ty = self.locals[place.root.0].ty.clone();
            let mut count = 1i128;
            for part in &place.path {
                if matches!(part, Part::Index(None))
                    && let Type::Array { len, .. } = &ty
                {
                    count = count.saturating_mul(len.as_const_integer().unwrap_or(1));
                }
                ty = self.step_type(&ty, part);
            }
            let present: BTreeSet<_> = values.iter().filter_map(|d| d.carrier.as_deref()).collect();
            if (present.len() as i128) < count
                && !present.iter().any(|p| p.contains(&Part::Index(None)))
            {
                values.insert(Dependency {
                    carrier: Some(Box::default()),
                    lent: None,
                    origin: BackingOrigin::Known(Origin::Static),
                    loan: None,
                    component: vec![],
                    role: DependencyRole::Provenance,
                    via: None,
                });
            }
        }
        self.annotate_loaded(prior, place, &mut values);
        values
    }

    /// Load the value at `path` by walking descriptor targets to their
    /// current stored cells and projecting the landed components. Returns
    /// the loaded facts (possibly empty for a known empty cell), every
    /// resolved footprint for conflict checks, and completeness.
    fn load_through(
        &self,
        state: &State,
        root_deps: Option<&Dependencies>,
        path: &[Part],
        derefs: &[usize],
    ) -> Option<(Dependencies, ResolvedTargets, bool)> {
        let (finals, all, complete) = self.resolve_deref(state, root_deps, path, derefs)?;
        let mut loaded = Dependencies::new();
        for (footprint, _, _) in &finals {
            loaded.extend(projected(
                state.values.get(&Slot::Local(footprint.root)),
                &footprint.path,
            ));
        }
        Some((loaded, all, complete))
    }

    /// Transfer facts for one call/writeback source term from an argument
    /// slot, composing `via` annotations for inherited sources and applying
    /// any slice window to transferred loans.
    fn transfer_deps(
        &self,
        state: &State,
        slot_deps: Option<&Dependencies>,
        transfer: &Transfer,
        operation: ExprId,
    ) -> Dependencies {
        // Regional receivers and captures borrow subplaces of the argument.
        // Only the addresses acquired here are storage, not inherited views
        // or reborrows of existing referents.
        let argument_address = |dep: &Dependency| {
            let Slot::Expr(id) = transfer.slot else {
                return false;
            };
            // A temporary can itself contain a view of another temporary.
            // Only discard the address acquired for this argument.
            if let BackingOrigin::Temporary(borrower, _) = dep.origin {
                return borrower == id;
            }
            let (Some(loan), Some(place)) = (&dep.loan, &transfer.place) else {
                return false;
            };
            loan.id == LoanId::Argument(id)
                && loan.parents.is_empty()
                && loan.backing.root == place.root
                && loan.backing.path.starts_with(&place.path)
                && !loan.backing.path.contains(&Part::Referent)
        };
        let nested = |mode: &TransferMode| {
            self.transfer_deps(
                state,
                slot_deps,
                &Transfer {
                    mode: mode.clone(),
                    ..transfer.clone()
                },
                operation,
            )
        };
        let mut values = match &transfer.mode {
            TransferMode::Empty => return Dependencies::new(),
            TransferMode::Apply(app, mode) => {
                // Retain one level beyond any contract so loop joins converge
                // without a truncated chain ever satisfying a shorter proof.
                let depth = self
                    .program
                    .provider_invariants
                    .iter()
                    .map(|i| i.depth)
                    .max()
                    .unwrap_or(0);
                return nested(mode)
                    .into_iter()
                    .map(|mut d| {
                        if let Some(l) = &mut d.loan
                            && l.applications.len() <= depth
                        {
                            l.applications.push(app.clone());
                        }
                        d
                    })
                    .collect();
            }
            TransferMode::Step(path) => {
                let mut deps = nested(&TransferMode::WholeValue);
                deps.insert(lending::marker(path.clone(), true));
                return deps;
            }
            TransferMode::Publish(path, mode) => {
                let mut deps = Dependencies::from([lending::marker(path.clone(), false)]);
                for mut dep in nested(mode) {
                    if let Some(loan) = &mut dep.loan
                        && let Some(origin) = loan.inherited_span.take()
                    {
                        loan.span = origin;
                    }
                    let step = dep.lent.as_ref().is_some_and(|b| b.step);
                    dep.lent = Some(lending::BoundFact {
                        path: path.clone(),
                        step,
                    });
                    deps.insert(dep);
                }
                return deps;
            }
            TransferMode::Project(path, fallback) => {
                let mut deps = Dependencies::new();
                let mut covered = BTreeSet::new();
                let mut step = false;
                for dep in slot_deps.into_iter().flatten() {
                    if let Some(b) = &dep.lent
                        && dep.component.is_empty()
                        && path.starts_with(&b.path)
                    {
                        covered.insert(dep.carrier.as_deref());
                        step |= b.step;
                        let mut dep = dep.clone();
                        dep.lent = None;
                        deps.insert(dep);
                    }
                }

                if covered.is_empty() {
                    deps = nested(fallback);
                } else if let Some(values) = slot_deps
                    && values
                        .iter()
                        .any(|d| d.carrier.is_some() && !covered.contains(&d.carrier.as_deref()))
                {
                    // Only the matching elements can waive their maximum.
                    // The acquisition of the indexed place is shared by all
                    // alternatives and must reach any uncovered fallback.
                    let uncovered = values
                        .iter()
                        .filter(|d| d.carrier.is_none() || !covered.contains(&d.carrier.as_deref()))
                        .cloned()
                        .collect();
                    deps.extend(self.transfer_deps(
                        state,
                        Some(&uncovered),
                        &Transfer {
                            mode: *fallback.clone(),
                            ..transfer.clone()
                        },
                        operation,
                    ));
                }
                if step {
                    let mut addresses = slot_deps
                        .into_iter()
                        .flatten()
                        // An implicit dyn coercion acquires the same receiver
                        // place under the inner expression's loan id.
                        .filter(|d| {
                            argument_address(d)
                                || d.loan
                                    .as_ref()
                                    .is_some_and(|l| transfer.place.as_ref() == Some(&l.backing))
                        })
                        .peekable();
                    if addresses.peek().is_none() {
                        deps.insert(lending::marker(path.clone(), true));
                    }
                    deps.extend(addresses.cloned());
                }
                return deps
                    .into_iter()
                    .map(|mut d| {
                        d.carrier = None;
                        if let Some(l) = &mut d.loan {
                            l.projection = transfer.place.clone().map(|mut p| {
                                if let Some(&root) = state.receivers.get(&Slot::Local(p.root)) {
                                    p.root = root;
                                }
                                (p, path.clone())
                            });
                            l.applications.clear();
                        }
                        d
                    })
                    .collect();
            }
            TransferMode::ArrayStorage => {
                // A span points to the array. Its elements' loans are reached
                // through the store, not additional targets of the span itself.
                let mut values = projected(slot_deps, &[]);
                if values.iter().any(|dep| {
                    dep.component.is_empty()
                        && dep
                            .loan
                            .as_ref()
                            .is_some_and(|loan| transfer.place.as_ref() == Some(&loan.backing))
                }) {
                    values.retain(|dep| !matches!(dep.component.first(), Some(Part::Index(_))));
                }
                values
            }
            TransferMode::Region(region) => {
                let result = [Part::Region(*region)];
                projected(slot_deps, &[])
                    .into_iter()
                    .filter_map(|mut dep| {
                        // The environment retains exclusive access during the call.
                        // Only the direct result loan becomes shared. Keep inherited
                        // backing, aliases and whole-place loans intact.
                        if let Some(place) = &transfer.place
                            && let Some(loan) = &mut dep.loan
                            && loan.parents.is_empty()
                            && loan.backing.root == place.root
                            && let Some(path) =
                                loan.backing.path.strip_prefix(place.path.as_slice())
                        {
                            if !paths_overlap(self.program, &result, path) {
                                return None;
                            }
                            if path == result && dep.role == DependencyRole::Provenance {
                                loan.exclusive = false;
                                loan.shared_capture = true;
                            }
                        }
                        Some(dep)
                    })
                    .collect()
            }
            TransferMode::VisitBacking | TransferMode::VisitFields(_) => projected(slot_deps, &[])
                .into_iter()
                .filter_map(|mut dep| {
                    if let TransferMode::VisitFields(fields) = &transfer.mode
                        && !fields.iter().any(|&i| {
                            paths_overlap(self.program, &dep.component, &[Part::Field(i)])
                        })
                    {
                        return None;
                    }
                    if argument_address(&dep) {
                        return None;
                    }
                    // A regional acquisition names a grant, not a value
                    // selector. Recover the original incoming carrier, never
                    // the field it may have been copied into on a prior visit.
                    if let Some(path) = self.incoming_carrier(&dep) {
                        dep.via = Some(normalize_selector(path));
                    }
                    Some(dep)
                })
                .collect(),
            TransferMode::Whole | TransferMode::EraseBorrow => projected(slot_deps, &[]),
            // The receiver already retains the original backing. The
            // symbolic incoming descriptor is scoped to this activation;
            // only replacements add dependencies at resumption.
            TransferMode::ReplacedValue(local) => projected(slot_deps, &[])
                .into_iter()
                .filter(|dep| {
                    let incoming = LoanId::Projection(*local);
                    !dep.loan
                        .as_ref()
                        .is_some_and(|loan| loan.id == incoming || loan.parents.contains(&incoming))
                })
                .collect(),
            TransferMode::WholeValue => projected(slot_deps, &[])
                .into_iter()
                .filter(|dep| {
                    dep.role != DependencyRole::Provenance
                        || transfer.coerced
                        || !(argument_address(dep)
                            || dep.loan.as_ref().is_some_and(|loan| {
                                !loan.backing.path.contains(&Part::Referent)
                                    && transfer.place.as_ref() == Some(&loan.backing)
                            }))
                })
                .collect(),
            TransferMode::Selector(selector) => {
                // Facts stored at or below the selector are selected values;
                // a fact at a strict prefix is the container/descriptor
                // itself, whose element facts arrive through `load_through`.
                let selected: Dependencies = slot_deps
                    .into_iter()
                    .flatten()
                    .filter(|dep| dep.role.is_token() || starts_with(&dep.component, selector))
                    .cloned()
                    .collect();
                let mut values = projected(Some(&selected), selector);
                let derefs: Vec<usize> = selector
                    .iter()
                    .enumerate()
                    .filter_map(|(i, part)| matches!(part, Part::Index(_)).then_some(i))
                    .collect();
                if !derefs.is_empty()
                    && let Some((loaded, _, _)) =
                        self.load_through(state, slot_deps, selector, &derefs)
                {
                    values.extend(loaded);
                }
                values
            }
        };
        if matches!(
            transfer.mode,
            TransferMode::Whole | TransferMode::Region(_) | TransferMode::ArrayStorage
        ) {
            for dep in slot_deps
                .into_iter()
                .flatten()
                .filter(|d| d.role == DependencyRole::IndirectStorage)
            {
                let mut storage = dep.clone();
                storage.role = DependencyRole::Provenance;
                values.insert(storage);
            }
        }
        if let TransferMode::Selector(selector) = &transfer.mode {
            let suffix = normalize_selector(selector);
            let taken = std::mem::take(&mut values);
            for mut dep in taken {
                if matches!(dep.origin, BackingOrigin::Known(Origin::Param(_))) {
                    let mut via = dep.via.clone().unwrap_or_default();
                    via.extend(suffix.iter().copied());
                    dep.via = Some(self.field_origin(&dep, via));
                }
                values.insert(dep);
            }
        }
        if !matches!(transfer.mode, TransferMode::EraseBorrow) {
            values.retain(|d| d.lent.is_none());
        }
        if let Some((rel_start, rel_len)) = transfer.window {
            let taken = std::mem::take(&mut values);
            for mut dep in taken {
                self.map_window(&mut dep, operation, rel_start, rel_len);
                values.insert(dep);
            }
        }
        values
    }

    /// Follow incoming descriptor loans before widening. A copied view
    /// survives writes to its old cell, even through nested spans.
    fn reachable_element_views<'a>(
        &self,
        state: &State,
        sources: impl Iterator<Item = &'a Dependency>,
    ) -> Dependencies {
        let backing = |dep: &Dependency| {
            dep.loan
                .as_ref()
                .filter(|loan| !loan.lifetime_only)
                .map(|loan| loan.backing.clone())
        };
        let mut pending: Vec<_> = sources.filter_map(backing).collect();
        let mut seen = BTreeSet::new();
        let mut views = Dependencies::new();
        while let Some(source) = pending.pop() {
            let index = Part::Index(None);
            let elem = self.step_type(&self.footprint_type(&source), &index);
            if !elem.may_carry_view(self.program, self.generics) {
                continue;
            }
            let cell = self.translate_rel(&source, &index);
            if !seen.insert(source) {
                continue;
            }
            for dep in projected(state.values.get(&Slot::Local(cell.root)), &cell.path) {
                if dep.role == DependencyRole::Provenance {
                    pending.extend(backing(&dep));
                    views.insert(dep);
                }
            }
        }
        views
    }

    fn widen_carriers(
        &self,
        state: &mut State,
        dest: &Footprint,
        selected: &[Path],
        carriers: &[Path],
        rebind: Option<ExprId>,
    ) {
        let key = Slot::Local(dest.root);
        let selected: Vec<Path> = selected
            .iter()
            .map(|suffix| {
                let mut path = dest.path.clone();
                path.extend_from_slice(suffix);
                path
            })
            .collect();
        let mut existing: Vec<_> = state
            .values
            .get(&key)
            .into_iter()
            .flatten()
            .filter(|dep| {
                dep.role == DependencyRole::Provenance
                    && regions::writeback_source(self.program, dest, &selected, &dep.component)
            })
            .cloned()
            .collect();
        // A descriptor alone still reads through the store. Snapshot its
        // cells only when another carrier can retain a copy independently.
        let sources = existing.iter().filter(|dep| {
            !matches!(carriers, [only]
                if Self::is_exact_path(&dep.component)
                    && dep.component.strip_prefix(dest.path.as_slice()) == Some(only.as_slice()))
        });
        let copied = self.reachable_element_views(state, sources);
        existing.extend(copied);
        for mut dep in existing {
            if let Some(operation) = rebind {
                self.map_window(&mut dep, operation, None, None);
            }
            let target = state.values.entry(key).or_default();
            for carrier in carriers {
                let mut aliased = dep.clone();
                aliased.component = dest.path.clone();
                aliased.component.extend(carrier.iter().copied());
                target.insert(aliased);
            }
        }
    }

    fn map_window(
        &self,
        dep: &mut Dependency,
        operation: ExprId,
        rel_start: Option<i128>,
        rel_len: Option<i128>,
    ) {
        if let Some(loan) = &mut dep.loan {
            // An opaque source can also be a record, a lifetime-only
            // owner or an abstract parameter. Only a physical sequence
            // has coordinates to forget; a window on a record would
            // spuriously overlap its fields' symbolic referents.
            let backing = &loan.backing;
            let ty = backing
                .path
                .iter()
                .fold(self.locals[backing.root.0].ty.clone(), |ty, part| {
                    self.step_type(&ty.normalize(self.program, self.generics), part)
                });
            if matches!(
                ty,
                Type::Array { .. } | Type::List(_) | Type::Span(_) | Type::MutSpan(_)
            ) {
                loan.backing = Self::compose_window(backing, operation, rel_start, rel_len);
            }
        }
    }

    fn backing_origin(&self, id: LocalId) -> Origin {
        if let Some((index, param)) = self.parameter(id)
            && param.intent != ParamIntent::Take
            && self
                .task_inputs
                .is_none_or(|inputs| inputs.borrowed.contains(&id))
        {
            Origin::Param(index)
        } else {
            Origin::Local(id)
        }
    }

    /// A custom destructor owns a complete receiver. Writing a field of a
    /// live receiver is fine; rebuilding a moved receiver starts with a whole
    /// value, not a sequence of field writes that can exit halfway through.
    fn check_field_restoration(&self, state: &State, place: &Footprint, site: Span) -> Result<()> {
        let Some((moved, source)) = state.moved.iter().find(|(moved, _)| {
            moved.root == place.root
                && moved.path.len() < place.path.len()
                && place.path.starts_with(&moved.path)
        }) else {
            return Ok(());
        };
        let mut ty = self.locals[place.root.0].ty.clone();
        for (depth, part) in place.path.iter().enumerate() {
            if depth >= moved.path.len() && may_have_custom_drop(self.program, self.generics, &ty) {
                let mut err = Diagnostic::invalid(
                    "V1001",
                    "restore the whole moved value with custom Drop before assigning its fields",
                )
                .at(site);
                err.related.push((*source, "value moved here".into()));
                return Err(err);
            }
            ty = match (part, ty.normalize(self.program, self.generics)) {
                (Part::Field(i), Type::Struct(id, args)) => self.program.structs[id.0].fields[*i]
                    .ty
                    .substitute_and_normalize(self.program, self.generics, &args),
                (Part::Field(i), Type::Tuple(fields)) => fields[*i].clone(),
                _ => break,
            };
        }
        Ok(())
    }

    fn ready(&self, state: &State, place: &Footprint, site: Span) -> Result<()> {
        if let Some((_, moved)) = state
            .moved
            .iter()
            .find(|(moved, _)| overlaps(self.program, moved, place))
        {
            let mut error = Diagnostic::invalid(
                "V1001",
                format!(
                    "use of moved or partially moved place {}",
                    self.locals[place.root.0].name
                ),
            )
            .at(site);
            error.related.push((*moved, "value moved here".into()));
            Err(error)
        } else {
            Ok(())
        }
    }

    // Only walk the graph on an error. Follow the same component demand
    // as liveness, stopping before a replacement can supply a different loan.
    fn keeping_use(&self, node: Node, slot: Slot, dep: &Dependency) -> Option<Span> {
        let mut seen = vec![false; self.graph.len()];
        let mut pending = VecDeque::from([node]);
        while let Some(next) = pending.pop_front() {
            if std::mem::replace(&mut seen[next], true)
                || !self.live[next]
                    .get(&slot)
                    .is_some_and(|d| d.includes(self.program, dep))
            {
                continue;
            }
            let instruction = &self.graph[next];
            let accesses = match &instruction.event {
                Event::Access { access, .. } => std::slice::from_ref(access),
                Event::AccessSet { accesses, .. } => accesses.as_slice(),
                // A partial store demands the old descriptor but can replace
                // its backing. Don't attribute the loan to a subsequent read.
                Event::Assign { place, span, .. } if Slot::Local(place.root) == slot => {
                    return Some(*span);
                }
                _ => &[],
            };
            for access in accesses {
                if Slot::Local(access.place.root) == slot {
                    let mut uses = Live::new();
                    access.add_demand(&mut uses);
                    if uses[&slot].includes(self.program, dep) {
                        return Some(access.span);
                    }
                }
            }
            if instruction.event.definition() != Some(slot) {
                pending.extend(&instruction.next);
            }
        }
        None
    }

    // Only a single, statically identified exclusive descriptor can
    // select one of its possible loans. A wildcard cell, opaque value or
    // aggregate may hold several borrowers at once.
    fn same_descriptor(&self, via: Via<'_>, slot: Slot, dep: &Dependency) -> bool {
        if dep.role != DependencyRole::Provenance {
            return false;
        }
        let (place, base, suffix) = match via {
            Via::Direct => return false,
            Via::Span(source) => return slot == source && dep.component.is_empty(),
            Via::Deref(place, [index]) => (place, &place.path[..*index], &[][..]),
            Via::Deref(..) => return false,
            Via::Value(place, suffix) => (place, place.path.as_slice(), suffix),
        };
        if slot != Slot::Local(place.root)
            || dep.component.strip_prefix(base) != Some(suffix)
            || !Self::is_exact_path(&dep.component)
        {
            return false;
        }
        let mut ty = self.locals[place.root.0].ty.clone();
        for part in &dep.component {
            // A span index reaches another holder, even with a constant index.
            if matches!(part, Part::Index(_))
                && !matches!(
                    ty.normalize(self.program, self.generics),
                    Type::Array { .. }
                )
            {
                return false;
            }
            ty = self.step_type(&ty, part);
        }
        loans::single_exclusive_descriptor(self.program, self.generics, &ty)
    }

    #[allow(clippy::too_many_arguments)]
    fn conflict(
        &self,
        node: Node,
        state: &State,
        actual: &Footprint,
        site: Span,
        exclusive: bool,
        authority: &BTreeSet<LoanId>,
        via: Via<'_>,
    ) -> Result<()> {
        if let Some((_, exit)) = state
            .protected
            .iter()
            .find(|(place, _)| overlaps(self.program, actual, place))
        {
            let mut error = Diagnostic::invalid(
                "V1002",
                "cleanup cannot access a protected traversal exit place",
            )
            .at(site);
            error.related.push((*exit, "value transferred here".into()));
            return Err(error);
        }
        // Provenance dependencies reach their backing cells: a descriptor
        // live at this node makes the backing slot's stored dependencies
        // visible here too. Copied scalars carry only CallAccess loans, so
        // following Provenance roles does not poison values copied out
        // while their backing was alive.
        // Exclusive authority propagates only through exclusive loans from
        // directly live slots: a dead container reached solely via a shared
        // dependency still pins its transitive backing against mutation, but
        // cannot resurrect exclusive write conflicts on reads.
        let mut slots: BTreeMap<_, _> = self.live[node]
            .iter()
            .map(|(&slot, demand)| (slot, (true, demand)))
            .collect();
        loop {
            let mut updates = Vec::new();
            for (&slot, &(exclusive_reach, demand)) in &slots {
                for dep in state.values.get(&slot).into_iter().flatten() {
                    if dep.role == DependencyRole::Provenance
                        && demand.includes(self.program, dep)
                        && let Some(loan) = &dep.loan
                    {
                        let backing = Slot::Local(loan.backing.root);
                        let child_exclusive = exclusive_reach && loan.exclusive;
                        if state.values.contains_key(&backing)
                            && slots.get(&backing).is_none_or(|&(prev, needed)| {
                                !matches!(needed, Demand::Whole) || child_exclusive && !prev
                            })
                        {
                            updates.push((backing, child_exclusive));
                        }
                    }
                }
            }
            if updates.is_empty() {
                break;
            }
            for (slot, child_exclusive) in updates {
                // An indirect reader can reach more than the fields used directly.
                let entry = slots.entry(slot).or_insert((false, &Demand::Whole));
                entry.0 |= child_exclusive;
                entry.1 = &Demand::Whole;
            }
        }
        let live = slots.iter().flat_map(|(slot, &(exclusive_reach, demand))| {
            state
                .values
                .get(slot)
                .into_iter()
                .flatten()
                .filter(move |dep| demand.includes(self.program, dep))
                .filter_map(move |dep| {
                    dep.loan
                        .as_ref()
                        .map(|loan| (loan, exclusive_reach, Some((slot, dep))))
                })
        });
        for job in &state.gpu {
            if (exclusive || job.loan.exclusive)
                && overlaps(self.program, actual, &job.loan.backing)
            {
                let (file, start, end) = job.loan.span;
                let mut error = Diagnostic::invalid(
                    "V1004",
                    "access conflicts with a GPU loan protected through completion",
                )
                .at(site);
                error.related.push((
                    Span { file, start, end },
                    "GPU backing borrowed here".into(),
                ));
                return Err(error);
            }
        }
        for (active, exclusive_reach, holder) in
            live.chain(state.tasks.iter().map(|task| (&task.loan, true, None)))
        {
            if (exclusive || (active.exclusive && exclusive_reach))
                && !authority.contains(&active.id)
                && !split_siblings(authority, active)
                && overlaps(self.program, actual, &active.backing)
            {
                // A merge retains all possible backing against outsiders.
                // Suppress only the competing fact in the selected carrier,
                // never its loan ID in another holder or a registered job.
                if active.exclusive
                    && !active.lifetime_only
                    && let Some((slot, dep)) = holder
                    && self.same_descriptor(via, *slot, dep)
                    && state.values[slot].iter().any(|peer| {
                        peer.role == DependencyRole::Provenance
                            && peer.component == dep.component
                            && peer.loan.as_ref().is_some_and(|loan| {
                                loan.exclusive
                                    && !loan.lifetime_only
                                    && authority.contains(&loan.id)
                            })
                    })
                {
                    continue;
                }
                // Prefer a concrete keeping use over an implicit destructor
                // when both hold the same incoming loan.
                let holder = holder.and_then(|(slot, dep)| {
                    if self.keeping_use(node, *slot, dep).is_some() {
                        return Some((slot, dep));
                    }
                    slots
                        .keys()
                        .find_map(|other| {
                            if !matches!(other, Slot::Local(_)) {
                                return None;
                            }
                            let fact = state.values.get(other)?.iter().find(|d| {
                                d.loan.as_ref().is_some_and(|l| {
                                    l.id == active.id && l.backing == active.backing
                                })
                            })?;
                            self.keeping_use(node, *other, fact).map(|_| (other, fact))
                        })
                        .or(Some((slot, dep)))
                });
                let message = regions::conflict_message(self.program, actual, &active.backing);
                let mut error = Diagnostic::invalid("V1004", message).at(site);
                let (file, start, end) = active.span;
                // A slot reached only through another view is not itself live.
                let mut keeping_use = None;
                let label = if let Some((slot @ Slot::Local(id), dep)) = holder
                    && self.live[node].contains_key(slot)
                    && *id != active.backing.root
                    && let name = self.locals[id.0].name.as_str()
                    && !name.starts_with('$')
                    && name != "_"
                {
                    if let Some(span) = self.keeping_use(node, *slot, dep)
                        && span != site
                        && span_key(span) != active.span
                    {
                        keeping_use =
                            Some((span, format!("this use of '{name}' keeps the loan live")));
                    }
                    format!("conflicting loan acquired here and still held by '{name}'")
                } else {
                    "conflicting loan acquired here".into()
                };
                let acquisition = Span { file, start, end };
                // Across a retry the acquisition and the conflicting access
                // may be the same site. Show the intervening save instead.
                let acquisition = if acquisition == site {
                    active.forwarded.unwrap_or(acquisition)
                } else {
                    acquisition
                };
                error.related.push((acquisition, label));
                error.related.extend(keeping_use);
                return Err(error);
            }
        }
        Ok(())
    }
}

/// Where this access got its authority, distinct from the backing it targets.
#[derive(Clone, Copy)]
enum Via<'a> {
    Direct,
    /// A component of a loaded or moved value.
    Value(&'a Footprint, &'a [Part]),
    /// The descriptor before a typed index or column projection.
    Deref(&'a Footprint, &'a [usize]),
    /// Indexing a non-place span expression.
    Span(Slot),
}

// A checked split establishes disjointness even when neither child
// has a known absolute offset. Reborrows retain the split in their chain.
fn split_siblings(authority: &BTreeSet<LoanId>, active: &Loan) -> bool {
    authority.iter().any(|id| {
        let LoanId::Split(site, side) = *id else {
            return false;
        };
        // A join or a repeated call site can carry more than one child.
        // Only two unambiguous, distinct authorities prove disjointness.
        let same_site = |loan: &LoanId| matches!(*loan, LoanId::Split(s, _) if s == site);
        if authority
            .iter()
            .any(|candidate| candidate != id && same_site(candidate))
        {
            return false;
        }
        let mut active_sides = std::iter::once(&active.id)
            .chain(&active.parents)
            .filter_map(|candidate| match *candidate {
                LoanId::Split(s, i) if s == site => Some(i),
                _ => None,
            });
        active_sides
            .next()
            .is_some_and(|other| other != side && active_sides.all(|i| i == other))
    })
}

impl Event {
    pub(super) fn definition(&self) -> Option<Slot> {
        match self {
            Self::Value { out, .. }
            | Self::Access { out, .. }
            | Self::AccessSet { out, .. }
            | Self::Split { out, .. }
            | Self::VisitResult { out, .. }
            | Self::CallResult { out, .. }
            | Self::Environment { out, .. }
            | Self::JoinTask { out, .. }
            | Self::GpuAdmit { out, .. }
            | Self::GpuWait { out, .. }
            | Self::Spawn(scope::Spawn { out, .. }) => Some(*out),
            Self::Assign {
                replaced: Some(out),
                ..
            } => Some(*out),
            Self::Assign {
                place,
                alias: false,
                ..
            } if place.path.is_empty() => Some(Slot::Local(place.root)),
            Self::EndLocal(id) | Self::EndProjection(id) => Some(Slot::Local(*id)),
            Self::BindAlias { local, .. } | Self::BindProjection { local, .. } => {
                Some(Slot::Local(*local))
            }
            _ => None,
        }
    }

    fn add_uses<'a>(&'a self, live: &mut Live<'a>) {
        let whole = match self {
            Self::Value { inputs, .. } => inputs.iter().map(|(_, source, _)| *source).collect(),
            Self::Environment { captures, .. } => {
                captures.iter().map(|(slot, _, _)| *slot).collect()
            }
            Self::Spawn(spawn) => spawn.uses(),
            Self::JoinTask { handle, .. } | Self::GpuWait { handle, .. } => vec![*handle],
            Self::GpuAdmit { inputs, .. } => inputs.clone(),
            Self::ProtectExit { place, .. } => vec![Slot::Local(place.root)],
            Self::Access { access, .. } => return access.add_demand(live),
            Self::AccessSet { accesses, .. } => {
                for access in accesses {
                    access.add_demand(live);
                }
                return;
            }
            Self::Assign {
                place,
                value,
                requires_live,
                alias,
                ..
            } => {
                let mut uses = vec![*value];
                if *requires_live || *alias || !place.path.is_empty() {
                    uses.push(Slot::Local(place.root));
                }
                uses
            }
            Self::Exit { payload, .. } => payload.iter().copied().collect(),
            Self::Use(slots) => slots.clone(),
            Self::Require {
                argument, allowed, ..
            } => std::iter::once(*argument)
                .chain(allowed.iter().map(|t| t.slot))
                .collect(),
            Self::BindAlias { source, .. } => vec![*source],
            Self::BindProjection { receiver, map, .. } => std::iter::once(*receiver)
                .chain(map.iter().map(|(place, _)| Slot::Local(place.root)))
                .collect(),
            Self::Refine { source, place, .. } => std::iter::once(*source)
                .chain(place.iter().map(|p| Slot::Local(p.root)))
                .collect(),
            Self::VisitResult { sources, .. } | Self::CallResult { sources, .. } => {
                sources.iter().map(|t| t.slot).collect()
            }
            Self::Split { source, .. } | Self::ReadIndex { source, .. } => vec![*source],
            Self::RebindElements { argument, .. } => vec![Slot::Expr(*argument)],
            Self::MutateArg {
                place,
                argument,
                incoming,
                ..
            } => place
                .iter()
                .map(|place| Slot::Local(place.root))
                .chain(std::iter::once(*argument))
                .chain(incoming.iter().map(|t| t.slot))
                .collect(),
            _ => vec![],
        };
        live.extend(whole.into_iter().map(|slot| (slot, Demand::Whole)));
    }
}

type WindowParts = Option<(ExprId, Option<i128>, Option<i128>)>;

fn split_window(path: &[Part]) -> (Path, WindowParts, Path) {
    let mut start = path.len();
    while start > 0 && matches!(path[start - 1], Part::Referent) {
        start -= 1;
    }
    if start > 0
        && let Part::SpanWindow {
            operation,
            start: win_start,
            len,
        } = path[start - 1]
    {
        return (
            path[..start - 1].to_vec(),
            Some((operation, win_start, len)),
            path[start..].to_vec(),
        );
    }
    (path.to_vec(), None, Vec::new())
}

fn normalize_selector(path: &[Part]) -> Path {
    path.iter()
        .filter_map(|part| match part {
            Part::Index(_) => Some(Part::Index(None)),
            Part::SpanWindow { .. } | Part::Referent => None,
            other => Some(*other),
        })
        .collect()
}

impl Access {
    fn add_demand<'a>(&'a self, live: &mut Live<'a>) {
        let slot = Slot::Local(self.place.root);
        let path = self.place.path.as_slice();
        // Calls and captures use the same checked footprint. Any whole,
        // indirect or writable access dominates the other reads in the set.
        let fields = match path.split_last() {
            Some((Part::Region(_), base)) => base,
            _ => path,
        };
        if matches!(self.acquisition, Acquisition::Read | Acquisition::Copy)
            && !path.is_empty()
            && fields.iter().all(|p| matches!(p, Part::Field(_)))
        {
            if let Demand::Fields(paths) = live
                .entry(slot)
                .or_insert_with(|| Demand::Fields(BTreeSet::new()))
            {
                paths.insert(path);
            }
        } else {
            live.insert(slot, Demand::Whole);
        }
    }
}

// Absent slots are dead. A whole use dominates field reads on any successor.
// Borrow paths from the checked graph; loops only union existing projections.
pub(super) type Live<'a> = BTreeMap<Slot, Demand<'a>>;

#[derive(Clone, PartialEq, Eq)]
pub(super) enum Demand<'a> {
    Whole,
    Fields(BTreeSet<&'a [Part]>),
}

impl Demand<'_> {
    fn merge(&mut self, other: &Self) {
        match (self, other) {
            (Self::Fields(paths), Self::Fields(more)) => paths.extend(more),
            (target, Self::Whole) => *target = Self::Whole,
            _ => {}
        }
    }

    fn includes(&self, program: &CheckedProgram, dep: &Dependency) -> bool {
        let Self::Fields(paths) = self else {
            return true;
        };
        // Narrow stored fields, not authority or tokens. An indirect store
        // can name a referent outside the descriptor's own region footprint.
        dep.role != DependencyRole::Provenance
            || dep.component.contains(&Part::Referent)
            || paths
                .iter()
                .any(|path| paths_overlap(program, path, &dep.component))
    }
}

pub(super) fn liveness(graph: &[Instruction]) -> Vec<Live<'_>> {
    let mut predecessors = vec![Vec::new(); graph.len()];
    for (index, instruction) in graph.iter().enumerate() {
        for &successor in &instruction.next {
            predecessors[successor].push(index);
        }
    }
    let mut live = vec![Live::new(); graph.len()];
    let mut pending: VecDeque<_> = (0..graph.len()).rev().collect();
    let mut queued = vec![true; graph.len()];
    while let Some(node) = pending.pop_front() {
        queued[node] = false;
        let instruction = &graph[node];
        let mut incoming = match instruction.next.as_slice() {
            [] => Live::new(),
            [only] => live[*only].clone(),
            [first, rest @ ..] => {
                let mut map = live[*first].clone();
                for &next in rest {
                    for (&slot, demand) in &live[next] {
                        map.entry(slot)
                            .and_modify(|d| d.merge(demand))
                            .or_insert_with(|| demand.clone());
                    }
                }
                map
            }
        };
        if let Some(definition) = instruction.event.definition() {
            incoming.remove(&definition);
        }
        instruction.event.add_uses(&mut incoming);
        if incoming != live[node] {
            live[node] = incoming;
            for &predecessor in &predecessors[node] {
                if !std::mem::replace(&mut queued[predecessor], true) {
                    pending.push_back(predecessor);
                }
            }
        }
    }
    live
}

impl State {
    fn merge(&mut self, other: Self) -> bool {
        let mut changed = scope::merge_values(&mut self.values, other.values);
        let len = self.receivers.len();
        self.receivers
            .retain(|slot, root| other.receivers.get(slot) == Some(root));
        changed |= self.receivers.len() != len;
        let len = self.tasks.len();
        self.tasks.extend(other.tasks);
        changed |= self.tasks.len() != len;
        let len = self.gpu.len();
        self.gpu.extend(other.gpu);
        changed |= self.gpu.len() != len;
        for (place, site) in other.protected {
            if let std::collections::btree_map::Entry::Vacant(entry) = self.protected.entry(place) {
                entry.insert(site);
                changed = true;
            }
        }
        for (place, site) in other.moved {
            if let std::collections::btree_map::Entry::Vacant(entry) = self.moved.entry(place) {
                entry.insert(site);
                changed = true;
            }
        }
        changed
    }
}
