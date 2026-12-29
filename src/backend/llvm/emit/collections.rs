//! Typed block cursor for collection algorithms shared by calls and drop glue.
//! Inputs are evaluated MIR operands. No source expressions or checker contexts
//! are available while constructing a probe, a growth path, or a destructor.
use super::super::layout::{self, LlvmLayout};
use super::buffer::int;
use super::traverse::Callback;
use super::*;
use crate::checked::{ListOp, ParamIntent, PoolKind};
use std::borrow::Borrow;
mod dispatch;
mod hash;
mod map;
mod pool;
mod set;

type Value = LlvmVal;

impl super::runtime::Host<'_, '_> {
    pub(super) fn visit_map(
        &mut self,
        owner: &Value,
        key: &Type,
        item: &Type,
        visit: impl FnOnce(&mut super::runtime::Host<'_, '_>, Value, Value),
    ) {
        let mut cursor = Cursor::new(self.module, self.f, self.bb);
        let table = cursor.map_table(owner);
        let slots = cursor.map_slots(key, item);
        cursor.map_visit_occupied(&table, &slots, |c, slot, _| {
            let k = c.map_slot_field(&slot, &slots, map::KEY);
            let v = c.map_slot_field(&slot, &slots, map::VALUE);
            let mut host = super::runtime::Host {
                module: c.module,
                f: c.f,
                bb: c.bb,
                error: None,
            };
            visit(&mut host, k, v);
            c.bb = host.bb;
            c.error = host.error;
        });
        if let Err(err) = cursor.finish(&mut self.bb) {
            self.error = Some(err)
        }
    }
}
use LlvmType::{Ptr as PTR, Void as UNIT};
struct Argument {
    ty: Type,
    ptr: Value,
}
fn pool_ty() -> LlvmType {
    LlvmType::Struct(vec![
        PTR,
        LlvmType::I32,
        LlvmType::I32,
        LlvmType::I32,
        LlvmType::I32,
    ])
}
fn map_ty() -> LlvmType {
    LlvmType::Struct(vec![PTR, LlvmType::I64, LlvmType::I64])
}
struct Cursor<'f, 'p> {
    module: &'f mut ModuleEmitter<'p>,
    f: &'f mut LlvmFunction,
    bb: usize,
    error: Option<Diagnostic>,
    factory: Option<Callback>,
}
impl<'f, 'p> Cursor<'f, 'p> {
    fn new(module: &'f mut ModuleEmitter<'p>, f: &'f mut LlvmFunction, bb: usize) -> Self {
        Self {
            module,
            f,
            bb,
            error: None,
            factory: None,
        }
    }
    fn finish(self, cur: &mut usize) -> Result<()> {
        *cur = self.bb;
        if let Some(e) = self.error {
            Err(e)
        } else {
            Ok(())
        }
    }
    fn ty(&self, t: &Type) -> LlvmType {
        layout_of(self.module.program, t).ty
    }
    fn value(&mut self, a: &Argument) -> Value {
        self.load(&a.ptr, self.ty(&a.ty))
    }
    fn slot(&mut self, ty: LlvmType) -> Value {
        self.f.alloca(&ty)
    }
    fn load(&mut self, p: &Value, t: impl Borrow<LlvmType>) -> Value {
        self.f.load(self.bb, p, t.borrow().clone())
    }
    fn store(&mut self, p: &Value, v: &Value) {
        self.f.store(self.bb, v, p)
    }
    fn spill(&mut self, v: &Value) -> Value {
        let p = self.slot(v.ty.clone());
        self.store(&p, v);
        p
    }
    fn field(&mut self, p: &Value, t: &LlvmType, i: usize) -> Value {
        self.f.gep_struct_field(self.bb, t, p, i)
    }
    fn element_ptr(&mut self, p: &Value, t: &LlvmType, i: &Value) -> Value {
        self.f.gep_elem(self.bb, t, p, i)
    }
    fn extract(&mut self, v: &Value, i: usize, t: LlvmType) -> Value {
        self.f.extractvalue(self.bb, v, i, t)
    }
    fn insert(&mut self, v: &Value, i: usize, x: &Value) -> Value {
        self.f.insertvalue(self.bb, v, x, i)
    }
    fn zero(&self, t: impl Borrow<LlvmType>) -> Value {
        Value::zero(t.borrow().clone())
    }
    fn unit(&self) -> Value {
        Value::zero(LlvmType::Struct(vec![]))
    }
    fn boolean(&self, b: bool) -> Value {
        Value::bool(b)
    }
    fn invert(&mut self, x: &Value) -> Value {
        self.op("xor", x, &Value::bool(true))
    }
    fn op(&mut self, name: &str, x: &Value, y: &Value) -> Value {
        self.f.binop(self.bb, name, x, y)
    }
    fn icmp(&mut self, name: &str, x: &Value, y: &Value) -> Value {
        self.f.icmp(self.bb, name, x, y)
    }
    fn select(&mut self, test: &Value, a: &Value, b: &Value) -> Value {
        self.f.select(self.bb, test, a, b)
    }
    fn cast(&mut self, name: &str, x: &Value, t: LlvmType) -> Value {
        if x.ty == t {
            x.clone()
        } else {
            self.f.cast(self.bb, name, x, t)
        }
    }
    fn view(&mut self, p: &Value, n: &Value) -> Value {
        let v = self.zero(self.ty(&Type::Str));
        let v = self.insert(&v, 0, p);
        self.insert(&v, 1, n)
    }
    fn view_parts(&mut self, v: &Value) -> (Value, Value) {
        (self.extract(v, 0, PTR), self.extract(v, 1, LlvmType::I64))
    }
    fn text_view(&mut self, text: &Value) -> Value {
        let t = self.ty(&Type::Str);
        let out = self.slot(t.clone());
        self.call("__vero_text_view", &[text.clone(), out.clone()], UNIT);
        self.load(&out, t)
    }
    fn call(&mut self, name: &str, args: &[Value], ret: LlvmType) -> Value {
        self.module.llvm.declare(
            name,
            ret.clone(),
            args.iter().map(|v| v.ty.clone()).collect(),
            "",
        );
        self.f.call(self.bb, &format!("@{name}"), args, ret)
    }
    fn call_fn(&mut self, id: FnId, args: &[Value], ret: LlvmType) -> Value {
        self.f.call(self.bb, &self.module.symbol(id.0), args, ret)
    }
    fn sum(&mut self, t: &Type, variant: VariantId, fields: &[(usize, Value)]) -> Value {
        let values = fields
            .iter()
            .enumerate()
            .map(|(i, (j, v))| {
                debug_assert_eq!(i, *j);
                v.clone()
            })
            .collect::<Vec<_>>();
        self.f
            .sum(self.module.program, self.bb, t, variant, &values)
    }
    fn allocation_refused(&mut self, t: &Type) -> Value {
        self.sum(t, layout::variants(self.module.program, t)[0], &[])
    }
    fn has_drop(&mut self, t: &Type) -> bool {
        match self.module.glue(t) {
            Ok(g) => g.is_some(),
            Err(e) => {
                self.error = Some(e);
                false
            }
        }
    }
    fn drop_ptr(&mut self, p: &Value, t: &Type) {
        if let Err(e) = self.module.drop_ptr(self.f, self.bb, p, t) {
            self.error = Some(e)
        }
    }
    fn drop_value(&mut self, v: &Value, t: &Type) {
        if self.has_drop(t) {
            let p = self.spill(v);
            self.drop_ptr(&p, t)
        }
    }
    fn copy_elements(&mut self, dst: &Value, src: &Value, n: &Value, size: u64) {
        let bytes = self.op("mul", n, &int(size));
        self.call(
            "llvm.memcpy.p0.p0.i64",
            &[dst.clone(), src.clone(), bytes, Value::bool(false)],
            UNIT,
        );
    }
    fn rounded_capacity(&mut self, n: &Value) -> Value {
        let last = self.op("sub", n, &int(1));
        let last = self.op("or", &last, &int(3));
        let zeros = self.call("llvm.ctlz.i64", &[last, Value::bool(false)], LlvmType::I64);
        let shift = self.op("sub", &zeros, &int(1));
        let overflow = self.icmp("eq", &zeros, &int(0));
        let shift = self.select(&overflow, &int(0), &shift);
        self.op("lshr", &int(1u64 << 63), &shift)
    }
    fn label(&mut self) -> usize {
        self.f.add_fresh_block("collection")
    }
    fn begin(&mut self, bb: usize) {
        self.bb = bb
    }
    fn jump(&mut self, target: usize) {
        self.f.branch(self.bb, target)
    }
    fn conditional(&mut self, c: &Value, yes: usize, no: usize) {
        self.f.branch_if(self.bb, c, yes, no)
    }
    fn choose(
        &mut self,
        cond: &Value,
        ty: impl Borrow<LlvmType>,
        yes: impl FnOnce(&mut Self) -> Option<Value>,
        no: impl FnOnce(&mut Self) -> Option<Value>,
    ) -> Option<Value> {
        let a = self.label();
        let b = self.label();
        let join = self.label();
        self.conditional(cond, a, b);
        self.begin(a);
        let x = yes(self)?;
        let left = self.bb;
        self.jump(join);
        self.begin(b);
        let y = no(self)?;
        let right = self.bb;
        self.jump(join);
        self.begin(join);
        let ty = ty.borrow().clone();
        if !ty.has_abi_slot() {
            return Some(Value::zero(ty));
        }
        let result = self.f.fresh("choice");
        let incoming = vec![
            (x.repr, self.f.blocks[left].label.clone()),
            (y.repr, self.f.blocks[right].label.clone()),
        ];
        self.f.blocks[join].phis.push(LlvmPhi {
            result: result.clone(),
            ty: ty.clone(),
            incoming,
        });
        Some(Value::local(ty, result))
    }
    fn counted(&mut self, count: &Value, body: impl FnOnce(&mut Self, Value)) {
        self.counted_until(count, |this, i, _| body(this, i));
    }
    fn counted_until(&mut self, count: &Value, body: impl FnOnce(&mut Self, Value, usize)) {
        let slot = self.spill(&int(0));
        let head = self.label();
        let start = self.label();
        let done = self.label();
        self.jump(head);
        self.begin(head);
        let i = self.load(&slot, LlvmType::I64);
        let more = self.icmp("ult", &i, count);
        self.conditional(&more, start, done);
        self.begin(start);
        body(self, i.clone(), done);
        let next = self.op("add", &i, &int(1));
        self.store(&slot, &next);
        self.jump(head);
        self.begin(done);
    }
}
