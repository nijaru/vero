//! Resolve monomorphic vtables and Box helpers from checked types and impls.

use super::*;
use crate::checked::DynTrait;
use crate::mir::{ErasureKind as Erasure, MirCallTarget as CallTarget};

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
        target: &CallTarget<Type>,
        source: Type,
        acquisition: Acquisition,
        subst: &[Type],
    ) -> CallTarget<Type> {
        match target {
            CallTarget::Erase(Erasure::Concrete(interface)) => {
                let interface = interface.map_types(|ty| self.concrete(ty, subst));

                let payload = if acquisition == Acquisition::Move {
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
                let Type::Box(payload) = source else {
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
                slot,
                params,
                strip_never_error,
            } => {
                let params = params
                    .iter()
                    .map(|(intent, ty)| (*intent, self.mono_type(&self.concrete(ty, subst))))
                    .collect();
                CallTarget::DynMethod {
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
}
