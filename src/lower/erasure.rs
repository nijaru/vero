//! Resolve monomorphic vtables and Box helpers from checked types and impls.

use super::*;
use crate::checked::{BoxOp, BuiltinOp, DynTrait, Erasure};

pub struct Vtable {
    pub payload: Type,
    pub methods: Vec<VtableEntry>,
}

pub enum VtableEntry {
    Method(FnId, Type),
    Invoke {
        direct: Option<FnId>,
        signature: Box<crate::checked::CallableSignature>,
    },
}

impl Specializer<'_> {
    pub(super) fn lower_erasure(
        &mut self,
        target: &CallTarget,
        args: &[CheckedArgument],
        subst: &[Type],
    ) -> CallTarget {
        match target {
            CallTarget::Erase(Erasure::Concrete(interface)) => {
                let interface = interface.map_types(|ty| self.concrete(ty, subst));
                let source = self.concrete(&args[0].value.ty, subst);
                let payload = if args[0].acquisition == Acquisition::Move {
                    let Type::Box(payload) = source else {
                        unreachable!("checked owner erasure")
                    };
                    *payload
                } else {
                    source
                };
                CallTarget::Erase(Erasure::Native(self.vtable(payload, interface)))
            }
            CallTarget::Erase(Erasure::Callable(signature)) => {
                let Type::Box(payload) = self.concrete(&args[0].value.ty, subst) else {
                    unreachable!("checked callable owner")
                };
                let key = (*payload, signature.mode);
                let index = if let Some(&index) = self.callable_tables.get(&key) {
                    index
                } else {
                    let direct = match &key.0 {
                        Type::Closure(shape) => Some(self.request_closure((**shape).clone())),
                        Type::FnPointer(_) | Type::Box(_) => None,
                        _ => unreachable!("concrete owned callable"),
                    };
                    let payload = self.mono_type(&key.0);
                    let signature =
                        signature.map_types(|ty| self.mono_type(&self.concrete(ty, subst)));
                    let index = self.vtables.len();
                    self.vtables.push(Vtable {
                        payload,
                        methods: vec![VtableEntry::Invoke {
                            direct,
                            signature: Box::new(signature),
                        }],
                    });
                    self.callable_tables.insert(key, index);
                    index
                };
                CallTarget::Erase(Erasure::Native(index))
            }
            CallTarget::Erase(Erasure::Reborrow) => target.clone(),
            CallTarget::DynMethod {
                trait_id,
                method_index,
                slot,
                params,
                strip_never_error,
            } => {
                let params = params
                    .iter()
                    .map(|param| {
                        let mut param = param.clone();
                        param.ty = self.mono_type(&self.concrete(&param.ty, subst));
                        param
                    })
                    .collect();
                CallTarget::DynMethod {
                    trait_id: *trait_id,
                    method_index: *method_index,
                    slot: *slot,
                    params,
                    strip_never_error: *strip_never_error,
                }
            }
            _ => unreachable!("expected checked erasure operation"),
        }
    }

    fn vtable(&mut self, payload: Type, mut interface: DynTrait) -> usize {
        // Markers constrain formation, not the representation or dispatch table.
        interface.send = false;
        interface.share = false;
        let key = (payload, interface);
        if let Some(&index) = self.vtable_ids.get(&key) {
            return index;
        }
        let (payload, interface) = &key;
        let methods = interface
            .methods(self.src)
            .map(|(tr, index, method)| {
                let tr = tr.normalize(self.src, &GenericParams::default());
                let subst = std::iter::once(payload.clone())
                    .chain(tr.args.iter().cloned())
                    .collect::<Vec<_>>();
                let ok = self.concrete(&method.return_ty, &subst);
                let ret = match method
                    .result_header_err
                    .as_ref()
                    .map(|ty| self.concrete(ty, &subst))
                {
                    Some(err) if err != Type::Never => Type::result(ok, err),
                    _ => ok,
                };
                let function = self.resolve_trait_dispatch(
                    tr.trait_id,
                    index,
                    payload,
                    &tr.args,
                    &[],
                    Self::request_fn,
                );
                VtableEntry::Method(function, self.mono_type(&ret))
            })
            .collect();
        let payload = self.mono_type(payload);
        let index = self.vtables.len();
        self.vtables.push(Vtable { payload, methods });
        self.vtable_ids.insert(key, index);
        index
    }

    pub(super) fn synth_box_payload(&mut self, root: LocalId, elem: &Type) -> CheckedExpr {
        self.synth_node(
            elem.clone(),
            CheckedExprKind::Place(CheckedPlace {
                root,
                ty: elem.clone(),
                span: Self::synth_span(),
                projections: vec![Projection::BoxPayload],
            }),
        )
    }

    pub(super) fn synth_box_compare(&mut self, elem: &Type, order: bool) -> CheckedExpr {
        let mono_elem = self.mono_type(elem);
        let lhs = self.synth_box_payload(LocalId(0), &mono_elem);
        let rhs = self.synth_box_payload(LocalId(1), &mono_elem);
        if order {
            self.emit_cmp_expr(elem, lhs, rhs)
        } else {
            self.emit_eq_expr(elem, lhs, rhs)
        }
    }

    pub(super) fn synth_box_clone(&mut self, elem: &Type, ty: &Type) -> CheckedExpr {
        let mono_elem = self.mono_type(elem);
        let place = self.synth_box_payload(LocalId(0), &mono_elem);
        let value = self.emit_clone_expr(elem, place);
        self.synth_node(
            ty.clone(),
            CheckedExprKind::Call(
                CallTarget::Builtin(BuiltinOp::Box(BoxOp::ClonePayload)),
                vec![CheckedArgument {
                    parameter: 0,
                    acquisition: Acquisition::Move,
                    value,
                }],
            ),
        )
    }
}
