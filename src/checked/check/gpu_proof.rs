//! Direct-kernel operational, participation, and access proofs. Calls use
//! resolved function identities and checked argument effects, never source.
use super::gpu_affine::{Affine, Domain, Test, Var, disjoint};
use super::*;
use crate::checked::gpu::{Admission, GpuOp, GpuType};
use CheckedExprKind as C;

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
    divergent: bool,
    returned: bool,
    partial_return: bool,
    partition_binding: Option<LocalId>,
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
    stack: Vec<FnId>,
    effects: Vec<Effect>,
    partitioned: BTreeSet<usize>,
    steps: usize,
}

pub(super) fn check(program: &mut CheckedProgram) -> Result<()> {
    let mut facts = vec![];
    for (&id, meta) in &program.gpu.kernels {
        let f = &program.functions[id.0];
        let mut proof = Proof {
            program,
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
        for local in &f.locals {
            self.storage(&f.generics, &local.ty, local.span)?;
        }
        self.storage(&f.generics, &f.return_ty, f.span)?;
        let mut state = State {
            domain: caller.domain.clone(),
            locals: vec![Value::Unknown(true); f.locals.len()],
            divergent: caller.divergent,
            returned: false,
            partial_return: false,
            partition_binding: None,
            consts: caller.consts.clone(),
        };
        for (param, value) in f.params.iter().zip(args) {
            state.locals[param.local.0] = value;
        }
        self.stack.push(id);
        let value = self.block(&f.body, &mut state);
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
            Type::Param(_) if transfer::facts(self.program, env, ty).transfer => Ok(()),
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

    fn block(&mut self, b: &CheckedBlock, state: &mut State) -> Result<Value> {
        for stmt in &b.statements {
            if state.returned {
                return Ok(Value::Unknown(true));
            }
            match stmt {
                CheckedStmt::Bind {
                    pattern,
                    value,
                    otherwise: None,
                } => {
                    let value = self.expr(value, state)?;
                    Self::bind(pattern, value, state)?;
                }
                CheckedStmt::Assign { place, op, value } => {
                    if state
                        .partition_binding
                        .is_some_and(|binding| place.root < binding)
                        && place
                            .projections
                            .iter()
                            .all(|p| matches!(p, Projection::Field(_)))
                    {
                        return Err(invalid(
                            place.span,
                            "a GPU lane partition cannot carry a reassigned outer binding between visits",
                        ));
                    }
                    let rhs = self.expr(value, state)?;
                    if let Some(slot) = Self::local_slot(place, &mut state.locals) {
                        let value = if let Some(op) = op {
                            self.arithmetic(
                                *op,
                                &place.ty,
                                slot.clone(),
                                rhs,
                                &state.domain,
                                place.span,
                            )?
                        } else {
                            rhs
                        };
                        if matches!(
                            value,
                            Value::Span(_)
                                | Value::Partition(_)
                                | Value::Grid
                                | Value::Block
                                | Value::Tile
                        ) {
                            return Err(invalid(
                                place.span,
                                "GPU descriptor reassignment is not supported",
                            ));
                        }
                        *slot = value;
                    } else {
                        // One evaluated address covers both halves of a compound
                        // assignment: the write already conflicts with all accesses.
                        let lhs = self.place(place, true, state)?;
                        if let Some(op) = op {
                            self.arithmetic(*op, &place.ty, lhs, rhs, &state.domain, place.span)?;
                        }
                    }
                }
                CheckedStmt::Expression(e) => {
                    let value = self.expr(e, state)?;
                    if state.returned {
                        return Ok(value);
                    }
                }
                _ => {
                    return Err(invalid(
                        b.span,
                        "statement is outside the GPU operational ceiling",
                    ));
                }
            }
        }
        b.tail
            .as_deref()
            .map_or(Ok(Value::Unknown(false)), |e| self.expr(e, state))
    }

    fn bind(pattern: &CheckedPattern, value: Value, state: &mut State) -> Result<()> {
        match (&pattern.kind, value) {
            (CheckedPatternKind::Bind(id), v) => state.locals[id.0] = v,
            (CheckedPatternKind::Tuple(items), Value::Tuple(vals)) => {
                for (p, v) in items.iter().zip(vals) {
                    Self::bind(p, v, state)?;
                }
            }
            (CheckedPatternKind::Wildcard, _) => (),
            _ => {
                return Err(invalid(
                    pattern.span,
                    "GPU binding requires a scalar, descriptor, or known tuple",
                ));
            }
        }
        Ok(())
    }

    // Local projections update the same fact tree that reads walk. Indexed
    // device accesses are effects, not changes to the descriptor itself.
    fn local_slot<'a>(place: &CheckedPlace, locals: &'a mut [Value]) -> Option<&'a mut Value> {
        let mut slot = &mut locals[place.root.0];
        for projection in &place.projections {
            let (Value::Tuple(items), Projection::Field(i)) = (slot, projection) else {
                return None;
            };
            slot = &mut items[*i];
        }
        Some(slot)
    }

    fn place(&mut self, place: &CheckedPlace, write: bool, state: &mut State) -> Result<Value> {
        let mut root = state.locals[place.root.0].clone();
        for p in &place.projections {
            root = self.project(root, p, write, state, place.span)?;
        }
        Ok(root)
    }

    fn project(
        &mut self,
        root: Value,
        p: &Projection,
        write: bool,
        state: &mut State,
        span: Span,
    ) -> Result<Value> {
        match (root, p) {
            (Value::Tuple(items), Projection::Field(i)) => Ok(items[*i].clone()),
            (Value::Span(param), Projection::Index(index)) => {
                let index = self.expr(index, state)?;
                self.access(param, index, write, state, span)?;
                Ok(Value::Unknown(true))
            }
            (Value::Tile, Projection::Index(i)) if !write => {
                self.expr(i, state)?;
                Ok(Value::Tile)
            }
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

    fn expr(&mut self, e: &CheckedExpr, state: &mut State) -> Result<Value> {
        self.tick(e.span)?;
        if self.program.unsafe_blocks.contains(&e.id) {
            return Err(invalid(
                e.span,
                "unsafe is outside the GPU operational ceiling",
            ));
        }
        let outside = || invalid(e.span, "operation is outside the GPU operational ceiling");
        let constant = |c: &Constant| match c {
            Constant::Integer(n) => Ok(Value::Num(Affine::int(*n))),
            Constant::Bool(b) => Ok(Value::Bool(Test::Truth(*b))),
            Constant::Float(_) => Ok(Value::Unknown(false)),
            _ => Err(outside()),
        };
        match &e.kind {
            C::Literal(c) => constant(c),
            C::Const(id) => constant(&self.program.consts[id.0].value),
            C::ConstParam(i) => Ok(state
                .consts
                .get(i)
                .cloned()
                .unwrap_or(Value::Unknown(false))),
            C::Place(p) => {
                let value = self.place(p, false, state)?;
                if self.program.gpu.kind(&e.ty).is_none() && matches!(value, Value::Tile) {
                    return Ok(Value::Unknown(true));
                }
                Ok(value)
            }
            C::Project(base, p) => {
                let value = self.expr(base, state)?;
                let value = self.project(value, p, false, state, e.span)?;
                if self.program.gpu.kind(&e.ty).is_none() && matches!(value, Value::Tile) {
                    return Ok(Value::Unknown(true));
                }
                Ok(value)
            }
            C::Tuple(items) => Ok(Value::Tuple(
                items
                    .iter()
                    .map(|e| self.expr(e, state))
                    .collect::<Result<_>>()?,
            )),
            C::Block(b) => self.block(b, state),
            C::Unary(op, a) => {
                let v = self.expr(a, state)?;
                match op {
                    UnaryOp::Not => Ok(Value::Bool(Test::Not(Box::new(v.test())))),
                    UnaryOp::BitNot => Ok(Value::Unknown(v.varies())),
                    UnaryOp::Negate if matches!(e.ty, Type::F32 | Type::F64) => {
                        Ok(Value::Unknown(v.varies()))
                    }
                    UnaryOp::Negate => self.arithmetic(
                        BinaryOp::Sub,
                        &e.ty,
                        Value::Num(Affine::int(0)),
                        v,
                        &state.domain,
                        e.span,
                    ),
                }
            }
            C::Binary(op @ (BinaryOp::And | BinaryOp::Or), a, b) => {
                let left = self.expr(a, state)?;
                let mut rhs = state.clone();
                rhs.partial_return = false;
                let t = left.clone().test();
                rhs.divergent |= t.varies();
                t.assume(*op == BinaryOp::And, &mut rhs.domain.facts);
                let right = self.expr(b, &mut rhs)?;
                if rhs.returned || rhs.partial_return {
                    state.divergent |= t.varies() || rhs.divergent;
                    state.partial_return = true;
                }
                for (prior, after) in state.locals.iter_mut().zip(rhs.locals) {
                    *prior = prior.clone().join(after, t.varies());
                }
                Ok(binary(*op, left, right))
            }
            C::Binary(op, a, b) => {
                let left = self.expr(a, state)?;
                let right = self.expr(b, state)?;
                self.arithmetic(*op, &a.ty, left, right, &state.domain, e.span)
            }
            C::If(c, yes, no, _) => {
                let CheckedCondition::Value(c) = c.as_ref() else {
                    return Err(outside());
                };
                let test = self.expr(c, state)?.test();
                let (mut y, mut n) = (state.clone(), state.clone());
                y.partial_return = false;
                n.partial_return = false;
                y.divergent |= test.varies();
                n.divergent |= test.varies();
                test.assume(true, &mut y.domain.facts);
                test.assume(false, &mut n.domain.facts);
                let a = self.block(yes, &mut y)?;
                let b = no
                    .as_deref()
                    .map_or(Ok(Value::Unknown(false)), |e| self.expr(e, &mut n))?;
                match (y.returned, n.returned) {
                    (false, true) => {
                        *state = y;
                        state.partial_return = true;
                        Ok(a)
                    }
                    (true, false) => {
                        *state = n;
                        state.partial_return = true;
                        Ok(b)
                    }
                    (true, true) => {
                        state.returned = true;
                        Ok(a.join(b, test.varies()))
                    }
                    (false, false) => {
                        // Both arms reconverge, unless one contains a partial
                        // return of its own. The branch mask alone is transient.
                        state.divergent |=
                            (y.partial_return && y.divergent) || (n.partial_return && n.divergent);
                        state.partial_return |= y.partial_return || n.partial_return;
                        for ((v, y), n) in state.locals.iter_mut().zip(y.locals).zip(n.locals) {
                            *v = y.join(n, test.varies());
                        }
                        Ok(a.join(b, test.varies()))
                    }
                }
            }
            C::Transfer {
                exit: Exit::Return,
                value,
                ..
            } => {
                let value = value
                    .as_deref()
                    .map_or(Ok(Value::Unknown(false)), |e| self.expr(e, state))?;
                state.returned = true;
                // A uniformly returned tile retains its checked workgroup shape.
                // The caller still discards summaries with partial returns.
                if matches!(value, Value::Tile) && !state.divergent {
                    return Ok(value);
                }
                // A helper with explicit early returns has no single affine
                // return summary. Do not infer one from its fallthrough path.
                Ok(Value::Unknown(value.varies() || state.divergent))
            }
            C::Call(target, args) => self.call(target, args, state, e),
            C::Loop(_, head, body, _) => {
                // Comptime ranges expand after checking. Prove each iteration
                // here with the same induction facts as an ordinary range.
                let (pat, source) = match head.as_ref() {
                    CheckedLoopHead::For(p, s) if matches!(p.kind, CheckedPatternKind::Bind(_)) => {
                        (p, s)
                    }
                    CheckedLoopHead::ComptimeFor(p, s) if matches!(s.kind, C::Range { .. }) => {
                        (p, s)
                    }
                    _ => return Err(outside()),
                };
                if let C::Range {
                    inclusive,
                    start: Some(start),
                    end: Some(end),
                } = &source.kind
                {
                    return self.bounded_range(pat, start, end, *inclusive, body, state);
                }
                let C::Call(CallTarget::Builtin(BuiltinOp::Gpu(GpuOp::Partition)), _) =
                    &source.kind
                else {
                    return Err(outside());
                };
                let Value::Partition(param) = self.expr(source, state)? else {
                    return Err(outside());
                };
                self.partitioned.insert(param);
                self.record_effect(Effect {
                    param,
                    index: None,
                    domain: state.domain.clone(),
                    write: true,
                    span: source.span,
                })?;
                let mut inner = state.clone();
                inner.divergent = true; // lane partitions can have differing sizes
                inner.partial_return = false;
                let CheckedPatternKind::Bind(binding) = pat.kind else {
                    return Err(outside());
                };
                inner.partition_binding = Some(binding);
                Self::bind(pat, Value::Unknown(true), &mut inner)?;
                self.block(body, &mut inner)?;
                if inner.returned || inner.partial_return {
                    return Err(invalid(
                        body.span,
                        "return from a GPU lane partition is not supported",
                    ));
                }
                for (a, b) in state.locals.iter_mut().zip(inner.locals) {
                    *a = a.clone().join(b, true);
                }
                Ok(Value::Unknown(false))
            }
            _ => Err(outside()),
        }
    }

    fn bounded_range(
        &mut self,
        pattern: &CheckedPattern,
        start: &CheckedExpr,
        end: &CheckedExpr,
        inclusive: bool,
        body: &CheckedBlock,
        state: &mut State,
    ) -> Result<Value> {
        let lo = self.expr(start, state)?;
        let hi = self.expr(end, state)?;
        let unproved = || {
            invalid(
                start.span,
                "GPU for range needs a small, statically checked trip count",
            )
        };
        let (Value::Num(lo), Value::Num(hi)) = (lo, hi) else {
            return Err(unproved());
        };
        let lo = lo.as_int().ok_or_else(unproved)?;
        let hi = hi
            .as_int()
            .and_then(|n| n.checked_add(i128::from(inclusive)))
            .ok_or_else(unproved)?;
        if hi.saturating_sub(lo) > 64 {
            return Err(unproved());
        }
        let prior_return = state.partial_return;
        // Visit each bounded iteration in order, retaining loop-carried facts.
        for i in lo..hi {
            state.partial_return = false;
            Self::bind(pattern, Value::Num(Affine::int(i)), state)?;
            self.block(body, state)?;
            if state.returned || state.partial_return {
                return Err(invalid(
                    body.span,
                    "return from a bounded GPU loop is not supported",
                ));
            }
        }
        state.partial_return = prior_return;
        Ok(Value::Unknown(false))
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
        target: &CallTarget,
        args: &[CheckedArgument],
        state: &mut State,
        e: &CheckedExpr,
    ) -> Result<Value> {
        let mut values = vec![Value::Unknown(true); args.len()];
        for arg in args {
            values[arg.parameter] = self.expr_argument(&arg.value, state)?;
            if matches!(arg.acquisition, Acquisition::Mut | Acquisition::MutSpan)
                && let C::Place(place) = &arg.value.kind
                && let Some(slot) = Self::local_slot(place, &mut state.locals)
                && !matches!(slot, Value::Span(_))
            {
                *slot = Value::Unknown(true);
            }
        }
        let pair =
            |a, b| Value::Tuple(vec![Value::Num(Affine::var(a)), Value::Num(Affine::var(b))]);
        let outside = || invalid(e.span, "call is outside the GPU operational ceiling");
        match target {
            CallTarget::Function(id, types) => {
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
                self.function(*id, &caller, values, e.span)
            }
            CallTarget::TraitMethod {
                trait_id,
                method_index,
                ..
            } => {
                let method = &self.program.traits[trait_id.0].methods[*method_index];
                let env = &self.program.functions[self.stack.last().unwrap().0].generics;
                let transfer = |ty| transfer::facts(self.program, env, ty).transfer;
                if !method.portable
                    || method.result_header_err.is_some()
                    || method
                        .params
                        .iter()
                        .any(|p| p.intent.access() == ParamIntent::Mut)
                    || !args.iter().all(|a| transfer(&a.value.ty))
                    || !transfer(&e.ty)
                {
                    return Err(outside());
                }
                // A portable witness over Transfer values cannot touch device
                // regions or collectives. Keep no affine facts about its result.
                Ok(Value::Unknown(values.iter().any(Value::varies)))
            }
            CallTarget::Builtin(BuiltinOp::IndexWiden) => Ok(values.remove(0)),
            CallTarget::Builtin(
                BuiltinOp::MulAdd | BuiltinOp::Integer(_) | BuiltinOp::ToBits | BuiltinOp::FromBits,
            ) => Ok(Value::Unknown(values.iter().any(Value::varies))),
            CallTarget::Builtin(BuiltinOp::Simd(SimdOp::MaskFrom)) => match values.remove(0) {
                Value::Tuple(mut items) if e.ty == Type::Bool && items.len() == 1 => {
                    Ok(items.remove(0))
                }
                Value::Tuple(items) => {
                    Ok(Value::Mask(items.into_iter().map(Value::test).collect()))
                }
                other => Ok(Value::Unknown(other.varies())),
            },
            CallTarget::Builtin(BuiltinOp::Simd(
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
            )) => Ok(Value::Unknown(values.iter().any(Value::varies))),
            CallTarget::Builtin(BuiltinOp::Simd(SimdOp::ReduceSum))
                if matches!(e.ty, Type::F32 | Type::F64) =>
            {
                Ok(Value::Unknown(values[0].varies()))
            }
            CallTarget::Builtin(BuiltinOp::SimdPreferredWidth(_)) => Ok(Value::Unknown(false)),
            CallTarget::Builtin(BuiltinOp::Gpu(op)) => match (op, values.as_slice()) {
                (GpuOp::Groups, [Value::Grid]) => Ok(pair(Var::Nx, Var::Ny)),
                (GpuOp::Block, [Value::Grid]) => Ok(Value::Block),
                (GpuOp::Index, [Value::Block]) => Ok(pair(Var::Gx, Var::Gy)),
                (GpuOp::Lane, [Value::Block]) => Ok(pair(Var::Lx, Var::Ly)),
                (GpuOp::Len, [Value::Span(p)]) => Ok(Value::Num(Affine::var(Var::Length(*p)))),
                (GpuOp::AsSpan, [v @ Value::Span(_)]) => Ok(v.clone()),
                (GpuOp::Partition, [Value::Grid, Value::Span(p)]) => Ok(Value::Partition(*p)),
                (GpuOp::Sync | GpuOp::Tabulate(_), _) if state.divergent => Err(invalid(
                    e.span,
                    "GPU collective requires workgroup-uniform participation; lane-varying control can bypass it",
                )),
                (GpuOp::Sync, [Value::Block]) => Ok(Value::Unknown(false)),
                (GpuOp::Tabulate(Some(id)), [Value::Block, _]) => {
                    let C::Closure(captures) = &args[1].value.kind else {
                        return Err(outside());
                    };
                    let mut values = vec![];
                    for cap in captures {
                        if cap.intent.access() != ParamIntent::Read {
                            return Err(invalid(
                                cap.value.span,
                                "tabulate captures must be read-only",
                            ));
                        }
                        values.push(self.expr(&cap.value, state)?);
                    }
                    values.extend([
                        Value::Num(Affine::var(Var::Ly)),
                        Value::Num(Affine::var(Var::Lx)),
                    ]);
                    let mut callback = state.clone();
                    // A tabulation callback cannot itself start a collective.
                    callback.divergent = true;
                    self.function(*id, &callback, values, e.span)?;
                    Ok(Value::Tile)
                }
                (
                    GpuOp::MaskedLoad | GpuOp::MaskedStore,
                    [Value::Span(p), Value::Num(base), mask, _],
                ) => {
                    let width = args
                        .iter()
                        .find(|a| a.parameter == 2)
                        .and_then(|a| a.value.ty.mask_width())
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
                            e.span,
                        )?;
                    }
                    Ok(Value::Unknown(true))
                }
                _ => Err(outside()),
            },
            _ => Err(outside()),
        }
    }

    fn expr_argument(&mut self, e: &CheckedExpr, state: &mut State) -> Result<Value> {
        match &e.kind {
            C::Closure(_) => Ok(Value::Unknown(false)),
            C::Array(items) => Ok(Value::Tuple(
                items
                    .iter()
                    .map(|item| self.expr(item, state))
                    .collect::<Result<_>>()?,
            )),
            _ => self.expr(e, state),
        }
    }
}
