//! Qualification of cleanup-before-known-effects, not a mutation summary.
//! Every captured readable referent is included, and exclusive referents include
//! their whole typed storage. Missing/opaque addresses fail closed. Rebinding
//! and subfield borrowing remain within this captured closure; fresh storage
//! cannot alias the existing invocation's holders.
use super::{
    super::super::{
        FunctionChecker,
        capabilities::{Address, Opaque},
        inputs::Input,
    },
    Plan,
};
use crate::{
    ir::{
        Place, PlaceRoot, Ty,
        borrowing::{Borrowing, Component, Leaf},
    },
    source::Span,
};
use std::collections::BTreeSet;

#[derive(Default)]
pub(super) struct Footprint {
    pub referents: BTreeSet<Place>,
    pub guards: BTreeSet<Place>,
}

impl FunctionChecker<'_> {
    pub(super) fn disposition_separated(
        &mut self,
        plan: &Plan,
        inputs: &[Input],
        span: Span,
    ) -> bool {
        let mut known = BTreeSet::new();
        for input in inputs
            .iter()
            .filter(|input| input.family_graph.is_none() && !input.inactive)
        {
            if let Some(storage) = &input.storage {
                let targets = self.physical(&storage.descriptor());
                if targets.is_empty() {
                    return false;
                }
                known.extend(targets);
            }
            if input.actual.borrow().is_some() {
                if input.positions.is_empty() {
                    return false;
                }
                for position in &input.positions {
                    let Some(value) = self.capabilities.get(position) else {
                        return false;
                    };
                    if value.supply.is_absent() {
                        continue;
                    }
                    if value.opaque != Opaque::None
                        || value.address != Address::Exact
                        || value.places.is_empty()
                        || !value.validity.complete()
                    {
                        return false;
                    }
                    known.extend(value.places.iter().cloned());
                    known.extend(value.validity.guards.iter().cloned());
                }
            }
        }
        let slots = plan
            .sources
            .iter()
            .map(|source| {
                self.physical(&source.place)
                    .into_iter()
                    .next()
                    .expect("qualified single slot")
            })
            .collect::<Vec<_>>();
        for (index, source) in plan.sources.iter().enumerate() {
            if !source
                .graph
                .may_contain(&[Component::Variant(source.optional.retained)])
            {
                continue;
            }
            let input = &inputs[source.input];
            let Some(footprint) = self.disposition_footprint(
                &input.actual,
                input.family_graph.as_ref().expect("family input"),
                span,
            ) else {
                return false;
            };
            // A hook may mutate the dying occurrence itself. Those writes are
            // confined to its owned subtree. An external route into a different
            // original, a known-effect holder, or a containing region is not.
            let mut dying = slots[index].clone();
            dying
                .fields
                .push(Component::Variant(source.optional.retained));
            for target in &footprint.referents {
                let confined =
                    target.root == dying.root && target.fields.starts_with(&dying.fields);
                if !confined
                    && (known.iter().any(|known| target.overlaps(known))
                        || slots.iter().any(|slot| target.overlaps(slot)))
                {
                    return false;
                }
            }
            // Physical pointee separation never waives descriptor-storage
            // ancestry. Moving a survivor cannot vacate one of its guards.
            if footprint
                .guards
                .iter()
                .any(|guard| slots.iter().any(|slot| guard.overlaps(slot)))
            {
                return false;
            }
        }
        true
    }

    pub(super) fn disposition_footprint(
        &mut self,
        ty: &Ty,
        graph: &Borrowing,
        span: Span,
    ) -> Option<Footprint> {
        let mut footprint = Footprint::default();
        let mut pending = vec![(ty.clone(), graph.clone())];
        let mut observed = BTreeSet::new();
        while let Some((ty, graph)) = pending.pop() {
            for (path, leaf) in self.program.borrow_leaves(&ty) {
                if !graph.may_contain(&path) {
                    continue;
                }
                let Leaf::Descriptor(Ty::Reference {
                    referent, access, ..
                }) = leaf
                else {
                    return None;
                };
                let positions = graph.positions_at(&path).cloned().collect::<BTreeSet<_>>();
                if positions.is_empty() {
                    return None;
                }
                if !observed.insert((referent.clone(), positions.clone())) {
                    continue;
                }
                let mut targets = BTreeSet::new();
                let mut present = false;
                for position in &positions {
                    let value = self.capabilities.get(position)?;
                    // This is verified descriptor absence, not missing DATA,
                    // and says nothing about whole-T presence (e.g. empty List).
                    if value.supply.is_absent() {
                        continue;
                    }
                    present = true;
                    if value.opaque != Opaque::None
                        || value.address != Address::Exact
                        || value.places.is_empty()
                        || !value.validity.complete()
                    {
                        return None;
                    }
                    footprint
                        .guards
                        .extend(value.validity.guards.iter().cloned());
                    targets.extend(value.places.iter().cloned());
                }
                if !present {
                    continue;
                }
                footprint.referents.extend(targets);
                if self.program.contains_borrow(&referent) {
                    let place = Place {
                        root: PlaceRoot::Through {
                            storage: vec![],
                            loans: graph.at(&path).to_vec(),
                            positions: positions.into_iter().collect(),
                            access,
                            holder: None,
                        },
                        fields: vec![],
                    };
                    let contents = self.contents(&place, &referent, span);
                    pending.push((*referent, contents));
                }
            }
        }
        Some(footprint)
    }
}
