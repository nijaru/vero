use super::*;
use crate::checked::types::{enum_payload_types, find_matching_impl, stable_traversal};

impl Checker<'_> {
    pub(super) fn register_time(&mut self) {
        use ParamIntent::Read;
        use TimeOp::*;

        let mut scalar = |name: &str, repr: Type| {
            let id = StructId(self.checked.structs.len());
            let span = builtin_span();
            self.checked.structs.push(CheckedStruct {
                name: name.into(),
                is_pub: true,
                is_view: false,
                repr_c: false,
                is_hash: false,
                is_copy: true,
                is_clone: true,
                is_equal: true,
                is_order: true,
                is_debug: true,
                generics: GenericParams::default(),
                fields: vec![CheckedField {
                    name: "ns".into(),
                    is_pub: false,
                    ty: repr,
                    span,
                }],
                regions: Vec::new(),
                span,
            });
            id
        };
        let duration = scalar("Duration", Type::U64);
        let instant = scalar("Instant", Type::U64);
        let system = scalar("SystemTime", Type::I64);
        self.standard
            .entry("time")
            .or_default()
            .insert("SystemTime".into(), Declaration::Struct(system));
        let wall = Type::Struct(system, vec![]);
        let cancelled = self.register_sync_enum("Cancelled", &["Cancelled"]);
        self.checked.builtins.duration_struct = duration;
        self.checked.builtins.instant_struct = instant;
        self.checked.builtins.cancelled_enum = cancelled;
        let d = Type::Struct(duration, vec![]);
        let i = Type::Struct(instant, vec![]);
        for (name, factor) in [
            ("ns", 1),
            ("us", 1_000),
            ("ms", 1_000_000),
            ("secs", 1_000_000_000),
        ] {
            self.register_container_intrinsic(
                name,
                d.clone(),
                None,
                vec![("n", Read, Type::U64)],
                d.clone(),
                None,
                vec![],
                BuiltinOp::Time(Duration(factor)),
            );
        }
        for (name, op, owner, extra, ret) in [
            ("as_ns", AsNs, d.clone(), None, Type::U64),
            ("as_ms", AsMs, d.clone(), None, Type::U64),
            (
                "after",
                After,
                i.clone(),
                Some(("duration", d.clone())),
                i.clone(),
            ),
            (
                "duration_since",
                Since,
                i.clone(),
                Some(("earlier", i.clone())),
                d.clone(),
            ),
            ("elapsed", Elapsed, i.clone(), None, d.clone()),
            ("unix_nanos", AsNs, wall.clone(), None, Type::I64),
            ("now", Now, i.clone(), None, i.clone()),
        ] {
            let mut inputs = vec![];
            if op != Now {
                inputs.push(("self", Read, owner.clone()));
            }
            if let Some((name, ty)) = extra {
                inputs.push((name, Read, ty));
            }
            self.register_container_intrinsic(
                name,
                owner,
                None,
                inputs,
                ret,
                None,
                vec![],
                BuiltinOp::Time(op),
            );
        }
        // Preserve the clock domain in the checked call; nominal struct IDs
        // are reassigned when only the reachable program is lowered.
        let now = self.primitive(
            BuiltinOp::Time(Now),
            Some(wall.clone()),
            io::io_function("now", vec![], wall.clone(), None),
            None,
        );
        self.primitive_flag(now, true);
        for (owner, name, ret, body) in [
            (
                d.clone(),
                "as_us",
                Type::Int,
                "int.from(self.as_ns() / 1000)",
            ),
            (
                d,
                "as_secs",
                Type::Int,
                "int.from(self.as_ns() / 1000000000)",
            ),
            (
                wall,
                "unix_secs",
                Type::I64,
                "let n = self.unix_nanos(); let s = n / 1000000000; if n % 1000000000 < 0 { s - 1 } else { s }",
            ),
        ] {
            let mut f = io::io_function(
                name,
                io::params(&[("self", Read, owner.clone())]),
                ret,
                None,
            );
            f.inherent_on = Some(owner);
            self.check_io_body(&mut f, &format!("fn body() {{ {body} }}"));
            self.push_io_function(f);
        }
        for (name, param, ty, op) in [
            ("sleep", "d", Type::Struct(duration, vec![]), Sleep),
            ("sleep_until", "deadline", i, SleepUntil),
        ] {
            let id = FnId(self.checked.functions.len());
            self.register_container_intrinsic(
                name,
                ty.clone(),
                None,
                vec![(param, Read, ty)],
                Type::Void,
                Some(Type::Enum(cancelled, vec![])),
                vec![],
                BuiltinOp::Time(op),
            );
            self.checked.functions[id.0].inherent_on = None;
            match op {
                Sleep => self.checked.builtins.sleep_fn = id,
                _ => self.checked.builtins.sleep_until_fn = id,
            }
        }
    }
}

