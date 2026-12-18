//! Keep host reachability separate from kernel effects. A helper using device
//! addressing cannot be invoked through an ordinary host call or function value.
use super::*;
use crate::checked::gpu::GpuType;
use CheckedExprKind as C;

#[derive(Default)]
struct Uses {
    edges: Vec<(FnId, Span)>,
    device: Option<Span>,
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
    let mut pending: Vec<_> = program.gpu.kernels.keys().copied().collect();
    while let Some(id) = pending.pop() {
        if reachable.insert(id) {
            pending.extend(uses[id.0].edges.iter().map(|(id, _)| *id));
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
                CheckedStmt::Assign { place, value, .. } => {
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

    fn expr(&mut self, p: &CheckedProgram, locals: &[CheckedLocal], e: &CheckedExpr) {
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
            C::Block(b) | C::Traversal(b) => self.block(p, locals, b),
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
            C::Binary(_, a, b) | C::Coalesce(a, b) | C::ReportOrReturn(a, b) => {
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
                    CheckedLoopHead::While(c) => self.condition(p, locals, c),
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
