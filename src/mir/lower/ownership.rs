use super::*;
use crate::checked::{Capture, CaptureAccess, LoanProjection as Part, PoolKind, ownership};
use crate::mir::{InstId, semantics::*};

use ownership::{Contracts, Operand, part};

fn refinement(facts: &Ownership, source: ValueId, tag: VariantId, matches: bool) -> Refinement {
    let place = facts
        .accesses
        .get(&source)
        .filter(|_| !facts.guarded.contains(&source))
        .and_then(|group| {
            let [a] = group.accesses.as_ref() else {
                return None;
            };
            (a.acquisition != Acquisition::Move && !a.path.contains(&Part::Index(None)))
                .then(|| (group.root, a.path.clone()))
        });
    Refinement {
        source,
        place,
        tag,
        matches,
    }
}

impl<E: MirTypeEnv, P: Phase> Builder<'_, '_, E, P> {
    pub(super) fn value_flow(&mut self, v: ValueId, k: &InstKind, span: Span) {
        let Some(facts) = &mut self.body.semantics.ownership else {
            return;
        };
        let mut flow = ValueFlow::default();
        match k {
            InstKind::Aggregate(kind, args) => {
                if let AggregateKind::Record(id) = kind {
                    flow.record = Some((
                        *id,
                        args.iter()
                            .enumerate()
                            .map(|(i, v)| (i, self.body.source.span(self.body.values[*v].origin)))
                            .collect(),
                    ));
                }
                for (i, &arg) in args.iter().enumerate() {
                    let path = match kind {
                        AggregateKind::Variant(tag) => vec![Part::Variant(*tag), Part::Field(i)],
                        AggregateKind::Array => vec![Part::Index(Some(i as i128))],
                        AggregateKind::Repeat(RepeatLen::Concrete(0)) => continue,
                        AggregateKind::Repeat(_) => vec![Part::Index(None)],
                        _ => vec![Part::Field(i)],
                    };
                    flow.inputs.push((path, arg, vec![]));
                }
            }
            InstKind::Project {
                base,
                projection: ValueProjection::Field(i) | ValueProjection::TupleIndex(i),
            } => flow.inputs.push((vec![], *base, vec![Part::Field(*i)])),
            InstKind::VariantField {
                value,
                variant,
                field,
            } => flow.inputs.push((
                vec![],
                *value,
                vec![Part::Variant(*variant), Part::Field(*field)],
            )),
            InstKind::LoadIndex { base, .. } => {
                let ty = self.env.checked_type(&self.body.places[*base].ty);
                facts.indices.insert(
                    v,
                    IndexRead {
                        base: *base,
                        borrow_storage: false,
                        source: None,
                        single_descriptor: ownership::single_exclusive_descriptor(
                            self.program,
                            &self.generics,
                            ty,
                        ),
                        part: Part::Index(None),
                        span,
                    },
                );
                return;
            }
            _ => return,
        }
        flow.structural_only = self.body.values[v].ty.as_value().is_some_and(|ty| {
            !self
                .env
                .checked_type(ty)
                .may_carry_view(self.program, &self.generics)
        });
        facts.flows.insert(v, flow);
    }

    pub(super) fn alias_source(&self, mut v: ValueId) -> (ValueId, Box<[Part]>) {
        let flows = &self.body.semantics.ownership.as_ref().unwrap().flows;
        let mut path = vec![];
        while let Some(flow) = flows.get(&v)
            && let [(dest, src, from)] = flow.inputs.as_slice()
            && dest.is_empty()
            && !from.is_empty()
        {
            path.splice(..0, from.iter().copied());
            v = *src;
        }
        (v, path.into())
    }

