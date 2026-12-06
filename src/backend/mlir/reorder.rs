use super::{Function, Type, Value, VariantId, indirect};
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
        let zero = self.int("i64", 0);
        let cursor = self.slot("i64");
        let param = CheckedParam {
            local: LocalId(0),
            name: String::new(),
            intent: ParamIntent::Read,
            regions: vec![],
            ty: elem.clone(),
            span: source.span,
        };
        // Stable insertion sort using adjacent swaps. Every slot stays
        // initialized at each call boundary, including with an affine element.
        self.counted(&len, |this, index| {
            this.store(&cursor, &index);
            let head = this.label();
            let test = this.label();
            let swap = this.label();
            let end = this.label();
            this.jump(head);
            this.begin(head);
            let right_index = this.load(&cursor, "i64");
            let has_left = this.icmp("ne", &right_index, &zero);
            this.conditional(&has_left, test, end);
            this.begin(test);
            let left_index = this.op("sub", &right_index, &one);
            let left = this.element_ptr(&base, &ir, &left_index);
            let right = this.element_ptr(&base, &ir, &right_index);
            let greater = this.compare_slots(&compare, &param, &left, &right);
            this.conditional(&greater, swap, end);
            this.begin(swap);
            this.swap_slots(&left, &right, &ir);
            this.store(&cursor, &left_index);
            this.jump(head);
            this.begin(end);
        });
        Some(self.unit())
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
