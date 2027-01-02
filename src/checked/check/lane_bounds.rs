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
                    "u{bits} subtraction needs left >= right; got {a} and {b}"
                ));
            }
            Shr if b.hi < u128::from(bits) => (a.lo >> b.hi, a.hi >> b.lo),
            Shr => {
                return Err(format!(
                    "u{bits} right shift count {b} must be below {bits}"
                ));
            }
            Div | Rem if b.lo == 0 => return Err(format!("u{bits} divisor {b} must be positive")),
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
            return Err(format!(
                "u{bits} {name} of {a} and {b} permits {hi}, exceeding {max}; widen before the operation or bound the inputs"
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

#[derive(Default)]
struct Flow {
    locals: BTreeMap<mir::LocalId, Range>,
    params: BTreeMap<mir::ValueId, Range>,
}

fn join<K: Ord>(left: &mut BTreeMap<K, Range>, right: &BTreeMap<K, Range>) {
    left.retain(|key, a| {
        let Some(b) = right.get(key) else {
            return false;
        };
        *a = a.join(*b);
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
                .map(Range::full)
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
            let get = |v: mir::ValueId| values[v.index()];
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
            let mut prove = |outcome: std::result::Result<Range, String>| {
                let range = outcome.as_ref().ok().copied();
                checks.insert(inst.id, outcome.map(|_| ()));
                range
            };
            let result = match inst.kind {
                I::Constant(c) => match t.constants[c].value {
                    MirConstantValue::Int(x) if (0..=full.hi as i128).contains(&x) => Some(Range {
                        lo: x as u128,
                        hi: x as u128,
                    }),
                    _ => None,
                },
                I::Acquire(id) => {
                    let p = &body.places[t.accesses[id].place];
                    if p.projections.is_empty() {
                        locals.get(&p.root).copied()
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
                    .and_then(|(a, b)| prove(a.binary(op, b, bits))),
                I::Call(id) => {
                    let call = &t.calls[id];
                    let MirCallTarget::Builtin(MirBuiltinOp::Checked(BuiltinOp::Simd(op))) =
                        call.target
                    else {
                        continue;
                    };
                    match op {
                        SimdOp::Splat | SimdOp::Widen => get(call.args[0].value),
                        SimdOp::Select => get(call.args[1].value)
                            .zip(get(call.args[2].value))
                            .map(|(a, b)| a.join(b)),
                        SimdOp::ExactOrTrap => prove(match get(call.args[0].value) {
                            Some(a) if a.hi <= full.hi => Ok(a),
                            Some(a) => Err(format!(
                                "exact conversion to u{bits} requires at most {}, got {a}",
                                full.hi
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
            values[v.index()] = Some(result.unwrap_or(full));
        }
        for edge in block.terminator.edges(t) {
            if visited.contains(&edge.target) {
                continue;
            }
            let params = body.blocks[edge.target]
                .params
                .iter()
                .zip(&edge.arguments)
                .filter_map(|(&p, &arg)| values[arg.index()].map(|r| (p, r)))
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
