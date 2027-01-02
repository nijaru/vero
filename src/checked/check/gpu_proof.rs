//! Direct-kernel operational, participation, and access proofs. Calls use
//! resolved function identities and checked argument effects, never source.
use super::gpu_affine::{Affine, Domain, Test, Var, disjoint};
use super::*;
use crate::checked::gpu::{Admission, GpuOp, GpuType};
use crate::mir::{
    self, BlockId, Idx, InstKind as I, MirBuiltinOp as Builtin, MirCallTarget as Target,
    MirConstantValue as ConstantValue, PlaceProjection as Projection, Terminator, ValueId,
};
type Body = mir::Body<Type, mir::Generic>;

#[derive(Clone, Debug, PartialEq)]
enum Value {
    Num(Affine),
    ScaledLane(Var),
    Bool(Test),
    Mask(Vec<Test>),
    Tuple(Vec<Value>),
    Span(usize),
    Partition(usize),
    Grid,
    Block,
    Tile,
    Unknown(bool),
}

impl Value {
    fn varies(&self) -> bool {
        match self {
            Self::Num(n) => n.varies(),
            Self::ScaledLane(_) => true,
            Self::Bool(t) => t.varies(),
            Self::Mask(lanes) => lanes.iter().any(Test::varies),
            Self::Tuple(items) => items.iter().any(Self::varies),
            Self::Unknown(v) => *v,
            _ => false,
        }
    }
    fn test(self) -> Test {
        match self {
            Self::Bool(t) => t,
            other => Test::Unknown(other.varies()),
        }
    }
    fn exact(&self) -> bool {
        match self {
            Self::Unknown(_) => false,
            Self::Bool(t) => t.exact(),
            Self::Mask(lanes) => lanes.iter().all(Test::exact),
            Self::Tuple(items) => items.iter().all(Self::exact),
            _ => true,
        }
    }
    fn join(self, other: Self, diverged: bool) -> Self {
        if self == other && (!diverged || self.exact()) {
            self
        } else {
            Self::Unknown(diverged || self.varies() || other.varies())
        }
    }
}

#[derive(Clone)]
struct State {
    domain: Domain,
    locals: Vec<Value>,
    values: Vec<Value>,
    divergence_site: Option<Span>,
    divergent: bool,
    returned: bool,
    partial_return: bool,
    partition_binding: Option<mir::LocalId>,
    consts: BTreeMap<usize, Value>,
}

struct Effect {
    param: usize,
    index: Option<Affine>, // None is this lane's checked partition.
    domain: Domain,
    write: bool,
    span: Span,
}

struct Proof<'a> {
    program: &'a CheckedProgram,
    bounds: &'a mut lane_bounds::Proofs,
    stack: Vec<FnId>,
    effects: Vec<Effect>,
    partitioned: BTreeSet<usize>,
    steps: usize,
}

pub(super) fn check(program: &mut CheckedProgram, bounds: &mut lane_bounds::Proofs) -> Result<()> {
    let mut facts = vec![];
    for (&id, meta) in &program.gpu.kernels {
        let f = &program.functions[id.0];
        let mut proof = Proof {
            program,
            bounds,
            stack: vec![],
            effects: vec![],
            partitioned: BTreeSet::new(),
            steps: 0,
        };
        let mut domain = Domain {
            shape: meta.shape.clone(),
            facts: vec![],
        };
        for (dim, axis) in meta.shape.iter().zip([Var::Ly, Var::Lx]) {
            if let Type::Const(c) = dim
                && let ConstExprKind::Param(i) = c.kind
            {
                Test::Compare(BinaryOp::Lt, Affine::var(axis), Affine::var(Var::Const(i)))
                    .assume(true, &mut domain.facts);
            }
        }
        if let Some(requirement) = &meta.requires {
            admission_value(requirement, &domain.shape)
                .test()
                .assume(true, &mut domain.facts);
        }
        let args = f
            .params
            .iter()
            .enumerate()
            .map(|(i, p)| match program.gpu.kind(&p.ty) {
                Some(GpuType::Grid) => Value::Grid,
                Some(GpuType::Span | GpuType::MutSpan) => Value::Span(i),
                _ => Value::Unknown(false),
            })
            .collect();
        proof.function(
            id,
            &State {
                domain,
                locals: vec![],
                values: vec![],
                divergence_site: None,
                divergent: false,
                returned: false,
                partial_return: false,
                partition_binding: None,
                consts: f
                    .generics
                    .params
                    .iter()
                    .enumerate()
                    .filter(|(_, p)| p.const_ty == Some(Type::Int))
                    .map(|(i, _)| (i, Value::Num(Affine::var(Var::Const(i)))))
                    .collect(),
            },
            args,
            f.span,
        )?;
        for access in proof.effects.iter().filter(|a| a.write) {
            for other in &proof.effects {
                if other.param != access.param {
                    continue;
                }
                let disjoint = match (&access.index, &other.index) {
                    (None, None) => true,
                    (Some(a), Some(b)) => disjoint(a, &access.domain, b, &other.domain),
                    _ => false,
                };
                if !disjoint {
                    let mut error = invalid(
                        access.span,
                        "GPU disjointness proof failed: possible unordered cross-lane device read/write or write/write race",
                    );
                    error
                        .related
                        .push((other.span, "potentially overlapping device access".into()));
                    return Err(error);
                }
            }
        }
        for access in &proof.effects {
            if let Some(index) = &access.index
                && !access.domain.in_span(index, access.param)
            {
                return Err(invalid(
                    access.span,
                    "GPU device bounds proof failed: a possible lane bounds trap is not permitted",
                ));
            }
        }
        facts.push((id, proof.partitioned.into_iter().collect()));
    }
    for (id, parts) in facts {
        program.gpu.kernels.get_mut(&id).unwrap().partitioned = parts;
    }
    Ok(())
}