// These bundled Vero methods share their position with EachStream, but
// their bodies only update ordinary fields. Resolve their standard API
// identities once; neither a user type nor a method name implies a step.
fn json_cursors(program: &CheckedProgram) -> BTreeSet<StructId> {
    let json = crate::pkg::standard_module("json").expect("bundled std.json");
    program
        .modules
        .iter()
        .find(|m| m.path == json)
        .into_iter()
        .flat_map(|m| &m.exports)
        .filter_map(|(name, decl)| match (name.as_str(), decl) {
            ("Items" | "Members", Declaration::Struct(id)) => Some(*id),
            _ => None,
        })
        .collect()
}

/// Effects are computed on checked bodies, including deferred expressions and
/// accessor activations. GPU admissions can wait directly or at lexical
/// retirement; either route disqualifies a non-suspending Drop hook.
/// The same resolved edges identify calls that may resume a stream from
/// registered cleanup. Keep this fact separate from suspension: a stream
/// can advance synchronously, and ordinary cleanup can suspend.
pub(super) fn check_effects(
    program: &mut CheckedProgram,
    resume_sites: &BTreeSet<ExprId>,
) -> Result<crate::checked::stop::StreamEffects> {
    let cursors = json_cursors(program);
    let mut stream_calls = BTreeMap::new();
    let mut deferred = Vec::new();
    let mut forwarders = BTreeMap::<FnId, Vec<FnId>>::new();
    let mut advances = vec![false; program.functions.len()];
    let mut streams = Vec::new();
    let mut callers = vec![vec![]; program.functions.len()];
    let mut pending = Vec::new();
    let mut causes = vec![None; program.functions.len()];
    // Keep direct dispatch on a type parameter separate from unconditional
    // effects. A concrete caller supplies its witness; an indirect caller
    // and the generic interface must still account for any implementation.
    let mut scans = Vec::new();
    let mut dispatch = Vec::new();
    for f in &program.functions {
        let mut scan = Calls {
            program,
            env: &f.generics,
            locals: &f.locals,
            pointers: BTreeMap::new(),
            resume_sites,
            deferred: vec![],
            forwarded: vec![],
            edges: vec![],
            direct: vec![],
            dispatch: vec![],
            advances: Vec::new(),
            suspends: (f.boundary.abi() == CallableAbi::C).then_some(f.span),
        };
        scan.block(&f.body);
        dispatch.push(std::mem::take(&mut scan.dispatch));
        scans.push(scan);
    }
    for (i, mut scan) in scans.into_iter().enumerate() {
        let f = &program.functions[i];
        for &(_, _, _, site) in &dispatch[i] {
            stream_calls.insert(site.id, true);
        }
        // Resolve only the immediate edge. Further generic forwarding and
        // calls without type arguments stay conservative, including cycles.
        for (callee, site, types) in std::mem::take(&mut scan.direct) {
            callers[callee.0].push((i, site));
            stream_calls.entry(site.id).or_insert(false);
            for &(param, tr, method, _) in &dispatch[callee.0] {
                if let Some(ty) = types.get(param) {
                    scan.trait_call(tr, method, ty, &[], site);
                } else {
                    scan.unknown_dispatch(site);
                }
            }
        }
        deferred.extend(scan.deferred.into_iter().map(|site| (FnId(i), site)));
        for accessor in scan.forwarded {
            forwarders.entry(accessor).or_default().push(FnId(i));
        }
        for (callee, site) in scan.edges {
            if !dispatch[callee.0].is_empty() {
                scan.advances.push(site.id);
                scan.suspends = Some(site.span);
            }
            stream_calls.entry(site.id).or_insert(false);
            callers[callee.0].push((i, site));
        }
        let json_step = f.name == "next"
            && matches!(&f.inherent_on, Some(Type::Struct(id, _)) if cursors.contains(id));
        if json_step || !scan.advances.is_empty() {
            advances[i] = true;
            streams.push(i);
            for id in scan.advances {
                stream_calls.insert(id, true);
            }
        }
        if let Some(span) = scan.suspends {
            pending.push(i);
            causes[i] = Some(span);
        }
    }
    while let Some(callee) = streams.pop() {
        for &(caller, site) in &callers[callee] {
            stream_calls.insert(site.id, true);
            if !advances[caller] {
                advances[caller] = true;
                streams.push(caller);
            }
        }
    }
    while let Some(callee) = pending.pop() {
        for &(caller, site) in &callers[callee] {
            if causes[caller].is_none() {
                causes[caller] = Some(site.span);
                pending.push(caller);
            }
        }
    }
    for (i, requirements) in dispatch.iter().enumerate() {
        if let Some((_, _, _, site)) = requirements.first() {
            causes[i].get_or_insert(site.span);
        }
    }
    for (function, cause) in program.functions.iter_mut().zip(causes) {
        function.may_suspend = cause.is_some();
        if let Some(span) = cause
            && function.impl_trait.is_some_and(|id| {
                program.impls[id.0].trait_ref.trait_id == program.builtins.drop_trait
            })
        {
            return Err(invalid(
                span,
                "Drop.drop must be non-suspending; this call may suspend",
            ));
        }
    }
    // A deferred call runs in full. A projection enclosing a yield has
    // already acquired its place: only its resumption can advance here.
    let mut resumes = BTreeSet::new();
    let mut pending = deferred
        .into_iter()
        .filter_map(|(id, site)| stream_calls[&site].then_some(id))
        .collect::<Vec<_>>();
    while let Some(id) = pending.pop() {
        if resumes.insert(id)
            && let Some(callers) = forwarders.get(&id)
        {
            pending.extend(callers);
        }
    }
    Ok(crate::checked::stop::StreamEffects {
        calls: stream_calls,
        resumes,
    })
}

