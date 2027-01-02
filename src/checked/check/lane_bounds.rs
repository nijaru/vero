//! Local facts for unsigned arithmetic, independent of launch geometry and
//! placement. One interval covers every lane, even for a symbolic SIMD width.
//! Only the conclusions are shared; they never change host trap semantics.
use super::*;
use crate::mir::{
    self, Idx, InstKind as I, MirBuiltinOp, MirCallTarget, MirConstantValue, StoreTarget,
    verify::Dominators,
};

type Body = mir::Body<Type, mir::Generic>;
pub(super) type Checks = BTreeMap<mir::InstId, std::result::Result<(), String>>;

#[derive(Default)]
pub(super) struct Proofs(BTreeMap<FnId, Checks>);

impl Proofs {
    pub(super) fn for_function(&mut self, id: FnId, body: &Body) -> &Checks {
        self.0.entry(id).or_insert_with(|| analyze(body))
    }
}

// Vero's widest unsigned lane is 64 bits. Both a sum and an entire product
// fit in u128. Never propagate a result past a failed width check.
#[derive(Clone, Copy)]
struct Range {
    lo: u128,
    hi: u128,
}

impl Range {
    fn full(bits: u32) -> Self {
        Self {
            lo: 0,
            hi: (1u128 << bits) - 1,
        }
    }

    fn join(self, other: Self) -> Self {
        Self {
            lo: self.lo.min(other.lo),
            hi: self.hi.max(other.hi),
        }
    }

    fn evidence(self) -> String {
        if self.lo == self.hi {
            format!("value {self}")
        } else {
            format!("conservative range {self}")
        }
    }

    fn binary(self, op: BinaryOp, rhs: Self, bits: u32) -> std::result::Result<Self, String> {
        use BinaryOp::*;
        let max = Self::full(bits).hi;
        let a = self;
        let b = rhs;
        let (lo, hi) = match op {
            BitAnd => (0, a.hi.min(b.hi)),
            Add => (a.lo + b.lo, a.hi + b.hi),
            Mul => (a.lo * b.lo, a.hi * b.hi),
            Sub if a.lo >= b.hi => (a.lo - b.hi, a.hi - b.lo),
            Sub => {
                return Err(format!(
                    "u{bits} subtraction needs left >= right; left {}, right {}",
                    a.evidence(),
                    b.evidence()
                ));
            }
            Shr if b.hi < u128::from(bits) => (a.lo >> b.hi, a.hi >> b.lo),
            Shr => {
                return Err(format!(
                    "u{bits} right shift count must be below {bits}; got {}",
                    b.evidence()
                ));
            }
            Div | Rem if b.lo == 0 => {
                return Err(format!(
                    "u{bits} divisor must be positive; got {}",
                    b.evidence()
                ));
            }
            Div => (a.lo / b.hi, a.hi / b.lo),
            Rem => (0, a.hi.min(b.hi - 1)),
            _ => unreachable!(),
        };
        if hi > max {
            let name = if op == Add {
                "addition"
            } else {
                "multiplication"
            };
            let evidence = if lo == hi {
                format!("value {hi}")
            } else {
                format!("conservative upper bound {hi}")
            };
            let advice = if bits < 64 {
                "widen before the operation or bound the inputs"
            } else {
                "bound the inputs"
            };
            return Err(format!(
                "u{bits} {name} of {a} and {b}: {evidence} exceeds {max}; {advice}"
            ));
        }
        Ok(Self { lo, hi })
    }
}

impl std::fmt::Display for Range {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.lo == self.hi {
            write!(f, "{}", self.lo)
        } else {
            write!(f, "{}..={}", self.lo, self.hi)
        }
    }
}

// A base is an immutable SSA snapshot, never a mutable local. Only equalities
// may be negated: subtracting an upper estimate would underestimate the result.
#[derive(Clone, PartialEq, Eq)]
struct Affine {
    constant: i128,
    terms: BTreeMap<mir::ValueId, i128>,
    exact: bool,
}

impl Affine {
    fn scale(mut self, range: Range) -> Option<Self> {
        let factor = range.hi as i128;
        self.exact &= range.lo == range.hi;
        self.constant = self.constant.checked_mul(factor)?;
        for coeff in self.terms.values_mut() {
            *coeff = coeff.checked_mul(factor)?;
        }
        Some(self)
    }

    fn combine(mut self, rhs: &Self, subtract: bool) -> Option<Self> {
        if subtract && !rhs.exact {
            return None;
        }
        let sign = if subtract { -1 } else { 1 };
        self.exact &= rhs.exact;
        self.constant = self.constant.checked_add(rhs.constant.checked_mul(sign)?)?;
        for (&base, &coeff) in &rhs.terms {
            let sum = self
                .terms
                .get(&base)
                .copied()
                .unwrap_or(0)
                .checked_add(coeff.checked_mul(sign)?)?;
            if sum == 0 {
                self.terms.remove(&base);
            } else {
                self.terms.insert(base, sum);
            }
        }
        (self.terms.len() <= 8).then_some(self)
    }

