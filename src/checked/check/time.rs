use super::*;
use crate::checked::types::{enum_payload_types, find_matching_impl, stable_traversal};

impl Checker<'_> {
    pub(super) fn register_time(&mut self) {
        use ParamIntent::Read;
        use TimeOp::*;

        let mut scalar = |name: &str| {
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
                    ty: Type::U64,
                    span,
                }],
                regions: Vec::new(),
                span,
            });
            id
        };
        let duration = scalar("Duration");
        let instant = scalar("Instant");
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
            ("elapsed", Elapsed, i.clone(), None, d),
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

    pub(super) fn resolve_time(&self, name: &str) -> Option<Declaration> {
        let b = self.checked.builtins;
        Some(match name {
            "Duration" => Declaration::Struct(b.duration_struct),
            "Instant" => Declaration::Struct(b.instant_struct),
            "Cancelled" => Declaration::Enum(b.cancelled_enum),
            "sleep" => Declaration::Function(b.sleep_fn),
            "sleep_until" => Declaration::Function(b.sleep_until_fn),
            _ => return None,
        })
    }
}

/// Effects are computed on checked bodies, including deferred expressions and
/// accessor activations. GPU admissions can wait directly or at lexical
/// retirement; either route disqualifies a non-suspending Drop hook.
pub(super) fn check_suspension(program: &mut CheckedProgram) -> Result<()> {
    let mut callers = vec![vec![]; program.functions.len()];
    let mut pending = Vec::new();
    let mut causes = vec![None; program.functions.len()];
    for (i, f) in program.functions.iter().enumerate() {
        let mut scan = Calls {
            program,
            env: &f.generics,
            edges: vec![],
            suspends: (f.boundary.abi() == CallableAbi::C).then_some(f.span),
        };
        scan.block(&f.body);
        for (callee, span) in scan.edges {
            callers[callee.0].push((i, span));
        }
        if let Some(span) = scan.suspends {
            pending.push(i);
            causes[i] = Some(span);
        }
    }
    while let Some(callee) = pending.pop() {
        for &(caller, span) in &callers[callee] {
            if causes[caller].is_none() {
                causes[caller] = Some(span);
                pending.push(caller);
            }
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
    Ok(())
}

struct Calls<'a> {
    program: &'a CheckedProgram,
    env: &'a GenericParams,
    edges: Vec<(FnId, Span)>,
    suspends: Option<Span>,
}

impl Calls<'_> {
    fn map_dispatch(&mut self, key: &Type, span: Span) {
        let b = self.program.builtins;
        self.trait_call(b.hash_trait, 0, key, &[], span);
        self.trait_call(b.equal_trait, 0, key, &[], span);
    }

    fn function(&mut self, id: FnId, type_args: &[Type], span: Span) {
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
            if let Some(CheckedExprKind::Call(CallTarget::Builtin(op), _)) =
                operation.map(|expr| &expr.kind)
                && matches!(
                    op,
                    BuiltinOp::Map(
                        MapOp::Contains
                            | MapOp::Get
                            | MapOp::Project
                            | MapOp::EntryOrInsert
                            | MapOp::Insert
                            | MapOp::TryInsert
                            | MapOp::Remove,
                        _
                    ) | BuiltinOp::Set(
                        SetOp::Contains
                            | SetOp::Insert
                            | SetOp::TryInsert
                            | SetOp::Remove
                            | SetOp::Equal,
                        _
                    )
                )
            {
                let key = type_args[0].normalize(self.program, self.env);
                self.map_dispatch(&key, span);
                return;
            }
        }
        self.edges.push((id, span));
    }

    fn trait_call(&mut self, id: TraitId, method: usize, recv: &Type, args: &[Type], span: Span) {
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
            if id != self.program.builtins.drop_trait {
                self.suspends = Some(span);
            }
        } else if let Some((imp, _)) = find_matching_impl(self.program, self.env, id, recv, args) {
            let method = self.program.impls[imp.0]
                .methods
                .iter()
                .find_map(|(n, f)| (*n == definition.name).then_some(*f))
                .or(definition.default_body);
            self.edges
                .push((method.expect("checked trait implementation"), span));
        } else if let Some(default) = definition.default_body
            && stable_traversal(self.program, recv, id).is_some_and(|tr| tr.args == args)
        {
            self.edges.push((default, span));
        } else {
            let b = self.program.builtins;
            if id == b.partial_order_trait {
                if !matches!(recv, Type::F32 | Type::F64) {
                    self.trait_call(b.order_trait, 0, recv, &[], span);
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
                    self.trait_call(id, method, &field, args, span);
                }
            } else if id != b.drop_trait && id != b.hasher_trait {
                self.suspends = Some(span);
            }
        }
    }

    fn callable(&mut self, callee: &CheckedExpr, direct: Option<FnId>, span: Span) {
        let known = direct.or(match &callee.kind {
            CheckedExprKind::FunctionAddress(id, _) => Some(*id),
            _ => match &callee.ty {
                Type::Closure(shape) => Some(shape.function),
                _ => None,
            },
        });
        if let Some(id) = known {
            self.edges.push((id, span));
        } else {
            self.suspends = Some(span);
        }
    }

    fn block(&mut self, block: &CheckedBlock) {
        for statement in &block.statements {
            match statement {
                CheckedStmt::Bind {
                    value, otherwise, ..
                } => {
                    self.expr(value);
                    if let Some(block) = otherwise {
                        self.block(block);
                    }
                }
                CheckedStmt::Assign { place, value, .. } => {
                    self.place(place);
                    self.expr(value);
                }
                CheckedStmt::Defer(_, e)
                | CheckedStmt::Yield(e)
                | CheckedStmt::YieldIfPresent(e)
                | CheckedStmt::Expression(e) => self.expr(e),
            }
        }
        self.optional(block.tail.as_deref());
    }

    fn optional(&mut self, e: Option<&CheckedExpr>) {
        if let Some(e) = e {
            self.expr(e);
        }
    }

    fn place(&mut self, p: &CheckedPlace) {
        for projection in &p.projections {
            self.projection(projection);
        }
    }

    fn projection(&mut self, p: &Projection) {
        if let Projection::Index(e) = p {
            self.expr(e);
        }
    }

    fn condition(&mut self, c: &CheckedCondition) {
        match c {
            CheckedCondition::Value(e) | CheckedCondition::Let(_, e) => self.expr(e),
            CheckedCondition::Comptime(_) => (),
        }
    }

    fn arm(&mut self, a: &CheckedArm) {
        self.optional(a.guard.as_ref());
        self.expr(&a.body);
    }

    fn expr(&mut self, e: &CheckedExpr) {
        use CheckedExprKind::*;
        let span = e.span;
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
                    self.suspends = Some(span);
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
            Binary(_, a, b) | Coalesce(a, b) => {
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
                self.function(*accessor, type_args, span);
                args.iter().for_each(|a| self.expr(&a.value));
                self.block(body);
                self.optional(otherwise.as_deref());
            }
            Call(target, args) => {
                match target {
                    CallTarget::Function(id, types) => self.function(*id, types, span),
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
                            self.callable(&visitor.value, None, span);
                        } else {
                            self.trait_call(
                                *trait_id,
                                *method_index,
                                receiver_ty,
                                trait_args,
                                span,
                            );
                        }
                    }
                    CallTarget::Callable { callee, direct, .. } => {
                        self.expr(callee);
                        self.callable(callee, *direct, span);
                    }
                    CallTarget::Builtin(BuiltinOp::Net(op)) if op.may_suspend() => {
                        self.suspends = Some(span);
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
                    ) => self.suspends = Some(span),
                    CallTarget::Builtin(BuiltinOp::Traverse {
                        visit: Some(id), ..
                    }) => self.edges.push((*id, span)),
                    CallTarget::Builtin(BuiltinOp::Traverse { visit: None, .. }) => {
                        self.suspends = Some(span)
                    }
                    CallTarget::Builtin(BuiltinOp::Map(op, _))
                        if !matches!(op, MapOp::New | MapOp::Len) =>
                    {
                        self.map_dispatch(&args[1].value.ty, span);
                    }
                    CallTarget::Builtin(BuiltinOp::Set(op, _))
                        if !matches!(op, SetOp::New | SetOp::Len) =>
                    {
                        let Type::Struct(_, types) = &args[0].value.ty else {
                            unreachable!()
                        };
                        self.map_dispatch(&types[0], span);
                    }
                    CallTarget::Builtin(BuiltinOp::HashTraverse { .. }) => {
                        self.callable(&args[1].value, None, span)
                    }
                    CallTarget::Builtin(BuiltinOp::SequenceReorder(ReorderOp::Sort(..))) => self
                        .trait_call(
                            self.program.builtins.order_trait,
                            0,
                            args[0].value.ty.element().unwrap(),
                            &[],
                            span,
                        ),
                    CallTarget::Builtin(BuiltinOp::SequenceReorder(ReorderOp::SortBy(..))) => {
                        self.callable(&args[1].value, None, span);
                    }
                    CallTarget::Builtin(BuiltinOp::SequenceContains(_)) => self.trait_call(
                        self.program.builtins.equal_trait,
                        0,
                        &args[1].value.ty,
                        &[],
                        span,
                    ),
                    CallTarget::Builtin(BuiltinOp::Print { .. } | BuiltinOp::Interpolate(_)) => {
                        let b = self.program.builtins;
                        for arg in args {
                            if matches!(target, CallTarget::Builtin(BuiltinOp::Interpolate(_)))
                                || arg.parameter == 2
                            {
                                self.trait_call(b.display_trait, 0, &arg.value.ty, &[], span);
                            } else if arg.parameter == 3 {
                                self.trait_call(b.write_trait, 0, &arg.value.ty, &[], span);
                            }
                        }
                    }
                    CallTarget::DynMethod { .. } => self.suspends = Some(span),
                    CallTarget::Builtin(_) | CallTarget::Erase(_) => (),
                }
                args.iter().for_each(|a| self.expr(&a.value));
            }
        }
    }
}
