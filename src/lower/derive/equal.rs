use super::*;
impl Specializer<'_> {
    pub(in crate::lower) fn request_derive_eq(&mut self, t: &Type) -> FnId {
        if let Some(&id) = self.derive_eq_map.get(t) {
            return id;
        }
        let id = self.reserve_fn();
        self.derive_eq_map.insert(t.clone(), id);
        let ty = self.mono_type(t);
        let mut b = self.helper(
            id,
            "__derive_eq".into(),
            &[t],
            [
                ("self", ParamIntent::Read, ty.clone()),
                ("other", ParamIntent::Read, ty),
            ],
            Type::Bool,
        );
        let v = match t {
            Type::Struct(..) | Type::Tuple(_) => {
                for (i, t) in self.fields(t).iter().enumerate() {
                    b.check_field(self, t, P::Field(i));
                }
                b.boolean(true)
            }
            Type::Enum(..) | Type::Result { .. } | Type::Option(_) => {
                let a = b.param(0);
                let rhs = b.param(1);
                for (variant, fields) in self.variants(t) {
                    let is = b.test(a, variant);
                    let no = b.select(is);
                    let same = b.test(rhs, variant);
                    b.require(same);
                    for (field, t) in fields.iter().enumerate() {
                        b.check_field(self, t, P::VariantPayload { variant, field });
                    }
                    let v = b.boolean(true);
                    b.ret(v);
                    b.block = no;
                }
                b.boolean(false)
            }
            Type::Box(elem) => b.child(
                self,
                self.src.builtins.equal_trait,
                elem,
                Some(P::DerefBox),
                Type::Bool,
            ),
            Type::Array { elem, len } => {
                let len = b.constant(Constant::Integer(len.array_length().into()), Type::Int);
                b.sequence(self, elem, len)
            }
            Type::Span(elem) | Type::MutSpan(elem) | Type::List(elem) => {
                let len = b.len(0);
                let other = b.len(1);
                let same = b.value(I::Binary(BinaryOp::Eq, len, other), Type::Bool);
                b.require(same);
                b.sequence(self, elem, len)
            }
            Type::Void | Type::NumericError | Type::SliceError | Type::Never => b.boolean(true),
            _ => b.binary(BinaryOp::Eq),
        };
        self.finish_helper(b, v);
        id
    }
}
impl Builder {
    fn boolean(&mut self, x: bool) -> V {
        self.constant(Constant::Bool(x), Type::Bool)
    }
    fn require(&mut self, condition: V) {
        let yes = self.fresh();
        let no = self.fresh();
        self.marker(m::Region::Selection { merge: yes });
        self.term(T::Branch {
            condition,
            yes: Edge::goto(yes),
            no: Edge::goto(no),
        });
        self.block = no;
        let v = self.boolean(false);
        self.ret(v);
        self.block = yes;
    }
    fn check_field(&mut self, s: &mut Specializer<'_>, t: &Type, p: P<Type>) {
        let eq = self.child(s, s.src.builtins.equal_trait, t, Some(p), Type::Bool);
        self.require(eq)
    }
    fn len(&mut self, i: u32) -> V {
        let value = self.param(i);
        self.call(
            m::MirCallTarget::Builtin(m::MirBuiltinOp::Checked(BuiltinOp::Len)),
            Box::new([m::CallArg {
                value,
                parameter: 0,
                acquisition: Acquisition::Read,
                is_pack_spread: false,
            }]),
            Type::Int,
        )
    }
    fn sequence(&mut self, s: &mut Specializer<'_>, elem: &Type, len: V) -> V {
        let zero = self.constant(Constant::Integer(0), Type::Int);
        let h = self.fresh();
        let items = self.fresh();
        let continuing = self.fresh();
        let merge = self.fresh();
        self.term(T::Goto(Edge::with_args(h, vec![zero])));
        self.block = h;
        let index = self.body.values.push(m::ValueDef {
            ty: MirTy::Value(Type::Int),
            origin: m::OriginId(0),
            kind: m::ValueKind::BlockParam { block: h, index: 0 },
        });
        self.body.blocks[h].params.push(index);
        let condition = self.value(I::Binary(BinaryOp::Lt, index, len), Type::Bool);
        self.marker(m::Region::Loop {
            merge,
            continuing,
            bound: m::LoopBound::Range,
        });
        self.term(T::Branch {
            condition,
            yes: Edge::goto(items),
            no: Edge::goto(merge),
        });
        self.block = items;
        self.check_field(
            s,
            elem,
            P::Index {
                index,
                proven_in_bounds: true,
            },
        );
        self.term(T::Goto(Edge::goto(continuing)));
        self.block = continuing;
        let one = self.constant(Constant::Integer(1), Type::Int);
        let next = self.value(I::Binary(BinaryOp::Add, index, one), Type::Int);
        self.term(T::Goto(Edge::with_args(h, vec![next])));
        self.block = merge;
        self.boolean(true)
    }
}
