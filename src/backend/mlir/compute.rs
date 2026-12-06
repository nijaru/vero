//! Synchronous CPU placement. Admission happens before calling any mapper.
//! An admitted operation completes before its borrowed input can be reused.
use super::*;
use crate::checked::ComputeOp;

const PTR: &str = "!llvm.ptr";
// Host sequence lengths are signed i64. The largest possible complete
// subtree has 2^62 leaves; one slot per height suffices.
const TREE_LEVELS: u64 = i64::BITS as u64 - 1;

struct Callback {
    symbol: String,
    pointer_abi: &'static str,
    captures: Vec<Value>,
}

impl<'p> Function<'_, 'p> {
    pub(super) fn compute_operation(
        &mut self,
        op: ComputeOp,
        args: &'p [CheckedArgument],
        ty: &Type,
    ) -> Option<Value> {
        match op {
            ComputeOp::Accelerators => return Some(self.zero(layout::LIST)),
            ComputeOp::FromSpan => {
                let input = self.expr(&args[0].value)?;
                let (base, len) = self.view_parts(&input);
                let elem = args[0].value.ty.element().unwrap();
                let ir = self.ty(elem);
                let Type::Result { ok, .. } = ty else {
                    unreachable!()
                };
                return self.compute_list(
                    &len,
                    elem,
                    ty,
                    |this, index| {
                        let ptr = this.element_ptr(&base, &ir, &index);
                        this.load(&ptr, &ir)
                    },
                    |this, list| {
                        let tensor = this.zero(&this.ty(ok));
                        this.insert(&tensor, 0, &list)
                    },
                );
            }
            _ => {}
        }
        let target = self.expr(&args[0].value)?;
        let Type::Enum(id, _) = args[0].value.ty else {
            unreachable!()
        };
        let cpu = self.tag_is(&target, VariantId::Enum(id, ComputeOp::CPU));
        self.choose(
            &cpu,
            &self.ty(ty),
            |this| this.cpu_operation(op, args, ty),
            |this| Some(this.compute_error(ty, ComputeOp::UNAVAILABLE)),
        )
    }

    fn cpu_operation(
        &mut self,
        op: ComputeOp,
        args: &'p [CheckedArgument],
        ty: &Type,
    ) -> Option<Value> {
        let input = self.expr(&args[1].value)?;
        let Type::Result { ok, .. } = ty else {
            unreachable!()
        };
        if op == ComputeOp::HistogramU8 {
            let (base, len) = self.view_parts(&input);
            let bins = self.zero(&self.ty(ok));
            let bins = self.spill(&bins);
            let one = self.int("i64", 1);
            self.counted(&len, |this, index| {
                let src = this.element_ptr(&base, "i8", &index);
                let byte = this.load(&src, "i8");
                let bin = this.extend(&byte, "i64", false);
                let slot = this.element_ptr(&bins, "i64", &bin);
                let count = this.load(&slot, "i64");
                let next = this.op("add", &count, &one);
                this.store(&slot, &next);
            });
            let value = self.load(&bins, &self.ty(ok));
            return Some(self.sum(ty, VariantId::Ok, &[(0, value)]));
        }
        let list = self.extract(&input, 0, layout::LIST);
        let (base, len) = self.view_parts(&list);
        let Type::Struct(id, _) = args[1].value.ty else {
            unreachable!()
        };
        let elem = self.module.program.structs[id.0].fields[0]
            .ty
            .element()
            .unwrap();
        let map_id = match op {
            ComputeOp::MapReduce { map, .. } | ComputeOp::MapToHost { map } => map,
            _ => unreachable!(),
        };
        let mapper = self.compute_callback(&args[2].value, map_id)?;
        let map = |this: &mut Self, index: Value, result: &Type| {
            let addr = this.element_ptr(&base, &this.ty(elem), &index);
            let input = this.compute_operand(&addr, elem);
            this.invoke_compute(&mapper, &[input], result)
        };
        match op {
            ComputeOp::MapToHost { .. } => {
                let result = ok.element().unwrap();
                self.compute_list(
                    &len,
                    result,
                    ty,
                    |this, index| map(this, index, result),
                    |_, list| list,
                )
            }
            ComputeOp::MapReduce { reduce, .. } => {
                let reducer = self.compute_callback(&args[3].value, reduce)?;
                let seed = self.expr(&args[4].value)?;
                let fixed = |this: &mut Self| {
                    this.fixed_tree(&len, &seed, ok, &reducer, |this, i| map(this, i, ok))
                };
                let result = if ok.integer_bounds().is_some() {
                    let policy = self.expr(&args[5].value)?;
                    let Type::Enum(id, _) = args[5].value.ty else {
                        unreachable!()
                    };
                    let fixed_tree =
                        self.tag_is(&policy, VariantId::Enum(id, ComputeOp::FIXED_TREE));
                    self.choose(
                        &fixed_tree,
                        &seed.ir,
                        |this| Some(fixed(this)),
                        |this| {
                            // This policy was admitted only with a checked modular
                            // addition reducer. Reduce modulo the accumulator width.
                            let zero = this.zero(&seed.ir);
                            let acc = this.spill(&zero);
                            this.counted(&len, |this, index| {
                                let value = map(this, index, ok);
                                let previous = this.load(&acc, &seed.ir);
                                let sum = this.op("add", &previous, &value);
                                this.store(&acc, &sum);
                            });
                            let sum = this.load(&acc, &seed.ir);
                            Some(this.op("add", &seed, &sum))
                        },
                    )?
                } else {
                    fixed(self)
                };
                Some(self.sum(ty, VariantId::Ok, &[(0, result)]))
            }
            _ => unreachable!(),
        }
    }

    fn compute_list(
        &mut self,
        len: &Value,
        elem: &Type,
        result: &Type,
        mut element: impl FnMut(&mut Self, Value) -> Value,
        wrap: impl Fn(&mut Self, Value) -> Value,
    ) -> Option<Value> {
        let ir = self.ty(result);
        let zero = self.int("i64", 0);
        let empty = self.icmp("eq", len, &zero);
        self.choose(
            &empty,
            &ir,
            |this| {
                let list = this.zero(layout::LIST);
                let owner = wrap(this, list);
                Some(this.sum(result, VariantId::Ok, &[(0, owner)]))
            },
            |this| {
                let layout = layout::of(this.module.program, elem);
                let max = this.int("i64", i64::MAX as u64 / layout.size.max(1));
                let fits = this.icmp("ule", len, &max);
                this.choose(
                    &fits,
                    &ir,
                    |this| {
                        this.module.alloc_zeroed = true;
                        let (bytes, align) = this.list_bytes(len, elem);
                        let data = this.call("__vero_alloc_zeroed", &[bytes, align], PTR);
                        let null = this.zero(PTR);
                        let allocated = this.icmp("ne", &data, &null);
                        this.choose(
                            &allocated,
                            &ir,
                            |this| {
                                this.counted(len, |this, index| {
                                    let value = element(this, index.clone());
                                    let slot = this.element_ptr(&data, &layout.ir, &index);
                                    this.store(&slot, &value);
                                });
                                let list = this.zero(layout::LIST);
                                let list = this.insert(&list, 0, &data);
                                let list = this.insert(&list, 1, len);
                                let list = this.insert(&list, 2, len);
                                let owner = wrap(this, list);
                                Some(this.sum(result, VariantId::Ok, &[(0, owner)]))
                            },
                            |this| Some(this.compute_error(result, ComputeOp::ALLOCATION)),
                        )
                    },
                    |this| Some(this.compute_error(result, ComputeOp::ALLOCATION)),
                )
            },
        )
    }

    fn compute_error(&mut self, result: &Type, tag: usize) -> Value {
        let Type::Result { err, .. } = result else {
            unreachable!()
        };
        let Type::Enum(id, _) = **err else {
            unreachable!()
        };
        let error = self.sum(err, VariantId::Enum(id, tag), &[]);
        self.sum(result, VariantId::Err, &[(0, error)])
    }

    fn compute_callback(
        &mut self,
        expr: &'p CheckedExpr,
        direct: Option<FnId>,
    ) -> Option<Callback> {
        Some(if let Some(id) = direct {
            let env = self.address(expr)?;
            Callback {
                symbol: format!("@vero_fn_{}", id.0),
                pointer_abi: "",
                captures: self.closure_operands(&env, &expr.ty, id),
            }
        } else {
            Callback {
                symbol: self.expr(expr)?.name,
                pointer_abi: "!llvm.ptr, ",
                captures: vec![],
            }
        })
    }

    fn compute_operand(&mut self, addr: &Value, ty: &Type) -> Value {
        if read_indirect(ty) {
            addr.clone()
        } else {
            self.load(addr, &self.ty(ty))
        }
    }

    fn invoke_compute(&mut self, callback: &Callback, inputs: &[Value], result: &Type) -> Value {
        let mut operands = callback.captures.clone();
        operands.extend_from_slice(inputs);
        self.emit_call(
            &callback.symbol,
            callback.pointer_abi,
            &operands,
            &self.ty(result),
        )
    }

    fn combine(&mut self, reducer: &Callback, left: &Value, right: &Value, elem: &Type) -> Value {
        let operands = if read_indirect(elem) {
            [self.spill(left), self.spill(right)]
        } else {
            [left.clone(), right.clone()]
        };
        self.invoke_compute(reducer, &operands, elem)
    }

    fn fixed_tree(
        &mut self,
        len: &Value,
        seed: &Value,
        elem: &Type,
        reducer: &Callback,
        map: impl FnOnce(&mut Self, Value) -> Value,
    ) -> Value {
        let zero = self.int("i64", 0);
        let one = self.int("i64", 1);
        let empty = self.icmp("eq", len, &zero);
        self.choose(
            &empty,
            &seed.ir,
            |_| Some(seed.clone()),
            |this| {
                // The binary representation of the prefix length describes a
                // stack of complete subtrees, from largest (left) to smallest
                // (right). Carry merges adjacent siblings in input order.
                let ir = &seed.ir;
                let stack = this.slot(&format!("!llvm.array<{TREE_LEVELS} x {ir}>"));
                let carry = this.slot(ir);
                let height = this.slot("i64");
                let bits = this.slot("i64");
                this.counted(len, |this, index| {
                    let mapped = map(this, index.clone());
                    this.store(&carry, &mapped);
                    this.store(&height, &zero);
                    this.store(&bits, &index);
                    let head = this.label();
                    let merge = this.label();
                    let save = this.label();
                    this.jump(head);
                    this.begin(head);
                    let level = this.load(&height, "i64");
                    let prefix = this.load(&bits, "i64");
                    let bit = this.op("and", &prefix, &one);
                    let occupied = this.icmp("ne", &bit, &zero);
                    let slot = this.element_ptr(&stack, ir, &level);
                    this.conditional(&occupied, merge, save);
                    this.begin(merge);
                    let left = this.load(&slot, ir);
                    let right = this.load(&carry, ir);
                    let value = this.combine(reducer, &left, &right, elem);
                    this.store(&carry, &value);
                    let next = this.op("add", &level, &one);
                    this.store(&height, &next);
                    let remaining = this.op("lshr", &prefix, &one);
                    this.store(&bits, &remaining);
                    this.jump(head);
                    this.begin(save);
                    let value = this.load(&carry, ir);
                    this.store(&slot, &value);
                });
                // Fold surviving subtrees right-to-left, then combine the seed
                // as the left operand exactly once. Empty input never calls reduce.
                let seen = this.slot("i1");
                let no = this.boolean(false);
                this.store(&seen, &no);
                let levels = this.int("i64", TREE_LEVELS);
                this.counted(&levels, |this, level| {
                    let mask = this.op("shl", &one, &level);
                    let bit = this.op("and", len, &mask);
                    let occupied = this.icmp("ne", &bit, &zero);
                    let visit = this.label();
                    let skip = this.label();
                    this.conditional(&occupied, visit, skip);
                    this.begin(visit);
                    let slot = this.element_ptr(&stack, ir, &level);
                    let left = this.load(&slot, ir);
                    let have_right = this.load(&seen, "i1");
                    let value = this
                        .choose(
                            &have_right,
                            ir,
                            |this| {
                                let right = this.load(&carry, ir);
                                Some(this.combine(reducer, &left, &right, elem))
                            },
                            |_| Some(left.clone()),
                        )
                        .unwrap();
                    this.store(&carry, &value);
                    let yes = this.boolean(true);
                    this.store(&seen, &yes);
                    this.jump(skip);
                    this.begin(skip);
                });
                let tree = this.load(&carry, ir);
                Some(this.combine(reducer, seed, &tree, elem))
            },
        )
        .unwrap()
    }
}
