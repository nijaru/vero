//! Keep host reachability separate from kernel effects. A helper using device
//! addressing cannot be invoked through an ordinary host call or function value.
use super::*;
use crate::checked::gpu::GpuType;
use CheckedExprKind as C;

#[derive(Default)]
struct Uses {
    edges: Vec<(FnId, Span)>,
    device: Option<Span>,
    strict_f32: bool,
}

impl CheckedProgram {
    /// Specialization replaces trait dispatch by the selected checked function.
    /// Propagate requirements along those exact edges, including compute callbacks.
    pub(crate) fn specialize_gpu_requirements(&mut self) {
        if self.gpu.kernels.is_empty() && !self.gpu.compute_runtime {
            return;
        }
        let mut callers = vec![Vec::new(); self.functions.len()];
        let mut work = Vec::new();
        for (i, f) in self.functions.iter().enumerate() {
            if f.is_builtin {
                continue;
            }
            let mut uses = Uses::default();
            uses.block(self, &f.locals, &f.body);
            if uses.strict_f32 {
                work.push(FnId(i));
            }
            for (callee, _) in uses.edges {
                callers[callee.0].push(FnId(i));
            }
        }
        while let Some(id) = work.pop() {
            if self.gpu.strict_functions.insert(id) {
                work.extend_from_slice(&callers[id.0]);
            }
        }
        for (id, kernel) in &mut self.gpu.kernels {
            kernel.strict_f32 = self.gpu.strict_functions.contains(id);
        }
    }
}

pub(super) fn check(program: &mut CheckedProgram) -> Result<()> {
    let uses: Vec<_> = program
        .functions
        .iter()
        .map(|f| {
            let mut uses = Uses::default();
            if !f.is_builtin {
                uses.block(program, &f.locals, &f.body);
            }
            uses
        })
        .collect();
    let mut reachable = BTreeSet::new();
    for (&root, kernel) in &mut program.gpu.kernels {
        let mut seen = BTreeSet::new();
        let mut work = vec![root];
        while let Some(id) = work.pop() {
            if !seen.insert(id) {
                continue;
            }
            kernel.strict_f32 |= uses[id.0].strict_f32;
            for &(callee, site) in &uses[id.0].edges {
                if let Some(profile) = kernel.weaker_profile
                    && program.portable_functions.contains(&callee)
                {
                    let f = &program.functions[callee.0];
                    let mut error = invalid(
                        site,
                        format!("kernel cannot weaken strict portable function '{}'", f.name),
                    );
                    error
                        .related
                        .push((profile, "weaker numerical profile requested here".into()));
                    error.related.push((
                        program
                            .gpu
                            .portable_headers
                            .get(&callee)
                            .copied()
                            .unwrap_or(f.span),
                        "strict portable function declared here".into(),
                    ));
                    return Err(error);
                }
                work.push(callee);
            }
        }
        reachable.extend(seen);
        if let Some(site) = kernel.weaker_profile {
            return Err(invalid(site, "unsupported kernel numerical profile"));
        }
    }
    let mut device: BTreeSet<_> = program.gpu.kernels.keys().copied().collect();
    for (i, u) in uses.iter().enumerate() {
        if let Some(span) = u.device {
            if !reachable.contains(&FnId(i))
                || program.functions[i].boundary != FunctionBoundary::Safe
            {
                return Err(invalid(
                    span,
                    "Host cannot address Device or Workgroup storage (device-only operation)",
                ));
            }
            device.insert(FnId(i));
        }
    }
    let mut changed = true;
    while changed {
        changed = false;
        for (i, u) in uses.iter().enumerate() {
            if let Some((_, span)) = u.edges.iter().find(|(id, _)| device.contains(id)) {
                if !reachable.contains(&FnId(i))
                    || program.functions[i].boundary != FunctionBoundary::Safe
                {
                    return Err(invalid(
                        *span,
                        "Host cannot call a helper that accesses Device or Workgroup storage",
                    ));
                }
                changed |= device.insert(FnId(i));
            }
        }
    }
    for t in &program.tests {
        let mut u = Uses::default();
        u.block(program, &t.locals, &t.body);
        if let Some(span) = u.device.or_else(|| {
            u.edges
                .iter()
                .find(|(id, _)| device.contains(id))
                .map(|(_, span)| *span)
        }) {
            return Err(invalid(
                span,
                "Host cannot address Device or Workgroup storage",
            ));
        }
    }
    for id in &device {
        let f = &program.functions[id.0];
        if f.impl_trait.is_some() || program.const_functions.contains(id) {
            return Err(invalid(
                f.span,
                "device-only helpers cannot implement a host trait or const interface",
            ));
        }
    }
    program.gpu.device_functions = device;
    Ok(())
}

