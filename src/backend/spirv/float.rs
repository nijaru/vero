//! Vulkan 1.1 does not require a particular rounding mode, gradual underflow,
//! or correctly rounded division. NoContraction alone cannot provide Vero's
//! IEEE contract. Operate on integer significands except for proven exact,
//! normal native additions and multiplications. No float-control extension
//! is needed, including on Vulkan 1.1 implementations.
use super::*;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum FloatOp {
    Add,
    Sub,
    Mul,
    Div,
    Rem,
    Fma,
    Round,
}

#[derive(Clone, Copy)]
struct Wide {
    lo: Id,
    hi: Id,
}
#[derive(Clone, Copy)]
struct Parts {
    bits: Id,
    sign: Id,
    mag: Id,
    exp: Id,
    frac: Id,
    sig: Id,
    power: Id,
}
#[derive(Clone, Copy)]
struct Format {
    fraction: u32,
    bias: u32,
    exponent: u32,
}
impl Format {
    fn of(ty: &Type) -> Self {
        if *ty == Type::F32 {
            Self {
                fraction: 23,
                bias: 127,
                exponent: 8,
            }
        } else {
            Self {
                fraction: 52,
                bias: 1023,
                exponent: 11,
            }
        }
    }
    fn max_exp(self) -> u32 {
        (1 << self.exponent) - 1
    }
    fn sign(self) -> u64 {
        1 << (self.fraction + self.exponent)
    }
    fn hidden(self) -> u64 {
        1 << self.fraction
    }
    fn inf(self) -> u64 {
        u64::from(self.max_exp()) << self.fraction
    }
}

impl Body<'_, '_> {
    pub(super) fn strict(
        &mut self,
        op: FloatOp,
        ty: &Type,
        from: &Type,
        values: &[Id],
    ) -> Result<Id> {
        let key = (op, ty.clone(), from.clone());
        let ret = self.m.ty(ty, self.span)?;
        let fun = if let Some(&id) = self.m.float_functions.get(&key) {
            id
        } else {
            let span = self.span;
            let mut implementation = Body::new(self.m, self.shape, span, 0);
            let arg_ty = implementation.m.ty(from, span)?;
            let params: Vec<_> = values
                .iter()
                .map(|_| (arg_ty, implementation.m.id()))
                .collect();
            let arg: Vec<_> = params.iter().map(|&(_, id)| id).collect();
            let mut soft = Soft::new(&mut implementation);
            let bits = if op == FloatOp::Round {
                soft.convert(ty, from, arg[0])?
            } else {
                soft.arithmetic(op, ty, &arg)?
            };
            let value = soft.bitcast_float(ty, bits)?;
            implementation.terminate(Op::ReturnValue, &[value]);
            let id = implementation.finish(ret, &params);
            self.m.float_functions.insert(key, id);
            id
        };
        let args: Vec<_> = std::iter::once(fun).chain(values.iter().copied()).collect();
        Ok(self.op(Op::FunctionCall, ret, &args))
    }
    pub(super) fn float_compare(&mut self, ty: &Type, op: BinaryOp, a: Id, b: Id) -> Result<Id> {
        let mut soft = Soft::new(self);
        let format = Format::of(ty);
        let a = soft.bits(ty, a)?;
        let b = soft.bits(ty, b)?;
        Ok(soft.compare(format, op, a, b))
    }
    pub(super) fn float_negate(&mut self, ty: &Type, id: Id) -> Result<Id> {
        let mut s = Soft::new(self);
        let x = s.bits(ty, id)?;
        let sign = s.u(Format::of(ty).sign());
        let bits = s.w(Op::BitwiseXor, x, sign);
        s.bitcast_float(ty, bits)
    }
}

