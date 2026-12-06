use super::{Function, Type, UNIT, Value, VariantId, indirect, layout};
use crate::checked::{CheckedArgument, CheckedParam, FnId, LocalId, ParamIntent, ReorderOp};

enum Comparator<'a> {
    Order(FnId),
    Closure(FnId, Value, &'a Type),
    Pointer(Value, &'a Type),
}

impl<'p> Function<'_, 'p> {
    pub(super) fn sequence_reorder(
        &mut self,
        op: ReorderOp,
        args: &'p [CheckedArgument],
    ) -> Option<Value> {
        let source = &args[0].value;
        let view = self.sequence(source)?;
        let (base, len) = self.view_parts(&view);
        let elem = source.ty.element().unwrap();
        let ir = self.ty(elem);
        let one = self.int("i64", 1);
        let compare = match op {
            ReorderOp::Reverse => {
                let half = self.op("lshr", &len, &one);
                self.counted(&half, |this, i| {
                    let last = this.op("sub", &len, &one);
                    let j = this.op("sub", &last, &i);
                    let left = this.element_ptr(&base, &ir, &i);
                    let right = this.element_ptr(&base, &ir, &j);
                    this.swap_slots(&left, &right, &ir);
                });
                return Some(self.unit());
            }
            ReorderOp::Swap => {
                let i = self.expr(&args[1].value)?;
                let j = self.expr(&args[2].value)?;
                let valid_i = self.icmp("ult", &i, &len);
                let valid_j = self.icmp("ult", &j, &len);
                let valid = self.op("and", &valid_i, &valid_j);
                self.require(&valid, source.span, "swap index out of bounds");
                let distinct = self.icmp("ne", &i, &j);
                let swap = self.label();
                let end = self.label();
                self.conditional(&distinct, swap, end);
                self.begin(swap);
                let left = self.element_ptr(&base, &ir, &i);
                let right = self.element_ptr(&base, &ir, &j);
                self.swap_slots(&left, &right, &ir);
                self.jump(end);
                self.begin(end);
                return Some(self.unit());
            }
            ReorderOp::Sort(id) => Comparator::Order(id.expect("specialized Order comparator")),
            ReorderOp::SortBy(direct) => {
                let comparator = &args[1].value;
                if let Some(id) = direct {
                    Comparator::Closure(id, self.address(comparator)?, &comparator.ty)
                } else {
                    let Type::FnPointer(signature) = &comparator.ty else {
                        unreachable!()
                    };
                    Comparator::Pointer(self.expr(comparator)?, &signature.result)
                }
            }
        };
        let param = CheckedParam {
            local: LocalId(0),
            name: String::new(),
            intent: ParamIntent::Read,
            regions: vec![],
            writeback_from: Vec::new(),
            ty: elem.clone(),
            span: source.span,
        };
        self.merge_sort(&base, &len, &param, &compare);
        Some(self.unit())
    }

    fn merge_sort(
        &mut self,
        base: &Value,
        len: &Value,
        param: &CheckedParam,
        compare: &Comparator<'_>,
    ) {
        const PTR: &str = "!llvm.ptr";
        let one = self.int("i64", 1);
        let needs_sort = self.icmp("ugt", len, &one);
        let sort = self.label();
        let done = self.label();
        self.conditional(&needs_sort, sort, done);
        self.begin(sort);
        let elem = layout::of(self.module.program, &param.ty);
        let max = self.int("i64", i64::MAX as u64 / elem.size.max(1));
        let fits = self.icmp("ule", len, &max);
        self.require(&fits, param.span, "sort allocation refused");
        let (bytes, align) = self.list_bytes(len, &param.ty);
        self.module.alloc_zeroed = true;
        let scratch = self.call("__vero_alloc_zeroed", &[bytes.clone(), align.clone()], PTR);
        let null = self.zero(PTR);
        let allocated = self.icmp("ne", &scratch, &null);
        self.require(&allocated, param.span, "sort allocation refused");

        // A pass consumes each input slot once, transferring it to the other
        // buffer. Only the live heads of the two runs reach the comparator.
        let src = self.spill(base);
        let dst = self.spill(&scratch);
        let width_slot = self.spill(&one);
        let start_slot = self.slot("i64");
        let left_slot = self.slot("i64");
        let right_slot = self.slot("i64");
        let pass = self.label();
        let run = self.label();
        let merge = self.label();
        let advance = self.label();
        let finish = self.label();
        self.jump(pass);
        self.begin(pass);
        let from = self.load(&src, PTR);
        let to = self.load(&dst, PTR);
        let width = self.load(&width_slot, "i64");
        let zero = self.int("i64", 0);
        self.store(&start_slot, &zero);
        self.jump(run);
        self.begin(run);
        let start = self.load(&start_slot, "i64");
        let pending = self.icmp("ult", &start, len);
        self.conditional(&pending, merge, advance);
        self.begin(merge);
        let mid = self.run_end(&start, &width, len);
        let end = self.run_end(&mid, &width, len);
        self.store(&left_slot, &start);
        self.store(&right_slot, &mid);
        let count = self.op("sub", &end, &start);
        self.counted(&count, |this, offset| {
            let i = this.load(&left_slot, "i64");
            let j = this.load(&right_slot, "i64");
            let has_left = this.icmp("ult", &i, &mid);
            let has_right = this.icmp("ult", &j, &end);
            let both = this.op("and", &has_left, &has_right);
            let take_right = this
                .choose(
                    &both,
                    "i1",
                    |this| {
                        let a = this.element_ptr(&from, &elem.ir, &i);
                        let b = this.element_ptr(&from, &elem.ir, &j);
                        Some(this.compare_slots(compare, param, &a, &b))
                    },
                    |this| Some(this.invert(&has_left)),
                )
                .unwrap();
            let index = this.select(&take_right, &j, &i);
            let input = this.element_ptr(&from, &elem.ir, &index);
            let pos = this.op("add", &start, &offset);
            let output = this.element_ptr(&to, &elem.ir, &pos);
            let value = this.load(&input, &elem.ir);
            this.store(&output, &value);
            let cursor = this.select(&take_right, &right_slot, &left_slot);
            let next = this.op("add", &index, &one);
            this.store(&cursor, &next);
        });
        self.store(&start_slot, &end);
        self.jump(run);
        self.begin(advance);
        self.store(&src, &to);
        self.store(&dst, &from);
        let width = self.op("add", &width, &width);
        self.store(&width_slot, &width);
        let more = self.icmp("ult", &width, len);
        self.conditional(&more, pass, finish);
        self.begin(finish);
        let in_scratch = self.icmp("eq", &to, &scratch);
        let restore = self.label();
        let free = self.label();
        self.conditional(&in_scratch, restore, free);
        self.begin(restore);
        self.counted(len, |this, i| {
            let input = this.element_ptr(&scratch, &elem.ir, &i);
            let value = this.load(&input, &elem.ir);
            let output = this.element_ptr(base, &elem.ir, &i);
            this.store(&output, &value);
        });
        self.jump(free);
        self.begin(free);
        self.call("__vero_dealloc", &[scratch, bytes, align], UNIT);
        self.jump(done);
        self.begin(done);
    }

    fn run_end(&mut self, start: &Value, width: &Value, len: &Value) -> Value {
        // Both operands are at most i64::MAX, so the unsigned sum fits.
        let end = self.op("add", start, width);
        let fits = self.icmp("ult", &end, len);
        self.select(&fits, &end, len)
    }

    fn swap_slots(&mut self, left: &Value, right: &Value, ir: &str) {
        let a = self.load(left, ir);
        let b = self.load(right, ir);
        self.store(left, &b);
        self.store(right, &a);
    }

    fn compare_slots(
        &mut self,
        comparator: &Comparator<'_>,
        param: &CheckedParam,
        left: &Value,
        right: &Value,
    ) -> Value {
        let args = [left, right].map(|slot| {
            if indirect(param) {
                slot.clone()
            } else {
                self.load(slot, &self.ty(&param.ty))
            }
        });
        let (ordering, ty) = match comparator {
            Comparator::Order(id) => {
                let ty = &self.module.program.functions[id.0].return_ty;
                (
                    self.call(&format!("vero_fn_{}", id.0), &args, &self.ty(ty)),
                    ty,
                )
            }
            Comparator::Closure(id, callback, env_ty) => {
                let ty = &self.module.program.functions[id.0].return_ty;
                let mut operands = self.closure_operands(callback, env_ty, *id);
                operands.extend(args);
                (
                    self.call(&format!("vero_fn_{}", id.0), &operands, &self.ty(ty)),
                    ty,
                )
            }
            Comparator::Pointer(pointer, ty) => (
                self.emit_call(&pointer.name, "!llvm.ptr, ", &args, &self.ty(ty)),
                *ty,
            ),
        };
        let Type::Enum(id, _) = ty else {
            unreachable!()
        };
        self.tag_is(&ordering, VariantId::Enum(*id, 2))
    }
}
