//! Native helper synthesis. Keep operands as places until the selected ABI is known.
use super::*;
use crate::checked::Operator;
use crate::mir::{
    self as m, AggregateKind as A, BlockId as B, Edge, InstKind as I, MirTy, PlaceProjection as P,
    Terminator as T, ValueId as V, lower::indirect_input,
};
mod clone;
mod equal;
mod order;

pub(super) struct Builder {
    body: m::Body<Type, Specialized>,
    block: B,
}
impl Builder {
    fn fresh(&mut self) -> B {
        self.body.blocks.push(m::Block {
            params: vec![],
            instructions: vec![],
            terminator: T::Unreachable,
        })
    }
    fn marker(&mut self, r: m::Region) {
        let m::Structure::Structured(t) = &mut self.body.structure else {
            unreachable!()
        };
        t.markers.insert(self.block, r);
    }
    fn term(&mut self, t: T) {
        self.body.blocks[self.block].terminator = t
    }
    fn select(&mut self, condition: V) -> B {
        let yes = self.fresh();
        let no = self.fresh();
        self.marker(m::Region::Selection { merge: no });
        self.term(T::Branch {
            condition,
            yes: Edge::goto(yes),
            no: Edge::goto(no),
        });
        self.block = yes;
        no
    }
    fn ret(&mut self, v: V) {
        self.term(T::Return(Some(v)))
    }
    fn emit(&mut self, kind: I, ty: MirTy<Type>) -> V {
        let id = self.body.next_inst_id();
        let origin = m::OriginId(0);
        let block = self.block;
        let v = self.body.values.push(m::ValueDef {
            ty,
            kind: m::ValueKind::Inst { block, inst: id },
            origin,
        });
        self.body.blocks[block].instructions.push(m::Inst {
            id,
            result: Some(v),
            kind,
            origin,
        });
        v
    }
    fn value(&mut self, k: I, t: Type) -> V {
        self.emit(k, MirTy::Value(t))
    }
    fn constant(&mut self, c: Constant, t: Type) -> V {
        let id = self.body.semantics.constants.push(m::MirConstant {
            value: m::MirConstantValue::from_checked(&c),
            ty: t.clone(),
        });
        self.value(I::Constant(id), t)
    }
    fn operand(&mut self, i: u32, projection: Option<P<Type>>, ty: &Type, addr: bool) -> V {
        let place = self.body.places.push(m::Place {
            root: m::LocalId(i),
            ty: ty.clone(),
            projections: projection.into_iter().collect(),
        });
        if addr {
            self.emit(I::AddressOf(place), MirTy::PlaceRef(ty.clone()))
        } else {
            let id = self.body.semantics.accesses.push(m::AccessPlan {
                place,
                acquisition: Acquisition::Read,
            });
            self.value(I::Acquire(id), ty.clone())
        }
    }
    fn param(&mut self, i: u32) -> V {
        let t = self.body.locals[m::LocalId(i)].ty.clone();
        self.operand(i, None, &t, false)
    }
    pub(super) fn intrinsic(&mut self, op: BuiltinOp) {
        let args = (0..self.body.param_count)
            .map(|i| {
                let l = &self.body.locals[m::LocalId(i as u32)];
                let m::LocalKind::Param { intent, .. } = l.kind else {
                    unreachable!()
                };
                let mutable = intent == ParamIntent::Mut;
                let ty = l.ty.clone();
                let value = self.operand(i as u32, None, &ty, mutable);
                m::CallArg {
                    parameter: i,
                    value,
                    acquisition: if mutable {
                        Acquisition::Mut
                    } else {
                        Acquisition::Read
                    },
                    is_pack_spread: false,
                }
            })
            .collect();
        let call = self.body.semantics.calls.push(m::CallPlan {
            target: m::MirCallTarget::Builtin(m::MirBuiltinOp::Checked(op)),
            args,
            return_ty: Type::Void,
        });
        let id = self.body.next_inst_id();
        self.body.blocks[self.block].instructions.push(m::Inst {
            id,
            origin: m::OriginId(0),
            kind: I::Call(call),
            result: None,
        });
        self.term(T::Return(None));
    }
    fn call(
        &mut self,
        target: m::MirCallTarget<Type>,
        args: Box<[m::CallArg]>,
        return_ty: Type,
    ) -> V {
        let id = self.body.semantics.calls.push(m::CallPlan {
            target,
            args,
            return_ty: return_ty.clone(),
        });
        self.value(I::Call(id), return_ty)
    }
    fn child(
        &mut self,
        s: &mut Specializer<'_>,
        trait_id: TraitId,
        t: &Type,
        projection: Option<P<Type>>,
        ret: Type,
    ) -> V {
        let id = s.resolve_trait_dispatch(trait_id, 0, t, &[], &[], Specializer::request_fn);
        let ty = s.mono_type(t);
        let addr = indirect_input(ParamIntent::Read, &ty);
        let args = (0..self.body.param_count)
            .map(|i| m::CallArg {
                value: self.operand(i as u32, projection.clone(), &ty, addr),
                parameter: i,
                acquisition: Acquisition::Read,
                is_pack_spread: false,
            })
            .collect();
        self.call(
            m::MirCallTarget::Function {
                id,
                type_args: Box::new([]),
            },
            args,
            ret,
        )
    }
    fn variant(&mut self, v: VariantId, values: Vec<V>, ty: Type) -> V {
        self.value(I::Aggregate(A::Variant(v), values.into()), ty)
    }
    fn test(&mut self, value: V, variant: VariantId) -> V {
        self.value(I::IsVariant { value, variant }, Type::Bool)
    }
    fn binary(&mut self, op: BinaryOp) -> V {
        let a = self.param(0);
        let b = self.param(1);
        self.value(I::Binary(op, a, b), Type::Bool)
    }
}
impl Specializer<'_> {
    pub(super) fn helper(
        &mut self,
        id: FnId,
        name: String,
        operands: &[&Type],
        signature: impl IntoIterator<Item = (&'static str, ParamIntent, Type)>,
        return_ty: Type,
    ) -> Builder {
        let span = Span {
            file: crate::diag::FileId(u32::MAX),
            start: 0,
            end: 0,
        };
        let mut body = m::Body::new(
            m::BodyOwner::Function {
                id,
                name: name.clone(),
            },
            return_ty.clone(),
            0,
        );
        let types = operands
            .iter()
            .map(|t| crate::cache::instance_type(self.src, t))
            .collect::<Vec<_>>();
        body.stable_key.signature_hash = crate::cache::digest(&(&name, types));
        let origin = body.source.push(span);
        let params: Vec<_> = signature
            .into_iter()
            .enumerate()
            .map(|(index, (name, intent, ty))| {
                let local = LocalId(index);
                body.locals.push(m::Local {
                    name: name.into(),
                    ty: ty.clone(),
                    kind: m::LocalKind::Param { index, intent },
                    checked_local: Some(local),
                    mutable: intent == ParamIntent::Mut,
                    borrowed: false,
                    origin,
                });
                CheckedParam {
                    local,
                    name: name.into(),
                    ty,
                    intent,
                    regions: vec![],
                    writeback_from: vec![],
                    span,
                }
            })
            .collect();
        body.param_count = params.len();
        self.functions[id.0] = Some(CheckedFunction {
            name,
            params,
            return_ty,
            span,
            lending: Default::default(),
            accessor: None,
            inherent_on: None,
            impl_trait: None,
            impl_generic_count: 0,
            is_pub: false,
            is_builtin: true,
            generics: Default::default(),
            result_header_err: None,
            from_sources: vec![],
            locals: vec![],
            body: empty_block(span),
            boundary: FunctionBoundary::Safe,
            may_suspend: false,
            may_park: false,
            may_block: false,
            closure: None,
            once_captures: vec![],
        });
        let mut b = Builder { body, block: B(0) };
        b.fresh();
        b
    }
    pub(super) fn finish_helper(&mut self, b: Builder, v: V) {
        let mut b = b;
        b.ret(v);
        self.insert_helper(b);
    }
    pub(super) fn insert_helper(&mut self, b: Builder) {
        let m::BodyOwner::Function { id, .. } = b.body.owner else {
            unreachable!()
        };
        self.mir.functions.insert(id, m::StructuredBody(b.body));
    }
    fn fields(&self, t: &Type) -> Vec<Type> {
        match t {
            Type::Struct(id, args) => self.src.structs[id.0]
                .fields
                .iter()
                .map(|f| self.concrete(&f.ty, args))
                .collect(),
            Type::Tuple(ts) => ts.clone(),
            _ => unreachable!(),
        }
    }
    fn variants(&mut self, t: &Type) -> Vec<(VariantId, Vec<Type>)> {
        match t {
            Type::Option(t) => vec![
                (VariantId::None, vec![]),
                (VariantId::Some, vec![(**t).clone()]),
            ],
            Type::Result { ok, err } => vec![
                (VariantId::Ok, vec![(**ok).clone()]),
                (VariantId::Err, vec![(**err).clone()]),
            ],
            Type::Enum(id, args) => {
                let n = self.mono_enum(*id, args);
                self.src.enums[id.0]
                    .variants
                    .iter()
                    .enumerate()
                    .map(|(i, v)| {
                        let fields = match &v.payload {
                            VariantPayload::Unit => vec![],
                            VariantPayload::Tuple(ts) => {
                                ts.iter().map(|t| self.concrete(t, args)).collect()
                            }
                            VariantPayload::Record(fs) => {
                                fs.iter().map(|f| self.concrete(&f.ty, args)).collect()
                            }
                        };
                        (VariantId::Enum(n, i), fields)
                    })
                    .collect()
            }
            _ => unreachable!(),
        }
    }
    pub(super) fn builtin_operator(&mut self, id: TraitId, ty: &Type) -> FnId {
        let key = (id, ty.clone());
        if let Some(&n) = self.builtin_operators.get(&key) {
            return n;
        }
        let n = self.reserve_fn();
        self.builtin_operators.insert(key, n);
        let mono = self.mono_type(ty);
        let partial = id == self.src.builtins.partial_order_trait;
        let ret = if partial {
            Type::Option(Box::new(self.ordering()))
        } else {
            mono.clone()
        };
        let params = self.src.traits[id.0].methods[0]
            .params
            .iter()
            .enumerate()
            .map(|(i, p)| {
                (
                    if i == 0 { "self" } else { "other" },
                    p.intent,
                    mono.clone(),
                )
            });
        let mut b = self.helper(
            n,
            format!("__operator_{}", self.src.traits[id.0].name),
            &[ty],
            params,
            ret.clone(),
        );
        let v = if partial {
            b.partial(self, ty)
        } else {
            let lhs = b.param(0);
            let kind = match self.src.builtins.operator(id).unwrap() {
                Operator::Unary(op) => I::Unary(op, lhs),
                Operator::Binary(op) => I::Binary(op, lhs, b.param(1)),
            };
            b.value(kind, ret)
        };
        self.finish_helper(b, v);
        n
    }
}
