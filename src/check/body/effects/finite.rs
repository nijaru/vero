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
        let (owners, alternatives) = match effects {
            FiniteEffects::Choice([left, right]) => (
                [Some(left), Some(right)],
                [(Some(left), None), (Some(right), None)],
            ),
            FiniteEffects::Optional {
                input,
                retained,
                discarded,
            } => (
                [Some(input), None],
                [(Some(input), Some(retained)), (None, Some(discarded))],
            ),
        };
        let span = site.span();
        assert!(
            owners.iter().flatten().all(|&input| {
                !self.program.needs_drop(values[input].ty)
                    || self.temporary_contents.contains_key(&values[input].span)
            }),
            "a closed finite call owns its acquired operands"
        );
        let before = self.snapshot();
        let result_ty = header.ty(&header.signature.result);
        let mut paths = vec![];
        let mut results = vec![];
        for (selected, tag) in alternatives {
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
                let discarded = owners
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
}
