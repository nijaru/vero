use super::{
    BinaryOp, CallTarget, CheckedExpr, CheckedPlace, Expr, Function, Projection, Span, Type, Value,
    numeric,
};
use crate::checked::{BuiltinOp, CheckedArgument, Constant, IntegerOp, SimdOp};

/// Recognize v = v.replace(i, x), including indexed slots.
/// The receiver is evaluated before i and x, but the destination normally
/// follows them. Reuse its address only when neither can change the slot,
/// its index, or another lane. Calls and control flow take the value path.
pub(super) fn lane_update<'a>(
    dest: &CheckedPlace,
    rhs: &'a CheckedExpr,
) -> Option<(&'a CheckedPlace, &'a CheckedExpr, &'a CheckedExpr)> {
    if !matches!(dest.ty, Type::Simd(..)) {
        return None;
    }
    let Expr::Call(CallTarget::Builtin(BuiltinOp::Simd(SimdOp::Replace)), args) = &rhs.kind else {
        return None;
    };
    let [receiver, lane, value] = args.as_slice() else {
        return None;
    };
    let Expr::Place(src) = &receiver.value.kind else {
        return None;
    };
    if lane.parameter != 1
        || !same_slot(src, dest)
        || !read_only(&lane.value)
        || !read_only(&value.value)
    {
        return None;
    }
    Some((src, &lane.value, &value.value))
}

fn same_slot(a: &CheckedPlace, b: &CheckedPlace) -> bool {
    a.root == b.root
        && a.projections.len() == b.projections.len()
        && a.projections
            .iter()
            .zip(&b.projections)
            .all(|(x, y)| match (x, y) {
                (Projection::Field(i), Projection::Field(j)) => i == j,
                (Projection::Index(i), Projection::Index(j)) => same_index(i, j),
                _ => false,
            })
}

fn same_index(a: &CheckedExpr, b: &CheckedExpr) -> bool {
    if a.ty != b.ty {
        return false;
    }
    match (&a.kind, &b.kind) {
        (Expr::Place(x), Expr::Place(y)) => same_slot(x, y),
        (Expr::Literal(Constant::Integer(x)), Expr::Literal(Constant::Integer(y))) => x == y,
        (Expr::Binary(op, x, y), Expr::Binary(other, u, v)) => {
            op == other && same_index(x, u) && same_index(y, v)
        }
        _ => false,
    }
}

fn read_only(expr: &CheckedExpr) -> bool {
    match &expr.kind {
        Expr::Literal(_) | Expr::Const(_) => true,
        Expr::Place(place) => place.projections.iter().all(|p| match p {
            Projection::Index(index) => read_only(index),
            Projection::Field(_) => true,
            _ => false,
        }),
        Expr::Binary(_, a, b) => read_only(a) && read_only(b),
        _ => false,
    }
}

