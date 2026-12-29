//! Contiguous and ring buffers share a prefix (base, length, capacity).
use super::super::layout::LlvmLayout;
use super::*;

pub(super) fn int(n: impl Into<i128>) -> LlvmVal {
    LlvmVal::int(64, n.into())
}

impl LlvmFunction {
    pub(super) fn branch(&mut self, bb: usize, target: usize) {
        let label = self.blocks[target].label.clone();
        self.br(bb, &label)
    }
    pub(super) fn branch_if(&mut self, bb: usize, cond: &LlvmVal, yes: usize, no: usize) {
        let a = self.blocks[yes].label.clone();
        let b = self.blocks[no].label.clone();
        self.cond_br(bb, cond, &a, &b)
    }
    pub(super) fn counted(
        &mut self,
        cur: &mut usize,
        count: &LlvmVal,
        body: impl FnOnce(&mut Self, &mut usize, &LlvmVal, usize),
    ) {
        let head = self.add_fresh_block("head");
        let mut step = self.add_fresh_block("body");
        let end = self.add_fresh_block("done");
        self.branch(*cur, head);
        let i = LlvmVal::local(LlvmType::I64, self.fresh("i"));
        let more = self.icmp(head, "ult", &i, count);
        self.branch_if(head, &more, step, end);
        body(self, &mut step, &i, end);
        let next = self.binop(step, "add", &i, &int(1));
        self.branch(step, head);
        let incoming = vec![
            ("0".into(), self.blocks[*cur].label.clone()),
            (next.repr, self.blocks[step].label.clone()),
        ];
        self.blocks[head].phis.push(LlvmPhi {
            result: i.repr,
            ty: LlvmType::I64,
            incoming,
        });
        *cur = end;
    }
    pub(super) fn set_field(
        &mut self,
        bb: usize,
        owner: &LlvmVal,
        ty: &LlvmType,
        i: usize,
        v: &LlvmVal,
    ) {
        let p = self.gep_struct_field(bb, ty, owner, i);
        self.store(bb, v, &p);
    }
}

