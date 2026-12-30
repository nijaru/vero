//! An affine relation between a device address and the executing lane.
use super::*;

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(super) enum Var {
    Gx,
    Gy,
    Lx,
    Ly,
    Nx,
    Ny,
    Length(usize),
    Const(usize),
    /// A checked mixed-radix lane coordinate: y * cols + x (or x * rows + y).
    FlatRowMajor,
    FlatColumnMajor,
    TileCells,
}
pub(super) const AXES: [Var; 4] = [Var::Gx, Var::Gy, Var::Lx, Var::Ly];
/// Runtime dispatch bounds each grid axis and total lanes before admission.
pub(super) const MAX_GROUPS: i128 = u32::MAX as i128;

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(super) struct Affine {
    pub constant: i128,
    pub terms: BTreeMap<Var, i128>,
}

impl Affine {
    pub fn int(constant: i128) -> Self {
        Self {
            constant,
            terms: BTreeMap::new(),
        }
    }
    pub fn var(v: Var) -> Self {
        Self {
            constant: 0,
            terms: BTreeMap::from([(v, 1)]),
        }
    }
    pub fn as_int(&self) -> Option<i128> {
        self.terms.is_empty().then_some(self.constant)
    }
    pub fn varies(&self) -> bool {
        self.terms.keys().any(|v| {
            matches!(
                v,
                Var::Lx | Var::Ly | Var::FlatRowMajor | Var::FlatColumnMajor
            )
        })
    }
    pub fn add(&self, other: &Self, sign: i128) -> Option<Self> {
        let mut out = self.clone();
        out.constant = out
            .constant
            .checked_add(other.constant.checked_mul(sign)?)?;
        for (&v, &coef) in &other.terms {
            let sum = out
                .terms
                .get(&v)
                .copied()
                .unwrap_or(0)
                .checked_add(coef.checked_mul(sign)?)?;
            if sum == 0 {
                out.terms.remove(&v);
            } else {
                out.terms.insert(v, sum);
            }
        }
        Some(out)
    }
    pub fn scale(&self, factor: i128) -> Option<Self> {
        if factor == 0 {
            return Some(Self::int(0));
        }
        Some(Self {
            constant: self.constant.checked_mul(factor)?,
            terms: self
                .terms
                .iter()
                .map(|(&v, &c)| Some((v, c.checked_mul(factor)?)))
                .collect::<Option<_>>()?,
        })
    }
    pub fn interval(&self, bounds: impl Fn(Var) -> (i128, i128)) -> Option<(i128, i128)> {
        let mut range = (self.constant, self.constant);
        for (&v, &c) in &self.terms {
            let (lo, hi) = bounds(v);
            let a = lo.checked_mul(c)?;
            let b = hi.checked_mul(c)?;
            range.0 = range.0.checked_add(a.min(b))?;
            range.1 = range.1.checked_add(a.max(b))?;
        }
        Some(range)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Test {
    Compare(BinaryOp, Affine, Affine),
    And(Box<Self>, Box<Self>),
    Or(Box<Self>, Box<Self>),
    Not(Box<Self>),
    Truth(bool),
    Unknown(bool),
}

impl Test {
    pub fn exact(&self) -> bool {
        match self {
            Self::And(a, b) | Self::Or(a, b) => a.exact() && b.exact(),
            Self::Not(a) => a.exact(),
            Self::Unknown(_) => false,
            _ => true,
        }
    }

    pub fn varies(&self) -> bool {
        match self {
            Self::Compare(_, a, b) => a.varies() || b.varies(),
            Self::And(a, b) | Self::Or(a, b) => a.varies() || b.varies(),
            Self::Not(a) => a.varies(),
            Self::Truth(_) => false,
            Self::Unknown(v) => *v,
        }
    }

    pub fn assume(&self, truth: bool, facts: &mut Vec<Affine>) {
        use BinaryOp::*;
        match self {
            Self::And(a, b) if truth => {
                a.assume(true, facts);
                b.assume(true, facts);
            }
            Self::Or(a, b) if !truth => {
                a.assume(false, facts);
                b.assume(false, facts);
            }
            Self::Not(a) => a.assume(!truth, facts),
            Self::Compare(op, a, b) => {
                let mut le = |a: &Affine, b: &Affine, strict: bool| {
                    if let Some(mut diff) = a.add(b, -1)
                        && let Some(constant) = diff.constant.checked_add(i128::from(strict))
                    {
                        diff.constant = constant;
                        facts.push(diff);
                    }
                };
                match (op, truth) {
                    (Lt, true) | (Ge, false) => le(a, b, true),
                    (Le, true) | (Gt, false) => le(a, b, false),
                    (Gt, true) | (Le, false) => le(b, a, true),
                    (Ge, true) | (Lt, false) => le(b, a, false),
                    (Eq, true) | (Ne, false) => {
                        le(a, b, false);
                        le(b, a, false);
                    }
                    _ => (),
                }
            }
            _ => (),
        }
    }
}

#[derive(Clone, Debug)]
pub(super) struct Domain {
    pub shape: [Type; 2],
    // Each fact is an inequality of the form affine <= 0.
    pub facts: Vec<Affine>,
}

impl Domain {
    fn baseline(&self, v: Var) -> (i128, i128) {
        let [r, c] = self
            .shape
            .each_ref()
            .map(|d| d.as_const_integer().unwrap_or(MAX_GROUPS));
        let mut b = match v {
            Var::Gx => (0, self.baseline(Var::Nx).1.saturating_sub(1)),
            Var::Gy => (0, self.baseline(Var::Ny).1.saturating_sub(1)),
            Var::Nx | Var::Ny => (1, MAX_GROUPS),
            Var::Lx => (0, c - 1),
            Var::Ly => (0, r - 1),
            Var::Length(_) => (0, i64::MAX.into()),
            // Group admission caps total threads by a hardware u32 limit.
            Var::FlatRowMajor | Var::FlatColumnMajor => (0, MAX_GROUPS - 1),
            Var::TileCells => (1, MAX_GROUPS),
            Var::Const(i)
                if self
                    .shape
                    .iter()
                    .any(|d| matches!(d, Type::Const(e) if e.kind == ConstExprKind::Param(i))) =>
            {
                (1, MAX_GROUPS)
            }
            Var::Const(_) => (i64::MIN.into(), i64::MAX.into()),
        };
        for fact in &self.facts {
            if let Some((&var, &factor)) = fact.terms.first_key_value()
                && fact.terms.len() == 1
                && var == v
            {
                tighten(&mut b, fact.constant, factor);
            }
        }
        b
    }

    pub fn bound(&self, v: Var) -> (i128, i128) {
        let mut range = self.baseline(v);
        // Isolate an axis using the least possible contribution of the
        // others. For example, g * 2 + lane < 5 proves g <= 2 without
        // relying on a separate early exit for excess groups.
        for fact in &self.facts {
            let Some(&coef) = fact.terms.get(&v) else {
                continue;
            };
            if fact.terms.len() == 1 {
                continue;
            }
            let Some((min, _)) = fact.interval(|axis| {
                if axis == v {
                    (0, 0)
                } else {
                    self.baseline(axis)
                }
            }) else {
                continue;
            };
            tighten(&mut range, min, coef);
        }
        if range.0 <= range.1 { range } else { (0, -1) }
    }

    pub fn interval(&self, value: &Affine) -> Option<(i128, i128)> {
        value.interval(|v| self.bound(v))
    }

    pub fn nonpositive(&self, value: &Affine) -> bool {
        let bounded = |n: &Affine| self.interval(n).is_some_and(|(_, max)| max <= 0);
        if bounded(value)
            || self
                .facts
                .iter()
                .any(|fact| value.add(fact, -1).as_ref().is_some_and(bounded))
        {
            return true;
        }
        // Keep each guarded coordinate intact: bounding block and lane
        // separately loses the partial last tile. Subtracting a positive
        // multiple of a nonpositive fact only increases the upper bound.
        // Cancel whole groups of terms, e.g. width * y and then x.
        let mut rest = value.clone();
        while rest.terms.len() >= 2 {
            // Prefer the tightest bound, e.g. the inner border guard over
            // the earlier whole-grid guard. Each step removes at least two terms.
            let best = self
                .facts
                .iter()
                .filter(|f| f.terms.len() >= 2)
                .filter_map(|fact| {
                    let (axis, coef) = fact.terms.first_key_value()?;
                    let scale = rest.terms.get(axis)?.checked_div(*coef)?;
                    if scale <= 0 {
                        return None;
                    }
                    let next = rest.add(fact, -scale)?;
                    if next.terms.len() + fact.terms.len() != rest.terms.len() {
                        return None;
                    }
                    Some((self.interval(&next)?.1, next))
                })
                .min_by_key(|(max, _)| *max);
            let Some((max, next)) = best else { break };
            if max <= 0 {
                return true;
            }
            rest = next;
        }
        false
    }

    pub fn in_span(&self, index: &Affine, span: usize) -> bool {
        let lower = index.scale(-1);
        let upper = index
            .add(&Affine::var(Var::Length(span)), -1)
            .and_then(|i| i.add(&Affine::int(1), 1));
        lower.is_some_and(|i| self.nonpositive(&i))
            && (upper.is_some_and(|i| self.nonpositive(&i))
                || ([Var::FlatRowMajor, Var::FlatColumnMajor]
                    .into_iter()
                    .any(|v| *index == Affine::var(v))
                    && Affine::var(Var::TileCells)
                        .add(&Affine::var(Var::Length(span)), -1)
                        .is_some_and(|i| self.nonpositive(&i))))
    }

    /// Enumerate only a small, statically bounded rectangular superset. Keep
    /// coordinates, not just addresses, to distinguish same-lane accesses.
    pub fn lanes(&self, index: &Affine) -> Option<Vec<(i128, [i128; 4])>> {
        if index.terms.keys().any(|v| !AXES.contains(v)) {
            return None;
        }
        let bounds = AXES.map(|axis| self.bound(axis));
        let count = bounds
            .iter()
            .try_fold(1, |n: i128, &(lo, hi)| n.checked_mul((hi - lo + 1).max(0)))?;
        if count > 4096 {
            return None;
        }
        let mut lanes = Vec::new();
        for gx in bounds[0].0..=bounds[0].1 {
            for gy in bounds[1].0..=bounds[1].1 {
                for lx in bounds[2].0..=bounds[2].1 {
                    for ly in bounds[3].0..=bounds[3].1 {
                        let lane = [gx, gy, lx, ly];
                        let interval = |a: &Affine| {
                            a.interval(|v| {
                                AXES.iter()
                                    .position(|&axis| axis == v)
                                    .map_or_else(|| self.bound(v), |i| (lane[i], lane[i]))
                            })
                        };
                        if self
                            .facts
                            .iter()
                            .any(|fact| interval(fact).is_some_and(|(min, _)| min > 0))
                        {
                            continue;
                        }
                        lanes.push((interval(index)?.0, lane));
                    }
                }
            }
        }
        Some(lanes)
    }
}

fn tighten(range: &mut (i128, i128), constant: i128, factor: i128) {
    let Some(neg) = constant.checked_neg() else {
        return;
    };
    if factor > 0 {
        range.1 = range.1.min(neg.div_euclid(factor));
    } else if let Some(divisor) = factor.checked_neg() {
        range.0 = range.0.max(neg.div_euclid(divisor).saturating_neg());
    }
}

/// A mixed radix address is injective if every more significant coefficient
/// dominates the entire range of the less significant axes. This also proves
/// disjoint adjacent SIMD cells via the coefficient gcd.
pub(super) fn disjoint(a: &Affine, ad: &Domain, b: &Affine, bd: &Domain) -> bool {
    // For the same mixed-radix lane mapping, equality within the same
    // workgroup implies the same lane, even for symbolic rows and columns.
    if a == b
        && a.terms.len() == 1
        && a.terms
            .first_key_value()
            .is_some_and(|(v, c)| matches!(v, Var::FlatRowMajor | Var::FlatColumnMajor) && *c != 0)
        && [Var::Gx, Var::Gy].into_iter().all(|v| {
            let (lo, hi) = ad.bound(v);
            lo == hi && (lo, hi) == bd.bound(v)
        })
    {
        return true;
    }
    if let (Some(left), Some(right)) = (ad.lanes(a), bd.lanes(b)) {
        let mut seen = BTreeMap::new();
        for (address, lane) in left {
            if seen
                .insert(address, lane)
                .is_some_and(|prior| prior != lane)
            {
                return false;
            }
        }
        return right
            .iter()
            .all(|(address, lane)| seen.get(address).is_none_or(|prior| prior == lane));
    }
    if a.terms != b.terms
        || a.terms
            .iter()
            .any(|(v, n)| !AXES.contains(v) || *n == i128::MIN)
    {
        return false;
    }
    let mut axes = AXES
        .iter()
        .filter_map(|&v| {
            let (al, ah) = ad.bound(v);
            let (bl, bh) = bd.bound(v);
            let size = ah.max(bh) - al.min(bl);
            (size > 0).then(|| (a.terms.get(&v).copied().unwrap_or(0).abs(), size))
        })
        .collect::<Vec<_>>();
    axes.sort_unstable();
    if a.constant != b.constant {
        let gcd = |mut m: i128, mut n: i128| {
            while n != 0 {
                (m, n) = (n, m % n);
            }
            m
        };
        let divisor = a.terms.values().fold(0, |g, c| gcd(g, c.abs()));
        return divisor != 0 && a.constant.rem_euclid(divisor) != b.constant.rem_euclid(divisor);
    }
    let mut covered = 0i128;
    for (coef, size) in axes {
        if coef <= covered {
            return false;
        }
        let Some(next) = coef.checked_mul(size).and_then(|c| covered.checked_add(c)) else {
            return false;
        };
        covered = next;
    }
    true
}