    pub(super) fn expression_flow(&mut self, expr: &CheckedExpr, v: ValueId) {
        let facts = self.body.semantics.ownership.as_mut().unwrap();
        match &expr.kind {
            Expr::Literal(_)
            | Expr::Const(_)
            | Expr::ConstParam(_)
            | Expr::ConstValue(_)
            | Expr::Call(
                CallTarget::Builtin(BuiltinOp::Raw(crate::checked::RawOp::FromStaticRawParts)),
                _,
            ) if expr.ty.may_carry_view(self.program, &self.generics) => {
                facts.flows.entry(v).or_default().static_origin = true
            }
            Expr::Project(base, p) if let Some(&src) = self.operands.get(&base.id) => {
                let path = part(self.program, p);
                if let Some(read) = facts.indices.get_mut(&v) {
                    read.source = Some(src);
                    read.part = path;
                }
                let flow = facts.flows.entry(v).or_default();
                flow.structural_only = !expr.ty.may_carry_view(self.program, &self.generics);
                flow.inputs = vec![(vec![], src, vec![path])];
            }
            Expr::Propagate {
                value,
                failure: None,
            } => {
                let tag = if matches!(value.ty, Type::Option(_)) {
                    VariantId::Some
                } else {
                    VariantId::Ok
                };
                let known = refinement(facts, self.operands[&value.id], tag, true);
                facts.flows.entry(v).or_default().refinement = Some(known);
            }
            Expr::Unary(_, operand) if expr.ty.may_carry_view(self.program, &self.generics) => {
                facts.flows.entry(v).or_default().inputs.push((
                    vec![],
                    self.operands[&operand.id],
                    vec![],
                ));
            }
            Expr::Binary(_, left, right)
                if expr.ty.may_carry_view(self.program, &self.generics) =>
            {
                facts.flows.entry(v).or_default().inputs = [left, right]
                    .map(|e| (vec![], self.operands[&e.id], vec![]))
                    .into();
            }
            Expr::Place(place) if let Some(read) = facts.indices.get_mut(&v) => {
                read.part = part(
                    self.program,
                    place.projections.last().expect("indexed place"),
                );
            }
            Expr::Spawn {
                registrar,
                task,
                direct,
            } => {
                let root = registrar.place().expect("checked registrar").root;
                let reg = self.local_map[&root];
                let local = self
                    .cleanup
                    .iter()
                    .any(|c| matches!(c,CleanupAction::Drain(l) if *l==reg));
                let Type::Closure(shape) = &task.ty else {
                    unreachable!()
                };
                let contracts = Contracts {
                    program: self.program,
                    generics: &self.generics,
                    locals: self.locals,
                };
                facts.spawns.insert(
                    v,
                    contracts.spawn(
                        root,
                        task.span,
                        &shape.signature.result,
                        *direct,
                        local,
                        self.closure.and_then(|c| c.task.as_ref()),
                    ),
                );
            }
            Expr::Record(id, fields) => {
                facts.flows.entry(v).or_default().record =
                    Some((*id, fields.iter().map(|(i, e)| (*i, e.span)).collect()))
            }
            _ => (),
        }
    }

    pub(super) fn refinements(&mut self, t: &Terminator) {
        let Some(facts) = &mut self.body.semantics.ownership else {
            return;
        };
        let mut add = |edge, source, tag, matches| {
            let fact = refinement(facts, source, tag, matches);
            facts
                .refinements
                .entry((self.current, edge))
                .or_default()
                .push(fact)
        };
        match t {
            Terminator::Branch { condition, .. }
                if let Some(inst) = self.body.blocks[self.current]
                    .instructions
                    .iter()
                    .rev()
                    .find(|i| i.result == Some(*condition))
                    && let InstKind::IsVariant { value, variant } = inst.kind =>
            {
                add(0, value, variant, true);
                add(1, value, variant, false);
            }
            Terminator::SwitchVariant {
                value,
                arms,
                default,
            } => {
                for (i, arm) in arms.iter().enumerate() {
                    add(i, *value, arm.variant, true);
                    if default.is_some() {
                        add(arms.len(), *value, arm.variant, false);
                    }
                }
            }
            _ => (),
        }
    }

