//! SIMD values retain their array ABI in memory and across calls.
use super::*;
use crate::checked::SimdOp;

fn shape(ty: &Type) -> (&Type, usize) {
    match ty {
        Type::Simd(elem, n) => (elem, n.array_length() as usize),
        Type::Mask(n) => (&Type::Bool, n.array_length() as usize),
        _ => (ty, 1),
    }
}

impl FnEmitter<'_, '_> {
    pub(super) fn pack_vector(&mut self, bb: usize, v: &LlvmVal) -> LlvmVal {
        let LlvmType::Array(n, elem) = &v.ty else {
            unreachable!("SIMD array ABI")
        };
        let mut packed = LlvmVal::zero(LlvmType::Vector(*n, elem.clone()));
        for i in 0..*n as usize {
            let lane = self.lane(bb, v, i);
            let name = self.func.fresh("pack");
            self.func.emit_raw(
                bb,
                format!(
                    "{name} = insertelement {} {}, {elem} {}, i32 {i}",
                    packed.ty, packed.repr, lane.repr
                ),
            );
            packed.repr = name;
        }
        packed
    }
    pub(super) fn unpack(&mut self, bb: usize, v: &LlvmVal) -> LlvmVal {
        let LlvmType::Vector(n, elem) = &v.ty else {
            unreachable!("packed SIMD value")
        };
        let mut value = LlvmVal::zero(LlvmType::Array(*n, elem.clone()));
        for i in 0..*n as usize {
            let name = self.func.fresh("lane");
            self.func.emit_raw(
                bb,
                format!("{name} = extractelement {} {}, i32 {i}", v.ty, v.repr),
            );
            value = self
                .func
                .insertvalue(bb, &value, &LlvmVal::local(*elem.clone(), name), i);
        }
        value
    }
    pub(super) fn lane(&mut self, bb: usize, v: &LlvmVal, i: usize) -> LlvmVal {
        if let LlvmType::Array(_, elem) = &v.ty {
            self.func.extractvalue(bb, v, i, *elem.clone())
        } else {
            v.clone()
        }
    }
    fn put_lane(&mut self, bb: usize, v: &LlvmVal, lane: &LlvmVal, i: usize) -> LlvmVal {
        if matches!(v.ty, LlvmType::Array(..)) {
            self.func.insertvalue(bb, v, lane, i)
        } else {
            lane.clone()
        }
    }
    pub(super) fn simd_binary(
        &mut self,
        cur: &mut usize,
        op: BinaryOp,
        ty: &Type,
        a: &LlvmVal,
        b: &LlvmVal,
        span: Span,
    ) -> LlvmVal {
        let (elem, n) = shape(ty);
        if matches!(op, BinaryOp::Shl | BinaryOp::Shr) {
            let x = self.pack_vector(*cur, a);
            let y = self.pack_vector(*cur, b);
            let (signed, bits) = elem.integer_layout().unwrap();
            let limit = LlvmVal::local(x.ty.clone(), format!("splat (i{bits} {bits})"));
            let mask = self.func.icmp(*cur, "ult", &y, &limit);
            let ok = self.intrinsic(*cur, "vector.reduce.and", &[mask], LlvmType::I1);
            self.emit_require(cur, &ok, span, "shift count out of bounds");
            let right = if signed { "ashr" } else { "lshr" };
            let shifted = self.func.binop(
                *cur,
                if op == BinaryOp::Shr { right } else { "shl" },
                &x,
                &y,
            );
            if op == BinaryOp::Shl {
                let restored = self.func.binop(*cur, right, &shifted, &y);
                let mask = self.func.icmp(*cur, "eq", &restored, &x);
                let ok = self.intrinsic(*cur, "vector.reduce.and", &[mask], LlvmType::I1);
                self.emit_require(cur, &ok, span, "left shift overflow");
            }
            return self.unpack(*cur, &shifted);
        }
        if matches!(elem, Type::F32 | Type::F64)
            || matches!(
                op,
                BinaryOp::BitAnd
                    | BinaryOp::BitOr
                    | BinaryOp::BitXor
                    | BinaryOp::Add
                    | BinaryOp::Sub
                    | BinaryOp::Mul
            )
        {
            let x = self.pack_vector(*cur, a);
            let y = self.pack_vector(*cur, b);
            let v = self.emit_binary(cur, op, elem, &x, &y, span);
            return self.unpack(*cur, &v);
        }
        let mut out = LlvmVal::zero(a.ty.clone());
        for i in 0..n {
            let x = self.lane(*cur, a, i);
            let y = self.lane(*cur, b, i);
            let lane = self.emit_binary(cur, op, elem, &x, &y, span);
            out = self.put_lane(*cur, &out, &lane, i);
        }
        out
    }
    pub(super) fn simd_unary(
        &mut self,
        cur: &mut usize,
        op: UnaryOp,
        ty: &Type,
        a: &LlvmVal,
        span: Span,
    ) -> LlvmVal {
        let (elem, n) = shape(ty);
        if op != UnaryOp::Negate || matches!(elem, Type::F32 | Type::F64) {
            let x = self.pack_vector(*cur, a);
            let value = if op == UnaryOp::Negate {
                let name = self.func.fresh("neg");
                self.func
                    .emit_raw(*cur, format!("{name} = fneg {} {}", x.ty, x.repr));
                LlvmVal::local(x.ty, name)
            } else {
                let LlvmType::Vector(_, lane) = &x.ty else {
                    unreachable!()
                };
                let ones = LlvmVal::local(x.ty.clone(), format!("splat ({lane} -1)"));
                self.func.binop(*cur, "xor", &x, &ones)
            };
            return self.unpack(*cur, &value);
        }
        let mut out = LlvmVal::zero(a.ty.clone());
        for i in 0..n {
            let x = self.lane(*cur, a, i);
            let lane = match op {
                UnaryOp::Negate if matches!(elem, Type::F32 | Type::F64) => {
                    let name = self.func.fresh("neg");
                    self.func
                        .emit_raw(*cur, format!("{name} = fneg {} {}", x.ty, x.repr));
                    LlvmVal::local(x.ty, name)
                }
                UnaryOp::Negate => self.emit_binary(
                    cur,
                    BinaryOp::Sub,
                    elem,
                    &LlvmVal::zero(x.ty.clone()),
                    &x,
                    span,
                ),
                _ => {
                    let LlvmType::Int(bits) = x.ty else {
                        unreachable!()
                    };
                    self.func.binop(*cur, "xor", &x, &LlvmVal::int(bits, -1))
                }
            };
            out = self.put_lane(*cur, &out, &lane, i);
        }
        out
    }
    pub(super) fn simd(
        &mut self,
        cur: &mut usize,
        op: SimdOp,
        args: &[crate::mir::CallArg],
        ret: &Type,
        span: Span,
    ) -> Result<Option<LlvmVal>> {
        use SimdOp::*;
        let arg = |i| args.iter().find(|a| a.parameter == i).unwrap().value;
        let src = self.argument_ty(arg(0)).clone();
        if matches!(
            op,
            Load | Store | MaskedLoad | MaskedStore | LoadPartial | LoadOr
        ) {
            let store = matches!(op, Store | MaskedStore);
            let idx = usize::from(store);
            let (ptr, len) = self.sequence_parts(*cur, arg(idx));
            let base = self.operand(*cur, arg(idx + 1));
            let partial = matches!(op, LoadPartial | LoadOr);
            let rem = if partial {
                let valid = self.func.icmp(*cur, "ule", &base, &len);
                self.emit_require(
                    cur,
                    &valid,
                    span,
                    "SIMD partial load base index out of bounds",
                );
                Some(self.func.binop(*cur, "sub", &len, &base))
            } else {
                None
            };
            let lanes = if store {
                &src
            } else if let Type::Tuple(t) = ret {
                &t[0]
            } else {
                ret
            };
            let (elem, n) = shape(lanes);
            let lane_ty = layout_of(self.module.program, elem).ty;
            let mut result = LlvmVal::zero(layout_of(self.module.program, lanes).ty);
            let mut mask = if let Type::Tuple(t) = ret {
                Some(LlvmVal::zero(layout_of(self.module.program, &t[1]).ty))
            } else {
                None
            };
            let active_mask =
                matches!(op, MaskedLoad | MaskedStore).then(|| self.operand(*cur, arg(idx + 2)));
            let data = if store {
                Some(self.operand(*cur, arg(0)))
            } else if partial {
                Some(self.operand(*cur, arg(2)))
            } else if op == MaskedLoad {
                Some(self.operand(*cur, arg(3)))
            } else {
                None
            };
            for i in 0..n {
                let offset = LlvmVal::int(64, i as i128);
                let active = if let Some(m) = &active_mask {
                    Some(self.lane(*cur, m, i))
                } else {
                    rem.as_ref()
                        .map(|r| self.func.icmp(*cur, "ult", &offset, r))
                };
                if let Some(m) = &mut mask {
                    *m = self.put_lane(*cur, m, active.as_ref().unwrap(), i)
                }
                let value = data.as_ref().map(|v| self.lane(*cur, v, i));
                let access = |this: &mut Self, bb: &mut usize| {
                    let index =
                        this.emit_binary(bb, BinaryOp::Add, &Type::Int, &base, &offset, span);
                    let valid = this.func.icmp(*bb, "ult", &index, &len);
                    this.emit_require(bb, &valid, span, "masked SIMD lane index out of bounds");
                    let addr = this.func.gep_elem(*bb, &lane_ty, &ptr, &index);
                    if store {
                        this.func.store(*bb, value.as_ref().unwrap(), &addr);
                        LlvmVal::zero(LlvmType::Void)
                    } else {
                        this.func.load(*bb, &addr, lane_ty.clone())
                    }
                };
                let lane = if let Some(cond) = active {
                    let no = if store {
                        LlvmVal::zero(LlvmType::Void)
                    } else {
                        value.clone().unwrap()
                    };
                    self.when(cur, &cond, no, access)
                } else {
                    access(self, cur)
                };
                if !store {
                    result = self.put_lane(*cur, &result, &lane, i)
                }
            }
            if let Some(mask) = mask {
                let tuple = LlvmVal::zero(layout_of(self.module.program, ret).ty);
                let tuple = self.func.insertvalue(*cur, &tuple, &result, 0);
                result = self.func.insertvalue(*cur, &tuple, &mask, 1);
            }
            return Ok((!store).then_some(result));
        }
        let v = self.operands(*cur, args);
        let a = &v[0];
        let (elem, n) = shape(&src);
        let (dest, width) = shape(ret);
        let mut out = LlvmVal::zero(layout_of(self.module.program, ret).ty);
        match op {
            Compare(cmp) if matches!(src, Type::Simd(..)) => {
                let x = self.pack_vector(*cur, a);
                let y = self.pack_vector(*cur, &v[1]);
                let mask = self.emit_binary(cur, cmp, elem, &x, &y, span);
                out = self.unpack(*cur, &mask);
            }
            Select if matches!(src, Type::Mask(_)) => {
                let mask = self.pack_vector(*cur, a);
                let x = self.pack_vector(*cur, &v[1]);
                let y = self.pack_vector(*cur, &v[2]);
                let selected = self.func.select(*cur, &mask, &x, &y);
                out = self.unpack(*cur, &selected);
            }
            MaskFrom | FromArray | ToArray if a.ty == out.ty => out = a.clone(),
            MaskFrom | FromArray => out = self.lane(*cur, a, 0),
            ToArray => out = self.put_lane(*cur, &out, a, 0),
            Extract | Replace => {
                if n == 1 && !matches!(a.ty, LlvmType::Array(..)) {
                    out = if op == Extract {
                        a.clone()
                    } else {
                        v[2].clone()
                    }
                } else {
                    let slot = self.spill(*cur, a);
                    let ty = layout_of(self.module.program, elem).ty;
                    let ptr = self.func.gep_elem(*cur, &ty, &slot, &v[1]);
                    if op == Extract {
                        out = self.func.load(*cur, &ptr, ty)
                    } else {
                        self.func.store(*cur, &v[2], &ptr);
                        out = self.func.load(*cur, &slot, a.ty.clone())
                    }
                }
            }
            MaskCount | MaskFirst => {
                let bits = self.numeric(cur, &BuiltinOp::ToBits, args, &Type::U64, span);
                if op == MaskCount {
                    out = self.intrinsic(*cur, "ctpop", &[bits], LlvmType::I64)
                } else {
                    let has = self.func.icmp(*cur, "ne", &bits, &LlvmVal::int(64, 0));
                    let first =
                        self.intrinsic(*cur, "cttz", &[bits, LlvmVal::bool(false)], LlvmType::I64);
                    let yes = self.emit_sum(*cur, ret, VariantId::Some, &[first]);
                    let no = self.emit_sum(*cur, ret, VariantId::None, &[]);
                    out = self.func.select(*cur, &has, &yes, &no);
                }
            }
            Widen
                if matches!(src, Type::Simd(..))
                    && elem.integer_layout().is_some()
                    && dest.integer_layout().is_some()
                    && elem != dest =>
            {
                let lane = layout_of(self.module.program, dest).ty;
                if layout_of(self.module.program, elem).ty == lane {
                    return Ok(Some(a.clone()));
                }
                let x = self.pack_vector(*cur, a);
                let y = self.func.cast(
                    *cur,
                    if elem.integer_layout().unwrap().0 {
                        "sext"
                    } else {
                        "zext"
                    },
                    &x,
                    LlvmType::Vector(n as u64, Box::new(lane)),
                );
                out = self.unpack(*cur, &y);
            }
            ReduceMin | ReduceMax | ReduceWrappingSum
                if matches!(src, Type::Simd(..)) && elem.integer_layout().is_some() =>
            {
                let name = match (op, elem.integer_layout().unwrap().0) {
                    (ReduceMin, true) => "smin",
                    (ReduceMax, true) => "smax",
                    (ReduceMin, false) => "umin",
                    (ReduceMax, false) => "umax",
                    _ => "add",
                };
                let x = self.pack_vector(*cur, a);
                out = self.intrinsic(*cur, &format!("vector.reduce.{name}"), &[x], out.ty);
            }
            ReduceSum | ReduceWrappingSum | ReduceMin | ReduceMax => {
                out = self.lane(*cur, a, 0);
                for i in 1..n {
                    let b = self.lane(*cur, a, i);
                    out = match op {
                        ReduceSum => self.emit_binary(cur, BinaryOp::Add, elem, &out, &b, span),
                        ReduceWrappingSum => self.func.binop(*cur, "add", &out, &b),
                        _ if matches!(elem, Type::F32 | Type::F64) => self.intrinsic(
                            *cur,
                            if op == ReduceMin {
                                "minimum"
                            } else {
                                "maximum"
                            },
                            &[out, b],
                            layout_of(self.module.program, elem).ty,
                        ),
                        _ => {
                            let first = self.emit_binary(
                                cur,
                                if op == ReduceMin {
                                    BinaryOp::Lt
                                } else {
                                    BinaryOp::Gt
                                },
                                elem,
                                &out,
                                &b,
                                span,
                            );
                            self.func.select(*cur, &first, &out, &b)
                        }
                    };
                }
            }
            Exact | ExactOrTrap => {
                let ok = match (op, ret) {
                    (Exact, Type::Result { ok, .. }) => ok.as_ref(),
                    (ExactOrTrap, _) => ret,
                    _ => unreachable!(),
                };
                let (dest, _) = shape(ok);
                let mut result = LlvmVal::zero(layout_of(self.module.program, ok).ty);
                let mut valid = LlvmVal::bool(true);
                for i in 0..n {
                    let input = self.lane(*cur, a, i);
                    let (exact, value) = self.exact_lane(*cur, &input, elem, dest);
                    valid = self.func.binop(*cur, "and", &valid, &exact);
                    result = self.put_lane(*cur, &result, &value, i);
                }
                out = if op == ExactOrTrap {
                    self.emit_require(cur, &valid, span, "explicit trap");
                    result
                } else {
                    self.checked_result(*cur, ret, &valid, result)
                };
            }
            _ => {
                for i in 0..width {
                    let x = self.lane(*cur, a, i);
                    let lane = match op {
                        Splat => x,
                        MaskPrefix => self.func.icmp(*cur, "slt", &LlvmVal::int(64, i as i128), a),
                        Compare(cmp) => {
                            let y = self.lane(*cur, &v[1], i);
                            self.emit_binary(cur, cmp, elem, &x, &y, span)
                        }
                        Select => {
                            let y = self.lane(*cur, &v[1], i);
                            let z = self.lane(*cur, &v[2], i);
                            self.func.select(*cur, &x, &y, &z)
                        }
                        Widen | RoundTo => {
                            let to = layout_of(self.module.program, dest).ty;
                            if x.ty == to {
                                x
                            } else {
                                let signed = elem.integer_layout().is_some_and(|t| t.0);
                                let cast = match elem {
                                    Type::F32 => "fpext",
                                    Type::F64 => "fptrunc",
                                    _ if matches!(dest, Type::F32 | Type::F64) => {
                                        if signed {
                                            "sitofp"
                                        } else {
                                            "uitofp"
                                        }
                                    }
                                    _ if signed => "sext",
                                    _ => "zext",
                                };
                                self.func.cast(*cur, cast, &x, to)
                            }
                        }
                        _ => unreachable!(),
                    };
                    out = self.put_lane(*cur, &out, &lane, i);
                }
            }
        }
        Ok(Some(out))
    }
}