struct Soft<'a, 'm, 'p> {
    b: &'a mut Body<'m, 'p>,
    u64_ty: Id,
    i32_ty: Id,
    bool_ty: Id,
    zero: Id,
    one: Id,
}
impl<'a, 'm, 'p> Soft<'a, 'm, 'p> {
    fn new(b: &'a mut Body<'m, 'p>) -> Self {
        let u64_ty = b.m.int(true, false);
        let i32_ty = b.m.int(false, true);
        let bool_ty = b.m.declare(Op::TypeBool, None, &[]);
        let zero = b.m.declare(Op::Constant, Some(u64_ty), &[0, 0]);
        let one = b.m.declare(Op::Constant, Some(u64_ty), &[1, 0]);
        Self {
            b,
            u64_ty,
            i32_ty,
            bool_ty,
            zero,
            one,
        }
    }
    fn u(&mut self, n: u64) -> Id {
        self.b.m.declare(
            Op::Constant,
            Some(self.u64_ty),
            &[n as u32, (n >> 32) as u32],
        )
    }
    fn i(&mut self, n: i32) -> Id {
        self.b
            .m
            .declare(Op::Constant, Some(self.i32_ty), &[n as u32])
    }
    fn w(&mut self, op: Op, x: Id, y: Id) -> Id {
        self.b.op(op, self.u64_ty, &[x, y])
    }
    fn int(&mut self, op: Op, x: Id, y: Id) -> Id {
        self.b.op(op, self.i32_ty, &[x, y])
    }
    fn int_const(&mut self, op: Op, x: Id, y: i32) -> Id {
        let y = self.i(y);
        self.int(op, x, y)
    }
    fn mask(&mut self, x: Id, mask: u64) -> Id {
        let mask = self.u(mask);
        self.w(Op::BitwiseAnd, x, mask)
    }
    fn cmp(&mut self, op: Op, x: Id, y: Id) -> Id {
        self.b.ibool(op, x, y)
    }
    fn and(&mut self, x: Id, y: Id) -> Id {
        self.cmp(Op::LogicalAnd, x, y)
    }
    fn or(&mut self, x: Id, y: Id) -> Id {
        self.cmp(Op::LogicalOr, x, y)
    }
    fn not(&mut self, x: Id) -> Id {
        self.b.op(Op::LogicalNot, self.bool_ty, &[x])
    }
    fn any(&mut self, x: Id) -> Id {
        self.cmp(Op::INotEqual, x, self.zero)
    }
    fn sw(&mut self, c: Id, a: Id, b: Id) -> Id {
        self.b.op(Op::Select, self.u64_ty, &[c, a, b])
    }
    fn si(&mut self, c: Id, a: Id, b: Id) -> Id {
        self.b.op(Op::Select, self.i32_ty, &[c, a, b])
    }
    fn max(&mut self, a: Id, b: Id) -> Id {
        let c = self.cmp(Op::SGreaterThan, a, b);
        self.si(c, a, b)
    }
    fn shr(&mut self, x: Id, n: Id) -> Id {
        self.w(Op::ShiftRightLogical, x, n)
    }
    fn shl(&mut self, x: Id, n: Id) -> Id {
        self.w(Op::ShiftLeftLogical, x, n)
    }
    fn s64(&mut self, w: Id) -> Id {
        let word = self.b.narrow(w);
        self.b.op(Op::Bitcast, self.i32_ty, &[word])
    }
    fn bits(&mut self, ty: &Type, x: Id) -> Result<Id> {
        Ok(if *ty == Type::F32 {
            let word = self.b.m.int(false, false);
            let x = self.b.op(Op::Bitcast, word, &[x]);
            self.b.op(Op::UConvert, self.u64_ty, &[x])
        } else {
            self.b.op(Op::Bitcast, self.u64_ty, &[x])
        })
    }
    fn bitcast_float(&mut self, ty: &Type, bits: Id) -> Result<Id> {
        let st = self.b.m.ty(ty, self.b.span)?;
        let bits = if *ty == Type::F32 {
            self.b.narrow(bits)
        } else {
            bits
        };
        Ok(self.b.op(Op::Bitcast, st, &[bits]))
    }
    fn decode(&mut self, f: Format, bits: Id) -> Parts {
        let sign = self.mask(bits, f.sign());
        let mag = self.mask(bits, f.sign() - 1);
        let fracture = self.mask(mag, f.hidden() - 1);
        let shift = self.i(f.fraction as i32);
        let exp = self.shr(mag, shift);
        let exp = self.s64(exp);
        let one = self.i(1);
        let zero = self.i(0);
        let normal = self.cmp(Op::INotEqual, exp, zero);
        let hidden = self.u(f.hidden());
        let hidden = self.sw(normal, hidden, self.zero);
        let sig = self.w(Op::BitwiseOr, hidden, fracture);
        let e = self.max(exp, one);
        let power = self.int_const(Op::ISub, e, (f.bias + f.fraction) as i32);
        Parts {
            bits,
            sign,
            mag,
            exp,
            frac: fracture,
            sig,
            power,
        }
    }
    fn compare(&mut self, f: Format, op: BinaryOp, a: Id, b: Id) -> Id {
        let a_mag = self.mask(a, f.sign() - 1);
        let b_mag = self.mask(b, f.sign() - 1);
        let inf = self.u(f.inf());
        let a_ok = self.cmp(Op::ULessThanEqual, a_mag, inf);
        let b_ok = self.cmp(Op::ULessThanEqual, b_mag, inf);
        let ordered = self.and(a_ok, b_ok);
        let magnitudes = self.w(Op::BitwiseOr, a_mag, b_mag);
        let nonzero = self.any(magnitudes);
        let equal = self.cmp(Op::IEqual, a, b);
        let both_zero = self.not(nonzero);
        let equal = self.or(equal, both_zero);
        let eq = self.and(ordered, equal);
        if op == BinaryOp::Eq {
            return eq;
        }
        if op == BinaryOp::Ne {
            return self.not(eq);
        }
        let key = |s: &mut Self, x: Id| {
            let sign = s.mask(x, f.sign());
            let negative = s.any(sign);
            let all = s.u(f.sign() | (f.sign() - 1));
            let top = s.u(f.sign());
            let mask = s.sw(negative, all, top);
            s.w(Op::BitwiseXor, x, mask)
        };
        let ka = key(self, a);
        let kb = key(self, b);
        let less = self.cmp(
            if matches!(op, BinaryOp::Lt | BinaryOp::Le) {
                Op::ULessThan
            } else {
                Op::UGreaterThan
            },
            ka,
            kb,
        );
        let less = self.and(less, nonzero);
        let less = self.and(less, ordered);
        if matches!(op, BinaryOp::Le | BinaryOp::Ge) {
            self.or(less, eq)
        } else {
            less
        }
    }
    fn top64(&mut self, x: Id) -> Id {
        let n = self.i(32);
        let hi = self.shr(x, n);
        let lo = self.b.narrow(x);
        let hi_nonzero = self.any(hi);
        let hi = self.b.narrow(hi);
        let word = self.b.m.int(false, false);
        let v = self.b.op(Op::Select, word, &[hi_nonzero, hi, lo]);
        let lib = if let Some(id) = self.b.m.glsl {
            id
        } else {
            let id = self.b.m.id();
            self.b.m.glsl = Some(id);
            id
        };
        // FindUMsb returns -1 for zero (GLSL.std.450 instruction 75).
        let bit = self.b.op(Op::ExtInst, self.i32_ty, &[lib, 75, v]);
        let high = self.int(Op::IAdd, bit, n);
        self.si(hi_nonzero, high, bit)
    }
    fn top(&mut self, x: Wide) -> Id {
        let hi = self.any(x.hi);
        let limb = self.sw(hi, x.hi, x.lo);
        let top = self.top64(limb);
        let top_hi = self.int_const(Op::IAdd, top, 64);
        self.si(hi, top_hi, top)
    }
    fn lo(&self, x: Id) -> Wide {
        Wide {
            lo: x,
            hi: self.zero,
        }
    }
    // Shifts of an individual limb always get a count in 0..64. The
    // out-of-range and zero cases are selected explicitly, avoiding poison.
    fn shift(&mut self, x: Wide, n: Id, right: bool) -> Wide {
        let zero = self.i(0);
        let sixty_four = self.i(64);
        let one_twenty_eight = self.i(128);
        let mask = self.i(63);
        let small = self.cmp(Op::SLessThan, n, sixty_four);
        let in_range = self.cmp(Op::SLessThan, n, one_twenty_eight);
        let low = self.int(Op::BitwiseAnd, n, mask);
        let needs_cross = self.cmp(Op::INotEqual, low, zero);
        let inverse = self.int(Op::ISub, zero, low);
        let inverse = self.int(Op::BitwiseAnd, inverse, mask);
        let (first, last) = if right { (x.hi, x.lo) } else { (x.lo, x.hi) };
        let (same, opposite) = if right {
            (Op::ShiftRightLogical, Op::ShiftLeftLogical)
        } else {
            (Op::ShiftLeftLogical, Op::ShiftRightLogical)
        };
        let simple = self.w(same, first, low);
        let cross = self.w(opposite, first, inverse);
        let cross = self.sw(needs_cross, cross, self.zero);
        let last = self.w(same, last, low);
        let last = self.w(Op::BitwiseOr, last, cross);
        let last = self.sw(small, last, simple);
        let last = self.sw(in_range, last, self.zero);
        let first = self.sw(small, simple, self.zero);
        if right {
            Wide {
                lo: last,
                hi: first,
            }
        } else {
            Wide {
                lo: first,
                hi: last,
            }
        }
    }
    fn jam(&mut self, x: Wide, n: Id) -> Wide {
        let shifted = self.shift(x, n, true);
        let restored = self.shift(shifted, n, false);
        let a = self.cmp(Op::INotEqual, x.lo, restored.lo);
        let b = self.cmp(Op::INotEqual, x.hi, restored.hi);
        let lost = self.or(a, b);
        let sticky = self.sw(lost, self.one, self.zero);
        let lo = self.w(Op::BitwiseOr, shifted.lo, sticky);
        Wide { lo, hi: shifted.hi }
    }
    fn plus(&mut self, x: Wide, y: Wide) -> Wide {
        let lo = self.w(Op::IAdd, x.lo, y.lo);
        let carry = self.cmp(Op::ULessThan, lo, x.lo);
        let carry = self.sw(carry, self.one, self.zero);
        let hi = self.w(Op::IAdd, x.hi, y.hi);
        let hi = self.w(Op::IAdd, hi, carry);
        Wide { lo, hi }
    }
    fn minus(&mut self, x: Wide, y: Wide) -> Wide {
        let lo = self.w(Op::ISub, x.lo, y.lo);
        let borrow = self.cmp(Op::ULessThan, x.lo, y.lo);
        let borrow = self.sw(borrow, self.one, self.zero);
        let hi = self.w(Op::ISub, x.hi, y.hi);
        let hi = self.w(Op::ISub, hi, borrow);
        Wide { lo, hi }
    }
    fn select(&mut self, cond: Id, a: Wide, b: Wide) -> Wide {
        Wide {
            lo: self.sw(cond, a.lo, b.lo),
            hi: self.sw(cond, a.hi, b.hi),
        }
    }
    fn product(&mut self, f: Format, a: Id, b: Id) -> Wide {
        let lo = self.w(Op::IMul, a, b);
        if f.fraction == 23 {
            return self.lo(lo);
        }
        // Two 53-bit significands: the two cross products fit in 54 bits.
        let al = self.mask(a, 0xffff_ffff);
        let bl = self.mask(b, 0xffff_ffff);
        let n = self.i(32);
        let ah = self.shr(a, n);
        let bh = self.shr(b, n);
        let mid1 = self.w(Op::IMul, al, bh);
        let mid2 = self.w(Op::IMul, ah, bl);
        let mid = self.w(Op::IAdd, mid1, mid2);
        let al_bl = self.w(Op::IMul, al, bl);
        let al_bl_high = self.shr(al_bl, n);
        let mid = self.w(Op::IAdd, mid, al_bl_high);
        let carry = self.shr(mid, n);
        let high = self.w(Op::IMul, ah, bh);
        let hi = self.w(Op::IAdd, high, carry);
        Wide { lo, hi }
    }
    fn pack(&mut self, f: Format, sign: Id, x: Wide, power: Id) -> Id {
        let top = self.top(x);
        let normal_shift = self.int_const(Op::ISub, top, f.fraction as i32);
        let min_power = 1 - (f.bias + f.fraction) as i32;
        let min_power = self.i(min_power);
        let denorm_shift = self.int(Op::ISub, min_power, power);
        let shift = self.max(normal_shift, denorm_shift);
        let two = self.i(2);
        let zero = self.i(0);
        // Keep guard and sticky below the prospective low bit; only one
        // round-to-nearest-even step is applied, including for subnormals.
        let distance = self.int(Op::ISub, shift, two);
        let shift_right = self.cmp(Op::SGreaterThanEqual, distance, zero);
        let back = self.int(Op::ISub, zero, distance);
        let a = self.jam(x, distance);
        let b = self.shift(x, back, false);
        let window = self.sw(shift_right, a.lo, b.lo);
        let truncated = self.shr(window, two);
        let discarded = self.mask(window, 3);
        let half = self.u(2);
        let above = self.cmp(Op::UGreaterThan, discarded, half);
        let tie = self.cmp(Op::IEqual, discarded, half);
        let low = self.mask(truncated, 1);
        let odd = self.any(low);
        let odd_tie = self.and(tie, odd);
        let round = self.or(above, odd_tie);
        let inc = self.sw(round, self.one, self.zero);
        let rounded = self.w(Op::IAdd, truncated, inc);
        let hidden = self.u(f.hidden());
        let carry_value = self.u(f.hidden() * 2);
        let carry = self.cmp(Op::IEqual, rounded, carry_value);
        let exponent = self.int(Op::IAdd, power, shift);
        let exponent = self.int_const(Op::IAdd, exponent, (f.bias + f.fraction) as i32);
        let one = self.i(1);
        let inc = self.si(carry, one, zero);
        let exponent = self.int(Op::IAdd, exponent, inc);
        let max = self.i(f.max_exp() as i32);
        let overflow = self.cmp(Op::SGreaterThanEqual, exponent, max);
        let exponent = self.b.op(Op::UConvert, self.u64_ty, &[exponent]);
        let exp_shift = self.i(f.fraction as i32);
        let exponent = self.shl(exponent, exp_shift);
        let fraction = self.mask(rounded, f.hidden() - 1);
        let normal = self.w(Op::BitwiseOr, exponent, fraction);
        let infinity = self.u(f.inf());
        let normal = self.sw(overflow, infinity, normal);
        let denorm = self.cmp(Op::ULessThan, rounded, hidden);
        let mag = self.sw(denorm, rounded, normal);
        self.w(Op::BitwiseOr, sign, mag)
    }
    fn sum(&mut self, f: Format, (sa, a, ea): (Id, Wide, Id), (sb, b, eb): (Id, Wide, Id)) -> Id {
        let at = self.top(a);
        let bt = self.top(b);
        let zero = self.i(0);
        let az = self.cmp(Op::SLessThan, at, zero);
        let bz = self.cmp(Op::SLessThan, bt, zero);
        let target = self.i(126);
        let an = self.int(Op::ISub, target, at);
        let bn = self.int(Op::ISub, target, bt);
        let na = self.shift(a, an, false);
        let nb = self.shift(b, bn, false);
        let pa = self.int(Op::ISub, ea, an);
        let pb = self.int(Op::ISub, eb, bn);
        // A zero operand doesn't constrain the common exponent.
        let max = self.max(pa, pb);
        let max = self.si(az, pb, max);
        let max = self.si(bz, pa, max);
        let ashift = self.int(Op::ISub, max, pa);
        let bshift = self.int(Op::ISub, max, pb);
        let a = self.jam(na, ashift);
        let b = self.jam(nb, bshift);
        let plus = self.plus(a, b);
        let a_b = self.minus(a, b);
        let b_a = self.minus(b, a);
        let high_gt = self.cmp(Op::UGreaterThan, a.hi, b.hi);
        let high_eq = self.cmp(Op::IEqual, a.hi, b.hi);
        let low_gt = self.cmp(Op::UGreaterThan, a.lo, b.lo);
        let tie = self.and(high_eq, low_gt);
        let a_gt = self.or(high_gt, tie);
        let low_eq = self.cmp(Op::IEqual, a.lo, b.lo);
        let equal = self.and(high_eq, low_eq);
        let same_sign = self.cmp(Op::IEqual, sa, sb);
        let sign = self.sw(a_gt, sa, sb);
        let sign = self.sw(equal, self.zero, sign);
        let sign = self.sw(same_sign, sa, sign);
        let diff = self.select(a_gt, a_b, b_a);
        let sig = self.select(same_sign, plus, diff);
        self.pack(f, sign, sig, max)
    }
    fn normal_sig(&mut self, f: Format, x: Parts) -> (Id, Id) {
        let top = self.top64(x.sig);
        let target = self.i(f.fraction as i32);
        let shift = self.int(Op::ISub, target, top);
        let sig = self.shl(x.sig, shift);
        let power = self.int(Op::ISub, x.power, shift);
        (sig, power)
    }
    fn divide(&mut self, f: Format, sign: Id, a: Parts, b: Parts) -> Result<Id> {
        let (a, ea) = self.normal_sig(f, a);
        let (b, eb) = self.normal_sig(f, b);
        let fraction = f.fraction + 4;
        let q = if f.fraction == 23 {
            let shift = self.i(fraction as i32);
            let numerator = self.shl(a, shift);
            let q = self.w(Op::UDiv, numerator, b);
            let rem = self.w(Op::UMod, numerator, b);
            let nonzero = self.any(rem);
            let sticky = self.sw(nonzero, self.one, self.zero);
            self.w(Op::BitwiseOr, q, sticky)
        } else {
            let q = self.b.spill(self.u64_ty, self.zero);
            let rem = self.b.spill(self.u64_ty, a);
            let start = self.b.m.u(0);
            let end = self.b.m.u(fraction + 1);
            let step = self.b.m.u(1);
            let ty = self.u64_ty;
            let zero = self.zero;
            let one = self.one;
            self.b.count(start, end, step, |body, _| {
                let mut s = Soft::new(body);
                let partial = s.b.load(ty, rem);
                let quotient = s.b.load(ty, q);
                let enough = s.cmp(Op::UGreaterThanEqual, partial, b);
                let set = s.sw(enough, one, zero);
                let subtract = s.sw(enough, b, zero);
                let partial = s.w(Op::ISub, partial, subtract);
                let shifted = s.shl(partial, one);
                s.b.store(rem, shifted);
                let shifted = s.shl(quotient, one);
                let next = s.w(Op::BitwiseOr, shifted, set);
                s.b.store(q, next);
                Ok(())
            })?;
            let q = self.b.load(ty, q);
            let rem = self.b.load(ty, rem);
            let nonzero = self.any(rem);
            let sticky = self.sw(nonzero, one, zero);
            self.w(Op::BitwiseOr, q, sticky)
        };
        let power = self.int(Op::ISub, ea, eb);
        let power = self.int_const(Op::ISub, power, fraction as i32);
        Ok(self.pack(f, sign, self.lo(q), power))
    }
    fn remainder(&mut self, f: Format, sign: Id, a: Parts, b: Parts) -> Result<Id> {
        let original = a.bits;
        let (a, ea) = self.normal_sig(f, a);
        let (b, eb) = self.normal_sig(f, b);
        let diff = self.int(Op::ISub, ea, eb);
        let zero = self.i(0);
        let small = self.cmp(Op::SLessThan, diff, zero);
        let dest = self.b.spill(self.u64_ty, original);
        let take = self.not(small);
        self.b.when(take, |body| {
            let mut s = Soft::new(body);
            let rem = s.w(Op::UMod, a, b);
            let cursor = s.b.spill(s.u64_ty, rem);
            let zero = s.b.m.u(0);
            let one = s.b.m.u(1);
            let word = s.b.m.int(false, false);
            let end = s.b.op(Op::Bitcast, word, &[diff]);
            s.b.count(zero, end, one, |body, _| {
                let mut s = Soft::new(body);
                let rem = s.b.load(s.u64_ty, cursor);
                let twice = s.shl(rem, s.one);
                let rem = s.w(Op::UMod, twice, b);
                s.b.store(cursor, rem);
                Ok(())
            })?;
            let rem = s.b.load(s.u64_ty, cursor);
            let result = s.pack(f, sign, s.lo(rem), eb);
            s.b.store(dest, result);
            Ok(())
        })?;
        Ok(self.b.load(self.u64_ty, dest))
    }
    fn arithmetic(&mut self, op: FloatOp, ty: &Type, args: &[Id]) -> Result<Id> {
        let f = Format::of(ty);
        let a = self.bits(ty, args[0])?;
        let b = self.bits(ty, args[1])?;
        let b = if op == FloatOp::Sub {
            let sign = self.u(f.sign());
            self.w(Op::BitwiseXor, b, sign)
        } else {
            b
        };
        let a = self.decode(f, a);
        let b = self.decode(f, b);
        let inf = self.u(f.inf());
        let nan = self.u(f.inf() | (f.hidden() >> 1));
        let a_inf = self.cmp(Op::IEqual, a.mag, inf);
        let b_inf = self.cmp(Op::IEqual, b.mag, inf);
        let a_nan = self.cmp(Op::UGreaterThan, a.mag, inf);
        let b_nan = self.cmp(Op::UGreaterThan, b.mag, inf);
        let a_zero = self.cmp(Op::IEqual, a.mag, self.zero);
        let b_zero = self.cmp(Op::IEqual, b.mag, self.zero);
        let xy_sign = self.w(Op::BitwiseXor, a.sign, b.sign);
        let either_inf = self.or(a_inf, b_inf);
        let either_nan = self.or(a_nan, b_nan);
        let either_zero = self.or(a_zero, b_zero);
        let c = if op == FloatOp::Fma {
            let bits = self.bits(ty, args[2])?;
            Some(self.decode(f, bits))
        } else {
            None
        };
        let (special, immediate) = match op {
            FloatOp::Add | FloatOp::Sub => {
                let both_inf = self.and(a_inf, b_inf);
                let signs_differ = self.any(xy_sign);
                let invalid = self.and(both_inf, signs_differ);
                let invalid = self.or(either_nan, invalid);
                let exceptional = self.or(either_inf, invalid);
                let preferred = self.sw(a_inf, a.bits, b.bits);
                (exceptional, self.sw(invalid, nan, preferred))
            }
            FloatOp::Mul | FloatOp::Fma => {
                let invalid = self.and(either_inf, either_zero);
                let mut invalid = self.or(either_nan, invalid);
                let product = self.w(Op::BitwiseOr, xy_sign, inf);
                let mut preferred = product;
                let mut exceptional = either_inf;
                if let Some(c) = c {
                    let c_nan = self.cmp(Op::UGreaterThan, c.mag, inf);
                    let c_inf = self.cmp(Op::IEqual, c.mag, inf);
                    let both_inf = self.and(either_inf, c_inf);
                    let differs = self.cmp(Op::INotEqual, xy_sign, c.sign);
                    let opposed = self.and(both_inf, differs);
                    invalid = self.or(invalid, c_nan);
                    invalid = self.or(invalid, opposed);
                    preferred = self.sw(either_inf, product, c.bits);
                    exceptional = self.or(either_inf, c_inf);
                }
                exceptional = self.or(exceptional, invalid);
                (exceptional, self.sw(invalid, nan, preferred))
            }
            FloatOp::Div => {
                let both_zero = self.and(a_zero, b_zero);
                let both_inf = self.and(a_inf, b_inf);
                let invalid = self.or(both_zero, both_inf);
                let invalid = self.or(invalid, either_nan);
                let infinite = self.or(a_inf, b_zero);
                let zero = self.or(a_zero, b_inf);
                let exceptional = self.or(infinite, zero);
                let exceptional = self.or(exceptional, invalid);
                let signed_inf = self.w(Op::BitwiseOr, xy_sign, inf);
                let preferred = self.sw(infinite, signed_inf, xy_sign);
                (exceptional, self.sw(invalid, nan, preferred))
            }
            FloatOp::Rem => {
                let invalid = self.or(a_inf, b_zero);
                let invalid = self.or(invalid, either_nan);
                let exceptional = self.or(invalid, b_inf);
                let exceptional = self.or(exceptional, a_zero);
                (exceptional, self.sw(invalid, nan, a.bits))
            }
            FloatOp::Round => unreachable!(),
        };
        let out = self.b.spill(self.u64_ty, immediate);
        let finite = self.not(special);
        self.b.when(finite, |body| {
            let mut s = Soft::new(body);
            let compute = |s: &mut Soft<'_, '_, '_>| -> Result<Id> {
                Ok(match op {
                    FloatOp::Add | FloatOp::Sub => s.sum(
                        f,
                        (a.sign, s.lo(a.sig), a.power),
                        (b.sign, s.lo(b.sig), b.power),
                    ),
                    FloatOp::Mul => {
                        let x = s.product(f, a.sig, b.sig);
                        let e = s.int(Op::IAdd, a.power, b.power);
                        s.pack(f, xy_sign, x, e)
                    }
                    FloatOp::Div => s.divide(f, xy_sign, a, b)?,
                    FloatOp::Rem => s.remainder(f, a.sign, a, b)?,
                    FloatOp::Fma => {
                        let c = c.unwrap();
                        let x = s.product(f, a.sig, b.sig);
                        let e = s.int(Op::IAdd, a.power, b.power);
                        s.sum(f, (xy_sign, x, e), (c.sign, s.lo(c.sig), c.power))
                    }
                    FloatOp::Round => unreachable!(),
                })
            };
            if *ty == Type::F32 && matches!(op, FloatOp::Add | FloatOp::Sub | FloatOp::Mul) {
                let exact = s.native_exact(f, op, a, b);
                s.b.choose(
                    exact,
                    |body| {
                        let mut s = Soft::new(body);
                        let st = s.b.m.ty(ty, s.b.span)?;
                        let instruction = match op {
                            FloatOp::Add => Op::FAdd,
                            FloatOp::Sub => Op::FSub,
                            _ => Op::FMul,
                        };
                        let result = s.b.op(instruction, st, args);
                        s.b.m.decorate(&[result, 42]); // NoContraction
                        let bits = s.bits(ty, result)?;
                        s.b.store(out, bits);
                        Ok(())
                    },
                    |body| {
                        let mut s = Soft::new(body);
                        let bits = compute(&mut s)?;
                        s.b.store(out, bits);
                        Ok(())
                    },
                )
            } else {
                let bits = compute(&mut s)?;
                s.b.store(out, bits);
                Ok(())
            }
        })?;
        Ok(self.b.load(self.u64_ty, out))
    }
    fn native_exact(&mut self, f: Format, op: FloatOp, a: Parts, b: Parts) -> Id {
        let zero = self.i(0);
        let ar = self.cmp(Op::SGreaterThan, a.exp, zero);
        let br = self.cmp(Op::SGreaterThan, b.exp, zero);
        let normals = self.and(ar, br); // Caller already excluded inf and NaN.
        let max = self.i(f.max_exp() as i32);
        let exact = if op == FloatOp::Mul {
            let aa = self.cmp(Op::IEqual, a.frac, self.zero);
            let bb = self.cmp(Op::IEqual, b.frac, self.zero);
            let scale = self.or(aa, bb);
            let sum = self.int(Op::IAdd, a.exp, b.exp);
            let result = self.int_const(Op::ISub, sum, f.bias as i32);
            let low = self.cmp(Op::SGreaterThan, result, zero);
            let high = self.cmp(Op::SLessThan, result, max);
            let in_bounds = self.and(low, high);
            self.and(scale, in_bounds)
        } else {
            let same_exponent = self.cmp(Op::IEqual, a.exp, b.exp);
            let same_sign = self.cmp(Op::IEqual, a.sign, b.sign);
            let max = self.int_const(Op::ISub, max, 1);
            let fits = self.cmp(Op::SLessThan, a.exp, max);
            let low = self.w(Op::BitwiseXor, a.frac, b.frac);
            let low = self.mask(low, 1);
            let even = self.cmp(Op::IEqual, low, self.zero);
            let sum_exact = self.and(fits, even);
            let same = self.and(same_exponent, same_sign);
            self.and(sum_exact, same)
        };
        self.and(exact, normals)
    }
    fn convert(&mut self, to: &Type, from: &Type, value: Id) -> Result<Id> {
        let f = Format::of(to);
        if floating(from) {
            let src = Format::of(from);
            let bits = self.bits(from, value)?;
            let a = self.decode(src, bits);
            let negative = self.any(a.sign);
            let sign = self.u(f.sign());
            let sign = self.sw(negative, sign, self.zero);
            let inf = self.u(src.inf());
            let infinite = self.cmp(Op::IEqual, a.mag, inf);
            let nan = self.cmp(Op::UGreaterThan, a.mag, inf);
            let dst_inf = self.u(f.inf());
            let dst_nan = self.u(f.inf() | (f.hidden() >> 1));
            let dst_inf = self.w(Op::BitwiseOr, sign, dst_inf);
            let dst_nan = self.w(Op::BitwiseOr, sign, dst_nan);
            let bits = self.pack(f, sign, self.lo(a.sig), a.power);
            let bits = self.sw(infinite, dst_inf, bits);
            Ok(self.sw(nan, dst_nan, bits))
        } else {
            let st = self.b.m.ty(from, self.b.span)?;
            let raw = if signed(from) {
                let ty = self.b.m.int(true, true);
                let value = if wide(from) {
                    value
                } else {
                    self.b.op(Op::SConvert, ty, &[value])
                };
                self.b.op(Op::Bitcast, self.u64_ty, &[value])
            } else if st != self.u64_ty {
                self.b.op(Op::UConvert, self.u64_ty, &[value])
            } else {
                value
            };
            let (sign, mag) = if signed(from) {
                let bit = self.mask(raw, 1 << 63);
                let negative = self.any(bit);
                let sign = self.u(f.sign());
                let sign = self.sw(negative, sign, self.zero);
                let abs = self.w(Op::ISub, self.zero, raw);
                (sign, self.sw(negative, abs, raw))
            } else {
                (self.zero, raw)
            };
            let power = self.i(0);
            Ok(self.pack(f, sign, self.lo(mag), power))
        }
    }
}