    fn upper(&self, values: &[Option<Fact>]) -> Option<u128> {
        let mut total = self.constant;
        for (&base, &coeff) in &self.terms {
            let r = values[base.index()].as_ref()?.range;
            let endpoint = if coeff < 0 { r.lo } else { r.hi };
            total = total.checked_add(coeff.checked_mul(endpoint as i128)?)?;
        }
        total.try_into().ok()
    }
}

#[derive(Clone)]
struct Fact {
    range: Range,
    // Keep both tied product bounds: either factor might cancel in a later sum.
    forms: Vec<Affine>,
}

impl Fact {
    fn interval(range: Range) -> Self {
        Self {
            range,
            forms: Vec::new(),
        }
    }

    fn ensure_base(&mut self, v: mir::ValueId) {
        if self.forms.is_empty() {
            let fixed = self.range.lo == self.range.hi;
            self.forms.push(Affine {
                constant: if fixed { self.range.hi as i128 } else { 0 },
                terms: if fixed {
                    BTreeMap::new()
                } else {
                    BTreeMap::from([(v, 1)])
                },
                exact: true,
            });
        }
    }

    fn join(&mut self, other: &Self) {
        self.range = self.range.join(other.range);
        self.forms.retain(|f| other.forms.contains(f));
    }

    fn binary(
        &self,
        op: BinaryOp,
        rhs: &Self,
        bits: u32,
        values: &[Option<Fact>],
    ) -> std::result::Result<Self, String> {
        // Correlation refines a successful operation, never excuses a failed check.
        let mut out = Self::interval(self.range.binary(op, rhs.range, bits)?);
        if out.range.lo == out.range.hi {
            return Ok(out);
        }
        let mut consider = |candidate: Option<Affine>| {
            let Some(form) = candidate else { return };
            let Some(hi) = form.upper(values) else { return };
            if hi < out.range.hi {
                out.range.hi = hi;
                out.forms.clear();
            }
            if hi == out.range.hi && out.forms.len() < 2 && !out.forms.contains(&form) {
                out.forms.push(form);
            }
        };
        match op {
            BinaryOp::Add | BinaryOp::Sub => {
                for a in &self.forms {
                    for b in &rhs.forms {
                        consider(a.clone().combine(b, op == BinaryOp::Sub));
                    }
                }
            }
            BinaryOp::Mul => {
                for (a, b) in [(self, rhs), (rhs, self)] {
                    // For a constant factor, scaling the other operand is exact
                    // and preserves its terms instead of replacing it by its max.
                    if a.range.lo == a.range.hi {
                        continue;
                    }
                    for form in &a.forms {
                        consider(form.clone().scale(b.range));
                    }
                }
            }
            _ => (),
        }
        Ok(out)
    }
}

#[derive(Default)]
struct Flow {
    locals: BTreeMap<mir::LocalId, Fact>,
    params: BTreeMap<mir::ValueId, Fact>,
}

fn join<K: Ord>(left: &mut BTreeMap<K, Fact>, right: &BTreeMap<K, Fact>) {
    left.retain(|key, a| {
        let Some(b) = right.get(key) else {
            return false;
        };
        a.join(b);
        true
    });
}