impl Uses {
    fn block(&mut self, p: &CheckedProgram, locals: &[CheckedLocal], b: &CheckedBlock) {
        for stmt in &b.statements {
            match stmt {
                CheckedStmt::Bind {
                    value, otherwise, ..
                } => {
                    self.expr(p, locals, value);
                    if let Some(b) = otherwise {
                        self.block(p, locals, b);
                    }
                }
                CheckedStmt::Assign { place, value, op } => {
                    if op.is_some() {
                        self.arithmetic(&place.ty);
                    }
                    self.place(p, locals, place);
                    self.expr(p, locals, value);
                }
                CheckedStmt::Yield(e)
                | CheckedStmt::YieldIfPresent(e)
                | CheckedStmt::Defer(_, e)
                | CheckedStmt::Expression(e) => self.expr(p, locals, e),
            }
        }
        self.optional(p, locals, b.tail.as_deref());
    }

    fn optional(&mut self, p: &CheckedProgram, locals: &[CheckedLocal], e: Option<&CheckedExpr>) {
        if let Some(e) = e {
            self.expr(p, locals, e);
        }
    }

    fn place(&mut self, p: &CheckedProgram, locals: &[CheckedLocal], place: &CheckedPlace) {
        let mut ty = locals[place.root.0].ty.clone();
        for pr in &place.projections {
            ty = match pr {
                Projection::Index(i) => {
                    self.expr(p, locals, i);
                    if matches!(
                        p.gpu.kind(&ty),
                        Some(GpuType::Span | GpuType::MutSpan | GpuType::Tile | GpuType::TileRow)
                    ) {
                        self.device = Some(place.span);
                        break;
                    }
                    ty.element().cloned().unwrap_or(Type::Void)
                }
                Projection::Field(i) => field(p, &ty, *i),
                Projection::BoxPayload => match ty {
                    Type::Box(t) => *t,
                    _ => Type::Void,
                },
                Projection::Column(_, ty) => ty.clone(),
            };
        }
    }

    fn condition(&mut self, p: &CheckedProgram, locals: &[CheckedLocal], c: &CheckedCondition) {
        if let CheckedCondition::Value(e) | CheckedCondition::Let(_, e) = c {
            self.expr(p, locals, e);
        }
    }

    fn arithmetic(&mut self, ty: &Type) {
        // A generic arithmetic witness may specialize to binary32. A mere
        // transport of bits through a buffer needs no arithmetic mode.
        self.strict_f32 |= matches!(ty, Type::F32 | Type::Param(_) | Type::AssocProj { .. })
            || matches!(ty, Type::Simd(lane, _) if **lane == Type::F32 || lane.has_generic());
    }

