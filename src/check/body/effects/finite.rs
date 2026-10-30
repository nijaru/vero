//! Complete whole-value survivor/disposal images for closed finite interfaces.
use super::super::{FunctionChecker, cleanup::Owner, inputs::Operand};
use crate::{
    check::{call_header::CallHeader, families::FiniteEffects},
    ir::{
        Passing,
        borrowing::{Borrowing, Component},
        capabilities::{CallSite, Port},
    },
    source::Result,
};
use std::collections::BTreeSet;

impl FunctionChecker<'_> {
    pub(super) fn finite_effects(
        &mut self,
        header: &CallHeader<'_>,
        values: &[Operand<'_>],
        effects: FiniteEffects,
        site: &CallSite,
    ) -> Result<Borrowing> {
        let (owners, retained, discarded) = match effects {
            FiniteEffects::Choice([left, right]) => ([Some(left), Some(right)], None, None),
            FiniteEffects::Optional {
                inputs,
                retained,
                discarded,
            } => (inputs, Some(retained), Some(discarded)),
            FiniteEffects::OptionalSlot { input, discarded } => {
                return self.finite_slot_effects(header, values[input], discarded, site);
            }
        };
        let span = site.span();
        assert!(
            owners.iter().flatten().all(|&input| {
                !self.program.needs_drop(values[input].ty)
                    || self.temporary_contents.contains_key(&values[input].span)
            }),
            "a closed finite call owns its acquired operands"
        );
        let mut alternatives = owners
            .into_iter()
            .flatten()
            .map(|selected| (Some(selected), retained, owners))
            .collect::<Vec<_>>();
        if let Some(discarded) = discarded {
            alternatives.push((None, Some(discarded), owners));
            if let [Some(left), Some(right)] = owners {
                // An absent result disposes both complete originals. Explicit
                // disposal and private container order permit either sequence;
                // no private body chooses the caller's public effect image.
                alternatives.push((None, Some(discarded), [Some(right), Some(left)]));
            }
        }
        let before = self.snapshot();
        let result_ty = header.ty(&header.signature.result);
        let mut paths = vec![];
        let mut results = vec![];
        for (selected, tag, order) in alternatives {
            self.restore(before.clone());
            let checked = (|| {
                let mut result = Borrowing::default();
                if let Some(selected) = selected {
                    let inputs = self.input_descriptors(
                        selected,
                        Passing::Take,
                        &header.signature.params[selected].ty,
                        values[selected],
                    );
                    let exposed = inputs
                        .iter()
                        .flat_map(|input| input.positions.iter().cloned())
                        .collect();
                    let transferred = self.family_transport(
                        &inputs,
                        &header.signature.params[selected].ty,
                        header.function,
                        Port::Result(tag.into_iter().map(Component::Variant).collect()),
                        site,
                        &BTreeSet::new(),
                    )?;
                    self.capabilities
                        .invoke(&exposed, transferred.outgoing, transferred.images);
                    // This is a transfer to the result, not a copy or Drop.
                    self.temporary_contents.remove(&values[selected].span);
                    if let Some(tag) = tag {
                        result.embed(Component::Variant(tag), &transferred.graph);
                    } else {
                        result = transferred.graph;
                    }
                }
                if let Some(tag) = tag {
                    // Both declaration-permitted tags are checked separately;
                    // no private constructor or caller Bool selects a fate.
                    result.presence.select(&[], tag);
                }
                // Hold the complete result through every discarded original's
                // checked public hook and ordered post-hook field cleanup.
                let held = self.active_values.len();
                self.active_values.extend(result.positions().cloned());
                let discarded = order
                    .iter()
                    .flatten()
                    .filter(|&&input| Some(input) != selected)
                    .map(|&input| Owner::Temporary(values[input].span));
                let cleanup = self
                    .cleanup_owners(discarded, span, true)
                    .and_then(|()| self.validate_cleanup_retention(span));
                self.active_values.truncate(held);
                cleanup?;
                self.require_ready(
                    Operand {
                        ty: &result_ty,
                        borrowing: &result,
                        place: None,
                        span,
                    },
                    Passing::Take,
                )?;
                Ok(result)
            })();
            match checked {
                Ok(result) => {
                    paths.push(self.snapshot());
                    results.push(result);
                }
                Err(error) => {
                    self.restore(before);
                    return Err(error);
                }
            }
        }
        Ok(self.join(
            &before,
            &paths,
            span,
            &results.iter().map(Some).collect::<Vec<_>>(),
            Some(&result_ty),
        ))
    }

    fn finite_slot_effects(
        &mut self,
        header: &CallHeader<'_>,
        value: Operand<'_>,
        discarded: usize,
        site: &CallSite,
    ) -> Result<Borrowing> {
        use crate::ir::{Place, PlaceRoot, Ty, loans::Access};
        let Ty::Reference {
            access: Access::Exclusive,
            referent,
            ..
        } = value.ty
        else {
            unreachable!("checked exclusive optional slot");
        };
        let place = Place {
            root: PlaceRoot::Through {
                storage: vec![],
                loans: value.borrowing.roots().to_vec(),
                positions: value.borrowing.positions_at(&[]).cloned().collect(),
                access: Access::Exclusive,
                holder: None,
            },
            fields: vec![],
        };
        let span = site.span();
        let before = self.snapshot();
        // Preserving the original sum also preserves an absent entry. Missing
        // descriptors cannot manufacture a retained T or establish its tag.
        let retained = before.clone();
        let checked = (|| {
            // This is replacement through the acquired exclusive reference,
            // not ownership of its referent. Include the sum's own hook and
            // every current post-hook field before installing the empty tag.
            if self.program.destructor(referent) == Some(header.function) {
                self.destruction_hook_contents(&place, referent, span)?;
            } else {
                self.replacement_uses(&place, referent, span)?;
            }
            let mut empty = Borrowing::default();
            empty.presence.select(&[], discarded);
            self.complete_storage_projection(&place, referent, span);
            self.store_contents(&place, &[], &empty, false, span)?;
            self.validate_cleanup_retention(span)
        })();
        if let Err(error) = checked {
            self.restore(before);
            return Err(error);
        }
        let destroyed = self.snapshot();
        Ok(self.join(&before, &[retained, destroyed], span, &[], None))
    }
}
