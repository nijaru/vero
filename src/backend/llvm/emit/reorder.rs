//! Stable bottom-up merges and in-place unstable heaps operate on owning slots.
use super::buffer::int;
use super::traverse::Callback;
use super::*;
use crate::checked::{ParamIntent, ReorderOp, SortKind};

fn exchange(f: &mut LlvmFunction, bb: usize, a: &LlvmVal, b: &LlvmVal, ty: &LlvmType) {
    let x = f.load(bb, a, ty.clone());
    let y = f.load(bb, b, ty.clone());
    f.store(bb, &x, b);
    f.store(bb, &y, a);
}
struct Sort {
    base: LlvmVal,
    len: LlvmVal,
    ir: LlvmType,
    indirect: bool,
    compare: Callback,
}
impl Sort {
    fn greater(
        &self,
        module: &ModuleEmitter,
        f: &mut LlvmFunction,
        bb: usize,
        a: &LlvmVal,
        b: &LlvmVal,
    ) -> LlvmVal {
        let args = [a, b].map(|p| {
            if self.indirect {
                p.clone()
            } else {
                f.load(bb, p, self.ir.clone())
            }
        });
        let result = self.compare.call(module, f, bb, &args);
        let tag = f.extractvalue(bb, &result, 0, LlvmType::I32);
        f.icmp(bb, "eq", &tag, &LlvmVal::int(32, 2))
    }
    fn merge(&self, em: &mut FnEmitter, cur: &mut usize, scratch: &LlvmVal, size: u64) {
        let src = em.spill(*cur, &self.base);
        let dst = em.spill(*cur, scratch);
        let width = em.spill(*cur, &int(1));
        let start = em.func.alloca(&LlvmType::I64);
        let left = em.func.alloca(&LlvmType::I64);
        let right = em.func.alloca(&LlvmType::I64);
        let f = &mut em.func;
        let [
            pass,
            run,
            merge,
            heads,
            step,
            tail,
            advance,
            finish,
            restore,
            done,
        ] = [
            "pass", "run", "merge", "heads", "step", "tail", "advance", "finish", "restore",
            "sorted",
        ]
        .map(|s| f.add_fresh_block(s));
        f.branch(*cur, pass);
        let from = f.load(pass, &src, LlvmType::Ptr);
        let to = f.load(pass, &dst, LlvmType::Ptr);
        let w = f.load(pass, &width, LlvmType::I64);
        f.store(pass, &int(0), &start);
        f.branch(pass, run);
        let begin = f.load(run, &start, LlvmType::I64);
        let more = f.icmp(run, "ult", &begin, &self.len);
        f.branch_if(run, &more, merge, advance);
        let mut run_end = |i: &LlvmVal| {
            let end = f.binop(merge, "add", i, &w);
            let fits = f.icmp(merge, "ult", &end, &self.len);
            f.select(merge, &fits, &end, &self.len)
        };
        let mid = run_end(&begin);
        let end = run_end(&mid);
        f.store(merge, &begin, &left);
        f.store(merge, &mid, &right);
        f.branch(merge, heads);
        let i = f.load(heads, &left, LlvmType::I64);
        let j = f.load(heads, &right, LlvmType::I64);
        let has_left = f.icmp(heads, "ult", &i, &mid);
        let has_right = f.icmp(heads, "ult", &j, &end);
        let both = f.binop(heads, "and", &has_left, &has_right);
        let used = f.binop(heads, "sub", &j, &mid);
        let pos = f.binop(heads, "add", &i, &used);
        let output = f.gep_elem(heads, &self.ir, &to, &pos);
        f.branch_if(heads, &both, step, tail);
        let a = f.gep_elem(step, &self.ir, &from, &i);
        let b = f.gep_elem(step, &self.ir, &from, &j);
        let take_right = self.greater(em.module, f, step, &a, &b);
        let input = f.select(step, &take_right, &b, &a);
        let value = f.load(step, &input, self.ir.clone());
        f.store(step, &value, &output);
        let next_i = f.binop(step, "add", &i, &int(1));
        let next_j = f.binop(step, "add", &j, &int(1));
        let l = f.select(step, &take_right, &i, &next_i);
        let r = f.select(step, &take_right, &next_j, &j);
        f.store(step, &l, &left);
        f.store(step, &r, &right);
        f.branch(step, heads);
        let index = f.select(tail, &has_left, &i, &j);
        let input = f.gep_elem(tail, &self.ir, &from, &index);
        let count = f.binop(tail, "sub", &end, &pos);
        em.copy_items(tail, &output, &input, &count, size);
        let f = &mut em.func;
        f.store(tail, &end, &start);
        f.branch(tail, run);
        f.store(advance, &to, &src);
        f.store(advance, &from, &dst);
        let twice = f.binop(advance, "add", &w, &w);
        f.store(advance, &twice, &width);
        let more = f.icmp(advance, "ult", &twice, &self.len);
        f.branch_if(advance, &more, pass, finish);
        let copy = f.icmp(finish, "eq", &to, scratch);
        f.branch_if(finish, &copy, restore, done);
        em.copy_items(restore, &self.base, scratch, &self.len, size);
        em.func.branch(restore, done);
        *cur = done;
    }
    fn heap(&self, module: &ModuleEmitter, f: &mut LlvmFunction, cur: &mut usize) {
        let half = f.binop(*cur, "lshr", &self.len, &int(1));
        let cursor = f.alloca(&LlvmType::I64);
        let sift = |f: &mut LlvmFunction, bb: &mut usize, start: &LlvmVal, end: &LlvmVal| {
            let [head, children, pick, compare, swap, done] =
                ["sift", "children", "pick", "compare", "swap", "done"]
                    .map(|s| f.add_fresh_block(s));
            f.store(*bb, start, &cursor);
            f.branch(*bb, head);
            let root = f.load(head, &cursor, LlvmType::I64);
            let twice = f.binop(head, "add", &root, &root);
            let left = f.binop(head, "add", &twice, &int(1));
            let parent = f.icmp(head, "ult", &left, end);
            f.branch_if(head, &parent, children, done);
            let right = f.binop(children, "add", &left, &int(1));
            let both = f.icmp(children, "ult", &right, end);
            f.branch_if(children, &both, pick, compare);
            let a = f.gep_elem(pick, &self.ir, &self.base, &right);
            let b = f.gep_elem(pick, &self.ir, &self.base, &left);
            let larger = self.greater(module, f, pick, &a, &b);
            let best = f.select(pick, &larger, &right, &left);
            f.branch(pick, compare);
            let child = LlvmVal::local(LlvmType::I64, f.fresh("child"));
            let incoming = vec![
                (left.repr, f.blocks[children].label.clone()),
                (best.repr, f.blocks[pick].label.clone()),
            ];
            f.blocks[compare].phis.push(LlvmPhi {
                result: child.repr.clone(),
                ty: LlvmType::I64,
                incoming,
            });
            let a = f.gep_elem(compare, &self.ir, &self.base, &child);
            let b = f.gep_elem(compare, &self.ir, &self.base, &root);
            let larger = self.greater(module, f, compare, &a, &b);
            f.branch_if(compare, &larger, swap, done);
            exchange(f, swap, &a, &b, &self.ir);
            f.store(swap, &child, &cursor);
            f.branch(swap, head);
            *bb = done;
        };
        f.counted(cur, &half, |f, bb, i, _| {
            let rem = f.binop(*bb, "sub", &half, i);
            let root = f.binop(*bb, "sub", &rem, &int(1));
            sift(f, bb, &root, &self.len);
        });
        f.counted(cur, &self.len, |f, bb, i, done| {
            let rem = f.binop(*bb, "sub", &self.len, i);
            let end = f.binop(*bb, "sub", &rem, &int(1));
            let more = f.icmp(*bb, "ne", &end, &int(0));
            let extract = f.add_fresh_block("extract");
            f.branch_if(*bb, &more, extract, done);
            let last = f.gep_elem(extract, &self.ir, &self.base, &end);
            exchange(f, extract, &self.base, &last, &self.ir);
            *bb = extract;
            sift(f, bb, &int(0), &end);
        });
    }
}
impl FnEmitter<'_, '_> {
    pub(super) fn reorder(
        &mut self,
        cur: &mut usize,
        op: ReorderOp,
        args: &[crate::mir::CallArg],
        ret: &Type,
        span: Span,
    ) -> Option<LlvmVal> {
        let id = args[0].value;
        if matches!(op, ReorderOp::Swap) && args.len() == 2 {
            let dst = self.val(id);
            let old = self.operand(*cur, id);
            let new = self.operand(*cur, args[1].value);
            self.func.store(*cur, &new, &dst);
            if args[1].acquisition == Acquisition::Mut {
                self.func.store(*cur, &old, &self.val(args[1].value));
                return None;
            }
            return Some(old);
        }
        let (base, len) = self.sequence_parts(*cur, id);
        let elem = self.argument_ty(id).element().unwrap().clone();
        let storage = layout_of(self.module.program, &elem);
        let ir = &storage.ty;
        let (kind, compare) = match op {
            ReorderOp::Reverse => {
                let half = self.func.binop(*cur, "lshr", &len, &int(1));
                self.func.counted(cur, &half, |f, bb, i, _| {
                    let last = f.binop(*bb, "sub", &len, &int(1));
                    let j = f.binop(*bb, "sub", &last, i);
                    let a = f.gep_elem(*bb, ir, &base, i);
                    let b = f.gep_elem(*bb, ir, &base, &j);
                    exchange(f, *bb, &a, &b, ir);
                });
                return None;
            }
            ReorderOp::Swap => {
                let i = self.operand(*cur, args[1].value);
                let j = self.operand(*cur, args[2].value);
                let x = self.func.icmp(*cur, "ult", &i, &len);
                let y = self.func.icmp(*cur, "ult", &j, &len);
                let valid = self.func.binop(*cur, "and", &x, &y);
                self.emit_require(cur, &valid, span, "swap index out of bounds");
                let a = self.func.gep_elem(*cur, ir, &base, &i);
                let b = self.func.gep_elem(*cur, ir, &base, &j);
                exchange(&mut self.func, *cur, &a, &b, ir);
                return None;
            }
            ReorderOp::Sort(k, id) => (k, self.callback(*cur, id, None)),
            ReorderOp::SortBy(k, id) => (k, self.callback(*cur, id, Some(args[1].value))),
        };
        let sort = Sort {
            base,
            len: len.clone(),
            ir: ir.clone(),
            indirect: super::super::layout::indirect_input(ParamIntent::Read, &elem),
            compare,
        };
        if kind == SortKind::Unstable {
            sort.heap(self.module, &mut self.func, cur);
            return None;
        }
        let needs = self.func.icmp(*cur, "ugt", &len, &int(1));
        let success = self.emit_sum(*cur, ret, VariantId::Ok, &[]);
        Some(self.when(cur, &needs, success.clone(), |this, bb| {
            let stride = storage.size.max(1);
            let fits = this
                .func
                .icmp(*bb, "ule", &len, &int(i64::MAX as u64 / stride));
            let ptr = this.when(bb, &fits, LlvmVal::null_ptr(), |this, bb| {
                let bytes = this.func.binop(*bb, "mul", &len, &int(stride));
                this.runtime_call(
                    *bb,
                    "__vero_alloc_zeroed",
                    &[bytes, int(storage.align)],
                    LlvmType::Ptr,
                )
            });
            let valid = this.func.icmp(*bb, "ne", &ptr, &LlvmVal::null_ptr());
            let no = this.refused(*bb, ret, None);
            this.when(bb, &valid, no, |this, bb| {
                sort.merge(this, bb, &ptr, storage.size);
                this.module
                    .free_storage(&mut this.func, *bb, &ptr, &len, &storage);
                success
            })
        }))
    }
}