impl<'p> Function<'_, 'p> {
    pub(super) fn index_from(
        &mut self,
        args: &'p [CheckedArgument],
        ty: &Type,
        span: Span,
    ) -> Option<Value> {
        let (output, fallible) = match ty {
            Type::Result { ok, .. } => (ok.as_ref(), true),
            _ => (ty, false),
        };
        let Type::Index(n) = output else {
            unreachable!("checked Index")
        };
        let bound = n.as_const_integer().expect("specialized Index bound");
        let value = self.expr(&args[0].value)?;
        // Nonpositive bounds admit no values.
        let bound = self.int("i64", bound.max(0));
        // Unsigned comparison also rejects negative i64 inputs.
        let valid = self.icmp("ult", &value, &bound);
        self.checked_builtin(&valid, fallible, ty, span, "Index out of bounds", |_, _| {
            value
        })
    }

    pub(super) fn simd_map(
        &mut self,
        ir: &str,
        n: u64,
        mut f: impl FnMut(&mut Self, usize) -> Value,
    ) -> Value {
        let mut result = self.zero(ir);
        for i in 0..n as usize {
            let lane = f(self, i);
            result = self.insert(&result, i, &lane);
        }
        result
    }

    // LLVM vectors can have stronger alignment and a padded allocation
    // size. Use them only in SSA; memory and call boundaries stay arrays.
    pub(super) fn pack_vector(&mut self, array: &Value, lane: &str, n: u64) -> Value {
        let ir = format!("vector<{n}x{lane}>");
        let mut vector = self.zero(&ir);
        for i in 0..n as usize {
            let item = self.extract(array, i, lane);
            let index = self.int("i32", i);
            vector = self.value(
                &ir,
                format_args!(
                    "llvm.insertelement {}, {}[{} : i32] : {ir}",
                    item.name, vector.name, index.name
                ),
            );
        }
        vector
    }

    pub(super) fn integer_operation(
        &mut self,
        op: IntegerOp,
        ty: &Type,
        a: &Value,
        b: Option<&Value>,
    ) -> Value {
        let Type::Simd(elem, n) = ty else {
            return self.integer_instruction(op, ty, a, b);
        };
        let lane = self.ty(elem);
        let n = n.array_length();
        let left = self.pack_vector(a, &lane, n);
        let right = b.map(|b| self.pack_vector(b, &lane, n));
        let result = self.integer_instruction(op, ty, &left, right.as_ref());
        self.unpack_vector(&result, &a.ir, &lane, n)
    }

    fn integer_instruction(
        &mut self,
        op: IntegerOp,
        ty: &Type,
        a: &Value,
        b: Option<&Value>,
    ) -> Value {
        use IntegerOp::*;
        if op == CountOnes {
            return self.value(
                &a.ir,
                format_args!("\"llvm.intr.ctpop\"({}) : ({}) -> {}", a.name, a.ir, a.ir),
            );
        }
        let b = b.expect("checked binary integer operation");
        match op {
            WrappingAdd => self.op("add", a, b),
            WrappingSub => self.op("sub", a, b),
            WrappingMul => self.op("mul", a, b),
            WrappingShl | WrappingShr => {
                let elem = match ty {
                    Type::Simd(elem, _) => elem.as_ref(),
                    _ => ty,
                };
                let (signed, width) = elem.integer_layout().unwrap();
                let mask = if matches!(ty, Type::Simd(..)) {
                    self.vector_constant(&a.ir, &(width - 1).to_string())
                } else {
                    self.int(&a.ir, width - 1)
                };
                let count = self.op("and", b, &mask);
                let name = if op == WrappingShl {
                    "shl"
                } else if signed {
                    "ashr"
                } else {
                    "lshr"
                };
                self.op(name, a, &count)
            }
            CountOnes => unreachable!(),
        }
    }

    pub(super) fn vector_unary(&mut self, op: &str, ty: &Type, a: &Value) -> Value {
        let (elem, n) = shape(ty);
        let lane = self.ty(elem);
        let vector = self.pack_vector(a, &lane, n);
        let result = self.value(
            &vector.ir,
            format_args!("llvm.{op} {} : {}", vector.name, vector.ir),
        );
        self.unpack_vector(&result, &a.ir, &lane, n)
    }

    pub(super) fn vector_binary(&mut self, op: &str, ty: &Type, a: &Value, b: &Value) -> Value {
        let (elem, n) = shape(ty);
        let lane = self.ty(elem);
        let left = self.pack_vector(a, &lane, n);
        let right = self.pack_vector(b, &lane, n);
        let result = self.op(op, &left, &right);
        self.unpack_vector(&result, &a.ir, &lane, n)
    }

    pub(super) fn vector_checked_add(
        &mut self,
        ty: &Type,
        a: &Value,
        b: &Value,
        span: Span,
    ) -> Value {
        let (elem, n) = shape(ty);
        let lane = self.ty(elem);
        let left = self.pack_vector(a, &lane, n);
        let right = self.pack_vector(b, &lane, n);
        let (sum, flags) = self.integer_with_overflow(BinaryOp::Add, ty, &left, &right);
        // A lane-wise add has one trap site, unlike a horizontal reduction.
        let overflow = self.value(
            "i1",
            format_args!(
                "\"llvm.intr.vector.reduce.or\"({}) : ({}) -> i1",
                flags.name, flags.ir
            ),
        );
        let valid = self.invert(&overflow);
        self.require(&valid, span, "integer overflow");
        self.unpack_vector(&sum, &a.ir, &lane, n)
    }

    fn vector_constant(&mut self, ir: &str, value: &str) -> Value {
        self.constant(
            ir,
            format_args!("llvm.mlir.constant(dense<{value}> : {ir})"),
        )
    }

    fn vector_all_true(&mut self, mask: &Value) -> Value {
        self.value(
            "i1",
            format_args!(
                "\"llvm.intr.vector.reduce.and\"({}) : ({}) -> i1",
                mask.name, mask.ir
            ),
        )
    }

    pub(super) fn vector_shift(
        &mut self,
        left_shift: bool,
        ty: &Type,
        a: &Value,
        b: &Value,
        span: Span,
    ) -> Value {
        let (elem, n) = shape(ty);
        let lane = self.ty(elem);
        let left = self.pack_vector(a, &lane, n);
        let counts = self.pack_vector(b, &lane, n);
        // Every count must be valid before LLVM can shift. Unsigned
        // comparison also rejects negative counts in signed lanes.
        let width = self.vector_constant(&counts.ir, &lane[1..]);
        let valid = self.value(
            &format!("vector<{n}xi1>"),
            format_args!(
                "llvm.icmp \"ult\" {}, {} : {}",
                counts.name, width.name, counts.ir
            ),
        );
        let all = self.vector_all_true(&valid);
        self.require(&all, span, "shift count out of bounds");
        let right = if super::numeric::signed(elem) {
            "ashr"
        } else {
            "lshr"
        };
        if !left_shift {
            let result = self.op(right, &left, &counts);
            return self.unpack_vector(&result, &a.ir, &lane, n);
        }
        let shifted = self.op("shl", &left, &counts);
        let restored = self.op(right, &shifted, &counts);
        let exact = self.value(
            &format!("vector<{n}xi1>"),
            format_args!(
                "llvm.icmp \"eq\" {}, {} : {}",
                left.name, restored.name, left.ir
            ),
        );
        let all_exact = self.vector_all_true(&exact);
        self.require(&all_exact, span, "left shift overflow");
        self.unpack_vector(&shifted, &a.ir, &lane, n)
    }

    pub(super) fn vector_bit_not(&mut self, ty: &Type, a: &Value) -> Value {
        let (elem, n) = shape(ty);
        let lane = self.ty(elem);
        let vector = self.pack_vector(a, &lane, n);
        let ones = self.vector_constant(&vector.ir, "-1");
        let result = self.op("xor", &vector, &ones);
        self.unpack_vector(&result, &a.ir, &lane, n)
    }

    pub(super) fn unpack_vector(
        &mut self,
        result: &Value,
        array: &str,
        lane: &str,
        n: u64,
    ) -> Value {
        self.simd_map(array, n, |this, i| {
            let index = this.int("i32", i);
            this.value(
                lane,
                format_args!(
                    "llvm.extractelement {}[{} : i32] : {}",
                    result.name, index.name, result.ir
                ),
            )
        })
    }

    pub(super) fn mask_bits(&mut self, mask: &Value, width: u64) -> Value {
        // Define lane zero as the low bit independently of memory byte order.
        let mut bits = self.int("i64", 0);
        for i in 0..width {
            let lane = self.extract(mask, i as usize, "i1");
            let flag = self.cast("zext", &lane, "i64");
            let shift = self.int("i64", i);
            let shifted = self.op("shl", &flag, &shift);
            bits = self.op("or", &bits, &shifted);
        }
        bits
    }

    fn mask_prefix(&mut self, ty: &Type, count: &Value) -> Value {
        if *ty == Type::Bool {
            let zero = self.int("i64", 0);
            self.icmp("sgt", count, &zero)
        } else {
            let (_, n) = shape(ty);
            self.simd_map(&self.ty(ty), n, |this, i| {
                let idx = this.int("i64", i);
                this.icmp("slt", &idx, count)
            })
        }
    }

    pub(super) fn simd_operation(
        &mut self,
        op: SimdOp,
        args: &'p [CheckedArgument],
        ty: &Type,
        span: Span,
    ) -> Option<Value> {
        use SimdOp::*;
        // All intrinsic arguments evaluate exactly once in written order.
        let mut values = vec![None; args.len()];
        for arg in args {
            values[arg.parameter] = Some(
                if matches!(
                    (op, arg.parameter),
                    (Load | LoadOr | LoadPartial | MaskedLoad, 0) | (Store | MaskedStore, 1)
                ) {
                    self.sequence(&arg.value)?
                } else {
                    self.expr(&arg.value)?
                },
            );
        }
        let values = values.into_iter().map(Option::unwrap).collect::<Vec<_>>();
        let a = &values[0];
        let arg_ty = |i: usize| &args.iter().find(|a| a.parameter == i).unwrap().value.ty;
        let result = match op {
            MaskFrom => {
                if *ty == Type::Bool {
                    self.extract(a, 0, "i1")
                } else {
                    a.clone()
                }
            }
            FromArray => {
                if !matches!(ty, Type::Simd(..)) {
                    let lane_ir = self.ty(ty);
                    self.extract(a, 0, &lane_ir)
                } else {
                    a.clone()
                }
            }
            Widen => {
                if matches!(arg_ty(0), Type::Index(_)) {
                    let dst_ir = self.ty(ty);
                    if a.ir == dst_ir {
                        a.clone()
                    } else {
                        self.cast("zext", a, &dst_ir)
                    }
                } else {
                    let (src, n) = match arg_ty(0) {
                        t @ Type::Simd(..) => shape(t),
                        t => (t, 1),
                    };
                    let (dest, _) = match ty {
                        t @ Type::Simd(..) => shape(t),
                        t => (t, 1),
                    };
                    let src_ir = self.ty(src);
                    let dst_ir = self.ty(dest);
                    let dest_float = matches!(dest, Type::F32 | Type::F64);
                    if src_ir == dst_ir {
                        a.clone()
                    } else {
                        let op = match (src.integer_layout(), dest_float) {
                            (Some((true, _)), true) => "sitofp",
                            (Some((false, _)), true) => "uitofp",
                            (Some((true, _)), false) => "sext",
                            (Some((false, _)), false) => "zext",
                            (None, true) => "fpext",
                            (None, false) => unreachable!("checked widen"),
                        };
                        if matches!(ty, Type::Simd(..)) {
                            let input = self.pack_vector(a, &src_ir, n);
                            let result = self.cast(op, &input, &format!("vector<{n}x{dst_ir}>"));
                            self.unpack_vector(&result, &self.ty(ty), &dst_ir, n)
                        } else {
                            self.cast(op, a, &dst_ir)
                        }
                    }
                }
            }
            RoundTo => {
                let (src, n) = match arg_ty(0) {
                    t @ Type::Simd(..) => shape(t),
                    t => (t, 1),
                };
                let (dest, _) = match ty {
                    t @ Type::Simd(..) => shape(t),
                    t => (t, 1),
                };
                if src == dest {
                    a.clone()
                } else {
                    let src_ir = self.ty(src);
                    let dst_ir = self.ty(dest);
                    let op = match src {
                        Type::F32 => "fpext",
                        Type::F64 => "fptrunc",
                        _ if numeric::signed(src) => "sitofp",
                        _ => "uitofp",
                    };
                    if matches!(ty, Type::Simd(..)) {
                        let input = self.pack_vector(a, &src_ir, n);
                        let result = self.cast(op, &input, &format!("vector<{n}x{dst_ir}>"));
                        self.unpack_vector(&result, &self.ty(ty), &dst_ir, n)
                    } else {
                        self.cast(op, a, &dst_ir)
                    }
                }
            }
            Exact => {
                let receiver = args.iter().find(|arg| arg.parameter == 0).unwrap();
                self.exact_conversion(&receiver.value, a, ty)
            }
            ToArray => {
                if !matches!(arg_ty(0), Type::Simd(..)) {
                    let array_ir = self.ty(ty);
                    let z = self.zero(&array_ir);
                    self.insert(&z, 0, a)
                } else {
                    a.clone()
                }
            }
            MaskPrefix => self.mask_prefix(ty, a),
            MaskCount => {
                if *arg_ty(0) == Type::Bool {
                    self.cast("zext", a, "i64")
                } else {
                    let (_, n) = shape(arg_ty(0));
                    let bits = self.mask_bits(a, n);
                    self.value(
                        "i64",
                        format_args!("\"llvm.intr.ctpop\"({}) : (i64) -> i64", bits.name),
                    )
                }
            }
            MaskFirst => {
                let option_ir = self.ty(ty);
                if *arg_ty(0) == Type::Bool {
                    self.choose(
                        a,
                        &option_ir,
                        |this| {
                            let zero = this.int("i64", 0);
                            Some(this.sum(ty, super::VariantId::Some, &[(0, zero)]))
                        },
                        |this| Some(this.sum(ty, super::VariantId::None, &[])),
                    )
                    .unwrap()
                } else {
                    let (_, n) = shape(arg_ty(0));
                    let bits = self.mask_bits(a, n);
                    let zero = self.int("i64", 0);
                    let has = self.icmp("ne", &bits, &zero);
                    self.choose(
                        &has,
                        &option_ir,
                        |this| {
                            let tz = this.value(
                                "i64",
                                format_args!(
                                    "\"llvm.intr.cttz\"({}) <{{is_zero_poison = false}}> : (i64) -> i64",
                                    bits.name
                                ),
                            );
                            Some(this.sum(ty, super::VariantId::Some, &[(0, tz)]))
                        },
                        |this| Some(this.sum(ty, super::VariantId::None, &[])),
                    )
                    .unwrap()
                }
            }
            Splat => {
                if !matches!(ty, Type::Simd(..)) {
                    a.clone()
                } else {
                    let (_, n) = shape(ty);
                    self.simd_map(&self.ty(ty), n, |_, _| a.clone())
                }
            }
            Compare(cmp) => {
                if !matches!(arg_ty(0), Type::Simd(..)) {
                    self.binary(cmp, arg_ty(0), a, &values[1], span)
                } else {
                    let (elem, n) = shape(arg_ty(0));
                    let lane_ir = self.ty(elem);
                    let left = self.pack_vector(a, &lane_ir, n);
                    let right = self.pack_vector(&values[1], &lane_ir, n);
                    let mask_vec_ir = format!("vector<{n}xi1>");
                    let predicate = match cmp {
                        BinaryOp::Eq => "eq",
                        BinaryOp::Ne => "ne",
                        BinaryOp::Lt => "lt",
                        BinaryOp::Le => "le",
                        BinaryOp::Gt => "gt",
                        BinaryOp::Ge => "ge",
                        _ => unreachable!("checked SIMD comparison"),
                    };
                    let mask = if matches!(elem, Type::F32 | Type::F64) {
                        let order = if cmp == BinaryOp::Ne { "u" } else { "o" };
                        self.value(
                            &mask_vec_ir,
                            format_args!(
                                "llvm.fcmp \"{order}{predicate}\" {}, {} : {}",
                                left.name, right.name, left.ir
                            ),
                        )
                    } else {
                        let prefix = match cmp {
                            BinaryOp::Eq | BinaryOp::Ne => "",
                            _ if super::numeric::signed(elem) => "s",
                            _ => "u",
                        };
                        self.value(
                            &mask_vec_ir,
                            format_args!(
                                "llvm.icmp \"{prefix}{predicate}\" {}, {} : {}",
                                left.name, right.name, left.ir
                            ),
                        )
                    };
                    let mask_ir = self.ty(ty);
                    self.unpack_vector(&mask, &mask_ir, "i1", n)
                }
            }
            Select => {
                if *arg_ty(0) == Type::Bool {
                    self.select(a, &values[1], &values[2])
                } else {
                    let (elem, n) = shape(ty);
                    let lane_ir = self.ty(elem);
                    let active = self.pack_vector(a, "i1", n);
                    let yes = self.pack_vector(&values[1], &lane_ir, n);
                    let no = self.pack_vector(&values[2], &lane_ir, n);
                    let selected = self.value(
                        &yes.ir,
                        format_args!(
                            "llvm.select {}, {}, {} : {}, {}",
                            active.name, yes.name, no.name, active.ir, yes.ir
                        ),
                    );
                    let result_ir = self.ty(ty);
                    self.unpack_vector(&selected, &result_ir, &lane_ir, n)
                }
            }
            Extract | Replace => {
                if !matches!(arg_ty(0), Type::Simd(..) | Type::Mask(_)) {
                    if op == Extract {
                        a.clone()
                    } else {
                        values[2].clone()
                    }
                } else {
                    let (elem, n) = shape(arg_ty(0));
                    let lane_ir = self.ty(elem);
                    let vector = self.pack_vector(a, &lane_ir, n);
                    // The bound of the checked Index equals this vector's width.
                    if op == Extract {
                        self.value(
                            &lane_ir,
                            format_args!(
                                "llvm.extractelement {}[{} : {}] : {}",
                                vector.name, values[1].name, values[1].ir, vector.ir
                            ),
                        )
                    } else {
                        let updated = self.value(
                            &vector.ir,
                            format_args!(
                                "llvm.insertelement {}, {}[{} : {}] : {}",
                                values[2].name,
                                vector.name,
                                values[1].name,
                                values[1].ir,
                                vector.ir
                            ),
                        );
                        self.unpack_vector(&updated, &a.ir, &lane_ir, n)
                    }
                }
            }
            ReduceMin | ReduceMax if *arg_ty(0) == Type::Bool => a.clone(),
            ReduceMin | ReduceMax if let Type::Mask(n) = arg_ty(0) => {
                let lanes = self.pack_vector(a, "i1", n.array_length());
                if op == ReduceMin {
                    self.vector_all_true(&lanes)
                } else {
                    self.value(
                        "i1",
                        format_args!(
                            "\"llvm.intr.vector.reduce.or\"({}) : ({}) -> i1",
                            lanes.name, lanes.ir
                        ),
                    )
                }
            }
            ReduceWrappingSum => {
                if !matches!(arg_ty(0), Type::Simd(..)) {
                    a.clone()
                } else {
                    let (elem, n) = shape(arg_ty(0));
                    let lane_ir = self.ty(elem);
                    let vector = self.pack_vector(a, &lane_ir, n);
                    self.value(
                        &lane_ir,
                        format_args!(
                            "\"llvm.intr.vector.reduce.add\"({}) : ({}) -> {lane_ir}",
                            vector.name, vector.ir
                        ),
                    )
                }
            }
            ReduceSum | ReduceMin | ReduceMax => {
                if !matches!(arg_ty(0), Type::Simd(..)) {
                    a.clone()
                } else {
                    let (elem, n) = shape(arg_ty(0));
                    let lane_ir = self.ty(elem);
                    if matches!(op, ReduceMin | ReduceMax) && !matches!(elem, Type::F32 | Type::F64)
                    {
                        let vector = self.pack_vector(a, &lane_ir, n);
                        let sign = if super::numeric::signed(elem) {
                            "s"
                        } else {
                            "u"
                        };
                        let kind = if op == ReduceMin { "min" } else { "max" };
                        self.value(
                            &lane_ir,
                            format_args!(
                                "\"llvm.intr.vector.reduce.{sign}{kind}\"({}) : ({}) -> {lane_ir}",
                                vector.name, vector.ir
                            ),
                        )
                    } else {
                        let mut acc = self.extract(a, 0, &lane_ir);
                        for i in 1..n as usize {
                            let lane = self.extract(a, i, &lane_ir);
                            acc = match op {
                                ReduceSum => self.binary(BinaryOp::Add, elem, &acc, &lane, span),
                                _ => self.simd_extremum(elem, &acc, &lane, op == ReduceMin, span),
                            };
                        }
                        acc
                    }
                }
            }
            Load => {
                let (ptr, len) = self.view_parts(a);
                if !matches!(ty, Type::Simd(..)) {
                    let lane_ir = self.ty(ty);
                    let addr = self.masked_address(&ptr, &len, &values[1], 0, &lane_ir, span);
                    self.load(&addr, &lane_ir)
                } else {
                    let (elem, n) = shape(ty);
                    let lane_ir = self.ty(elem);
                    let array = self.ty(ty);
                    let addr = self.masked_address(&ptr, &len, &values[1], 0, &lane_ir, span);
                    self.masked_address(&ptr, &len, &values[1], n as usize - 1, &lane_ir, span);
                    self.load(&addr, &array)
                }
            }
            Store => {
                let (ptr, len) = self.view_parts(&values[1]);
                if !matches!(arg_ty(0), Type::Simd(..)) {
                    let lane_ir = self.ty(arg_ty(0));
                    let addr = self.masked_address(&ptr, &len, &values[2], 0, &lane_ir, span);
                    self.store(&addr, a);
                    self.unit()
                } else {
                    let (elem, n) = shape(arg_ty(0));
                    let lane_ir = self.ty(elem);
                    let addr = self.masked_address(&ptr, &len, &values[2], 0, &lane_ir, span);
                    self.masked_address(&ptr, &len, &values[2], n as usize - 1, &lane_ir, span);
                    self.store(&addr, a);
                    self.unit()
                }
            }
            LoadOr | LoadPartial => {
                let (lanes, mask) = match ty {
                    Type::Tuple(fields) => (&fields[0], Some(&fields[1])),
                    _ => (ty, None),
                };
                let (ptr, len) = self.view_parts(a);
                // Unsigned comparison rejects both base < 0 and base > len.
                let valid_base = self.icmp("ule", &values[1], &len);
                self.require(
                    &valid_base,
                    span,
                    "SIMD partial load base index out of bounds",
                );
                let rem = self.op("sub", &len, &values[1]);
                let loaded = if !matches!(lanes, Type::Simd(..)) {
                    let lane_ir = self.ty(lanes);
                    let has = self.icmp("ult", &values[1], &len);
                    self.choose(
                        &has,
                        &lane_ir,
                        |this| {
                            let addr = this.element_ptr(&ptr, &lane_ir, &values[1]);
                            Some(this.load(&addr, &lane_ir))
                        },
                        |_| Some(values[2].clone()),
                    )
                    .unwrap()
                } else {
                    let (elem, n) = shape(lanes);
                    let lane_ir = self.ty(elem);
                    let array = self.ty(lanes);
                    let width = self.int("i64", n);
                    let full = self.icmp("uge", &rem, &width);
                    self.choose(
                        &full,
                        &array,
                        |this| {
                            let addr = this.element_ptr(&ptr, &lane_ir, &values[1]);
                            Some(this.load(&addr, &array))
                        },
                        |this| {
                            Some(this.simd_map(&array, n, |this, i| {
                                let idx = this.int("i64", i);
                                let active = this.icmp("ult", &idx, &rem);
                                this.choose(
                                    &active,
                                    &lane_ir,
                                    |this| {
                                        let pos = this.op("add", &values[1], &idx);
                                        let addr = this.element_ptr(&ptr, &lane_ir, &pos);
                                        Some(this.load(&addr, &lane_ir))
                                    },
                                    |_| Some(values[2].clone()),
                                )
                                .unwrap()
                            }))
                        },
                    )
                    .unwrap()
                };
                if let Some(mask) = mask {
                    let active = self.mask_prefix(mask, &rem);
                    let pair = self.zero(&self.ty(ty));
                    let pair = self.insert(&pair, 0, &loaded);
                    self.insert(&pair, 1, &active)
                } else {
                    loaded
                }
            }
            MaskedLoad => {
                let (ptr, len) = self.view_parts(a);
                if !matches!(ty, Type::Simd(..)) {
                    let lane_ir = self.ty(ty);
                    self.choose(
                        &values[2],
                        &lane_ir,
                        |this| {
                            let addr =
                                this.masked_address(&ptr, &len, &values[1], 0, &lane_ir, span);
                            Some(this.load(&addr, &lane_ir))
                        },
                        |_| Some(values[3].clone()),
                    )
                    .unwrap()
                } else {
                    let (elem, n) = shape(ty);
                    let lane_ir = self.ty(elem);
                    let array = self.ty(ty);
                    let mask = self.pack_vector(&values[2], "i1", n);
                    let full = self.vector_all_true(&mask);
                    self.choose(
                        &full,
                        &array,
                        |this| {
                            // All lanes are active and contiguous. Check both ends
                            // before loading the array with ordinary lane alignment.
                            let addr =
                                this.masked_address(&ptr, &len, &values[1], 0, &lane_ir, span);
                            this.masked_address(
                                &ptr,
                                &len,
                                &values[1],
                                n as usize - 1,
                                &lane_ir,
                                span,
                            );
                            Some(this.load(&addr, &array))
                        },
                        |this| {
                            Some(this.simd_map(&array, n, |this, i| {
                                let active = this.extract(&values[2], i, "i1");
                                this.choose(
                                    &active,
                                    &lane_ir,
                                    |this| {
                                        let addr = this.masked_address(
                                            &ptr, &len, &values[1], i, &lane_ir, span,
                                        );
                                        Some(this.load(&addr, &lane_ir))
                                    },
                                    |this| Some(this.extract(&values[3], i, &lane_ir)),
                                )
                                .unwrap()
                            }))
                        },
                    )
                    .unwrap()
                }
            }
            MaskedStore => {
                let (ptr, len) = self.view_parts(&values[1]);
                if !matches!(arg_ty(0), Type::Simd(..)) {
                    let lane_ir = self.ty(arg_ty(0));
                    let yes = self.label();
                    let next = self.label();
                    self.conditional(&values[3], yes, next);
                    self.begin(yes);
                    let addr = self.masked_address(&ptr, &len, &values[2], 0, &lane_ir, span);
                    self.store(&addr, a);
                    self.jump(next);
                    self.begin(next);
                    self.unit()
                } else {
                    let (elem, n) = shape(arg_ty(0));
                    let lane_ir = self.ty(elem);
                    let mask = self.pack_vector(&values[3], "i1", n);
                    let full = self.vector_all_true(&mask);
                    let fast = self.label();
                    let slow = self.label();
                    let done = self.label();
                    self.conditional(&full, fast, slow);
                    self.begin(fast);
                    let addr = self.masked_address(&ptr, &len, &values[2], 0, &lane_ir, span);
                    self.masked_address(&ptr, &len, &values[2], n as usize - 1, &lane_ir, span);
                    self.store(&addr, a);
                    self.jump(done);
                    self.begin(slow);
                    for i in 0..n as usize {
                        let active = self.extract(&values[3], i, "i1");
                        let yes = self.label();
                        let next = self.label();
                        self.conditional(&active, yes, next);
                        self.begin(yes);
                        let addr = self.masked_address(&ptr, &len, &values[2], i, &lane_ir, span);
                        let lane = self.extract(a, i, &lane_ir);
                        self.store(&addr, &lane);
                        self.jump(next);
                        self.begin(next);
                    }
                    self.jump(done);
                    self.begin(done);
                    self.unit()
                }
            }
        };
        Some(result)
    }

    fn masked_address(
        &mut self,
        ptr: &Value,
        len: &Value,
        base: &Value,
        lane: usize,
        lane_ir: &str,
        span: Span,
    ) -> Value {
        // Only called in the active branch, including the checked addition.
        let lane = self.int("i64", lane);
        let index = self.binary(BinaryOp::Add, &Type::Int, base, &lane, span);
        let valid = self.icmp("ult", &index, len);
        self.require(&valid, span, "masked SIMD lane index out of bounds");
        self.element_ptr(ptr, lane_ir, &index)
    }

    fn simd_extremum(&mut self, ty: &Type, a: &Value, b: &Value, min: bool, span: Span) -> Value {
        let first = self.binary(
            if min { BinaryOp::Lt } else { BinaryOp::Gt },
            ty,
            a,
            b,
            span,
        );
        let result = self.select(&first, a, b);
        if !matches!(ty, Type::F32 | Type::F64) {
            return result;
        }
        // Numeric equality conflates the two zeros. Their bit patterns, viewed
        // as signed integers, put negative zero first. Other equal operands
        // have identical bits, so the same tie break is harmless for them.
        let ir = if *ty == Type::F32 { "i32" } else { "i64" };
        let a_bits = self.cast("bitcast", a, ir);
        let b_bits = self.cast("bitcast", b, ir);
        let bits_first = self.icmp(if min { "slt" } else { "sgt" }, &a_bits, &b_bits);
        let tied = self.select(&bits_first, a, b);
        let equal = self.binary(BinaryOp::Eq, ty, a, b, span);
        let result = self.select(&equal, &tied, &result);
        let b_nan = self.binary(BinaryOp::Ne, ty, b, b, span);
        let result = self.select(&b_nan, b, &result);
        let a_nan = self.binary(BinaryOp::Ne, ty, a, a, span);
        self.select(&a_nan, a, &result)
    }

    pub(super) fn simd_chunks(
        &mut self,
        args: &'p [CheckedArgument],
        ty: &Type,
        n: u64,
    ) -> Option<Value> {
        let view = self.sequence(&args[0].value)?;
        let (ptr, len) = self.view_parts(&view);
        let Type::Tuple(parts) = ty else {
            unreachable!("checked simd_chunks tuple")
        };
        let elem = args[0].value.ty.element().expect("checked span element");
        let width = self.int("i64", n);
        let count = self.op("udiv", &len, &width);
        let full = self.op("mul", &count, &width);
        let rem = self.op("sub", &len, &full);
        let prefix = self.view(&ptr, &full);
        let wrapper = self.zero(&self.ty(&parts[0]));
        let wrapper = self.insert(&wrapper, 0, &prefix);
        let tail_ptr = self.element_ptr(&ptr, &self.ty(elem), &full);
        let tail = self.view(&tail_ptr, &rem);
        let tuple = self.zero(&self.ty(ty));
        let tuple = self.insert(&tuple, 0, &wrapper);
        Some(self.insert(&tuple, 1, &tail))
    }

    pub(super) fn simd_chunks_visit(
        &mut self,
        args: &'p [CheckedArgument],
        mutable: bool,
        n: u64,
        visit: Option<crate::checked::FnId>,
    ) -> Option<Value> {
        let receiver = &args[0].value;
        let visitor = &args[1].value;
        let span_ty = super::layout::field(self.module.program, &receiver.ty, 0);
        let elem = span_ty.element().expect("checked simd_chunks element");
        let chunk_ty = if n == 1 {
            elem.clone()
        } else {
            Type::Simd(
                Box::new(elem.clone()),
                Box::new(Type::const_integer(n as i128)),
            )
        };
        let chunk_ir = self.ty(&chunk_ty);
        let wrapper = self.expr(receiver)?;
        let items = self.extract(&wrapper, 0, super::layout::VIEW);
        let (ptr, len) = self.view_parts(&items);
        let width = self.int("i64", n);
        let count = self.op("udiv", &len, &width);
        let callback = if visit.is_some() {
            self.address(visitor)?
        } else {
            self.read_operand(visitor)?
        };
        let ret = if let Some(id) = visit {
            &self.module.program.functions[id.0].return_ty
        } else {
            &visitor.ty.indirect_signature().result
        };
        let ret_ir = self.ty(ret);
        let intent = if mutable {
            crate::checked::ParamIntent::Mut
        } else {
            crate::checked::ParamIntent::Read
        };
        let param = crate::checked::CheckedParam {
            local: crate::checked::LocalId(0),
            name: String::new(),
            intent,
            regions: vec![],
            writeback_from: Vec::new(),
            ty: chunk_ty,
            span: receiver.span,
        };
        let pass_indirect = super::indirect(&param);

        let index_slot = self.slot("i64");
        let zero = self.int("i64", 0);
        let one = self.int("i64", 1);
        self.store(&index_slot, &zero);
        let head = self.label();
        let body = self.label();
        let step = self.label();
        let end = self.label();
        self.jump(head);
        self.begin(head);
        let i = self.load(&index_slot, "i64");
        let more = self.icmp("slt", &i, &count);
        self.conditional(&more, body, end);
        self.begin(body);
        let elem_ptr = self.element_ptr(&ptr, &chunk_ir, &i);
        let mut operands = if let Some(id) = visit {
            self.closure_operands(&callback, &visitor.ty, id)
        } else {
            vec![]
        };
        operands.push(if pass_indirect {
            elem_ptr
        } else {
            self.load(&elem_ptr, &chunk_ir)
        });
        let result = if let Some(id) = visit {
            self.call_fn(id, &operands, &ret_ir)
        } else {
            self.indirect_callback(&callback, &visitor.ty, &operands, &ret_ir)
        };
        let Type::Enum(control, _) = ret else {
            unreachable!("checked SIMD chunks control result")
        };
        let stopped = self.tag_is(&result, crate::checked::VariantId::Enum(*control, 1));
        self.conditional(&stopped, end, step);
        self.begin(step);
        let next = self.op("add", &i, &one);
        self.store(&index_slot, &next);
        self.jump(head);
        self.begin(end);
        Some(self.unit())
    }
}

pub(super) fn shape(ty: &Type) -> (&Type, u64) {
    match ty {
        Type::Simd(elem, n) => (elem, n.array_length()),
        Type::Mask(n) => (&Type::Bool, n.array_length()),
        _ => unreachable!("checked SIMD shape"),
    }
}
