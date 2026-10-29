//! Finite whole-value survivor/complement images for a closed affine chooser.
use super::super::{FunctionChecker, cleanup::Owner, inputs::Operand};
use crate::{
    check::call_header::CallHeader,
    ir::{
        Passing,
        borrowing::Borrowing,
        capabilities::{CallSite, Port},
    },
    source::Result,
};
use std::collections::BTreeSet;

impl FunctionChecker<'_> {
    pub(super) fn choice_effects(
        &mut self,
        header: &CallHeader<'_>,
        values: &[Operand<'_>],
        choices: [usize; 2],
        site: &CallSite,
    ) -> Result<Borrowing> {
        let span = site.span();
        assert!(
            choices.iter().all(|&input| {
                !self.program.needs_drop(values[input].ty)
                    || self.temporary_contents.contains_key(&values[input].span)
            }),
            "a closed chooser owns both acquired operands"
        );
        let before = self.snapshot();
        let mut paths = vec![];
        let mut results = vec![];
        for (selected, discarded) in [(choices[0], choices[1]), (choices[1], choices[0])] {
            self.restore(before.clone());
            let checked = (|| {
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
                    &header.signature.result,
                    header.function,
                    Port::Result(vec![]),
                    site,
                    &BTreeSet::new(),
                )?;
                self.capabilities
                    .invoke(&exposed, transferred.outgoing, transferred.images);
                // The selected operand has transferred to the result, not been
                // copied into another owner. Keep that result held throughout
                // the complement's complete checked hook and field cleanup.
                self.temporary_contents.remove(&values[selected].span);
                let held = self.active_values.len();
                self.active_values
                    .extend(transferred.graph.positions().cloned());
                let cleanup = self
                    .cleanup_owners([Owner::Temporary(values[discarded].span)], span, true)
                    .and_then(|()| self.validate_cleanup_retention(span));
                self.active_values.truncate(held);
                cleanup?;
                self.require_ready(
                    Operand {
                        ty: values[selected].ty,
                        borrowing: &transferred.graph,
                        place: None,
                        span,
                    },
                    Passing::Take,
                )?;
                Ok(transferred.graph)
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
        let result_ty = header.ty(&header.signature.result);
        Ok(self.join(
            &before,
            &paths,
            span,
            &results.iter().map(Some).collect::<Vec<_>>(),
            Some(&result_ty),
        ))
    }
}
