use super::*;
impl Specializer<'_> {
    pub(super) fn ordering(&mut self) -> Type {
        Type::Enum(self.mono_enum(self.src.builtins.ordering_enum, &[]), vec![])
    }
    pub(in crate::lower) fn request_derive_cmp(&mut self, t: &Type) -> FnId {
        if let Some(&id) = self.derive_cmp_map.get(t) {
            return id;
        }
        let id = self.reserve_fn();
        self.derive_cmp_map.insert(t.clone(), id);
        let ty = self.mono_type(t);
        let ord = self.ordering();
        let mut b = self.helper(
            id,
            "__derive_cmp".into(),
            &[t],
            [
                ("self", ParamIntent::Read, ty.clone()),
                ("other", ParamIntent::Read, ty),
            ],
            ord.clone(),
        );
        match t {
            Type::Struct(..) | Type::Tuple(_) => {
                for (i, t) in self.fields(t).iter().enumerate() {
                    b.compare(self, t, P::Field(i), &ord)
                }
            }
            Type::Enum(..) | Type::Result { .. } | Type::Option(_) => {
                let a = b.param(0);
                let rhs = b.param(1);
                for (variant, fields) in self.variants(t) {
                    let is = b.test(a, variant);
                    let same = b.test(rhs, variant);
                    let no = b.select(is);
                    let less = b.select(same);
                    for (field, t) in fields.iter().enumerate() {
                        b.compare(self, t, P::VariantPayload { variant, field }, &ord)
                    }
                    b.return_tag(&ord, 1);
                    b.block = less;
                    b.return_tag(&ord, 0);
                    b.block = no;
                    let next = b.select(same);
                    b.return_tag(&ord, 2);
                    b.block = next;
                }
            }
            Type::Box(elem) => b.compare(self, elem, P::DerefBox, &ord),
            Type::Void | Type::NumericError | Type::SliceError | Type::Never => (),
            _ => {
                for (op, tag) in [(BinaryOp::Lt, 0), (BinaryOp::Gt, 2)] {
                    let cond = b.binary(op);
                    let no = b.select(cond);
                    b.return_tag(&ord, tag);
                    b.block = no;
                }
            }
        }
        let v = b.tag(&ord, 1);
        self.finish_helper(b, v);
        id
    }
}
impl Builder {
    fn tag(&mut self, ord: &Type, index: usize) -> V {
        let Type::Enum(id, _) = ord else {
            unreachable!()
        };
        self.variant(VariantId::Enum(*id, index), vec![], ord.clone())
    }
    fn return_tag(&mut self, ord: &Type, index: usize) {
        let v = self.tag(ord, index);
        self.ret(v)
    }
    fn compare(&mut self, s: &mut Specializer<'_>, t: &Type, p: P<Type>, ord: &Type) {
        let cmp = self.child(s, s.src.builtins.order_trait, t, Some(p), ord.clone());
        let Type::Enum(id, _) = ord else {
            unreachable!()
        };
        for tag in [0, 2] {
            let test = self.test(cmp, VariantId::Enum(*id, tag));
            let next = self.select(test);
            self.ret(cmp);
            self.block = next;
        }
    }
    pub(super) fn partial(&mut self, s: &mut Specializer<'_>, t: &Type) -> V {
        let ord = s.ordering();
        let ret = self.body.return_ty.clone();
        if !matches!(t, Type::F32 | Type::F64) {
            let cmp = self.child(s, s.src.builtins.order_trait, t, None, ord);
            return self.variant(VariantId::Some, vec![cmp], ret);
        }
        for (op, i) in [(BinaryOp::Lt, 0), (BinaryOp::Gt, 2), (BinaryOp::Eq, 1)] {
            let cond = self.binary(op);
            let no = self.select(cond);
            let tag = self.tag(&ord, i);
            let v = self.variant(VariantId::Some, vec![tag], ret.clone());
            self.ret(v);
            self.block = no;
        }
        self.variant(VariantId::None, vec![], ret)
    }
}
