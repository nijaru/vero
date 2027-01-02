use super::*;
use crate::checked::{BuiltinOp, ListOp, SyncOp, TextOp};
use crate::mir::lower::indirect_input;
impl Instance<'_, '_> {
    fn empty_collection(&self, id: FnId, args: &[CallArg]) -> bool {
        let f = &self.spec.src.functions[id.0];
        f.is_builtin
            && f.result_header_err.is_none()
            && matches!(args,[a] if self.zeros.contains(&a.value))
            && self.spec.generic.functions[&id]
                .0
                .semantics
                .calls
                .iter()
                .any(|c| {
                    matches!(
                        c.target,
                        MirCallTarget::Builtin(MirBuiltinOp::Checked(
                            BuiltinOp::List(ListOp::WithCapacity)
                                | BuiltinOp::Text(TextOp::BuilderCapacity)
                        ))
                    )
                })
    }
    pub(super) fn call(&mut self, p: &CallPlan<Type>) -> Result<CallPlan<Type>> {
        use MirCallTarget::*;
        let mut args = vec![];
        for a in &p.args {
            if a.is_pack_spread {
                for i in 0..self.cx.pack.len() {
                    let local = self.cx.pack[i];
                    let place = self.root(local);
                    let ty = self.src_local_ty[&local].clone();
                    let value = self.emit(
                        InstKind::AddressOf(place),
                        MirTy::PlaceRef(self.out.places[place].ty.clone()),
                        ty,
                    );
                    self.addresses.insert(value, place);
                    args.push(CallArg {
                        value,
                        is_pack_spread: false,
                        ..*a
                    });
                }
            } else {
                args.push(CallArg {
                    value: self.val(a.value),
                    ..*a
                })
            }
        }
        if let Function { id, .. } = p.target
            && self.empty_collection(id, &args)
        {
            return Ok(CallPlan {
                target: Builtin(MirBuiltinOp::Checked(BuiltinOp::EmptyCollection)),
                args: Box::new([]),
                return_ty: self.mono(&p.return_ty),
            });
        }
        let types: Vec<_> = args.iter().map(|a| self.src(a.value)).collect();
        let subst = &self.cx.frame.subst;
        let concrete = |ts: &[Type]| {
            ts.iter()
                .map(|t| self.spec.concrete(t, subst))
                .collect::<Vec<_>>()
        };
        let functions = &self.functions;
        let mut intents = Vec::new();
        let mut request = |spec: &mut Specializer<'_>, id: FnId, mut ts: Vec<Type>| {
            let f = &spec.src.functions[id.0];
            let mut shapes = BTreeMap::new();
            let mut callbacks = BTreeMap::new();
            let compute = spec.src.builtins.compute;
            for (a, t) in args.iter().zip(&types) {
                let p = &f.params[a.parameter];
                intents.push(p.intent);
                if matches!(p.ty, Type::Callable(_)) {
                    shapes.insert(p.local, t.clone());
                }
                if (id == compute.map_to_host || id == compute.map_reduce)
                    && matches!(a.parameter, 2 | 3)
                    && let Some(&n) = functions.get(&a.value)
                {
                    callbacks.insert(CheckedLocal(a.parameter), n);
                }
            }
            if let Some((param, slot)) = spec.src.pack(&f.params) {
                let elements: Vec<_> = args
                    .iter()
                    .zip(&types)
                    .filter(|(a, _)| a.parameter == param)
                    .map(|(_, t)| t.clone())
                    .collect();
                let mut next = param;
                for a in &mut args {
                    if a.parameter == param {
                        a.parameter = next;
                        next += 1
                    } else if a.parameter > param {
                        a.parameter = a.parameter - 1 + elements.len()
                    }
                }
                ts[slot] = Type::Tuple(elements);
            }
            spec.request_shaped_fn(id, ts, shapes, callbacks)
        };
        let target = match &p.target {
            Function { id, type_args } => {
                let ts = concrete(type_args);
                let id = request(self.spec, *id, ts);
                Function {
                    id,
                    type_args: Box::new([]),
                }
            }
            TraitMethod {
                trait_id,
                method_index,
                receiver_ty,
                trait_args,
                fn_args,
            } => {
                let ty = self.concrete(receiver_ty);
                let id = self.spec.resolve_trait_dispatch(
                    *trait_id,
                    *method_index,
                    &ty,
                    &concrete(trait_args),
                    &concrete(fn_args),
                    request,
                );
                Function {
                    id,
                    type_args: Box::new([]),
                }
            }
            Callable { callee, .. } => {
                let callee = self.val(*callee);
                let direct = match self.src(callee) {
                    Type::Closure(shape) => Some(self.spec.request_closure(*shape)),
                    _ => None,
                };
                Callable { callee, direct }
            }
            Erase(_) | DynMethod { .. } => {
                self.spec
                    .lower_erasure(&p.target, types[0].clone(), args[0].acquisition, subst)
            }
            Builtin(b) => Builtin(match b {
                MirBuiltinOp::GpuDownload { registrar } => MirBuiltinOp::GpuDownload {
                    registrar: self.local(*registrar),
                },
                MirBuiltinOp::GpuSubmit {
                    registrar,
                    kernel,
                    types,
                } => {
                    let kernel = self.spec.request_fn(*kernel, concrete(types));
                    MirBuiltinOp::GpuSubmit {
                        registrar: self.local(*registrar),
                        kernel,
                        types: vec![],
                    }
                }
                MirBuiltinOp::MapEntryFactory { .. } => {
                    let d = self.spec.map_dispatch(types[0].hash_table_key());
                    let direct = match &types[2] {
                        Type::Closure(shape) => Some(self.spec.request_closure((**shape).clone())),
                        _ => None,
                    };
                    MirBuiltinOp::MapEntryFactory {
                        dispatch: Some((d.hash, d.equal)),
                        direct,
                    }
                }
                MirBuiltinOp::Checked(op) => {
                    MirBuiltinOp::Checked(self.spec.builtin(op, &args, &types, subst)?)
                }
            }),
        };
        // An instantiated signature, not the generic acquisition, determines
        // whether a read is passed by address. Intrinsics have their own ABI.
        for (index, a) in args.iter_mut().enumerate() {
            if let DynMethod { params, .. } = &target
                && let Type::ScopedCallback(sig) = &params[a.parameter].1
            {
                let ty = params[a.parameter].1.clone();
                let erase = self.spec.callable_table(types[index].clone(), sig.clone());
                let call = self.out.semantics.calls.push(CallPlan {
                    target: erase,
                    args: Box::new([CallArg { parameter: 0, ..*a }]),
                    return_ty: ty.clone(),
                });
                a.value = self.emit(InstKind::Call(call), MirTy::Value(ty.clone()), ty);
                continue;
            }
            let ty = match &self.out.values[a.value].ty {
                MirTy::Value(t) | MirTy::PlaceRef(t) => t,
                _ => continue,
            };
            let indirect = match &target {
                TraitMethod { .. } => unreachable!("trait dispatch resolved above"),
                Function { id, .. } => {
                    let intent = intents.get(index).copied().unwrap_or_else(|| {
                        self.spec.functions[id.0]
                            .as_ref()
                            .expect("synthesized signature")
                            .params[a.parameter]
                            .intent
                    });
                    indirect_input(intent, ty)
                }
                DynMethod { params, .. } => indirect_input(params[a.parameter].0, ty),
                Callable { callee, .. } => {
                    let callee = &self.src_val_ty[callee];
                    let sig = match callee {
                        Type::Closure(shape) => &shape.signature,
                        _ => callee.indirect_signature(),
                    };
                    indirect_input(sig.params[a.parameter].0, ty)
                }
                Builtin(b) => {
                    a.acquisition == Acquisition::Mut
                        || matches!(b, MirBuiltinOp::Checked(BuiltinOp::Sync(SyncOp::Atomic(_))))
                            && matches!(a.acquisition, Acquisition::Read | Acquisition::MatchRead)
                            && indirect_input(ParamIntent::Read, ty)
                }
                Erase(_) => {
                    a.acquisition == Acquisition::Mut
                        || matches!(a.acquisition, Acquisition::Read | Acquisition::MatchRead)
                            && indirect_input(ParamIntent::Read, ty)
                }
            };
            a.value = self.normalize(a.value, indirect);
        }
        Ok(CallPlan {
            target,
            args: args.into(),
            return_ty: self.mono(&p.return_ty),
        })
    }
}