pub(super) struct Buffer {
    pub base: LlvmVal,
    pub len: LlvmVal,
    pub cap: LlvmVal,
    pub head: Option<LlvmVal>,
    pub elem: LlvmLayout,
    pub ty: LlvmType,
}
impl Buffer {
    pub(super) fn new(f: &mut LlvmFunction, bb: usize, v: &LlvmVal, elem: LlvmLayout) -> Self {
        let ring = matches!(&v.ty,LlvmType::Struct(fields) if fields.len()==4);
        Self {
            base: f.extractvalue(bb, v, 0, LlvmType::Ptr),
            len: f.extractvalue(bb, v, 1, LlvmType::I64),
            cap: f.extractvalue(bb, v, 2, LlvmType::I64),
            head: ring.then(|| f.extractvalue(bb, v, 3, LlvmType::I64)),
            elem,
            ty: v.ty.clone(),
        }
    }
    pub(super) fn index(&self, f: &mut LlvmFunction, bb: usize, i: &LlvmVal) -> LlvmVal {
        let Some(head) = &self.head else {
            return i.clone();
        };
        let mask = f.binop(bb, "sub", &self.cap, &int(1));
        let idx = f.binop(bb, "add", head, i);
        f.binop(bb, "and", &idx, &mask)
    }
    pub(super) fn slot(&self, f: &mut LlvmFunction, bb: usize, i: &LlvmVal) -> LlvmVal {
        let idx = self.index(f, bb, i);
        f.gep_elem(bb, &self.elem.ty, &self.base, &idx)
    }
    pub(super) fn drop_suffix(
        &self,
        f: &mut LlvmFunction,
        cur: &mut usize,
        keep: &LlvmVal,
        glue: &str,
    ) {
        let count = f.binop(*cur, "sub", &self.len, keep);
        let last = f.binop(*cur, "sub", &self.len, &int(1));
        f.counted(cur, &count, |f, bb, i, _| {
            let idx = f.binop(*bb, "sub", &last, i);
            let slot = self.slot(f, *bb, &idx);
            f.call(*bb, &format!("@{glue}"), &[slot], LlvmType::Void);
        });
    }
    pub(super) fn free(&self, module: &mut ModuleEmitter, f: &mut LlvmFunction, bb: usize) {
        module.free_storage(f, bb, &self.base, &self.cap, &self.elem);
    }
}
impl ModuleEmitter<'_> {
    pub(super) fn free_storage(
        &mut self,
        f: &mut LlvmFunction,
        bb: usize,
        base: &LlvmVal,
        cap: &LlvmVal,
        elem: &LlvmLayout,
    ) {
        let bytes = f.binop(bb, "mul", cap, &int(elem.size.max(1)));
        self.llvm.declare(
            "__vero_dealloc",
            LlvmType::Void,
            vec![LlvmType::Ptr, LlvmType::I64, LlvmType::I64],
            "",
        );
        f.call(
            bb,
            "@__vero_dealloc",
            &[base.clone(), bytes, int(elem.align)],
            LlvmType::Void,
        );
    }
}
impl FnEmitter<'_, '_> {
    pub(super) fn allocate(
        &mut self,
        cur: &mut usize,
        cap: &LlvmVal,
        elem: &LlvmLayout,
    ) -> LlvmVal {
        let stride = elem.size.max(1);
        let fits = self
            .func
            .icmp(*cur, "ule", cap, &int(i64::MAX as u64 / stride));
        let nonempty = self.func.icmp(*cur, "ne", cap, &int(0));
        let alloc = self.func.binop(*cur, "and", &fits, &nonempty);
        self.when(cur, &alloc, LlvmVal::null_ptr(), |this, bb| {
            let size = this.func.binop(*bb, "mul", cap, &int(stride));
            this.runtime_call(*bb, "__vero_alloc", &[size, int(elem.align)], LlvmType::Ptr)
        })
    }
    pub(super) fn rounded_capacity(&mut self, bb: usize, required: &LlvmVal) -> LlvmVal {
        let last = self.func.binop(bb, "sub", required, &int(1));
        let last = self.func.binop(bb, "or", &last, &int(3));
        let zeros = self.intrinsic(bb, "ctlz", &[last, LlvmVal::bool(false)], LlvmType::I64);
        let shift = self.func.binop(bb, "sub", &zeros, &int(1));
        let overflow = self.func.icmp(bb, "eq", &zeros, &int(0));
        let shift = self.func.select(bb, &overflow, &int(0), &shift);
        self.func.binop(bb, "lshr", &int(1u64 << 63), &shift)
    }
    pub(super) fn copy_items(
        &mut self,
        bb: usize,
        dst: &LlvmVal,
        src: &LlvmVal,
        n: &LlvmVal,
        size: u64,
    ) {
        if size == 0 {
            return;
        }
        let bytes = self.func.binop(bb, "mul", n, &int(size));
        self.runtime_call(
            bb,
            "llvm.memcpy.p0.p0.i64",
            &[dst.clone(), src.clone(), bytes, LlvmVal::bool(false)],
            LlvmType::Void,
        );
    }
    pub(super) fn ensure_buffer(
        &mut self,
        cur: &mut usize,
        owner: &LlvmVal,
        old: &Buffer,
        required: &LlvmVal,
    ) -> LlvmVal {
        let grow = self.func.icmp(*cur, "ugt", required, &old.cap);
        self.when(cur, &grow, LlvmVal::bool(true), |this, bb| {
            let cap = if old.head.is_some() {
                this.rounded_capacity(*bb, required)
            } else {
                let empty = this.func.icmp(*bb, "eq", &old.cap, &int(0));
                let doubled = this.func.binop(*bb, "add", &old.cap, &old.cap);
                let preferred = this.func.select(*bb, &empty, &int(4), &doubled);
                let big = this.func.icmp(
                    *bb,
                    "ugt",
                    &preferred,
                    &int(i64::MAX as u64 / old.elem.size.max(1)),
                );
                let small = this.func.icmp(*bb, "ult", &preferred, required);
                let exact = this.func.binop(*bb, "or", &big, &small);
                this.func.select(*bb, &exact, required, &preferred)
            };
            let data = this.allocate(bb, &cap, &old.elem);
            let ok = this.func.icmp(*bb, "ne", &data, &LlvmVal::null_ptr());
            this.when(bb, &ok, LlvmVal::bool(false), |this, bb| {
                if let Some(head) = &old.head {
                    let tail = this.func.binop(*bb, "sub", &old.cap, head);
                    let wraps = this.func.icmp(*bb, "ugt", &old.len, &tail);
                    let first = this.func.select(*bb, &wraps, &tail, &old.len);
                    let second = this.func.binop(*bb, "sub", &old.len, &first);
                    let src = this.func.gep_elem(*bb, &old.elem.ty, &old.base, head);
                    this.copy_items(*bb, &data, &src, &first, old.elem.size);
                    let dst = this.func.gep_elem(*bb, &old.elem.ty, &data, &first);
                    this.copy_items(*bb, &dst, &old.base, &second, old.elem.size);
                    this.func.set_field(*bb, owner, &old.ty, 3, &int(0));
                } else {
                    this.copy_items(*bb, &data, &old.base, &old.len, old.elem.size);
                }
                old.free(this.module, &mut this.func, *bb);
                this.func.set_field(*bb, owner, &old.ty, 0, &data);
                this.func.set_field(*bb, owner, &old.ty, 2, &cap);
                LlvmVal::bool(true)
            })
        })
    }
}