#[derive(Clone, Copy)]
struct Site {
    id: ExprId,
    span: Span,
}

struct Calls<'a> {
    program: &'a CheckedProgram,
    env: &'a GenericParams,
    locals: &'a [CheckedLocal],
    pointers: BTreeMap<LocalId, BTreeSet<FnId>>,
    resume_sites: &'a BTreeSet<ExprId>,
    deferred: Vec<ExprId>,
    forwarded: Vec<FnId>,
    edges: Vec<(FnId, Site)>,
    direct: Vec<(FnId, Site, &'a [Type])>,
    dispatch: Vec<(usize, TraitId, usize, Site)>,
    advances: Vec<ExprId>,
    suspends: Option<Span>,
}

impl<'a> Calls<'a> {
    // Unknown code can resume a stream synchronously. Propagate that
    // possibility through callers just like a known read, independently
    // of the suspension check. Only stop-sensitive paths consult it.
    fn unknown_dispatch(&mut self, site: Site) {
        self.advances.push(site.id);
        self.suspends = Some(site.span);
    }

    fn table_equality(&mut self, owner: &Type, site: Site) {
        let equal = self.program.builtins.equal_trait;
        self.trait_call(equal, 0, owner.hash_table_key(), &[], site);
        if let Type::Map { value, .. } = owner {
            self.trait_call(equal, 0, value, &[], site);
        }
    }

