use super::*;
impl Specializer<'_> {
    pub(in crate::lower) fn request_derive_clone(&mut self, t: &Type) -> FnId {
        if let Some(&id) = self.derive_clone_map.get(t) {
            return id;
        }
        let id = self.reserve_fn();
        self.derive_clone_map.insert(t.clone(), id);
        let ty = self.mono_type(t);
        let mut b = self.helper(
            id,
            "__derive_clone".into(),
            &[t],
            [("self", ParamIntent::Read, ty.clone())],
            ty.clone(),
        );
        let v = match t {
            Type::Struct(..) | Type::Tuple(_) => {
                let items = self
                    .fields(t)
                    .iter()
                    .enumerate()
                    .map(|(i, field)| b.clone_field(self, field, P::Field(i)))
                    .collect();
                let kind = if let Type::Struct(id, _) = ty {
                    A::Record(id)
                } else {
                    A::Tuple
                };
                b.value(I::Aggregate(kind, items), ty)
            }
            Type::Array { elem, len } => {
                let items = (0..len.array_length())
                    .map(|i| {
                        let index = b.constant(Constant::Integer(i.into()), Type::Int);
                        b.clone_field(
                            self,
                            elem,
                            P::Index {
                                index,
                                proven_in_bounds: true,
                            },
                        )
                    })
                    .collect();
                b.value(I::Aggregate(A::Array, items), ty)
            }
            Type::Enum(..) | Type::Option(_) | Type::Result { .. } => {
                let value = b.param(0);
                let mut variants = self.variants(t).into_iter().peekable();
                if variants.peek().is_none() {
                    b.body.blocks[b.block].terminator = m::Terminator::Unreachable;
                    self.insert_helper(b);
                    return id;
                }
                loop {
                    let (variant, fields) = variants.next().unwrap();
                    let next = variants.peek().map(|_| {
                        let test = b.test(value, variant);
                        b.select(test)
                    });
                    let items = fields
                        .iter()
                        .enumerate()
                        .map(|(field, t)| {
                            b.clone_field(self, t, P::VariantPayload { variant, field })
                        })
                        .collect();
                    let v = b.variant(variant, items, ty.clone());
                    let Some(no) = next else { break v };
                    b.ret(v);
                    b.block = no;
                }
            }
            _ => b.param(0),
        };
        self.finish_helper(b, v);
        id
    }
}
impl Builder {
    fn clone_field(&mut self, s: &mut Specializer<'_>, t: &Type, p: P<Type>) -> V {
        let ty = s.mono_type(t);
        let tr = s.src.builtins.clone_trait;
        if t.is_copy(s.src)
            && find_matching_impl(s.src, &GenericParams::default(), tr, t, &[]).is_none()
            && !matches!(
                t,
                Type::Struct(..)
                    | Type::Tuple(_)
                    | Type::Enum(..)
                    | Type::Array { .. }
                    | Type::Result { .. }
                    | Type::Option(_)
            )
        {
            self.operand(0, Some(p), &ty, false)
        } else {
            self.child(s, tr, t, Some(p), ty)
        }
    }
}
