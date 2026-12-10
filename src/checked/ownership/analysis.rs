use super::*;
use std::collections::VecDeque;

impl Analyzer<'_> {
    fn parameter(&self, local: LocalId) -> Option<(usize, &CheckedParam)> {
        self.params
            .iter()
            .enumerate()
            .find(|(_, p)| p.local == local)
    }

    fn allowed_for_param(&self, dep: &Dependency, index: usize, descriptor: bool) -> bool {
        match dep.origin {
            BackingOrigin::Known(Origin::Static) => true,
            BackingOrigin::Known(Origin::Param(source)) if source == index => dep
                .loan
                .as_ref()
                .is_none_or(|loan| loan.backing.path.contains(&Part::Referent)),
            BackingOrigin::Known(Origin::Param(source)) if descriptor => {
                self.params[index].writeback_from.contains(&source)
            }
            _ => false,
        }
    }

    pub(super) fn solve(&self, entry: Node, initial: State) -> Result<Vec<Option<State>>> {
        let mut states = vec![None; self.graph.len()];
        states[entry] = Some(initial);
        let mut pending = VecDeque::from([entry]);
        let mut queued = vec![false; self.graph.len()];
        while let Some(node) = pending.pop_front() {
            queued[node] = false;
            let mut state = states[node].clone().unwrap();
            self.apply(node, &mut state, false)?;
            for &next in &self.graph[node].next {
                let mut incoming = state.clone();
                // A live view reaches its backing cell: retain backing slots
                // transitively so later reads and invalidation checks still
                // see provenance written through another alias.
                let mut retained = self.live[next].clone();
                loop {
                    let mut added = Vec::new();
                    for slot in &retained {
                        for dep in incoming.values.get(slot).into_iter().flatten() {
                            if let Some(loan) = &dep.loan {
                                let backing = Slot::Local(loan.backing.root);
                                if incoming.values.contains_key(&backing)
                                    && !retained.contains(&backing)
                                {
                                    added.push(backing);
                                }
                            }
                        }
                    }
                    if added.is_empty() {
                        break;
                    }
                    retained.extend(added);
                }
                incoming.values.retain(|slot, _| retained.contains(slot));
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
                self.apply(node, &mut state.clone(), true)?;
            }
        }
        Ok(states)
    }

    pub(super) fn apply(&self, node: Node, state: &mut State, validate: bool) -> Result<()> {
        self.apply_event(node, state, validate, &self.graph[node].event)
    }

    pub(super) fn apply_event(
        &self,
        node: Node,
        state: &mut State,
        validate: bool,
        event: &Event,
    ) -> Result<()> {
        match event {
            Event::Nop | Event::ComptimeBackEdge { .. } | Event::Use(_) => {}
            Event::Value { out, inputs, fixed } => {
                let mut values = fixed.clone();
                for (into, source, from) in inputs {
                    for mut value in projected(state.values.get(source), from) {
                        value.component.splice(..0, into.iter().copied());
                        values.insert(value);
                    }
                }
                if validate
                    && let Slot::Local(id) = out
                    && values
                        .iter()
                        .any(|dep| matches!(dep.origin, BackingOrigin::Temporary(..)))
                {
                    return Err(Diagnostic::invalid(
                        "V1005",
                        "view of temporary storage cannot be stored in a local",
                    )
                    .at(self.locals[id.0].span));
                }
                state.values.insert(*out, values);
                if let Slot::Local(id) = out {
                    state.moved.retain(|place, _| place.root != *id);
                }
            }
            Event::Environment {
                out,
                captures,
                task,
            } => {
                let mut values = Dependencies::new();
                for (slot, formation, span) in captures {
                    let deps = state.values.get(slot).into_iter().flatten();
                    if *task || matches!(formation, Acquisition::Read | Acquisition::Mut) {
                        values.extend(deps.cloned());
                    } else if validate
                        && deps
                            .clone()
                            .any(|dep| dep.origin != BackingOrigin::Known(Origin::Static))
                    {
                        return Err(Diagnostic::invalid(
                            "V1005",
                            "owning capture requires program-long view backing",
                        )
                        .at(*span));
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
            } => gpu::admit(state, *out, *scope, inputs, *span, validate)?,
            Event::DrainGpu(scope, span) => {
                if validate
                    && self.live[node]
                        .iter()
                        .flat_map(|slot| state.values.get(slot).into_iter().flatten())
                        .any(|dep| dep.origin == BackingOrigin::GpuScope(*scope))
                {
                    return Err(Diagnostic::invalid(
                        "V1005",
                        "GPU completion cannot outlive its lexical admission scope",
                    )
                    .at(*span));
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
            Event::BindProjection { local, receiver } => {
                let values = state
                    .values
                    .get(receiver)
                    .into_iter()
                    .flatten()
                    .cloned()
                    .map(|mut dep| {
                        // Use the exported footprint, not the private field path.
                        dep.origin = BackingOrigin::Projection(*local);
                        dep.role = DependencyRole::Alias;
                        dep
                    })
                    .collect();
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
                    for slot in &self.live[node] {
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
            Event::AccessSet { out, accesses } => {
                self.apply_access_set(node, state, validate, *out, accesses)?;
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
                    match &resolved_load {
                        Some((loaded, _)) if !loaded.is_empty() => {
                            let mut values = loaded.clone();
                            values.extend(
                                regions::projected_access(self.program, prior, &place.path)
                                    .into_iter()
                                    .filter(|dep| dep.role.is_token()),
                            );
                            values
                        }
                        _ => regions::projected_access(self.program, prior, &place.path),
                    }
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
                if let Some((_, targets)) = &resolved_load {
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
                        && let Some((_, param)) = self.parameter(place.root)
                        && param.intent != ParamIntent::Take
                    {
                        return Err(Diagnostic::invalid(
                            "V1002",
                            "cannot move out of a borrowed parameter",
                        )
                        .at(*span));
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
                        self.conflict(node, state, &backing, *span, exclusive, &authority)?;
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
                    )?;
                    for (actual, authority) in &dereference {
                        self.conflict(node, state, actual, *span, exclusive || moving, authority)?;
                    }
                    if moving {
                        for dep in &values {
                            if let Some(loan) = &dep.loan
                                && !loan.lifetime_only
                                && !dep.component.contains(&Part::TaskResult)
                            {
                                let mut authority = loan.parents.clone();
                                authority.insert(loan.id);
                                self.conflict(node, state, &loan.backing, *span, true, &authority)?;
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
                            {
                                parent.parents.insert(parent.id);
                                parent.id = id;
                                parent.span = span_key(*span);
                                parent.exclusive = exclusive && !*shared_backing;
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
                            origin: BackingOrigin::Known(self.backing_origin(place.root)),
                            loan: Some(Loan {
                                id,
                                backing: place.clone(),
                                exclusive,
                                lifetime_only: *lifetime_only,
                                span: span_key(*span),
                                parents: BTreeSet::new(),
                            }),
                            component: Vec::new(),
                            role,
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
                                origin,
                                loan: Some(Loan {
                                    id,
                                    backing,
                                    exclusive,
                                    lifetime_only: *lifetime_only,
                                    span: span_key(*span),
                                    parents,
                                }),
                                component: Vec::new(),
                                role,
                            });
                        }
                    }
                    for (actual, parents) in dereference {
                        values.insert(Dependency {
                            origin: BackingOrigin::Known(self.backing_origin(actual.root)),
                            loan: Some(Loan {
                                id,
                                backing: actual,
                                exclusive,
                                lifetime_only: *lifetime_only,
                                span: span_key(*span),
                                parents,
                            }),
                            component: Vec::new(),
                            role: DependencyRole::CallAccess,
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
                span,
                requires_live,
                alias,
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
                if let Some((_, all)) = &resolved {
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
                    self.conflict(node, state, place, *span, true, &BTreeSet::new())?;
                    for (actual, authority) in &dereference {
                        self.conflict(node, state, actual, *span, true, authority)?;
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
                                self.conflict(node, state, &backing, *span, true, &authority)?;
                            }
                        }
                    }
                }
                let incoming = state.values.get(value).cloned().unwrap_or_default();
                if validate
                    && incoming
                        .iter()
                        .any(|dep| matches!(dep.origin, BackingOrigin::Temporary(..)))
                {
                    return Err(Diagnostic::invalid(
                        "V1005",
                        "view of temporary storage cannot be assigned to a place",
                    )
                    .at(*span));
                }

                let direct = deref_projections.is_empty();
                let destinations: Vec<Footprint> = if direct {
                    vec![place.clone()]
                } else if let Some((finals, _)) = &resolved {
                    finals.iter().map(|(fp, _)| fp.clone()).collect()
                } else {
                    let first = deref_projections[0];
                    legacy
                        .iter()
                        .map(|(fp, _)| {
                            let mut dest = fp.clone();
                            dest.path.push(Part::Index(None));
                            dest.path.extend_from_slice(&place.path[first + 1..]);
                            dest
                        })
                        .collect()
                };
                let mut canonicals: Vec<Footprint> = destinations
                    .iter()
                    .map(|dest| self.canonical_footprint(dest))
                    .collect();
                canonicals.sort();
                canonicals.dedup();
                let exact = canonicals.len() == 1 && Self::is_exact_path(&canonicals[0].path);
                if validate {
                    for canonical in &canonicals {
                        if let Some((index, param)) = self.parameter(canonical.root) {
                            let violation = incoming.iter().any(|dep| {
                                if direct {
                                    param.intent == ParamIntent::Mut
                                        && !self.allowed_for_param(dep, index, true)
                                } else {
                                    !self.allowed_for_param(dep, index, false)
                                }
                            });
                            if violation {
                                let message = if direct {
                                    "assignment would publish an undeclared or self-referential view dependency through a mut parameter"
                                } else {
                                    "assignment through a span would publish an undeclared view dependency"
                                };
                                return Err(Diagnostic::invalid("V1005", message).at(*span));
                            }
                        }
                    }
                }
                for canonical in &canonicals {
                    // A symbolic parameter referent has no caller cell facts
                    // in this body; its writeback is accounted at the call
                    // site. Known local cells receive the store.
                    if !direct && self.parameter(canonical.root).is_some() {
                        continue;
                    }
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
                    )?;
                }
                state.values.remove(&Slot::Local(*id));
                state.moved.retain(|place, _| place.root != *id);
            }
            Event::Exit { payload, span } if validate => {
                if let Some(payload) = payload {
                    for dep in state.values.get(payload).into_iter().flatten() {
                        if dep.role.is_token() {
                            continue;
                        }
                        let cause = match dep.origin {
                            BackingOrigin::Projection(local) => {
                                return Err(self.projection_escape(*span, local));
                            }
                            BackingOrigin::GpuScope(_) => {
                                return Err(Diagnostic::invalid(
                                    "V1005",
                                    "GPU completion cannot escape its lexical admission scope",
                                )
                                .at(*span));
                            }
                            BackingOrigin::Known(Origin::Static) => continue,
                            BackingOrigin::Known(Origin::Param(index))
                                if self.from.contains(&index) =>
                            {
                                continue;
                            }
                            BackingOrigin::Known(Origin::Param(index)) => Some((
                                self.params[index].span,
                                "parameter is absent from the return dependency",
                            )),
                            BackingOrigin::Known(Origin::Local(id)) => Some((
                                self.locals[id.0].span,
                                "local backing storage is declared here",
                            )),
                            BackingOrigin::Temporary(file, start, end) => Some((
                                Span { file, start, end },
                                "temporary backing storage is acquired here",
                            )),
                        };
                        let mut error = Diagnostic::invalid(
                            "V1005",
                            "returned view would escape its permitted backing storage",
                        )
                        .at(*span);
                        if let Some((span, label)) = cause {
                            error.related.push((span, label.into()));
                        }
                        return Err(error);
                    }
                }
                for p in self.params.iter().filter(|p| p.intent == ParamIntent::Mut) {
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
            Event::ReadIndex { source, span, part } => {
                // A non-place element load materializes the landed cell's
                // current facts into the descriptor slot (prefixed by the
                // index part, which the following projection strips), so
                // later projections see the stored value, not the snapshot.
                let loaded = self.load_through(state, state.values.get(source), &[*part], &[0]);
                if validate {
                    for (place, authority) in
                        dereferenced(state.values.get(source), &[Part::Index(None)], [0])
                    {
                        self.conflict(node, state, &place, *span, false, &authority)?;
                    }
                    if let Some((_, targets)) = &loaded {
                        for (place, authority) in targets {
                            self.conflict(node, state, place, *span, false, authority)?;
                        }
                    }
                }
                if let Some((values, _)) = loaded
                    && !values.is_empty()
                    && let Some(slot) = state.values.get_mut(source)
                {
                    slot.retain(|dep| dep.role != DependencyRole::Provenance);
                    for mut dep in values {
                        dep.component.splice(..0, [*part]);
                        slot.insert(dep);
                    }
                }
            }
            Event::Exit { .. } => {}
            Event::CallResult {
                out,
                sources,
                carriers,
            } => {
                let mut deps = Dependencies::new();
                for (source, from) in sources {
                    // An element result (`get`, or a `from` result that is
                    // the descriptor's element) loads the current stored
                    // facts through the descriptor target instead of the
                    // formation-time snapshot.
                    let mut values = projected(state.values.get(source), from);
                    if from.as_slice() == [Part::Index(None)]
                        && state.values.get(source).into_iter().flatten().any(|dep| {
                            dep.role == DependencyRole::Provenance && dep.component.is_empty()
                        })
                        && let Some((loaded, _)) = self.load_through(
                            state,
                            state.values.get(source),
                            &[Part::Index(None)],
                            &[0],
                        )
                        && !loaded.is_empty()
                    {
                        values = loaded;
                    }
                    for value in values {
                        if value.role != DependencyRole::Provenance {
                            continue;
                        }
                        for path in carriers {
                            let mut dependency = value.clone();
                            dependency.component.clone_from(path);
                            deps.insert(dependency);
                        }
                    }
                }
                state.values.insert(*out, deps);
            }
            Event::Split { out, source, id } => {
                let mut values = Dependencies::new();
                for side in [false, true] {
                    for mut dep in state.values.get(source).into_iter().flatten().cloned() {
                        if dep.role != DependencyRole::Provenance {
                            continue;
                        }
                        dep.component.insert(0, Part::Field(usize::from(side)));
                        if let Some(loan) = &mut dep.loan
                            && !loan
                                .backing
                                .path
                                .iter()
                                .any(|part| matches!(part, Part::Split { operation, .. } if operation == id))
                        {
                            loan.parents.insert(loan.id);
                            loan.id = LoanId::Split(*id, side);
                            loan.backing.path.push(Part::Split { operation: *id, right: side });
                        }
                        values.insert(dep);
                    }
                }
                state.values.insert(*out, values);
            }
            Event::MutateArg {
                place,
                deref_projections,
                carriers,
                sources,
                incoming,
                span,
            } => {
                let published: Dependencies = incoming
                    .iter()
                    .flat_map(|source| state.values.get(source).into_iter().flatten())
                    .filter(|dep| dep.role == DependencyRole::Provenance)
                    .cloned()
                    .collect();
                if !published.is_empty() {
                    if validate
                        && published
                            .iter()
                            .any(|dep| matches!(dep.origin, BackingOrigin::Temporary(..)))
                    {
                        return Err(Diagnostic::invalid(
                            "V1005",
                            "writeback would retain a view of temporary storage",
                        )
                        .at(*span));
                    }
                    let backing = dereferenced(
                        state.values.get(&Slot::Local(place.root)),
                        &place.path,
                        deref_projections.iter().copied(),
                    );
                    let direct = deref_projections.is_empty();
                    // May-writeback: destinations keep the full typed suffix
                    // after the dereference, but union weakly (no kill).
                    let destinations = if direct {
                        vec![place.clone()]
                    } else if let Some((finals, _)) = self.resolve_deref(
                        state,
                        state.values.get(&Slot::Local(place.root)),
                        &place.path,
                        deref_projections,
                    ) {
                        finals.into_iter().map(|(fp, _)| fp).collect()
                    } else {
                        let first = deref_projections[0];
                        backing
                            .into_iter()
                            .map(|(mut backing, _)| {
                                backing.path.push(Part::Index(None));
                                backing.path.extend_from_slice(&place.path[first + 1..]);
                                backing
                            })
                            .collect()
                    };
                    for destination in destinations {
                        let destination = self.canonical_footprint(&destination);
                        if validate
                            && let Some((index, _)) = self.parameter(destination.root)
                            && published
                                .iter()
                                .any(|dep| !self.allowed_for_param(dep, index, direct))
                        {
                            return Err(Diagnostic::invalid("V1005", "call would publish an undeclared or self-referential writeback dependency").at(*span));
                        }
                        let target = state
                            .values
                            .entry(Slot::Local(destination.root))
                            .or_default();
                        for carrier in carriers {
                            for dep in &published {
                                let mut dep = dep.clone();
                                dep.component.clone_from(&destination.path);
                                dep.component.extend_from_slice(carrier);
                                target.insert(dep);
                            }
                        }
                    }
                }
                let slot = Slot::Local(place.root);
                if let Some(values) = state.values.get_mut(&slot) {
                    scope::invalidate_admissions(self.program, values, &place.path);
                }
                let existing: Vec<Dependency> = state
                    .values
                    .get(&slot)
                    .into_iter()
                    .flatten()
                    .filter(|dep| {
                        dep.role == DependencyRole::Provenance
                            && regions::writeback_source(
                                self.program,
                                place,
                                sources,
                                &dep.component,
                            )
                    })
                    .cloned()
                    .collect();
                if !existing.is_empty() {
                    let target = state.values.entry(slot).or_default();
                    for dep in &existing {
                        for carrier in carriers {
                            let mut aliased = dep.clone();
                            aliased.component = place.path.clone();
                            aliased.component.extend(carrier.iter().copied());
                            target.insert(aliased);
                        }
                    }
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
    fn step_type(&self, ty: &Type, part: &Part) -> Type {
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
            (Part::Variant(VariantId::Some), Type::Option(elem)) => (**elem).clone(),
            (Part::Variant(VariantId::Ok), Type::Result { ok, .. }) => (**ok).clone(),
            (Part::Variant(VariantId::Err), Type::Result { err, .. }) => (**err).clone(),
            (Part::Variant(VariantId::Enum(id, variant)), Type::Enum(_, args)) => {
                self.program.enums[id.0]
                    .variants
                    .get(*variant)
                    .and_then(|v| match &v.payload {
                        VariantPayload::Tuple(types) => types.first().cloned(),
                        VariantPayload::Record(fields) => fields.first().map(|f| f.ty.clone()),
                        VariantPayload::Unit => None,
                    })
                    .map(|t| t.substitute_and_normalize(self.program, self.generics, args))
                    .unwrap_or(Type::Void)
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
                    if matches!(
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
                _ => return false,
            }
            ty = self.step_type(&normalized, want);
        }
        true
    }

    /// Resolve descriptor dereferences in `path` left to right against the
    /// current store: at each level the descriptor value loaded at that
    /// prefix supplies the next referent targets. Returns the final
    /// destination footprints (referent plus the remaining suffix), every
    /// intermediate referent footprint for conflict checks. `None` when no
    /// descriptor loan resolves (callers fall back to the descriptor snapshot).
    fn resolve_deref(
        &self,
        state: &State,
        root_deps: Option<&Dependencies>,
        path: &[Part],
        derefs: &[usize],
    ) -> Option<(ResolvedTargets, ResolvedTargets)> {
        if derefs.is_empty() {
            return None;
        }
        let mut descriptor_deps = projected(root_deps, &path[..derefs[0]]);
        let mut all: ResolvedTargets = Vec::new();
        let mut targets: ResolvedTargets = Vec::new();
        for (level, &d) in derefs.iter().enumerate() {
            targets.clear();
            for dep in &descriptor_deps {
                if dep.role != DependencyRole::Provenance {
                    continue;
                }
                let Some(loan) = &dep.loan else { continue };
                if loan.lifetime_only {
                    continue;
                }
                let mut authority = loan.parents.clone();
                authority.insert(loan.id);
                let mut footprint = loan.backing.clone();
                footprint.path.extend(column_parts(&path[d..=d]));
                targets.push((footprint, authority));
            }
            if targets.is_empty() {
                return None;
            }
            targets.sort_by(|a, b| a.0.cmp(&b.0));
            targets.dedup_by(|a, b| {
                if a.0 == b.0 {
                    // `dedup_by` may remove either argument; merge the
                    // authority union into both so the survivor keeps it.
                    let mut merged = std::mem::take(&mut a.1);
                    merged.append(&mut b.1);
                    a.1 = merged.clone();
                    b.1 = merged;
                    true
                } else {
                    false
                }
            });
            all.extend(targets.iter().cloned());
            if level + 1 < derefs.len() {
                let next = derefs[level + 1];
                let mut loaded = Dependencies::new();
                for (footprint, _) in &targets {
                    let mut suffix = footprint.path.clone();
                    suffix.extend_from_slice(&path[d..next]);
                    loaded.extend(projected(
                        state.values.get(&Slot::Local(footprint.root)),
                        &suffix,
                    ));
                }
                descriptor_deps = loaded;
            }
        }
        let last = *derefs.last().unwrap();
        let finals = targets
            .iter()
            .map(|(footprint, authority)| {
                let mut footprint = footprint.clone();
                footprint.path.extend_from_slice(&path[last..]);
                (footprint, authority.clone())
            })
            .collect::<Vec<_>>();
        all.extend(finals.iter().cloned());
        Some((finals, all))
    }

    /// Load the value at `path` by walking descriptor targets to their
    /// current stored cells and projecting the landed components. Returns
    /// the loaded facts (possibly empty for a known empty cell) and every
    /// resolved footprint for conflict checks.
    fn load_through(
        &self,
        state: &State,
        root_deps: Option<&Dependencies>,
        path: &[Part],
        derefs: &[usize],
    ) -> Option<(Dependencies, ResolvedTargets)> {
        let (finals, all) = self.resolve_deref(state, root_deps, path, derefs)?;
        let mut loaded = Dependencies::new();
        for (footprint, _) in &finals {
            loaded.extend(projected(
                state.values.get(&Slot::Local(footprint.root)),
                &footprint.path,
            ));
        }
        Some((loaded, all))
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

    fn conflict(
        &self,
        node: Node,
        state: &State,
        actual: &Footprint,
        site: Span,
        exclusive: bool,
        authority: &BTreeSet<LoanId>,
    ) -> Result<()> {
        // Provenance dependencies reach their backing cells: a descriptor
        // live at this node makes the backing slot's stored dependencies
        // visible here too. Copied scalars carry only CallAccess loans, so
        // following Provenance roles does not poison values copied out
        // while their backing was alive.
        let mut slots: BTreeSet<Slot> = self.live[node].iter().copied().collect();
        loop {
            let mut added = Vec::new();
            for slot in &slots {
                for dep in state.values.get(slot).into_iter().flatten() {
                    if dep.role == DependencyRole::Provenance
                        && let Some(loan) = &dep.loan
                    {
                        let backing = Slot::Local(loan.backing.root);
                        if state.values.contains_key(&backing) && !slots.contains(&backing) {
                            added.push(backing);
                        }
                    }
                }
            }
            if added.is_empty() {
                break;
            }
            slots.extend(added);
        }
        let live = slots
            .iter()
            .filter_map(|slot| state.values.get(slot))
            .flatten()
            .filter_map(|dep| dep.loan.as_ref());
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
        for active in live.chain(state.tasks.iter().map(|task| &task.loan)) {
            if (exclusive || active.exclusive)
                && !authority.contains(&active.id)
                && overlaps(self.program, actual, &active.backing)
            {
                let message = regions::conflict_message(self.program, actual, &active.backing);
                let mut error = Diagnostic::invalid("V1004", message).at(site);
                let (file, start, end) = active.span;
                error.related.push((
                    Span { file, start, end },
                    "conflicting loan acquired here".into(),
                ));
                return Err(error);
            }
        }
        Ok(())
    }
}

impl Event {
    pub(super) fn definition(&self) -> Option<Slot> {
        match self {
            Self::Value { out, .. }
            | Self::Access { out, .. }
            | Self::AccessSet { out, .. }
            | Self::Split { out, .. }
            | Self::CallResult { out, .. }
            | Self::Environment { out, .. }
            | Self::JoinTask { out, .. }
            | Self::GpuAdmit { out, .. }
            | Self::GpuWait { out, .. }
            | Self::Spawn(scope::Spawn { out, .. }) => Some(*out),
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

    fn uses(&self) -> Vec<Slot> {
        match self {
            Self::Value { inputs, .. } => inputs.iter().map(|(_, source, _)| *source).collect(),
            Self::Environment { captures, .. } => {
                captures.iter().map(|(slot, _, _)| *slot).collect()
            }
            Self::Spawn(spawn) => spawn.uses(),
            Self::JoinTask { handle, .. } | Self::GpuWait { handle, .. } => vec![*handle],
            Self::GpuAdmit { inputs, .. } => inputs.clone(),
            Self::Access { access, .. } => vec![Slot::Local(access.place.root)],
            Self::AccessSet { accesses, .. } => vec![Slot::Local(accesses[0].place.root)],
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
            Self::BindAlias { source, .. } => vec![*source],
            Self::BindProjection { receiver, .. } => vec![*receiver],
            Self::Refine { source, place, .. } => std::iter::once(*source)
                .chain(place.iter().map(|p| Slot::Local(p.root)))
                .collect(),
            Self::CallResult { sources, .. } => sources.iter().map(|(source, _)| *source).collect(),
            Self::Split { source, .. } | Self::ReadIndex { source, .. } => vec![*source],
            Self::MutateArg {
                place, incoming, ..
            } => std::iter::once(Slot::Local(place.root))
                .chain(incoming.iter().copied())
                .collect(),
            _ => vec![],
        }
    }
}

pub(super) fn liveness(graph: &[Instruction]) -> Vec<BTreeSet<Slot>> {
    let mut predecessors = vec![Vec::new(); graph.len()];
    for (index, instruction) in graph.iter().enumerate() {
        for &successor in &instruction.next {
            predecessors[successor].push(index);
        }
    }
    let mut live = vec![BTreeSet::new(); graph.len()];
    let mut pending: VecDeque<_> = (0..graph.len()).rev().collect();
    let mut queued = vec![true; graph.len()];
    while let Some(node) = pending.pop_front() {
        queued[node] = false;
        let instruction = &graph[node];
        let mut incoming: BTreeSet<_> = instruction
            .next
            .iter()
            .flat_map(|next| live[*next].iter().copied())
            .collect();
        if let Some(definition) = instruction.event.definition() {
            incoming.remove(&definition);
        }
        incoming.extend(instruction.event.uses());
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
        let len = self.tasks.len();
        self.tasks.extend(other.tasks);
        changed |= self.tasks.len() != len;
        let len = self.gpu.len();
        self.gpu.extend(other.gpu);
        changed |= self.gpu.len() != len;
        for (place, site) in other.moved {
            if let std::collections::btree_map::Entry::Vacant(entry) = self.moved.entry(place) {
                entry.insert(site);
                changed = true;
            }
        }
        changed
    }
}