    fn map_dispatch(&mut self, key: &Type, site: Site) {
        let b = self.program.builtins;
        self.trait_call(b.hash_trait, 0, key, &[], site);
        self.trait_call(b.equal_trait, 0, key, &[], site);
    }

    fn function(&mut self, id: FnId, type_args: &'a [Type], site: Site) {
        let f = &self.program.functions[id.0];
        if f.is_builtin {
            // Resolve key effects at the concrete call rather than inheriting
            // the generic hash-table wrapper's conservative effect.
            let operation = f.body.tail.as_deref().or(
                if let [CheckedStmt::YieldIfPresent(expr)] = f.body.statements.as_slice() {
                    Some(expr)
                } else {
                    None
                },
            );
            if let Some(CheckedExprKind::Call(CallTarget::Builtin(op), args)) =
                operation.map(|expr| &expr.kind)
            {
                match op {
                    BuiltinOp::HashTableEqual(_) => {
                        let owner = args[0]
                            .value
                            .ty
                            .substitute(type_args)
                            .normalize(self.program, self.env);
                        self.table_equality(&owner, site);
                        return;
                    }
                    BuiltinOp::Map(..) | BuiltinOp::Set(..) => {
                        let key = args[0]
                            .value
                            .ty
                            .hash_table_key()
                            .substitute(type_args)
                            .normalize(self.program, self.env);
                        self.map_dispatch(&key, site);
                        return;
                    }
                    _ => {}
                }
            }
        }
        if type_args.is_empty() {
            self.edges.push((id, site));
        } else {
            self.direct.push((id, site, type_args));
        }
    }

    fn trait_call(&mut self, id: TraitId, method: usize, recv: &Type, args: &[Type], site: Site) {
        let definition = &self.program.traits[id.0].methods[method];
        if definition.portable {
            // All witnesses have passed the portable ceiling, even under an
            // abstract receiver or when a default method is selected.
            return;
        }
        let recv = &recv.normalize(self.program, self.env);
        if recv.has_generic()
            || matches!(recv, Type::Opaque(..))
            || args.iter().any(Type::has_generic)
        {
            if id == self.program.builtins.drop_trait {
                // Drop's non-suspending ceiling does not forbid traversal.
                self.advances.push(site.id);
            } else {
                self.unknown_dispatch(site);
            }
        } else if let Some((imp, _)) = find_matching_impl(self.program, self.env, id, recv, args) {
            let method = self.program.impls[imp.0]
                .methods
                .iter()
                .find_map(|(n, f)| (*n == definition.name).then_some(*f))
                .or(definition.default_function());
            self.edges
                .push((method.expect("checked trait implementation"), site));
        } else if let Some(default) = definition.default_function()
            && stable_traversal(self.program, recv, id).is_some_and(|tr| tr.args == args)
        {
            self.edges.push((default, site));
        } else {
            let b = self.program.builtins;
            if id == b.partial_order_trait {
                if !matches!(recv, Type::F32 | Type::F64) {
                    self.trait_call(b.order_trait, 0, recv, &[], site);
                }
                return;
            }
            if [b.equal_trait, b.order_trait, b.clone_trait, b.hash_trait].contains(&id) {
                let fields = match recv {
                    Type::Struct(s, sub) => self.program.structs[s.0]
                        .fields
                        .iter()
                        .map(|f| f.ty.substitute(sub))
                        .collect(),
                    Type::Enum(e, sub) => enum_payload_types(&self.program.enums[e.0], sub),
                    Type::Tuple(fields) => fields.clone(),
                    Type::Array { elem, .. } | Type::Option(elem) | Type::Box(elem) => {
                        vec![(**elem).clone()]
                    }
                    Type::Span(elem) | Type::MutSpan(elem)
                        if id == b.equal_trait || id == b.order_trait =>
                    {
                        vec![(**elem).clone()]
                    }
                    Type::Result { ok, err } => vec![(**ok).clone(), (**err).clone()],
                    _ => vec![],
                };
                for field in fields {
                    self.trait_call(id, method, &field, args, site);
                }
            } else if id != b.drop_trait && id != b.hasher_trait {
                self.unknown_dispatch(site);
            }
        }
    }

