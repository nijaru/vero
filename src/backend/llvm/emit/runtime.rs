//! Typed runtime calls shared by host builtins and synthesized drop glue.
use super::*;
pub(super) type Value = LlvmVal;
pub(super) const PTR: &LlvmType = &LlvmType::Ptr;
pub(super) const UNIT: &LlvmType = &LlvmType::Void;
pub(super) fn view_ty() -> LlvmType {
    LlvmType::Struct(vec![LlvmType::Ptr, LlvmType::I64])
}
pub(super) fn list_ty() -> LlvmType {
    LlvmType::Struct(vec![LlvmType::Ptr, LlvmType::I64, LlvmType::I64])
}
pub(super) struct Operand {
    pub ty: Type,
    pub raw: Value,
    pub place: bool,
}
pub(super) struct Argument {
    pub value: Operand,
    pub parameter: usize,
}
pub(super) struct Host<'m, 'p> {
    pub module: &'m mut ModuleEmitter<'p>,
    pub f: &'m mut LlvmFunction,
    pub bb: usize,
    pub error: Option<Diagnostic>,
}
impl FnEmitter<'_, '_> {
    pub(super) fn host_builtin(
        &mut self,
        cur: &mut usize,
        op: &BuiltinOp,
        args: &[crate::mir::CallArg],
        ty: &Type,
        span: Span,
    ) -> Result<Option<Value>> {
        let args = &args
            .iter()
            .map(|a| Argument {
                parameter: a.parameter,
                value: Operand {
                    ty: self.argument_ty(a.value).clone(),
                    raw: self.val(a.value),
                    place: matches!(self.body.values[a.value].ty, MirTy::PlaceRef(_)),
                },
            })
            .collect::<Vec<_>>();
        let mut h = Host {
            module: self.module,
            f: &mut self.func,
            bb: *cur,
            error: None,
        };
        use BuiltinOp::*;
        let result = match op {
            Compute(o) => h.compute_operation(*o, args, ty, span),
            Text(o) => h.text_operation(*o, args, ty, span),
            Io(o) => h.io_operation(*o, args, ty),
            Hosted(o) => h.host_operation(*o, args, ty),
            Net(o) => h.net_operation(*o, args, ty),
            Time(o) => h.time_operation(*o, args, ty),
            Sync(o) => h.sync_operation(*o, args, ty),
            ParseNumber => h.parse_number(args, ty, span),
            DisplayScalar(Some(w)) if args.len() == 3 => h.debug_to(*w, args, ty),
            DisplayScalar(Some(w)) => h.display_scalar(*w, args, ty),
            WriteSink(Some(w)) => h.write_sink(*w, args, ty),
            _ => unreachable!(),
        };
        *cur = h.bb;
        if let Some(e) = h.error {
            return Err(e);
        }
        Ok(result.filter(|v| !v.ty.is_void()))
    }
}
impl Host<'_, '_> {
    pub fn ty(&self, ty: &Type) -> LlvmType {
        layout_of(self.module.program, ty).ty
    }
    pub fn expr(&mut self, a: &Operand) -> Option<Value> {
        Some(if a.place {
            self.load(&a.raw, &self.ty(&a.ty))
        } else {
            a.raw.clone()
        })
    }
    pub fn address(&mut self, a: &Operand) -> Option<Value> {
        Some(if a.place {
            a.raw.clone()
        } else {
            self.spill(&a.raw)
        })
    }
    pub fn intrinsic_operands(&mut self, args: &[Argument]) -> Option<Vec<Value>> {
        let mut a = args.iter().collect::<Vec<_>>();
        a.sort_by_key(|a| a.parameter);
        a.iter().map(|a| self.expr(&a.value)).collect()
    }
    pub fn int(&self, t: &LlvmType, n: impl Into<i128>) -> Value {
        let LlvmType::Int(bits) = t else {
            unreachable!()
        };
        Value::int(*bits, n.into())
    }
    pub fn boolean(&self, v: bool) -> Value {
        Value::bool(v)
    }
    pub fn zero(&self, t: &LlvmType) -> Value {
        Value::zero(t.clone())
    }
    pub fn unit(&self) -> Value {
        self.zero(UNIT)
    }
    pub fn slot(&mut self, t: &LlvmType) -> Value {
        self.f.alloca(t)
    }
    pub fn load(&mut self, p: &Value, t: &LlvmType) -> Value {
        self.f.load(self.bb, p, t.clone())
    }
    pub fn store(&mut self, p: &Value, v: &Value) {
        self.f.store(self.bb, v, p)
    }
    pub fn spill(&mut self, v: &Value) -> Value {
        if !v.ty.has_abi_slot() {
            return Value::null_ptr();
        }
        let p = self.slot(&v.ty);
        self.store(&p, v);
        p
    }
    pub fn extract(&mut self, v: &Value, i: usize, t: &LlvmType) -> Value {
        self.f.extractvalue(self.bb, v, i, t.clone())
    }
    pub fn insert(&mut self, v: &Value, i: usize, x: &Value) -> Value {
        self.f.insertvalue(self.bb, v, x, i)
    }
    pub fn element_ptr(&mut self, p: &Value, t: &LlvmType, i: &Value) -> Value {
        self.f.gep_elem(self.bb, t, p, i)
    }
    pub fn view_parts(&mut self, v: &Value) -> (Value, Value) {
        (self.extract(v, 0, PTR), self.extract(v, 1, &LlvmType::I64))
    }
    pub fn view(&mut self, p: &Value, n: &Value) -> Value {
        let v = self.insert(&self.zero(&view_ty()), 0, p);
        self.insert(&v, 1, n)
    }
    pub fn op(&mut self, op: &str, a: &Value, b: &Value) -> Value {
        self.f.binop(self.bb, op, a, b)
    }
    pub fn icmp(&mut self, op: &str, a: &Value, b: &Value) -> Value {
        self.f.icmp(self.bb, op, a, b)
    }
    pub fn select(&mut self, c: &Value, a: &Value, b: &Value) -> Value {
        self.f.select(self.bb, c, a, b)
    }
    pub fn cast(&mut self, op: &str, v: &Value, t: &LlvmType) -> Value {
        self.f.cast(self.bb, op, v, t.clone())
    }
    pub fn extend(&mut self, v: &Value, t: &LlvmType, signed: bool) -> Value {
        if &v.ty == t {
            v.clone()
        } else {
            self.cast(if signed { "sext" } else { "zext" }, v, t)
        }
    }
    pub fn call(&mut self, name: &str, args: &[Value], ret: &LlvmType) -> Value {
        self.module.llvm.declare(
            name,
            ret.clone(),
            args.iter().map(|a| a.ty.clone()).collect(),
            "",
        );
        self.f.call(self.bb, &format!("@{name}"), args, ret.clone())
    }
    pub fn call_fn(&mut self, id: FnId, args: &[Value], ret: &LlvmType) -> Value {
        self.f
            .call(self.bb, &self.module.symbol(id.0), args, ret.clone())
    }
    pub fn sum(&mut self, ty: &Type, v: VariantId, fields: &[(usize, Value)]) -> Value {
        let values = fields
            .iter()
            .enumerate()
            .map(|(i, (idx, x))| {
                assert_eq!(i, *idx);
                x.clone()
            })
            .collect::<Vec<_>>();
        self.f.sum(self.module.program, self.bb, ty, v, &values)
    }
    pub fn payload(&mut self, v: &Value, ty: &Type, variant: VariantId) -> Value {
        let slot = self.spill(v);
        let p = payload_ptr(self.module.program, self.f, self.bb, &slot, ty, variant, 0);
        self.load(
            &p,
            &self.ty(variant_fields(self.module.program, ty, variant)[0]),
        )
    }
    pub fn tag_is(&mut self, v: &Value, variant: VariantId) -> Value {
        let t = self.extract(v, 0, &LlvmType::I32);
        self.icmp("eq", &t, &Value::int(32, variant_tag(variant).into()))
    }
    pub fn label(&mut self) -> usize {
        self.f.add_fresh_block("host")
    }
    pub fn begin(&mut self, b: usize) {
        self.bb = b
    }
    pub fn jump(&mut self, b: usize) {
        self.f.branch(self.bb, b)
    }
    pub fn conditional(&mut self, c: &Value, y: usize, n: usize) {
        self.f.branch_if(self.bb, c, y, n)
    }
    pub fn unreachable(&mut self) {
        self.f.unreachable(self.bb)
    }
    pub fn require(&mut self, c: &Value, span: Span, msg: &str) {
        let y = self.label();
        let n = self.label();
        self.conditional(c, y, n);
        self.module.trap(self.f, n, span, msg);
        self.begin(y)
    }
    pub fn counted(&mut self, n: &Value, body: impl FnOnce(&mut Self, Value)) {
        let counter = self.spill(&buffer::int(0));
        let head = self.label();
        let step = self.label();
        let end = self.label();
        self.jump(head);
        self.begin(head);
        let i = self.load(&counter, &LlvmType::I64);
        let more = self.icmp("ult", &i, n);
        self.conditional(&more, step, end);
        self.begin(step);
        body(self, i.clone());
        let next = self.op("add", &i, &buffer::int(1));
        self.store(&counter, &next);
        self.jump(head);
        self.begin(end);
    }
    pub fn choose(
        &mut self,
        c: &Value,
        t: &LlvmType,
        y: impl FnOnce(&mut Self) -> Option<Value>,
        n: impl FnOnce(&mut Self) -> Option<Value>,
    ) -> Option<Value> {
        let a = self.label();
        let b = self.label();
        let end = self.label();
        self.conditional(c, a, b);
        let slot = self.slot(t);
        self.begin(a);
        let x = y(self)?;
        self.store(&slot, &x);
        self.jump(end);
        self.begin(b);
        let x = n(self)?;
        self.store(&slot, &x);
        self.jump(end);
        self.begin(end);
        Some(self.load(&slot, t))
    }
    pub fn drop_address(&mut self, ty: &Type) -> Value {
        match self.module.glue(ty) {
            Ok(Some(s)) => Value::global_sym(s),
            Ok(None) => Value::null_ptr(),
            Err(e) => {
                self.error = Some(e);
                Value::null_ptr()
            }
        }
    }
    pub fn drop_ptr(&mut self, p: &Value, ty: &Type) {
        if let Err(e) = self.module.drop_ptr(self.f, self.bb, p, ty) {
            self.error = Some(e)
        }
    }
}