fn analyze(body: &Body) -> Checks {
    let t = &body.semantics;
    let dom = Dominators::compute(body);
    let mut checks = Checks::new();
    let mut incoming = BTreeMap::<mir::BlockId, Flow>::new();
    let mut visited = BTreeSet::new();
    let mut values: Vec<_> = body
        .values
        .iter()
        .map(|v| {
            v.ty.as_value()
                .and_then(Type::unsigned_lane_bits)
                .map(|bits| Fact::interval(Range::full(bits)))
        })
        .collect();
    for &bb in dom.reverse_postorder() {
        // A backedge can carry an arbitrary new value, and a loop may also
        // execute zero times. Widen at the header instead of guessing a trip count.
        let mut flow = incoming.remove(&bb).unwrap_or_default();
        if dom.predecessors(bb).iter().any(|p| !visited.contains(p)) {
            flow = Flow::default();
        }
        visited.insert(bb);
        for (v, range) in flow.params {
            values[v.index()] = Some(range);
        }
        let mut locals = flow.locals;
        let block = &body.blocks[bb];
        for inst in &block.instructions {
            let get = |v: mir::ValueId| {
                let mut fact = values[v.index()].clone()?;
                fact.ensure_base(v);
                Some(fact)
            };
            match inst.kind {
                I::Store(id) => {
                    let store = &t.stores[id];
                    let place = match store.target {
                        StoreTarget::Place(p) => &body.places[p],
                        StoreTarget::Address(v) => {
                            if let Some(place) = body.operand_place(v) {
                                locals.remove(&place.root);
                            }
                            continue;
                        }
                    };
                    locals.remove(&place.root);
                    if place.projections.is_empty()
                        && store.op.is_none()
                        && let Some(r) = get(store.value)
                    {
                        locals.insert(place.root, r);
                    }
                    continue;
                }
                I::AddressOf(p)
                | I::MakeSpan {
                    place: p,
                    mutable: true,
                } => {
                    locals.remove(&body.places[p].root);
                }
                I::StoreIndex { base, .. } => {
                    if let Some(p) = body.operand_place(base) {
                        locals.remove(&p.root);
                    }
                }
                I::Acquire(id)
                    if matches!(
                        t.accesses[id].acquisition,
                        Acquisition::Mut | Acquisition::MutSpan
                    ) =>
                {
                    locals.remove(&body.places[t.accesses[id].place].root);
                    continue;
                }
                I::Call(id) => {
                    for arg in &t.calls[id].args {
                        if matches!(arg.acquisition, Acquisition::Mut | Acquisition::MutSpan)
                            && let Some(p) = body.operand_place(arg.value)
                        {
                            locals.remove(&p.root);
                        }
                    }
                }
                _ => (),
            }
            let Some(v) = inst.result else { continue };
            let Some(bits) = body.values[v]
                .ty
                .as_value()
                .and_then(Type::unsigned_lane_bits)
            else {
                continue;
            };
            let full = Range::full(bits);
            let mut prove = |outcome: std::result::Result<Fact, String>| {
                checks.insert(inst.id, outcome.as_ref().map(|_| ()).map_err(Clone::clone));
                outcome.ok()
            };
            let result = match inst.kind {
                I::Constant(c) => match t.constants[c].value {
                    MirConstantValue::Int(x) if (0..=full.hi as i128).contains(&x) => {
                        Some(Fact::interval(Range {
                            lo: x as u128,
                            hi: x as u128,
                        }))
                    }
                    _ => None,
                },
                I::Acquire(id) => {
                    let p = &body.places[t.accesses[id].place];
                    if p.projections.is_empty() {
                        let fact = locals.entry(p.root).or_insert_with(|| Fact::interval(full));
                        fact.ensure_base(v);
                        Some(fact.clone())
                    } else {
                        None
                    }
                }
                I::Binary(
                    op @ (BinaryOp::Add
                    | BinaryOp::Sub
                    | BinaryOp::Mul
                    | BinaryOp::Div
                    | BinaryOp::Rem
                    | BinaryOp::Shr
                    | BinaryOp::BitAnd),
                    a,
                    b,
                ) => get(a)
                    .zip(get(b))
                    .and_then(|(a, b)| prove(a.binary(op, &b, bits, &values))),
                I::Call(id) => {
                    let call = &t.calls[id];
                    let MirCallTarget::Builtin(MirBuiltinOp::Checked(BuiltinOp::Simd(op))) =
                        call.target
                    else {
                        continue;
                    };
                    match op {
                        SimdOp::Splat | SimdOp::Widen => get(call.args[0].value),
                        SimdOp::Select => get(call.args[1].value).zip(get(call.args[2].value)).map(
                            |(mut a, b)| {
                                a.join(&b);
                                a
                            },
                        ),
                        SimdOp::ExactOrTrap => prove(match get(call.args[0].value) {
                            Some(a) if a.range.hi <= full.hi => Ok(a),
                            Some(a) if a.range.lo == a.range.hi => Err(format!(
                                "exact conversion to u{bits}: value {} exceeds {}",
                                a.range, full.hi
                            )),
                            Some(a) => Err(format!(
                                "cannot prove exact conversion to u{bits}: {} does not fit in {full}",
                                a.range.evidence()
                            )),
                            None => Err(format!(
                                "exact conversion to u{bits} requires a proven input in {full}"
                            )),
                        }),
                        _ => None,
                    }
                }
                _ => None,
            };
            values[v.index()] = Some(result.unwrap_or_else(|| Fact::interval(full)));
        }
        for edge in block.terminator.edges(t) {
            if visited.contains(&edge.target) {
                continue;
            }
            let params = body.blocks[edge.target]
                .params
                .iter()
                .zip(&edge.arguments)
                .filter_map(|(&p, &arg)| values[arg.index()].clone().map(|r| (p, r)))
                .collect();
            incoming
                .entry(edge.target)
                .and_modify(|prev| {
                    join(&mut prev.locals, &locals);
                    join(&mut prev.params, &params);
                })
                .or_insert_with(|| Flow {
                    locals: locals.clone(),
                    params,
                });
        }
    }
    checks
}