    // Keep the complete set or none of it. An unknown arm must not inherit
    // the effects of a known sibling. expr() separately visits the work
    // done while selecting the pointer, including guards and block statements.
    fn callable_targets(&self, callee: &CheckedExpr) -> Option<BTreeSet<FnId>> {
        use CheckedExprKind as C;
        match (&callee.kind, &callee.ty) {
            (C::FunctionAddress(id, _), _) => Some(BTreeSet::from([*id])),
            (_, Type::Closure(shape)) => Some(BTreeSet::from([shape.function])),
            (C::Place(place), Type::FnPointer(_)) if place.projections.is_empty() => {
                self.pointers.get(&place.root).cloned()
            }
            (C::Block(block), Type::FnPointer(_)) => self.callable_targets(block.tail.as_deref()?),
            (C::If(_, yes, Some(no), _), Type::FnPointer(_)) => {
                let mut targets = self.callable_targets(yes.tail.as_deref()?)?;
                targets.extend(self.callable_targets(no)?);
                Some(targets)
            }
            (C::Match(_, arms), Type::FnPointer(_)) if !arms.is_empty() => {
                let mut targets = BTreeSet::new();
                for arm in arms {
                    targets.extend(self.callable_targets(&arm.body)?);
                }
                Some(targets)
            }
            _ => None,
        }
    }

    fn callable(&mut self, callee: &CheckedExpr, direct: Option<FnId>, site: Site) {
        if let Some(id) = direct {
            self.edges.push((id, site));
        } else if let Some(targets) = self.callable_targets(callee) {
            self.edges.extend(targets.into_iter().map(|id| (id, site)));
        } else {
            self.unknown_dispatch(site);
        }
    }

    fn block(&mut self, block: &'a CheckedBlock) {
        for statement in &block.statements {
            match statement {
                CheckedStmt::Bind {
                    pattern,
                    value,
                    otherwise,
                } => {
                    self.expr(value);
                    // Local IDs are unique in a checked function. Only an
                    // immutable binding keeps its initializer's targets on
                    // every path, including loop backedges and cleanup.
                    if let CheckedPatternKind::Bind(local) = pattern.kind
                        && matches!(pattern.ty, Type::FnPointer(_))
                        && !self.locals[local.0].mutable
                        && let Some(targets) = self.callable_targets(value)
                    {
                        self.pointers.insert(local, targets);
                    }
                    if let Some(block) = otherwise {
                        self.block(block);
                    }
                }
                CheckedStmt::Assign { place, value, .. } => {
                    self.place(place);
                    self.expr(value);
                }
                CheckedStmt::Defer(_, e) if self.resume_sites.contains(&e.id) => {
                    let edges = self.edges.len();
                    let advances = self.advances.len();
                    self.expr(e);
                    self.deferred
                        .extend(self.edges[edges..].iter().map(|(_, site)| site.id));
                    self.deferred.extend_from_slice(&self.advances[advances..]);
                }
                CheckedStmt::Defer(_, e)
                | CheckedStmt::Yield(e)
                | CheckedStmt::YieldIfPresent(e)
                | CheckedStmt::Expression(e) => self.expr(e),
            }
        }
        self.optional(block.tail.as_deref());
    }

    fn optional(&mut self, e: Option<&'a CheckedExpr>) {
        if let Some(e) = e {
            self.expr(e);
        }
    }

    fn place(&mut self, p: &'a CheckedPlace) {
        for projection in &p.projections {
            self.projection(projection);
        }
    }

    fn projection(&mut self, p: &'a Projection) {
        if let Projection::Index(e) = p {
            self.expr(e);
        }
    }

    fn condition(&mut self, c: &'a CheckedCondition) {
        match c {
            CheckedCondition::Value(e) | CheckedCondition::Let(_, e) => self.expr(e),
            CheckedCondition::Comptime(_) => (),
        }
    }