    fn expr(&mut self, p: &CheckedProgram, locals: &[CheckedLocal], e: &CheckedExpr) {
        match &e.kind {
            C::Binary(_, operand, _) | C::Unary(_, operand) => self.arithmetic(&operand.ty),
            C::Call(CallTarget::Builtin(_), _) => self.arithmetic(&e.ty),
            _ => {}
        }
        let visit = |this: &mut Self, e| this.expr(p, locals, e);
        match &e.kind {
            C::Literal(_) | C::Const(_) | C::ConstParam(_) | C::ConstValue(_) => (),
            C::FunctionAddress(id, _) => self.edges.push((*id, e.span)),
            C::Closure(caps) => {
                if let Type::Closure(s) = &e.ty {
                    self.edges.push((s.function, e.span));
                }
                for c in caps {
                    visit(self, &c.value);
                }
            }
            C::Place(place) => self.place(p, locals, place),
            C::Block(b) => self.block(p, locals, b),
            C::Scope { deadline, body, .. } => {
                self.optional(p, locals, deadline.as_deref());
                self.block(p, locals, body);
            }
            C::Spawn {
                registrar,
                task,
                direct,
            } => {
                self.edges.push((*direct, e.span));
                visit(self, registrar);
                visit(self, task);
            }
            C::Tuple(items) | C::Array(items) => {
                for v in items {
                    visit(self, v);
                }
            }
            C::Record(_, fields) | C::Variant(_, fields) => {
                for (_, v) in fields {
                    visit(self, v);
                }
            }
            C::Project(base, proj) => {
                visit(self, base);
                if let Projection::Index(i) = proj {
                    if matches!(
                        p.gpu.kind(&base.ty),
                        Some(GpuType::Span | GpuType::MutSpan | GpuType::Tile | GpuType::TileRow)
                    ) {
                        self.device = Some(e.span);
                    }
                    visit(self, i);
                }
            }
            C::Repeat(v, _) | C::Unary(_, v) | C::Propagate { value: v, .. } => visit(self, v),
            C::Binary(_, a, b) | C::Coalesce(a, b) => {
                visit(self, a);
                visit(self, b);
            }
            C::Range { start, end, .. } => {
                self.optional(p, locals, start.as_deref());
                self.optional(p, locals, end.as_deref());
            }
            C::Catch(v, a) => {
                visit(self, v);
                self.optional(p, locals, a.guard.as_ref());
                visit(self, &a.body);
            }
            C::Match(v, arms) => {
                visit(self, v);
                for a in arms {
                    self.optional(p, locals, a.guard.as_ref());
                    visit(self, &a.body);
                }
            }
            C::If(c, yes, no, _) => {
                self.condition(p, locals, c);
                self.block(p, locals, yes);
                self.optional(p, locals, no.as_deref());
            }
            C::Loop(_, head, b, _) => {
                match head.as_ref() {
                    CheckedLoopHead::For(_, e) | CheckedLoopHead::ComptimeFor(_, e) => {
                        visit(self, e)
                    }
                    CheckedLoopHead::While(c) | CheckedLoopHead::Cursor(c) => {
                        self.condition(p, locals, c)
                    }
                    _ => (),
                }
                self.block(p, locals, b);
            }
            C::Transfer { value, .. } => self.optional(p, locals, value.as_deref()),
            C::WithProjection {
                accessor,
                args,
                body,
                otherwise,
                ..
            } => {
                self.edges.push((*accessor, e.span));
                for a in args {
                    visit(self, &a.value);
                }
                self.block(p, locals, body);
                self.optional(p, locals, otherwise.as_deref());
            }
            C::Call(target, args) => {
                match target {
                    CallTarget::Function(id, _) => self.edges.push((*id, e.span)),
                    CallTarget::TraitMethod {
                        trait_id,
                        method_index,
                        ..
                    } => {
                        let method = &p.traits[trait_id.0].methods[*method_index];
                        if method.portable {
                            // Before specialization any checked witness can be selected.
                            for imp in &p.impls {
                                if imp.trait_ref.trait_id == *trait_id
                                    && let Some(id) = imp
                                        .methods
                                        .iter()
                                        .find(|(name, _)| *name == method.name)
                                        .map(|(_, id)| *id)
                                        .or(method.default_body)
                                {
                                    self.edges.push((id, e.span));
                                }
                            }
                        }
                    }
                    CallTarget::Callable { callee, .. } => visit(self, callee),
                    CallTarget::Builtin(BuiltinOp::Gpu(op)) if op.device_only() => {
                        self.device = Some(e.span)
                    }
                    _ => (),
                }
                for a in args {
                    visit(self, &a.value);
                }
            }
        }
    }
}

fn field(p: &CheckedProgram, ty: &Type, i: usize) -> Type {
    match ty {
        Type::Tuple(items) => items[i].clone(),
        Type::Struct(id, args) => p.structs[id.0].fields[i].ty.substitute(args),
        Type::ArenaVal(t) | Type::Pool(PoolKind::PoolView, t) => field(p, t, i),
        _ => Type::Void,
    }
}
