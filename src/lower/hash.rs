use super::*;
use crate::checked::{BuiltinOp, HashPlan, MapDispatch};

impl Specializer<'_> {
    pub(super) fn map_dispatch(&mut self, key: &Type) -> MapDispatch {
        let b = self.src.builtins;
        let hash = self.resolve_trait_dispatch(
            b.hash_trait,
            0,
            key,
            &[],
            &[Type::NativeHasher],
            Self::request_fn,
        );
        let equal = self.resolve_trait_dispatch(b.equal_trait, 0, key, &[], &[], Self::request_fn);
        MapDispatch { hash, equal }
    }

    pub(super) fn request_derive_hash(&mut self, ty: &Type, hasher: &Type) -> FnId {
        let cache_key = (ty.clone(), hasher.clone());
        if let Some(&id) = self.derive_hash_map.get(&cache_key) {
            return id;
        }
        let id = self.reserve_fn();
        self.derive_hash_map.insert(cache_key, id);
        let b = self.src.builtins;
        let child = |this: &mut Self, ty: &Type| {
            this.resolve_trait_dispatch(
                b.hash_trait,
                0,
                ty,
                &[],
                std::slice::from_ref(hasher),
                Self::request_fn,
            )
        };
        let writer = |this: &mut Self| {
            this.resolve_trait_dispatch(b.hasher_trait, 0, hasher, &[], &[], Self::request_fn)
        };
        let plan = match ty {
            Type::Box(elem) => HashPlan::Box(child(self, elem)),
            Type::Struct(sid, args) => HashPlan::Fields(
                self.src.structs[sid.0]
                    .fields
                    .iter()
                    .map(|f| {
                        let concrete = self.concrete(&f.ty, args);
                        child(self, &concrete)
                    })
                    .collect(),
            ),
            Type::Tuple(fields) => {
                HashPlan::Fields(fields.iter().map(|ty| child(self, ty)).collect())
            }
            Type::Array { elem, .. } => HashPlan::Array(child(self, elem)),
            Type::Enum(eid, args) => HashPlan::Sum {
                tag_writer: writer(self),
                variants: self.src.enums[eid.0]
                    .variants
                    .iter()
                    .map(|v| {
                        let fields = match &v.payload {
                            VariantPayload::Unit => vec![],
                            VariantPayload::Tuple(types) => types.iter().collect(),
                            VariantPayload::Record(fields) => {
                                fields.iter().map(|f| &f.ty).collect()
                            }
                        };
                        fields
                            .into_iter()
                            .map(|f| {
                                let concrete = self.concrete(f, args);
                                child(self, &concrete)
                            })
                            .collect()
                    })
                    .collect(),
            },
            Type::Option(elem) => HashPlan::Sum {
                tag_writer: writer(self),
                variants: vec![vec![], vec![child(self, elem)]],
            },
            Type::Result { ok, err } => HashPlan::Sum {
                tag_writer: writer(self),
                variants: vec![vec![child(self, ok)], vec![child(self, err)]],
            },
            Type::Bool
            | Type::Str
            | Type::Text
            | Type::Index(_)
            | Type::Pool(PoolKind::Id, _)
            | Type::RawPtr(..) => HashPlan::Leaf(writer(self)),
            scalar if scalar.integer_bounds().is_some() => HashPlan::Leaf(writer(self)),
            _ => unreachable!("non-Hash type in derive_hash: {ty:?}"),
        };
        let ty = self.mono_type(ty);
        let hasher = self.mono_type(hasher);
        self.synth_hash_intrinsic(
            id,
            "hash",
            [
                ("self", ParamIntent::Read, ty),
                ("hasher", ParamIntent::Mut, hasher),
            ],
            BuiltinOp::Hash(plan),
        );
        id
    }

    pub(super) fn request_native_hasher_write(&mut self) -> FnId {
        if let Some(id) = self.native_hasher_write {
            return id;
        }
        let id = self.reserve_fn();
        self.native_hasher_write = Some(id);
        self.synth_hash_intrinsic(
            id,
            "write",
            [
                ("self", ParamIntent::Mut, Type::NativeHasher),
                (
                    "bytes",
                    ParamIntent::RangeRead,
                    Type::Span(Box::new(Type::U8)),
                ),
            ],
            BuiltinOp::HasherWrite,
        );
        id
    }

    fn synth_hash_intrinsic(
        &mut self,
        id: FnId,
        name: &str,
        signature: [(&str, ParamIntent, Type); 2],
        op: BuiltinOp,
    ) {
        let span = Self::synth_span();
        let mut args = vec![];
        let mut locals = vec![];
        let mut params = vec![];
        for (i, (name, intent, ty)) in signature.into_iter().enumerate() {
            args.push(CheckedArgument {
                parameter: i,
                acquisition: if intent.access() == ParamIntent::Mut {
                    Acquisition::Mut
                } else {
                    Acquisition::Read
                },
                value: self.synth_local_place(LocalId(i), ty.clone()),
            });
            locals.push(CheckedLocal {
                name: name.into(),
                ty: ty.clone(),
                mutable: intent.access() == ParamIntent::Mut,
                borrowed: false,
                span,
            });
            params.push(CheckedParam {
                local: LocalId(i),
                name: name.into(),
                intent,
                regions: Vec::new(),
                writeback_from: Vec::new(),
                ty,
                span,
            });
        }
        let tail = self.synth_node(
            Type::Void,
            CheckedExprKind::Call(CallTarget::Builtin(op), args),
        );
        self.functions[id.0] = Some(CheckedFunction {
            lending: Default::default(),
            name: name.into(),
            inherent_on: None,
            impl_trait: None,
            impl_generic_count: 0,
            is_pub: false,
            is_builtin: true,
            generics: GenericParams::default(),
            params,
            accessor: None,
            return_ty: Type::Void,
            result_header_err: None,
            from_sources: vec![],
            locals,
            body: CheckedBlock {
                span,
                statements: vec![],
                tail: Some(Box::new(tail)),
                ty: Type::Void,
                cleanup: vec![],
                exit: Some(Exit::Return),
            },
            boundary: FunctionBoundary::Safe,
            may_suspend: false,
            once_captures: vec![],
            span,
        });
    }
}