    fn arm(&mut self, a: &'a CheckedArm) {
        self.optional(a.guard.as_ref());
        self.expr(&a.body);
    }

    fn expr(&mut self, e: &'a CheckedExpr) {
        use CheckedExprKind::*;
        let site = Site {
            id: e.id,
            span: e.span,
        };
        match &e.kind {
            Literal(_) | Const(_) | ConstParam(_) | ConstValue(_) | FunctionAddress(..) => (),
            Closure(captures) => captures.iter().for_each(|c| self.expr(&c.value)),
            Place(p) => self.place(p),
            Block(b) | Traversal(b) => self.block(b),
            Scope {
                registrar,
                deadline,
                body,
            } => {
                if registrar.is_some() {
                    self.suspends = Some(site.span);
                }
                self.optional(deadline.as_deref());
                self.block(body);
            }
            Spawn {
                registrar, task, ..
            } => {
                self.expr(registrar);
                self.expr(task);
            }
            Tuple(items) | Array(items) => items.iter().for_each(|e| self.expr(e)),
            Record(_, fields) | Variant(_, fields) => fields.iter().for_each(|(_, e)| self.expr(e)),
            Project(e, p) => {
                self.expr(e);
                self.projection(p);
            }
            Repeat(e, _) | Unary(_, e) | Propagate { value: e, .. } => self.expr(e),
            Binary(_, a, b) | Coalesce(a, b) | ReportOrReturn(a, b) => {
                self.expr(a);
                self.expr(b);
            }
            Range { start, end, .. } => {
                self.optional(start.as_deref());
                self.optional(end.as_deref());
            }
            Catch(e, arm) => {
                self.expr(e);
                self.arm(arm);
            }
            Match(e, arms) => {
                self.expr(e);
                arms.iter().for_each(|a| self.arm(a));
            }
            If(c, yes, no, _) => {
                self.condition(c);
                self.block(yes);
                self.optional(no.as_deref());
            }
            Loop(_, head, body, _) => {
                match head.as_ref() {
                    CheckedLoopHead::Loop => (),
                    CheckedLoopHead::While(c) => self.condition(c),
                    CheckedLoopHead::For(_, e) => self.expr(e),
                    CheckedLoopHead::ComptimeFor(..) => (),
                    CheckedLoopHead::Expanded(_) => unreachable!("expansion follows checking"),
                }
                self.block(body);
            }
            Transfer { value, .. } => self.optional(value.as_deref()),
            WithProjection {
                accessor,
                type_args,
                args,
                body,
                otherwise,
                ..
            } => {
                if self.resume_sites.contains(&e.id) {
                    self.forwarded.push(*accessor);
                }
                self.function(*accessor, type_args, site);
                args.iter().for_each(|a| self.expr(&a.value));
                self.block(body);
                self.optional(otherwise.as_deref());
            }
            Call(target, args) => {
                let stream = self.program.builtins.each_stream_trait;
                if matches!(target, CallTarget::TraitMethod { trait_id, method_index: 0, .. }
                    | CallTarget::DynMethod { trait_id, method_index: 0, .. } if *trait_id == stream)
                    || matches!(
                        target,
                        CallTarget::Builtin(
                            BuiltinOp::Io(IoOp::NextLine)
                                | BuiltinOp::Hosted(
                                    HostedOp::NextDirEntry
                                        | HostedOp::NextRawDirEntry
                                        | HostedOp::CommandStreamNext
                                )
                                | BuiltinOp::Text(TextOp::SplitNext)
                        )
                    )
                {
                    self.advances.push(e.id);
                }
                match target {
                    CallTarget::Function(id, types) => self.function(*id, types, site),
                    CallTarget::TraitMethod {
                        trait_id,
                        method_index,
                        receiver_ty,
                        trait_args,
                        ..
                    } => {
                        if *method_index == 0
                            && stable_traversal(self.program, receiver_ty, *trait_id)
                                .is_some_and(|tr| tr.args == *trait_args)
                        {
                            let visitor = args.iter().find(|a| a.parameter == 1).unwrap();
                            self.callable(&visitor.value, None, site);
                        } else if let Type::Param(param) = receiver_ty
                            && trait_args.is_empty()
                            && *trait_id != self.program.builtins.drop_trait
                            && !self.program.traits[trait_id.0].methods[*method_index].portable
                        {
                            self.dispatch.push((*param, *trait_id, *method_index, site));
                        } else {
                            self.trait_call(
                                *trait_id,
                                *method_index,
                                receiver_ty,
                                trait_args,
                                site,
                            );
                        }
                    }
                    CallTarget::Callable { callee, direct, .. } => {
                        self.expr(callee);
                        self.callable(callee, *direct, site);
                    }
                    CallTarget::Builtin(BuiltinOp::Net(op)) if op.may_suspend() => {
                        self.suspends = Some(site.span);
                    }
                    CallTarget::Builtin(
                        BuiltinOp::Time(TimeOp::Sleep | TimeOp::SleepUntil)
                        | BuiltinOp::Gpu(
                            crate::checked::gpu::GpuOp::Wait | crate::checked::gpu::GpuOp::Download,
                        )
                        | BuiltinOp::GpuSubmit(..)
                        | BuiltinOp::Compute(
                            ComputeOp::Accelerators
                            | ComputeOp::MapToHost { .. }
                            | ComputeOp::MapReduce { .. }
                            | ComputeOp::HistogramU8,
                        )
                        | BuiltinOp::TaskJoin
                        | BuiltinOp::Sync(SyncOp::Hosted(
                            HostedSyncOp::Lock | HostedSyncOp::Send | HostedSyncOp::Recv,
                        )),
                    ) => self.suspends = Some(site.span),
                    CallTarget::Builtin(BuiltinOp::Traverse {
                        visit: Some(id), ..
                    }) => self.edges.push((*id, site)),
                    CallTarget::Builtin(BuiltinOp::Traverse { visit: None, .. }) => {
                        self.unknown_dispatch(site)
                    }
                    CallTarget::Builtin(BuiltinOp::HashTableEqual(_)) => {
                        self.table_equality(&args[0].value.ty, site);
                    }
                    CallTarget::Builtin(BuiltinOp::Map(..) | BuiltinOp::Set(..)) => {
                        self.map_dispatch(args[0].value.ty.hash_table_key(), site);
                    }
                    CallTarget::Builtin(BuiltinOp::HashTraverse { .. }) => {
                        self.callable(&args[1].value, None, site)
                    }
                    CallTarget::Builtin(BuiltinOp::SequenceReorder(ReorderOp::Sort(..))) => self
                        .trait_call(
                            self.program.builtins.order_trait,
                            0,
                            args[0].value.ty.element().unwrap(),
                            &[],
                            site,
                        ),
                    CallTarget::Builtin(BuiltinOp::SequenceReorder(ReorderOp::SortBy(..))) => {
                        self.callable(&args[1].value, None, site);
                    }
                    CallTarget::Builtin(BuiltinOp::Print { .. } | BuiltinOp::Interpolate(_)) => {
                        let b = self.program.builtins;
                        for arg in args {
                            if matches!(target, CallTarget::Builtin(BuiltinOp::Interpolate(_)))
                                || crate::checked::print_slot::renders(arg.parameter)
                            {
                                self.trait_call(b.display_trait, 0, &arg.value.ty, &[], site);
                            } else if arg.parameter == crate::checked::print_slot::SINK {
                                self.trait_call(b.text_sink_trait, 0, &arg.value.ty, &[], site);
                            } else if arg.parameter == crate::checked::print_slot::WRITER {
                                self.trait_call(b.write_trait, 0, &arg.value.ty, &[], site);
                            }
                        }
                    }
                    CallTarget::DynMethod { .. } => self.unknown_dispatch(site),
                    CallTarget::Builtin(_) | CallTarget::Erase(_) => (),
                }
                args.iter().for_each(|a| self.expr(&a.value));
            }
        }
    }
}
