//! Resolve monomorphic vtables and Box helpers from checked types and impls.

use super::*;
use crate::checked::DynTrait;
use crate::mir::{ErasureKind as Erasure, MirCallTarget as CallTarget};

pub struct Vtable {
    pub payload: Type,
    pub methods: Vec<VtableEntry>,
}

pub enum VtableEntry {
    Method(FnId),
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
                let signature = signature.map_types(|ty| self.mono_type(&self.concrete(ty, subst)));
                self.callable_table(*payload, Box::new(signature))
            }
            CallTarget::Erase(Erasure::Reborrow) => target.clone(),
            CallTarget::DynMethod { slot, params } => {
                let params = params
                    .iter()
                    .map(|(intent, ty)| (*intent, self.mono_type(&self.concrete(ty, subst))))
                    .collect();
                CallTarget::DynMethod {
                    slot: *slot,
                    params,
                }
            }
            _ => unreachable!("expected checked erasure operation"),
        }
    }

    pub(super) fn callable_table(
        &mut self,
        source: Type,
        signature: Box<crate::checked::CallableSignature>,
    ) -> CallTarget<Type> {
        if matches!(source, Type::Callable(_)) {
            // Forward the original permission, including its cleanup entry.
            return CallTarget::Erase(Erasure::Reborrow);
        }
        let key = (source, signature.mode, signature.owned);
        let index = if let Some(&index) = self.callable_tables.get(&key) {
            index
        } else {
            let direct = match &key.0 {
                Type::Closure(shape) => Some(self.request_closure((**shape).clone())),
                Type::FnPointer(_) | Type::Box(_) => None,
                _ => unreachable!("concrete callable"),
            };
            let payload = self.mono_type(&key.0);
            let index = self.vtables.len();
            self.vtables.push(Vtable {
                payload,
                methods: vec![VtableEntry::Invoke { direct, signature }],
            });
            self.callable_tables.insert(key, index);
            index
        };
        CallTarget::Erase(Erasure::Native(index))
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
            .map(|(tr, index, _)| {
                let tr = tr.normalize(self.src, &GenericParams::default());
                let function = self.resolve_trait_dispatch(
                    tr.trait_id,
                    index,
                    payload,
                    &tr.args,
                    &[],
                    Self::request_fn,
                );
                VtableEntry::Method(function)
            })
            .collect();
        let payload = self.mono_type(payload);
        let index = self.vtables.len();
        self.vtables.push(Vtable { payload, methods });
        self.vtable_ids.insert(key, index);
        index
    }
}
