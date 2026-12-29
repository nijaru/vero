use super::*;
use crate::mir::CallArg;

impl ModuleEmitter<'_> {
    pub(in super::super) fn drop_collection(
        &mut self,
        f: &mut LlvmFunction,
        cur: &mut usize,
        ptr: &Value,
        t: &Type,
    ) -> Result<()> {
        let mut c = Cursor::new(self, f, *cur);
        match t {
            Type::Map { key, value } => c.drop_map(ptr, key, value),
            Type::Pool(PoolKind::Pool, item) => c.drop_pool(ptr, item),
            _ => unreachable!(),
        }
        c.finish(cur)
    }
}
impl FnEmitter<'_, '_> {
    fn collection_arg(&mut self, bb: usize, id: ValueId) -> Argument {
        let ty = self.argument_ty(id).clone();
        let ptr = match self.acquired.get(&id) {
            Some((p, a)) if *a != Acquisition::Move => p.clone(),
            _ => self.prepare_arg(bb, id, true),
        };
        Argument { ty, ptr }
    }
    pub(in super::super) fn collection(
        &mut self,
        cur: &mut usize,
        op: &BuiltinOp,
        args: &[CallArg],
        ret: &Type,
        factory: Option<Callback>,
    ) -> Result<Option<Value>> {
        let callback = match op {
            BuiltinOp::HashTraverse { visit, .. } | BuiltinOp::Traverse { visit, .. } => {
                Some(self.callback(*cur, *visit, Some(args[1].value)))
            }
            _ => None,
        };
        let args = args
            .iter()
            .take(if callback.is_some() { 1 } else { args.len() })
            .map(|a| self.collection_arg(*cur, a.value))
            .collect::<Vec<_>>();
        let mut c = Cursor::new(self.module, &mut self.func, *cur);
        c.factory = factory;
        let result = match op {
            BuiltinOp::Map(op, d) => c.map_operation(*op, *d, &args, ret),
            BuiltinOp::Set(op, d) => c.set_operation(*op, *d, &args, ret),
            BuiltinOp::MapView => c.map_view(&args, ret),
            BuiltinOp::HashTableEqual(Some((k, v))) => c.hash_table_equal(&args, *k, *v),
            BuiltinOp::HashTraverse { item, intent, .. } => {
                c.hash_traverse(&args, *item, *intent, callback.as_ref().unwrap())
            }
            BuiltinOp::Hash(plan) => c.hash(plan, &args),
            BuiltinOp::HasherWrite => c.hasher_write(&args),
            BuiltinOp::Pool(op) => c.pool_operation(*op, &args, ret),
            BuiltinOp::EmptyCollection => Some(c.empty_pool()),
            BuiltinOp::Len | BuiltinOp::IsEmpty => {
                let len = c.pool_len(&args[0].ptr);
                Some(if matches!(op, BuiltinOp::Len) {
                    len
                } else {
                    c.icmp("eq", &len, &int(0))
                })
            }
            BuiltinOp::Traverse { intent, .. } => {
                let Type::Pool(_, item) = &args[0].ty else {
                    unreachable!()
                };
                c.visit_pool(&args[0].ptr, item, *intent == ParamIntent::Take, |c, p| {
                    let value = if layout::indirect_input(*intent, item) {
                        p
                    } else {
                        c.load(&p, c.ty(item))
                    };
                    let v = callback
                        .as_ref()
                        .unwrap()
                        .call(c.module, c.f, c.bb, &[value]);
                    let tag = c.extract(&v, 0, LlvmType::I32);
                    c.icmp("eq", &tag, &Value::int(32, 1))
                });
                None
            }
            _ => unreachable!(),
        };
        c.finish(cur)?;
        Ok(result)
    }
    pub(in super::super) fn collection_capacity(
        &mut self,
        cur: &mut usize,
        op: ListOp,
        ty: &Type,
        args: &[CallArg],
        ret: &Type,
        span: Span,
    ) -> Result<Option<Value>> {
        let construct = op == ListOp::WithCapacity;
        let owner = if construct {
            self.spill(*cur, &Value::zero(layout_of(self.module.program, ty).ty))
        } else {
            self.collection_arg(*cur, args[0].value).ptr
        };
        let ty = if matches!(ty, Type::Struct(..)) {
            &field_type(self.module.program, ty, 0)
        } else {
            ty
        };
        let n = if op != ListOp::Clear && (construct || args.len() > 1) {
            let n = self.operand(*cur, args.last().unwrap().value);
            let valid = self.func.icmp(*cur, "sge", &n, &int(0));
            self.emit_require(cur, &valid, span, "negative collection capacity");
            Some(n)
        } else {
            None
        };
        let mut c = Cursor::new(self.module, &mut self.func, *cur);
        if op == ListOp::Clear {
            match ty {
                Type::Pool(_, item) => c.clear_pool(&owner, item),
                _ => c.clear_map(&owner, ty),
            }
            c.finish(cur)?;
            return Ok(None);
        }
        let result = match ty {
            Type::Pool(_, item) => c.pool_capacity(&owner, item, n.as_ref(), construct),
            _ => c.map_capacity(&owner, ty, n.as_ref()),
        };
        c.finish(cur)?;
        if n.is_none() {
            return Ok(Some(result));
        }
        let Type::Result { ok, .. } = ret else {
            unreachable!()
        };
        let payload = construct.then(|| {
            self.func
                .load(*cur, &owner, layout_of(self.module.program, ok).ty)
        });
        let yes = self.emit_sum(*cur, ret, VariantId::Ok, payload.as_slice());
        let no = self.refused(*cur, ret, None);
        Ok(Some(self.func.select(*cur, &result, &yes, &no)))
    }
}
