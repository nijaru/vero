use super::{Function, Type, UNIT, Value, VariantId, indirect, layout};
use crate::checked::{
    CheckedArgument, CheckedParam, FnId, LocalId, ParamIntent, ReorderOp, SortKind,
};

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
        ty: &Type,
    ) -> Option<Value> {
        let source = &args[0].value;
        let view = self.sequence(source)?;
        let (base, len) = self.view_parts(&view);
        let elem = source.ty.element().unwrap();
        let ir = self.ty(elem);
        let one = self.int("i64", 1);
        let (kind, compare) = match op {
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
            ReorderOp::Sort(kind, id) => (
                kind,
                Comparator::Order(id.expect("specialized Order comparator")),
            ),
            ReorderOp::SortBy(kind, direct) => {
                let comparator = &args[1].value;
                let comparator = if let Some(id) = direct {
                    Comparator::Closure(id, self.address(comparator)?, &comparator.ty)
                } else {
                    let Type::FnPointer(signature) = &comparator.ty else {
                        unreachable!()
                    };
                    Comparator::Pointer(self.expr(comparator)?, &signature.result)
                };
                (kind, comparator)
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
        if kind == SortKind::Unstable {
            self.heap_sort(&base, &len, &param, &compare);
            return Some(self.unit());
        }

        // Allocate before the first comparison. A null pointer is a
        // successful no-op only when the sequence needs no sorting.
        let needs_sort = self.icmp("ugt", &len, &one);
        let storage = layout::of(self.module.program, elem);
        let max = self.int("i64", i64::MAX as u64 / storage.size.max(1));
        let fits = self.icmp("ule", &len, &max);
        let allocate = self.op("and", &needs_sort, &fits);
        let (bytes, align) = self.list_bytes(&len, elem);
        self.module.alloc_zeroed = true;
        let scratch = self.choose(
            &allocate,
            "!llvm.ptr",
            |this| {
                Some(this.call(
                    "__vero_alloc_zeroed",
                    &[bytes.clone(), align.clone()],
                    "!llvm.ptr",
                ))
            },
            |this| Some(this.zero("!llvm.ptr")),
        )?;
        let null = self.zero("!llvm.ptr");
        let allocated = self.icmp("ne", &scratch, &null);
        let trivial = self.invert(&needs_sort);
        let accepted = self.op("or", &trivial, &allocated);
        self.on_allocation(
            &accepted,
            ty,
            source.span,
            "sort allocation refused",
            |this| {
                let sort = this.label();
                let done = this.label();
                this.conditional(&needs_sort, sort, done);
                this.begin(sort);
                this.merge_sort(&base, &len, &param, &compare, &scratch);
                this.call("__vero_dealloc", &[scratch, bytes, align], UNIT);
                this.jump(done);
                this.begin(done);
            },
        )
    }

    fn merge_sort(
        &mut self,
        base: &Value,
        len: &Value,
        param: &CheckedParam,
        compare: &Comparator<'_>,
        scratch: &Value,
    ) {
        const PTR: &str = "!llvm.ptr";
        let one = self.int("i64", 1);
        let elem = layout::of(self.module.program, &param.ty);
        // A pass consumes each input slot once, transferring it to the other
        // buffer. Only the live heads of the two runs reach the comparator.
        let src = self.spill(base);
        let dst = self.spill(scratch);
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
        let heads = self.label();
        let step = self.label();
        let tail = self.label();
        self.jump(heads);
        self.begin(heads);
        let i = self.load(&left_slot, "i64");
        let j = self.load(&right_slot, "i64");
        let has_left = self.icmp("ult", &i, &mid);
        let has_right = self.icmp("ult", &j, &end);
        let both = self.op("and", &has_left, &has_right);
        let consumed_right = self.op("sub", &j, &mid);
        let pos = self.op("add", &i, &consumed_right);
        let output = self.element_ptr(&to, &elem.ir, &pos);
        self.conditional(&both, step, tail);
        self.begin(step);
        let a = self.element_ptr(&from, &elem.ir, &i);
        let b = self.element_ptr(&from, &elem.ir, &j);
        let take_right = self.compare_slots(compare, param, &a, &b);
        let input = self.select(&take_right, &b, &a);
        let value = self.load(&input, &elem.ir);
        self.store(&output, &value);
        // Each run advances independently of the selected input address.
        let next_i = self.op("add", &i, &one);
        let next_j = self.op("add", &j, &one);
        let left = self.select(&take_right, &i, &next_i);
        let right = self.select(&take_right, &next_j, &j);
        self.store(&left_slot, &left);
        self.store(&right_slot, &right);
        self.jump(heads);
        self.begin(tail);
        // One run is empty. Transfer the remaining contiguous owners at once.
        let index = self.select(&has_left, &i, &j);
        let input = self.element_ptr(&from, &elem.ir, &index);
        let count = self.op("sub", &end, &pos);
        self.copy_elements(&output, &input, &count, elem.size);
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
        let in_scratch = self.icmp("eq", &to, scratch);
        let restore = self.label();
        let free = self.label();
        self.conditional(&in_scratch, restore, free);
        self.begin(restore);
        self.copy_elements(base, scratch, len, elem.size);
        self.jump(free);
        self.begin(free);
    }

    // A bottom-up max heap bounds work even for adversarial inputs. The
    // generated loops use constant stack space and never duplicate owners.
    fn heap_sort(
        &mut self,
        base: &Value,
        len: &Value,
        param: &CheckedParam,
        compare: &Comparator<'_>,
    ) {
        let ir = self.ty(&param.ty);
        let one = self.int("i64", 1);
        let zero = self.int("i64", 0);
        let half = self.op("lshr", len, &one);
        let cursor = self.slot("i64");
        let sift = |this: &mut Self, start: &Value, end: &Value| {
            this.store(&cursor, start);
            let head = this.label();
            let children = this.label();
            let swap = this.label();
            let done = this.label();
            this.jump(head);
            this.begin(head);
            let root = this.load(&cursor, "i64");
            let twice = this.op("add", &root, &root);
            let left = this.op("add", &twice, &one);
            let parent = this.icmp("ult", &left, end);
            this.conditional(&parent, children, done);
            this.begin(children);
            let right = this.op("add", &left, &one);
            let both = this.icmp("ult", &right, end);
            let child = this
                .choose(
                    &both,
                    "i64",
                    |this| {
                        let a = this.element_ptr(base, &ir, &right);
                        let b = this.element_ptr(base, &ir, &left);
                        let larger = this.compare_slots(compare, param, &a, &b);
                        Some(this.select(&larger, &right, &left))
                    },
                    |_| Some(left.clone()),
                )
                .unwrap();
            let a = this.element_ptr(base, &ir, &child);
            let b = this.element_ptr(base, &ir, &root);
            let larger = this.compare_slots(compare, param, &a, &b);
            this.conditional(&larger, swap, done);
            this.begin(swap);
            this.swap_slots(&a, &b, &ir);
            this.store(&cursor, &child);
            this.jump(head);
            this.begin(done);
        };
        self.counted(&half, |this, i| {
            let remaining = this.op("sub", &half, &i);
            let root = this.op("sub", &remaining, &one);
            sift(this, &root, len);
        });
        self.counted_until(len, |this, i, done| {
            let remaining = this.op("sub", len, &i);
            let end = this.op("sub", &remaining, &one);
            let more = this.icmp("ne", &end, &zero);
            let extract = this.label();
            this.conditional(&more, extract, done);
            this.begin(extract);
            let last = this.element_ptr(base, &ir, &end);
            this.swap_slots(base, &last, &ir);
            sift(this, &zero, &end);
        });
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