fn admission_value(e: &Admission, shape: &[Type; 2]) -> Value {
    match e {
        Admission::Integer(n) => Value::Num(Affine::int((*n).into())),
        Admission::ConstParam(i) => Value::Num(Affine::var(Var::Const(*i))),
        Admission::Bool(v) => Value::Bool(Test::Truth(*v)),
        Admission::Groups(i) => Value::Num(Affine::var([Var::Nx, Var::Ny][*i])),
        Admission::Length(i) => Value::Num(Affine::var(Var::Length(*i))),
        Admission::Binary { op, left, right } => {
            let (a, b) = (admission_value(left, shape), admission_value(right, shape));
            tile_cells(*op, &a, &b, shape).unwrap_or_else(|| binary(*op, a, b))
        }
        Admission::Not(e) => Value::Bool(Test::Not(Box::new(admission_value(e, shape).test()))),
    }
}

fn tile_cells(op: BinaryOp, a: &Value, b: &Value, shape: &[Type; 2]) -> Option<Value> {
    let dimension = |ty: &Type| {
        let Type::Const(c) = ty else { unreachable!() };
        Value::Num(match c.kind {
            ConstExprKind::Integer(n) => Affine::int(n),
            ConstExprKind::Param(i) => Affine::var(Var::Const(i)),
            _ => unreachable!("checked shape dimension"),
        })
    };
    if op != BinaryOp::Mul || !shape.iter().any(Type::has_generic) {
        return None;
    }
    let [rows, cols] = shape.each_ref().map(dimension);
    ((a == &rows && b == &cols) || (a == &cols && b == &rows))
        .then(|| Value::Num(Affine::var(Var::TileCells)))
}

fn binary(op: BinaryOp, l: Value, r: Value) -> Value {
    use BinaryOp::*;
    if matches!(op, And | Or) {
        let (a, b) = (Box::new(l.test()), Box::new(r.test()));
        return Value::Bool(if op == And {
            Test::And(a, b)
        } else {
            Test::Or(a, b)
        });
    }
    let vary = l.varies() || r.varies();
    let (Value::Num(l), Value::Num(r)) = (l, r) else {
        return Value::Unknown(vary);
    };
    if matches!(op, Eq | Ne | Lt | Le | Gt | Ge) {
        return Value::Bool(Test::Compare(op, l, r));
    }
    let n = match op {
        Add => l.add(&r, 1),
        Sub => l.add(&r, -1),
        Mul => l
            .as_int()
            .and_then(|n| r.scale(n))
            .or_else(|| r.as_int().and_then(|n| l.scale(n))),
        Div => l
            .as_int()
            .zip(r.as_int())
            .and_then(|(a, b)| a.checked_div(b))
            .map(Affine::int),
        Rem => l
            .as_int()
            .zip(r.as_int())
            .and_then(|(a, b)| a.checked_rem(b))
            .map(Affine::int),
        _ => None,
    };
    n.map_or(Value::Unknown(vary), Value::Num)
}

fn outside(span: Span) -> Diagnostic {
    invalid(span, "operation is outside the GPU operational ceiling")
}

impl State {
    fn get(&self, id: ValueId) -> Value {
        self.values[id.index()].clone()
    }
    fn edge(&mut self, b: &Body, e: &mir::Edge) {
        let args: Vec<_> = e.arguments.iter().map(|v| self.get(*v)).collect();
        for (p, v) in b.blocks[e.target].params.iter().zip(args) {
            self.values[p.index()] = v;
        }
    }
    fn collective(&self, span: Span) -> Result<()> {
        if !self.divergent {
            return Ok(());
        }
        let mut error = invalid(
            span,
            "GPU collective requires workgroup-uniform participation; lane-varying control can bypass it",
        );
        if let Some(site) = self.divergence_site {
            error.related.push((
                site,
                "lane-varying control can bypass this collective".into(),
            ));
        }
        Err(error)
    }
}