    fn contracts(&self) -> Contracts<'_> {
        Contracts {
            program: self.program,
            generics: &self.generics,
            locals: self.locals,
        }
    }

    pub(super) fn inspect(&mut self, expr: &CheckedExpr, mode: Option<Acquisition>) {
        if let Some(facts) = &mut self.body.semantics.ownership {
            let contracts = Contracts {
                program: self.program,
                generics: &self.generics,
                locals: self.locals,
            };
            let template = facts
                .templates
                .entry(expr.id)
                .or_insert_with(|| contracts.inspected(expr, mode));
            if mode.is_some() {
                template.acquisition = mode;
            }
        }
    }

    pub(super) fn needs_pin(&self, place: &CheckedPlace, len: usize) -> bool {
        self.contracts()
            .projection_bases(place)
            .take(len)
            .any(|(p, ty)| {
                matches!(
                    p,
                    Projection::BoxPayload | Projection::Index(_) | Projection::Column(..)
                ) || matches!(ty, Type::ArenaVal(_) | Type::Pool(PoolKind::PoolView, _))
            })
    }
    pub(super) fn pin(
        &self,
        place: &CheckedPlace,
        expr: ExprId,
        prefix: Option<usize>,
    ) -> AccessGroup {
        let base_len = prefix.unwrap_or(place.projections.len());
        let path = place.projections[..base_len]
            .iter()
            .map(|p| part(self.program, p))
            .collect();
        AccessGroup {
            expr,
            root: self.local_map[&place.root],
            base_len,
            whole_receiver: false,
            deref_projections: self
                .contracts()
                .deref_projections(place)
                .into_iter()
                .take_while(|&i| i < base_len)
                .collect(),
            accesses: Box::new([Access {
                path,
                acquisition: Acquisition::Read,
                span: place.span,
                carry: false,
                descriptor: false,
                shared_backing: prefix.is_some(),
                lifetime_only: false,
                loan: true,
            }]),
        }
    }

    pub(super) fn snapshot(
        &mut self,
        place: PlaceId,
        expr: &CheckedExpr,
        mode: Acquisition,
    ) -> ValueId {
        let id = self.body.semantics.accesses.push(AccessPlan {
            place,
            acquisition: mode,
        });
        let ty = self.body.places[place].ty.clone();
        let v = self.emit_val(InstKind::Acquire(id), MirTy::Value(ty), expr.span);
        self.body
            .semantics
            .ownership
            .as_mut()
            .unwrap()
            .snapshots
            .insert(v);
        self.access(expr, v, mode, &[], false, mode == Acquisition::MatchRead);
        v
    }

    // Materialization computes an address rather than loading intermediate
    // fields. Give each projected value a logical identity for alias and
    // descriptor checks without introducing a physical copy.
    pub(super) fn projected_snapshot(
        &mut self,
        place: PlaceId,
        base: PlaceId,
        expr: &CheckedExpr,
        parent: &CheckedExpr,
        projection: &Projection,
    ) {
        let v = self.snapshot(place, expr, expr.acquisition.unwrap_or(Acquisition::Read));
        let facts = self.body.semantics.ownership.as_mut().unwrap();
        facts.expressions.insert(v, expr.id);
        if matches!(projection, Projection::Index(_))
            && matches!(parent.ty, Type::Span(_) | Type::MutSpan(_))
        {
            facts.indices.insert(
                v,
                IndexRead {
                    base,
                    borrow_storage: ownership::may_own_backing(
                        self.program,
                        &self.generics,
                        &expr.ty,
                    ),
                    source: Some(self.operands[&parent.id]),
                    single_descriptor: ownership::single_exclusive_descriptor(
                        self.program,
                        &self.generics,
                        &parent.ty,
                    ),
                    part: part(self.program, projection),
                    span: expr.span,
                },
            );
        }
        self.expression_flow(expr, v);
    }

    pub(super) fn argument_access(
        &mut self,
        arg: &CheckedArgument,
        target: &CallTarget,
        args: &[CheckedArgument],
        result: &Type,
        value: ValueId,
    ) {
        if P::IS_SPECIALIZED {
            return;
        }
        let param = ownership::call_parameter(self.program, target, arg.parameter);
        let receiver = param.filter(|p| p.name == "self");
        let requests = receiver
            .map(|p| ownership::receiver_accesses(&p.regions, arg.value.span))
            .unwrap_or_default();
        self.access(
            &arg.value,
            value,
            arg.acquisition,
            &requests,
            receiver.is_some(),
            !requests.is_empty() || self.contracts().borrows(target, arg, result, args),
        );
    }

    pub(super) fn access(
        &mut self,
        expr: &CheckedExpr,
        value: ValueId,
        mode: Acquisition,
        requests: &[CaptureAccess],
        receiver: bool,
        borrow: bool,
    ) {
        if P::IS_SPECIALIZED {
            return;
        }
        let previous = self.operands.insert(expr.id, value);
        let (mode, column) = Contracts::acquisition(expr, mode);
        if matches!(expr.kind, Expr::Place(_))
            || borrow
            || column.is_some()
            || !self
                .body
                .semantics
                .ownership
                .as_ref()
                .unwrap()
                .templates
                .contains_key(&expr.id)
        {
            self.inspect(expr, Some(mode));
        }
        let facts = self.body.semantics.ownership.as_mut().unwrap();
        let sites = facts.inspected.entry(value).or_default();
        if sites.last() != Some(&expr.id) {
            sites.push(expr.id);
        }
        let Expr::Place(place) = &expr.kind else {
            // A span coercion or indirect argument gets its own SSA value.
            // Transfer the materialized input, not an earlier defer expansion.
            if let Some(source) = previous.filter(|&source| source != value)
                && !facts.snapshots.contains(&value)
                && !facts.expressions.contains_key(&value)
            {
                facts
                    .flows
                    .entry(value)
                    .or_default()
                    .inputs
                    .push((vec![], source, vec![]));
                if borrow {
                    self.borrow_projection(source, &expr.ty);
                }
            }
            if borrow || column.is_some() {
                self.borrow_temporary(expr, expr.id, mode);
            }
            return;
        };
        let path: Vec<_> = place
            .projections
            .iter()
            .map(|p| part(self.program, p))
            .collect();
        let deref_projections = self.contracts().deref_projections(place).into();
        let base = self.contracts().access(
            &expr.ty,
            path.clone(),
            mode,
            expr.span,
            borrow || column.is_some(),
            column.is_some(),
        );
        let make = |extra: &[Part], acquisition, span| {
            let mut a = base.clone();
            a.path.extend_from_slice(extra);
            a.acquisition = acquisition;
            a.span = span;
            a.loan = true;
            a.descriptor &= extra.is_empty();
            a.shared_backing =
                ownership::shared_access(self.program, &self.generics, &expr.ty, extra);
            a
        };
        let accesses = if requests.is_empty() {
            vec![base]
        } else {
            requests
                .iter()
                .map(|r| make(&r.path, r.acquisition, r.span))
                .collect()
        };
        let facts = self.body.semantics.ownership.as_mut().unwrap();
        facts.expressions.insert(value, expr.id);
        facts.accesses.insert(
            value,
            AccessGroup {
                expr: expr.id,
                root: self.local_map[&place.root],
                base_len: path.len(),
                whole_receiver: receiver && requests.is_empty(),
                deref_projections,
                accesses: accesses.into(),
            },
        );
    }

    fn borrow_projection(&mut self, value: ValueId, ty: &Type) {
        let facts = self.body.semantics.ownership.as_mut().unwrap();
        if let Some(flow) = facts.flows.get_mut(&value) {
            flow.structural_only = false;
        }
        // Borrowing an owned element can retain its address. Reborrowing
        // a descriptor such as Str only needs the referent it already carries.
        if let Some(read) = facts.indices.get_mut(&value) {
            read.borrow_storage = ownership::may_own_backing(self.program, &self.generics, ty);
        }
    }

    fn borrow_temporary(&mut self, expr: &CheckedExpr, borrower: ExprId, mode: Acquisition) {
        if let Expr::Project(parent, projection) = &expr.kind {
            if let Some(&v) = self.operands.get(&expr.id) {
                self.borrow_projection(v, &expr.ty);
            }
            let column = matches!(projection, Projection::Column(..));
            let mode = if column && mode == Acquisition::MutSpan {
                mode
            } else {
                Acquisition::Read
            };
            let borrower = if column { parent.id } else { borrower };
            if let Some(&v) = self.operands.get(&parent.id)
                && parent.place().is_some()
            {
                self.access(parent, v, mode, &[], false, true);
            } else {
                self.borrow_temporary(parent, borrower, mode);
            }
        } else if let Some(&v) = self.operands.get(&expr.id)
            && (!expr.ty.may_carry_view(self.program, &self.generics)
                || ownership::may_own_backing(self.program, &self.generics, &expr.ty))
        {
            self.body
                .semantics
                .ownership
                .as_mut()
                .unwrap()
                .flows
                .entry(v)
                .or_default()
                .temporary = Some((borrower, expr.span));
        }
    }

    fn operand(&self, slot: Operand) -> ValueId {
        let Operand::Expr(id) = slot else {
            unreachable!("expected an acquired operand")
        };
        self.operands[&id]
    }
    fn transfers(&self, ts: Vec<ownership::Transfer>) -> Vec<Transfer> {
        ts.into_iter()
            .map(|t| Transfer {
                source: match t.slot {
                    Operand::Local(l) => Source::Local(self.local_map[&l]),
                    s => Source::Value(self.operand(s)),
                },
                component: t.component,
                mode: t.mode,
                place: t.place.map(|p| (self.local_map[&p.root], p.path)),
                window: t.window,
                coerced: t.coerced,
            })
            .collect()
    }
    fn requirement(&self, r: ownership::Required) -> Requirement {
        Requirement {
            argument: self.operand(r.argument),
            allowed: self.transfers(r.allowed),
            span: r.span,
            bound: r.bound,
            projection: r.projection,
        }
    }
    fn writeback(&self, w: ownership::Write) -> Writeback {
        Writeback {
            argument: self.operand(w.argument),
            captured_assignment: w.captured_assignment,
            place: w.place.map(|p| (self.local_map[&p.root], p.path)),
            deref_projections: w.deref_projections,
            carriers: w.carriers,
            sources: w.sources,
            incoming: self.transfers(w.incoming),
            rebind: w.rebind,
            descriptor: w.descriptor,
            span: w.span,
        }
    }
    fn changes(&self, op: &mut Operation, changes: ownership::Changes) {
        op.writebacks
            .extend(changes.writes.into_iter().map(|w| self.writeback(w)));
        op.element_writes.extend(
            changes
                .elements
                .into_iter()
                .map(|(id, e)| (self.operands[&id], e)),
        );
    }
    pub(super) fn environment(&self, captures: &[Capture]) -> Operation {
        let c = self.contracts();
        let mut op = Operation::default();
        let moved = |cap: &Capture, path: &[Part], span| {
            let p = cap.value.place().expect("captured storage");
            VisitMove {
                root: self.local_map[&p.root],
                path: p
                    .projections
                    .iter()
                    .map(|p| part(self.program, p))
                    .chain(path.iter().copied())
                    .collect(),
                span,
            }
        };
        for cap in captures {
            op.visit_moves
                .extend(cap.moves.iter().map(|(path, span)| moved(cap, path, *span)));
            op.requirements.extend(
                c.capture_requirements(cap)
                    .into_iter()
                    .map(|r| self.requirement(r)),
            );
            self.changes(&mut op, c.capture_changes(cap, captures));
            if cap.exit_sources.is_some() {
                let (local, sources) = c.visit(cap, captures);
                for hole in &cap.exit_holes {
                    op.visit_holes.push((
                        self.local_map[&local],
                        moved(&captures[hole.param], &hole.path, hole.span),
                    ));
                }
                op.visit_result.push((
                    self.local_map[&local],
                    self.operands[&cap.value.id],
                    self.transfers(sources),
                ));
            }
        }
        op
    }
    pub(super) fn operation(
        &self,
        target: &CallTarget,
        args: &[CheckedArgument],
        result: &Type,
        binding: Option<CheckedLocalId>,
    ) -> Operation {
        let c = self.contracts();
        let mut op = Operation::default();
        if let Some(submit) = ownership::submission(target) {
            op.gpu_admit = Some(
                args.iter()
                    .filter(|a| ownership::protect(self.program, submit, a))
                    .map(|a| self.operands[&a.value.id])
                    .collect(),
            );
            return op;
        }
        if matches!(target, CallTarget::Builtin(BuiltinOp::Gpu(GpuOp::Wait))) {
            op.gpu_wait = Some(self.operands[&args[0].value.id]);
            return op;
        }
        op.requirements = c
            .requirements(args, target)
            .into_iter()
            .map(|r| self.requirement(r))
            .collect();
        if matches!(target,CallTarget::Function(id,_) if *id==self.program.builtins.replace)
            && result.may_carry_view(self.program, &self.generics)
            && args
                .iter()
                .any(|a| a.parameter == 0 && a.value.place().is_some())
        {
            return op;
        }
        if !matches!(
            target,
            CallTarget::Builtin(BuiltinOp::Raw(_) | BuiltinOp::Gpu(_))
        ) {
            for arg in args {
                self.changes(&mut op, c.changes(args, target, arg));
            }
        }
        if let Some(binding) = binding {
            let CallTarget::Function(id, _) = target else {
                unreachable!()
            };
            if let Some(w) = c.release(*id, &args[0], binding) {
                op.release_writebacks.push(self.writeback(w));
            }
        } else if !matches!(
            target,
            CallTarget::Builtin(BuiltinOp::Raw(crate::checked::RawOp::FromStaticRawParts))
        ) {
            match c.result(target, args, result) {
                ownership::CallResult::Split(source, at) => {
                    op.split = Some((self.operand(source), at))
                }
                ownership::CallResult::Transfer(ts, carriers) => {
                    op.result_transfers = self.transfers(ts);
                    op.carriers = carriers;
                }
            }
        }
        op
    }

    pub(super) fn drop_use(&mut self, inst: InstId, local: LocalId, overwritten: Option<&Type>) {
        let ty = overwritten.unwrap_or_else(|| self.env.checked_type(&self.body.locals[local].ty));
        if ty.may_carry_view(self.program, &self.generics)
            && ownership::may_need_drop(self.program, &self.generics, ty)
        {
            self.body
                .semantics
                .ownership
                .as_mut()
                .unwrap()
                .drop_uses
                .insert(inst, local);
        }
    }
    pub(super) fn assignment(
        &mut self,
        inst: InstId,
        place: &CheckedPlace,
        update: bool,
        expr: &CheckedExpr,
        value: ValueId,
        replaced: Option<ValueId>,
    ) {
        if P::IS_SPECIALIZED {
            return;
        }
        let path: Vec<_> = place
            .projections
            .iter()
            .map(|p| part(self.program, p))
            .collect();
        let deref_projections = self.contracts().deref_projections(place).into();
        if replaced.is_none() {
            self.drop_use(inst, self.local_map[&place.root], Some(&place.ty));
        }
        let owned = self.contracts().projects_owned_storage(place);
        let identity_store = !update
            && replaced.is_none()
            && path.iter().all(|p| matches!(p, Part::Field(_)))
            && matches!(&expr.kind,Expr::Place(p) if p.root == place.root && p.projections.iter().map(|p|part(self.program,p)).eq(path.iter().copied()));
        self.body
            .semantics
            .ownership
            .as_mut()
            .unwrap()
            .stores
            .insert(
                inst,
                Assignment {
                    expr: expr.id,
                    root: self.local_map[&place.root],
                    path,
                    deref_projections,
                    requires_live: update || owned || replaced.is_some(),
                    identity_store,
                    alias: self.locals[place.root.0].borrowed,
                    replaced,
                    span: place.span,
                    value_span: expr.span,
                    value,
                },
            );
    }
}