impl Proof<'_> {
    fn function(
        &mut self,
        id: FnId,
        caller: &State,
        args: Vec<Value>,
        span: Span,
    ) -> Result<Value> {
        let f = &self.program.functions[id.0];
        if self.stack.len() >= 32
            || self.stack.contains(&id)
            || f.boundary != FunctionBoundary::Safe
            || f.accessor.is_some()
            || f.result_header_err.is_some()
        {
            return Err(invalid(
                span,
                "operation is outside the GPU ceiling (recursive, unsafe, foreign, or fallible call)",
            ));
        }
        if f.params
            .iter()
            .zip(&args)
            .any(|(p, a)| p.intent.access() == ParamIntent::Mut && !matches!(a, Value::Span(_)))
        {
            return Err(invalid(
                span,
                "GPU helper mutable arguments must be checked device regions",
            ));
        }
        let body = &self.program.mir.functions[&id].0;
        for local in body.locals.iter().filter(|l| l.checked_local.is_some()) {
            self.storage(&f.generics, &local.ty, body.source.span(local.origin))?;
        }
        self.storage(&f.generics, &body.return_ty, f.span)?;
        let origins = &body.semantics.provenance;
        if let Some(&site) = origins.unsafe_sites.first() {
            return Err(invalid(
                site,
                "unsafe is outside the GPU operational ceiling",
            ));
        }
        if let Some(&site) = origins.defers.first() {
            return Err(invalid(
                site,
                "statement is outside the GPU operational ceiling",
            ));
        }
        if let Some(&site) = origins.scopes.first().or(origins.pattern_branches.first()) {
            return Err(outside(site));
        }
        let mut state = State {
            domain: caller.domain.clone(),
            locals: vec![Value::Unknown(true); body.locals.len()],
            values: vec![Value::Unknown(true); body.values.len()],
            divergence_site: caller.divergence_site,
            divergent: caller.divergent,
            returned: false,
            partial_return: false,
            partition_binding: None,
            consts: caller.consts.clone(),
        };
        for (local, def) in body.locals.iter_enumerated() {
            if let mir::LocalKind::Param { index, .. } = def.kind {
                state.locals[local.index()] = args.get(index).ok_or_else(|| outside(span))?.clone();
            }
        }
        self.stack.push(id);
        let value = self.path(body, body.entry, None, &mut state);
        self.stack.pop();
        if state.partial_return {
            value.map(|_| Value::Unknown(true))
        } else {
            value
        }
    }

    fn storage(&self, env: &GenericParams, ty: &Type, span: Span) -> Result<()> {
        match ty {
            Type::Void
            | Type::Never
            | Type::Bool
            | Type::F32
            | Type::F64
            | Type::Index(_)
            | Type::Mask(_)
            | Type::Simd(..) => Ok(()),
            n if n.integer_bounds().is_some() => Ok(()),
            Type::Tuple(items) => items.iter().try_for_each(|t| self.storage(env, t, span)),
            Type::Array { elem, .. } => self.storage(env, elem, span),
            Type::Param(_) | Type::AssocProj { .. }
                if transfer::facts(self.program, env, ty).transfer =>
            {
                Ok(())
            }
            Type::Struct(_, _) => match self.program.gpu.descriptor(ty) {
                Some((GpuType::Grid | GpuType::Block, _)) => Ok(()),
                Some((
                    GpuType::Span
                    | GpuType::MutSpan
                    | GpuType::Tile
                    | GpuType::TileRow
                    | GpuType::Partition,
                    [t, ..],
                )) => self.storage(env, t, span),
                _ => Err(invalid(
                    span,
                    "storage is outside the GPU operational ceiling",
                )),
            },
            _ => Err(invalid(
                span,
                "host or unsupported storage is outside the GPU operational ceiling",
            )),
        }
    }

    fn tick(&mut self, span: Span) -> Result<()> {
        self.steps += 1;
        if self.steps > 50_000 {
            return Err(invalid(
                span,
                "GPU access proof exceeded its analysis limit",
            ));
        }
        Ok(())
    }

    // Walk structured regions to their lexical boundary. Edge arguments are
    // evaluated in the predecessor; only merge parameters escape a selection.
    fn path(
        &mut self,
        b: &Body,
        mut bb: BlockId,
        stop: Option<BlockId>,
        state: &mut State,
    ) -> Result<Value> {
        let mir::Structure::Structured(tree) = &b.structure else {
            unreachable!()
        };
        let origins = &b.semantics.provenance;
        while Some(bb) != stop {
            let block = &b.blocks[bb];
            let span = b.source.span(b.scopes[mir::ScopeId(0)].origin);
            self.tick(span)?;
            if let Some(mir::Region::Loop {
                continuing,
                merge,
                bound,
            }) = tree.markers.get(&bb)
            {
                self.visit_loop(b, &origins.loops[&bb], *bound, *continuing, state)?;
                bb = *merge;
                continue;
            }
            for inst in &block.instructions {
                let value = self.instruction(b, inst, state)?;
                if let Some(v) = inst.result {
                    state.values[v.index()] = value;
                }
            }
            if let Some(&(exit, site)) = origins.transfers.get(&bb) {
                if exit != Exit::Return {
                    return Err(outside(site));
                }
                state.returned = true;
            }
            let edge = match &block.terminator {
                Terminator::Return(v) => {
                    let value = v.map_or(Value::Unknown(false), |v| state.get(v));
                    if state.returned && !(matches!(value, Value::Tile) && !state.divergent) {
                        return Ok(Value::Unknown(value.varies() || state.divergent));
                    }
                    return Ok(value);
                }
                Terminator::Goto(edge) => edge,
                Terminator::Branch { condition, yes, no } => {
                    let Some(&mir::Region::Selection { merge }) = tree.markers.get(&bb) else {
                        return Err(outside(span));
                    };
                    let site = origins
                        .branches
                        .get(&bb)
                        .copied()
                        .unwrap_or_else(|| b.source.span(b.values[*condition].origin));
                    let left = state.get(*condition);
                    let test = left.clone().test();
                    let mut arm = |edge: &mir::Edge, truth| -> Result<(State, Value)> {
                        let mut inner = state.clone();
                        inner.partial_return = false;
                        if test.varies() {
                            inner.divergent = true;
                            inner.divergence_site = Some(site);
                        }
                        test.assume(truth, &mut inner.domain.facts);
                        inner.edge(b, edge);
                        let value = self.path(b, edge.target, Some(merge), &mut inner)?;
                        Ok((inner, value))
                    };
                    let (y, a) = arm(yes, true)?;
                    let (n, c) = arm(no, false)?;
                    match (y.returned, n.returned) {
                        (true, true) => {
                            state.returned = true;
                            return Ok(a.join(c, test.varies()));
                        }
                        (false, true) | (true, false) => {
                            *state = if y.returned { n } else { y };
                            state.partial_return = true;
                        }
                        (false, false) => {
                            for inner in [&y, &n] {
                                if inner.partial_return {
                                    state.partial_return = true;
                                    if inner.divergent {
                                        state.divergent = true;
                                        state.divergence_site = inner.divergence_site;
                                    }
                                }
                            }
                            for ((v, a), c) in state.locals.iter_mut().zip(y.locals).zip(n.locals) {
                                *v = a.join(c, test.varies());
                            }
                            for &v in &b.blocks[merge].params {
                                let (a, c) =
                                    (y.values[v.index()].clone(), n.values[v.index()].clone());
                                // Short circuit edges skip the RHS and carry its identity.
                                state.values[v.index()] = if no.target == merge
                                    && c == Value::Bool(Test::Truth(false))
                                {
                                    binary(BinaryOp::And, left.clone(), a)
                                } else if yes.target == merge && a == Value::Bool(Test::Truth(true))
                                {
                                    binary(BinaryOp::Or, left.clone(), c)
                                } else {
                                    a.join(c, test.varies())
                                };
                            }
                        }
                    }
                    bb = merge;
                    continue;
                }
                Terminator::Checked {
                    operation, success, ..
                } => {
                    let op = &b.semantics.checked_ops[*operation];
                    let site = b.source.span(op.origin);
                    let (operator, left, right) = match (op.kind, &*op.operands) {
                        (mir::CheckedOpKind::Binary(bin), [a, c]) => (bin, state.get(*a), *c),
                        (mir::CheckedOpKind::Negate, [a]) => {
                            (BinaryOp::Sub, Value::Num(Affine::int(0)), *a)
                        }
                        _ => return Err(outside(site)),
                    };
                    self.arithmetic(
                        operator,
                        b.operand_ty(op.operands[0]),
                        left,
                        state.get(right),
                        &state.domain,
                        site,
                    )?;
                    success
                }
                Terminator::Trap(id) => {
                    return Err(invalid(
                        b.source.span(b.semantics.traps[*id].origin),
                        "call is outside the GPU operational ceiling",
                    ));
                }
                _ => return Err(outside(span)),
            };
            state.edge(b, edge);
            bb = edge.target;
        }
        Ok(Value::Unknown(false))
    }

    fn visit_loop(
        &mut self,
        b: &Body,
        origin: &mir::LoopOrigin,
        bound: mir::LoopBound,
        continuing: BlockId,
        state: &mut State,
    ) -> Result<()> {
        let source = || {
            origin
                .source
                .map(|p| state.locals[b.places[p].root.index()].clone())
        };
        let unproved = || {
            invalid(
                origin.source_span,
                "GPU for range needs a small, statically checked trip count",
            )
        };
        let (lo, hi) = match bound {
            mir::LoopBound::Partition => {
                let (Some(Value::Partition(param)), Some(binding)) = (source(), origin.binding)
                else {
                    return Err(outside(origin.span));
                };
                self.partitioned.insert(param);
                self.record_effect(Effect {
                    param,
                    index: None,
                    domain: state.domain.clone(),
                    write: true,
                    span: origin.source_span,
                })?;
                let mut inner = state.clone();
                inner.divergent = true;
                inner.divergence_site = Some(origin.span);
                inner.partial_return = false;
                inner.partition_binding = Some(binding);
                inner.locals[binding.index()] = Value::Unknown(true);
                self.path(b, origin.entry, Some(continuing), &mut inner)?;
                if inner.returned || inner.partial_return {
                    return Err(invalid(
                        origin.body_span,
                        "return from a GPU lane partition is not supported",
                    ));
                }
                for (a, c) in state.locals.iter_mut().zip(inner.locals) {
                    *a = a.clone().join(c, true);
                }
                return Ok(());
            }
            mir::LoopBound::Range if origin.bounded_range && origin.binding.is_some() => {
                let Some(Value::Tuple(items)) = source() else {
                    return Err(unproved());
                };
                let [
                    Value::Num(lo),
                    Value::Num(hi),
                    Value::Bool(Test::Truth(inclusive)),
                    _,
                ] = items.as_slice()
                else {
                    return Err(unproved());
                };
                (
                    lo.as_int().ok_or_else(unproved)?,
                    hi.as_int()
                        .and_then(|n| n.checked_add(i128::from(*inclusive)))
                        .ok_or_else(unproved)?,
                )
            }
            mir::LoopBound::Comptime(id) => {
                let mir::ComptimeLoopPlan::Range { start, end, .. } =
                    &b.semantics.comptime_loops[id]
                else {
                    return Err(outside(origin.span));
                };
                let generics = &self.program.functions[self.stack.last().unwrap().0].generics;
                let args: Vec<_> = (0..generics.params.len())
                    .map(|i| match state.consts.get(&i) {
                        Some(Value::Num(n)) => n
                            .as_int()
                            .map(Type::const_integer)
                            .unwrap_or(Type::Param(i)),
                        _ => Type::Param(i),
                    })
                    .collect();
                let locals = b
                    .locals
                    .iter_enumerated()
                    .filter_map(|(id, l)| {
                        let Value::Num(n) = &state.locals[id.index()] else {
                            return None;
                        };
                        Some((l.checked_local?, Constant::Integer(n.as_int()?)))
                    })
                    .collect();
                let scalar =
                    |e: &mir::MirComptimeExpr| match e.evaluate(self.program, &args, &locals) {
                        Ok(Constant::Integer(n)) => Ok(n),
                        _ => Err(unproved()),
                    };
                (scalar(start)?, scalar(end)?)
            }
            _ => return Err(outside(origin.span)),
        };
        if hi.saturating_sub(lo) > 64 {
            return Err(unproved());
        }
        let prior = state.partial_return;
        for i in lo..hi {
            state.partial_return = false;
            if let Some(id) = origin.binding {
                state.locals[id.index()] = Value::Num(Affine::int(i));
            }
            self.path(b, origin.entry, Some(continuing), state)?;
            if state.returned || state.partial_return {
                return Err(invalid(
                    origin.body_span,
                    "return from a bounded GPU loop is not supported",
                ));
            }
        }
        state.partial_return = prior;
        Ok(())
    }

    fn local_slot<'a>(place: &mir::Place<Type>, locals: &'a mut [Value]) -> Option<&'a mut Value> {
        let mut slot = &mut locals[place.root.index()];
        for p in &place.projections {
            let (Value::Tuple(items), Projection::Field(i)) = (slot, p) else {
                return None;
            };
            slot = items.get_mut(*i)?;
        }
        Some(slot)
    }
    fn place(
        &mut self,
        place: &mir::Place<Type>,
        write: bool,
        state: &State,
        span: Span,
    ) -> Result<Value> {
        let mut value = state.locals[place.root.index()].clone();
        for p in &place.projections {
            value = match (value, p) {
                (Value::Tuple(items), Projection::Field(i)) => items[*i].clone(),
                (base, Projection::Index { index, .. }) => {
                    self.index(base, state.get(*index), write, state, span)?
                }
                _ => return Err(invalid(span, "unproved projection in GPU code")),
            };
        }
        Ok(value)
    }
    fn index(
        &mut self,
        base: Value,
        index: Value,
        write: bool,
        state: &State,
        span: Span,
    ) -> Result<Value> {
        match base {
            Value::Span(param) => {
                self.access(param, index, write, state, span)?;
                Ok(Value::Unknown(true))
            }
            Value::Tile if !write => Ok(Value::Tile),
            _ => Err(invalid(span, "unproved projection in GPU code")),
        }
    }

    fn access(
        &mut self,
        param: usize,
        index: Value,
        write: bool,
        state: &State,
        span: Span,
    ) -> Result<()> {
        let Value::Num(index) = index else {
            return Err(invalid(
                span,
                "GPU access needs a checked affine device index and disjointness proof",
            ));
        };
        self.record_effect(Effect {
            param,
            index: Some(index),
            domain: state.domain.clone(),
            write,
            span,
        })
    }

    fn record_effect(&mut self, effect: Effect) -> Result<()> {
        if self.effects.len() >= 256 {
            return Err(invalid(
                effect.span,
                "GPU access proof exceeds 256 checked effects in one kernel",
            ));
        }
        self.effects.push(effect);
        Ok(())
    }

    fn instruction(&mut self, b: &Body, inst: &mir::Inst, state: &mut State) -> Result<Value> {
        use mir::{AggregateKind as Aggregate, DeviceInst as Device, ValueProjection as Field};
        let t = &b.semantics;
        let span = b.source.span(inst.origin);
        self.tick(span)?;
        let unit = Value::Unknown(false);
        let mut check = || {
            self.bounds
                .for_function(*self.stack.last().unwrap(), b)
                .get(&inst.id)
                .cloned()
        };
        let trap = |why: &str| {
            invalid(
                span,
                format!("possible individual-lane arithmetic trap in GPU kernel: {why}"),
            )
        };
        let value = match &inst.kind {
            I::Constant(id) => match t.constants[*id].value {
                ConstantValue::Int(n) => Value::Num(Affine::int(n)),
                ConstantValue::Bool(v) => Value::Bool(Test::Truth(v)),
                ConstantValue::ConstParam(i) => state.consts.get(&i).cloned().unwrap_or(unit),
                ConstantValue::Unit | ConstantValue::FloatBits { .. } => unit,
                _ => return Err(outside(span)),
            },
            I::Acquire(a) => self.place(&b.places[t.accesses[*a].place], false, state, span)?,
            I::AddressOf(p) => {
                // Compound stores consume this address once, as a write.
                if t.stores.iter().any(
                    |s| matches!(s.target,mir::StoreTarget::Address(a) if Some(a)==inst.result),
                ) {
                    return Ok(unit);
                }
                self.place(&b.places[*p], false, state, span)?
            }
            I::LoadIndex { base, index, .. } => {
                let root = self.place(&b.places[*base], false, state, span)?;
                self.index(root, state.get(*index), false, state, span)?
            }
            I::StoreIndex {
                base, index, value, ..
            } if matches!(b.operand_ty(*base), Type::Simd(..)) => {
                let place = b.operand_place(*base).ok_or_else(|| outside(span))?;
                let varies = state.get(*base).varies()
                    || state.get(*index).varies()
                    || state.get(*value).varies();
                if let Some(slot) = Self::local_slot(place, &mut state.locals) {
                    if state.partition_binding.is_some_and(|id| place.root < id) {
                        return Err(invalid(
                            span,
                            "a GPU lane partition cannot carry a reassigned outer binding between visits",
                        ));
                    }
                    *slot = Value::Unknown(varies);
                } else {
                    self.place(place, true, state, span)?;
                }
                unit
            }
            I::StoreIndex { base, index, .. } => {
                self.index(state.get(*base), state.get(*index), true, state, span)?;
                unit
            }
            I::BeginExit { payload, .. } => payload.map_or(unit, |v| state.get(v)),
            I::ExtractPendingPayload { pending, .. } => state.get(*pending),
            I::Store(id) => {
                let store = &t.stores[*id];
                let place = match store.target {
                    mir::StoreTarget::Place(p) => &b.places[p],
                    mir::StoreTarget::Address(a) => {
                        b.operand_place(a).ok_or_else(|| outside(span))?
                    }
                };
                let assignment = t.provenance.assignments.get(id);
                let site = assignment.copied().unwrap_or(span);
                if assignment.is_some()
                    && state.partition_binding.is_some_and(|i| place.root < i)
                    && place
                        .projections
                        .iter()
                        .all(|p| matches!(p, Projection::Field(_)))
                {
                    return Err(invalid(
                        site,
                        "a GPU lane partition cannot carry a reassigned outer binding between visits",
                    ));
                }
                let rhs = state.get(store.value);
                if let Some(slot) = Self::local_slot(place, &mut state.locals) {
                    let value = if let Some(op) = store.op {
                        self.arithmetic(op, &place.ty, slot.clone(), rhs, &state.domain, site)?
                    } else {
                        rhs
                    };
                    if assignment.is_some()
                        && matches!(
                            value,
                            Value::Span(_)
                                | Value::Partition(_)
                                | Value::Block
                                | Value::Grid
                                | Value::Tile
                        )
                    {
                        return Err(invalid(
                            site,
                            "GPU descriptor reassignment is not supported",
                        ));
                    }
                    *slot = value;
                } else {
                    let lhs = self.place(place, true, state, site)?;
                    if let Some(op) = store.op {
                        self.arithmetic(op, &place.ty, lhs, rhs, &state.domain, site)?;
                    }
                }
                unit
            }
            I::Project { base, projection } => {
                let Value::Tuple(items) = state.get(*base) else {
                    return Err(invalid(
                        span,
                        "GPU binding requires a scalar, descriptor, or known tuple",
                    ));
                };
                match projection {
                    Field::Field(i) | Field::TupleIndex(i) => items[*i].clone(),
                    Field::RangeStart => items[0].clone(),
                    _ => return Err(outside(span)),
                }
            }
            I::Aggregate(Aggregate::Tuple | Aggregate::Array | Aggregate::Range { .. }, items) => {
                Value::Tuple(items.iter().map(|v| state.get(*v)).collect())
            }
            I::Unary(op, a) => {
                let v = state.get(*a);
                match op {
                    UnaryOp::Not => Value::Bool(Test::Not(Box::new(v.test()))),
                    UnaryOp::BitNot => Value::Unknown(v.varies()),
                    UnaryOp::Negate => self.arithmetic(
                        BinaryOp::Sub,
                        b.operand_ty(*a),
                        Value::Num(Affine::int(0)),
                        v,
                        &state.domain,
                        span,
                    )?,
                }
            }
            I::Binary(op, a, c) => {
                let (left, right) = (state.get(*a), state.get(*c));
                let check = check();
                if matches!(check, Some(Ok(()))) {
                    // A bound proves safety, not uniformity or an address.
                    binary(*op, left, right)
                } else {
                    self.arithmetic(*op, b.operand_ty(*a), left, right, &state.domain, span)
                        .map_err(|error| match check {
                            Some(Err(why)) => trap(&why),
                            _ => error,
                        })?
                }
            }
            I::Device(Device::Barrier { .. }) => {
                state.collective(span)?;
                if !matches!(
                    state.get(t.provenance.barrier_receivers[&inst.id]),
                    Value::Block
                ) {
                    return Err(invalid(span, "call is outside the GPU operational ceiling"));
                }
                unit
            }
            I::Device(Device::GlobalLaneId | Device::TotalLanes) => Value::Unknown(true),
            I::MakeEnvironment(id) => {
                let env = &t.environments[*id];
                for cap in &env.captures {
                    if cap.intent.access() != ParamIntent::Read {
                        return Err(invalid(
                            b.source.span(b.values[cap.value].origin),
                            "tabulate captures must be read-only",
                        ));
                    }
                }
                Value::Tuple(env.captures.iter().map(|c| state.get(c.value)).collect())
            }
            I::Call(id)
                if matches!(
                    t.calls[*id].target,
                    Target::Builtin(Builtin::Checked(BuiltinOp::Simd(SimdOp::ExactOrTrap)))
                ) =>
            {
                match check() {
                    Some(Ok(())) => Value::Unknown(state.get(t.calls[*id].args[0].value).varies()),
                    Some(Err(why)) => return Err(trap(&why)),
                    None => return Err(outside(span)),
                }
            }
            I::Call(id) => self.call(b, &t.calls[*id], state, span)?,
            I::Effect(op) if op.analysis_only() => unit,
            I::Effect(
                mir::ObligationOp::DropLocal { .. } | mir::ObligationOp::DropValue { .. },
            ) => unit,
            _ => return Err(outside(span)),
        };
        if matches!(value, Value::Tile)
            && inst.result.is_some_and(|v| {
                b.values[v]
                    .ty
                    .as_value()
                    .is_some_and(|ty| self.program.gpu.kind(ty).is_none())
            })
        {
            return Ok(Value::Unknown(true));
        }
        Ok(value)
    }

    fn arithmetic(
        &self,
        op: BinaryOp,
        ty: &Type,
        left: Value,
        right: Value,
        domain: &Domain,
        span: Span,
    ) -> Result<Value> {
        if *ty == Type::Int {
            if let Some(cells) = tile_cells(op, &left, &right, &domain.shape) {
                return Ok(cells);
            }
            // Recognize a symbolic mixed-radix lane address from the checked
            // shape, not from a concrete instantiation of the kernel.
            for (major, minor, dim, flat) in [
                (Var::Ly, Var::Lx, &domain.shape[1], Var::FlatRowMajor),
                (Var::Lx, Var::Ly, &domain.shape[0], Var::FlatColumnMajor),
            ] {
                let matches_pair = |a: &Value, b: &Value| {
                    (&left == a && &right == b) || (&left == b && &right == a)
                };
                if let Type::Const(c) = dim
                    && let ConstExprKind::Param(i) = c.kind
                {
                    if op == BinaryOp::Mul
                        && matches_pair(
                            &Value::Num(Affine::var(major)),
                            &Value::Num(Affine::var(Var::Const(i))),
                        )
                    {
                        // Admitted rows * cols fit the device's thread limit.
                        return Ok(Value::ScaledLane(major));
                    }
                    if op == BinaryOp::Add
                        && matches_pair(&Value::ScaledLane(major), &Value::Num(Affine::var(minor)))
                    {
                        return Ok(Value::Num(Affine::var(flat)));
                    }
                }
            }
        }
        if let (Some((min, _)), Value::Num(a), Value::Num(b)) = (ty.integer_bounds(), &left, &right)
            && min < 0
            && matches!(op, BinaryOp::Div | BinaryOp::Rem)
            && a.as_int() == Some(min)
            && b.as_int() == Some(-1)
        {
            return Err(invalid(
                span,
                "possible individual-lane arithmetic trap in GPU kernel",
            ));
        }
        // A quotient or shifted sample need not itself be affine. Prove
        // the operation total without inventing an address for its result.
        if matches!(op, BinaryOp::Div | BinaryOp::Rem | BinaryOp::Shr)
            && let Some((signed, bits)) = ty.integer_layout()
            && let Value::Num(n) = &right
            && let Some((lo, hi)) = domain.interval(n)
            && lo <= hi
        {
            let safe = if op == BinaryOp::Shr {
                lo >= 0 && hi < i128::from(bits)
            } else {
                // Exclude signed MIN / -1 (and backend MIN % -1).
                lo > 0 || (signed && hi < -1)
            };
            if safe {
                return Ok(binary(op, left, right));
            }
        }
        let value = binary(op, left, right);
        if matches!(
            op,
            BinaryOp::Add
                | BinaryOp::Sub
                | BinaryOp::Mul
                | BinaryOp::Div
                | BinaryOp::Rem
                | BinaryOp::Shl
                | BinaryOp::Shr
        ) && let Some((min, max)) = ty.integer_bounds()
            && !matches!(&value, Value::Num(n) if domain.interval(n).is_some_and(|(lo, hi)| min <= lo && hi <= max))
        {
            return Err(invalid(
                span,
                "possible individual-lane arithmetic trap in GPU kernel (including paths to a collective)",
            ));
        }
        // A generic SimdLane can specialize to an integer, including at
        // width one. No scalar interval proof is available for that case.
        let unproved = match ty {
            Type::Simd(lane, _) => !matches!(**lane, Type::F32 | Type::F64),
            Type::Param(_) | Type::AssocProj { .. } | Type::Opaque(..) => {
                let env = &self.program.functions[self.stack.last().unwrap().0].generics;
                !ty.implements_trait(
                    self.program,
                    env,
                    &io::trait_ref(self.program.builtins.real_trait),
                )
            }
            _ => false,
        };
        if unproved
            && matches!(
                op,
                BinaryOp::Add
                    | BinaryOp::Sub
                    | BinaryOp::Mul
                    | BinaryOp::Div
                    | BinaryOp::Rem
                    | BinaryOp::Shl
                    | BinaryOp::Shr
            )
        {
            return Err(invalid(
                span,
                "possible individual-lane SIMD arithmetic trap in GPU kernel",
            ));
        }
        Ok(value)
    }

    fn call(
        &mut self,
        b: &Body,
        call: &mir::CallPlan<Type>,
        state: &mut State,
        span: Span,
    ) -> Result<Value> {
        let args = &*call.args;
        if let Target::Function { id, .. } = &call.target
            && self.program.functions[id.0].params.iter().any(|p| {
                matches!(
                    self.program.parameter_binder(p.span),
                    Some(ParameterBinder::Pack { .. })
                )
            })
        {
            return Err(invalid(
                span,
                "variadic packs are outside the GPU operational ceiling",
            ));
        }
        let mut values = vec![Value::Unknown(true); args.len()];
        for arg in args {
            *values.get_mut(arg.parameter).ok_or_else(|| outside(span))? = state.get(arg.value);
            if matches!(arg.acquisition, Acquisition::Mut | Acquisition::MutSpan)
                && let Some(place) = b.operand_place(arg.value)
                && let Some(slot) = Self::local_slot(place, &mut state.locals)
                && !matches!(slot, Value::Span(_))
            {
                *slot = Value::Unknown(true);
            }
        }
        let pair =
            |a, b| Value::Tuple(vec![Value::Num(Affine::var(a)), Value::Num(Affine::var(b))]);
        let outside = || invalid(span, "call is outside the GPU operational ceiling");
        match &call.target {
            Target::Function {
                id,
                type_args: types,
            } => {
                let mut caller = state.clone();
                caller.consts = types
                    .iter()
                    .enumerate()
                    .filter_map(|(i, ty)| {
                        let Type::Const(c) = ty else {
                            return None;
                        };
                        let value = match c.kind {
                            ConstExprKind::Integer(n) => Value::Num(Affine::int(n)),
                            ConstExprKind::Bool(b) => Value::Bool(Test::Truth(b)),
                            ConstExprKind::Param(p) => state.consts.get(&p)?.clone(),
                            _ => return None,
                        };
                        Some((i, value))
                    })
                    .collect();
                self.function(*id, &caller, values, span)
            }
            Target::TraitMethod {
                trait_id,
                method_index,
                ..
            } => {
                let method = &self.program.traits[trait_id.0].methods[*method_index];
                let env = &self.program.functions[self.stack.last().unwrap().0].generics;
                let transfer = |ty| transfer::facts(self.program, env, ty).transfer;
                if method.portable.is_none()
                    || method.result_header_err.is_some()
                    || method
                        .params
                        .iter()
                        .any(|p| p.intent.access() == ParamIntent::Mut)
                    || !args.iter().all(|a| transfer(b.operand_ty(a.value)))
                    || !transfer(&call.return_ty)
                {
                    return Err(outside());
                }
                // A portable witness over Transfer values cannot touch device
                // regions or collectives. Keep no affine facts about its result.
                Ok(Value::Unknown(values.iter().any(Value::varies)))
            }
            Target::Builtin(Builtin::Checked(op)) => match op {
                BuiltinOp::IndexWiden => Ok(values.remove(0)),
                BuiltinOp::MulAdd
                | BuiltinOp::Integer(_)
                | BuiltinOp::ToBits
                | BuiltinOp::FromBits => Ok(Value::Unknown(values.iter().any(Value::varies))),
                BuiltinOp::Simd(SimdOp::MaskFrom) => match values.remove(0) {
                    Value::Tuple(mut items) if call.return_ty == Type::Bool && items.len() == 1 => {
                        Ok(items.remove(0))
                    }
                    Value::Tuple(items) => {
                        Ok(Value::Mask(items.into_iter().map(Value::test).collect()))
                    }
                    other => Ok(Value::Unknown(other.varies())),
                },
                BuiltinOp::Simd(
                    SimdOp::MaskPrefix
                    | SimdOp::MaskCount
                    | SimdOp::MaskFirst
                    | SimdOp::FromArray
                    | SimdOp::ToArray
                    | SimdOp::Widen
                    | SimdOp::RoundTo
                    | SimdOp::Splat
                    | SimdOp::Compare(_)
                    | SimdOp::Select
                    | SimdOp::Extract
                    | SimdOp::Replace
                    | SimdOp::ReduceWrappingSum
                    | SimdOp::ReduceMin
                    | SimdOp::ReduceMax,
                ) => Ok(Value::Unknown(values.iter().any(Value::varies))),
                BuiltinOp::Simd(SimdOp::ReduceSum)
                    if matches!(call.return_ty, Type::F32 | Type::F64) =>
                {
                    Ok(Value::Unknown(values[0].varies()))
                }
                BuiltinOp::SimdPreferredWidth(_) => Ok(Value::Unknown(false)),
                BuiltinOp::Gpu(op) => match (op, values.as_slice()) {
                    (GpuOp::Groups, [Value::Grid]) => Ok(pair(Var::Nx, Var::Ny)),
                    (GpuOp::Block, [Value::Grid]) => Ok(Value::Block),
                    (GpuOp::Index, [Value::Block]) => Ok(pair(Var::Gx, Var::Gy)),
                    (GpuOp::Lane, [Value::Block]) => Ok(pair(Var::Lx, Var::Ly)),
                    (GpuOp::Len, [Value::Partition(_)]) => Ok(Value::Unknown(false)),
                    (GpuOp::Len, [Value::Span(p)]) => Ok(Value::Num(Affine::var(Var::Length(*p)))),
                    (GpuOp::AsSpan, [v @ Value::Span(_)]) => Ok(v.clone()),
                    (GpuOp::Partition, [Value::Grid, Value::Span(p)]) => Ok(Value::Partition(*p)),
                    (GpuOp::Sync, [Value::Block]) => {
                        state.collective(span)?;
                        Ok(Value::Unknown(false))
                    }
                    (GpuOp::Tabulate(Some(id)), [Value::Block, Value::Tuple(captures)]) => {
                        state.collective(span)?;
                        let mut values = captures.clone();
                        values.extend([
                            Value::Num(Affine::var(Var::Ly)),
                            Value::Num(Affine::var(Var::Lx)),
                        ]);
                        let mut callback = state.clone();
                        // A tabulation callback cannot itself start a collective.
                        callback.divergent = true;
                        self.function(*id, &callback, values, span)?;
                        Ok(Value::Tile)
                    }
                    (
                        GpuOp::MaskedLoad | GpuOp::MaskedStore,
                        [Value::Span(p), Value::Num(base), mask, _],
                    ) => {
                        let width = args
                            .iter()
                            .find(|a| a.parameter == 2)
                            .and_then(|a| b.operand_ty(a.value).mask_width())
                            .and_then(|n| n.as_const_integer())
                            .ok_or_else(outside)?;
                        let tests = match mask {
                            Value::Bool(test) => std::slice::from_ref(test),
                            Value::Mask(tests) => tests.as_slice(),
                            _ => &[],
                        };
                        for lane in 0..width {
                            let mut active = state.clone();
                            if let Some(test) = tests.get(lane as usize) {
                                if *test == Test::Truth(false) {
                                    continue;
                                }
                                test.assume(true, &mut active.domain.facts);
                            }
                            let index = base.add(&Affine::int(lane), 1).ok_or_else(outside)?;
                            self.access(
                                *p,
                                Value::Num(index),
                                *op == GpuOp::MaskedStore,
                                &active,
                                span,
                            )?;
                        }
                        Ok(Value::Unknown(true))
                    }
                    _ => Err(outside()),
                },
                _ => Err(outside()),
            },
            _ => Err(outside()),
        }
    }
}
