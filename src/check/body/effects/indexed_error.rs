//! An indexed comparator's opaque error can publish only the checked shared
//! element population, not the fresh address of either index.
use super::super::{FunctionChecker, inputs::Operand};
use crate::{
    check::{call_header::CallHeader, function_pointers},
    ir::{
        Passing, Place, PlaceRoot, PointerContract, Tag, Ty,
        borrowing::{Borrowing, Component, Exposure, Family},
        capabilities::{CallSite, Position},
        incoming::{Incoming, Step},
        loans::Access,
        origins::Origin,
        parameters::TypeParameter,
    },
    source::{Diagnostic, Result, Span},
};

impl FunctionChecker<'_> {
    pub(super) fn open_indexed_error(
        &mut self,
        header: &CallHeader<'_>,
        values: &[Operand<'_>],
        contract: &PointerContract,
        (item, error): (TypeParameter, TypeParameter),
        span: Span,
    ) -> Result<Borrowing> {
        let enclosing = &self.program.signatures[self.function];
        let unsupported = || {
            Diagnostic::new(
                span,
                "T010",
                "an indexed opaque refusal must come from the original shared slice",
            )
        };
        let Some(projection) = function_pointers::indexed_error(enclosing) else {
            return Err(unsupported());
        };
        if item != projection.item
            || error != projection.error
            || !matches!(&enclosing.params[projection.policy].ty,
                Ty::FunctionPointer(selected) if **selected == *contract)
        {
            return Err(unsupported());
        }
        let expected = Place {
            root: PlaceRoot::Incoming(Incoming::new(projection.source, vec![])),
            fields: vec![Component::Element],
        };
        for (slot, (param, value)) in header.signature.params.iter().zip(values).enumerate() {
            let inputs = self.input_descriptors(slot, Passing::Take, &param.ty, *value);
            let place = inputs
                .iter()
                .find_map(|input| {
                    if input.ty != Ty::Parameter(item) {
                        return None;
                    }
                    Some(input.storage.as_ref()?.descriptor())
                })
                .ok_or_else(unsupported)?;
            if self.physical(&place).into_iter().ne([expected.clone()]) {
                return Err(unsupported());
            }
        }
        let mut graph = Borrowing::default();
        let path = vec![Tag::Err.component()];
        graph.insert_family(
            path.clone(),
            Family {
                parameter: error,
                alternatives: Default::default(),
                policy_result: false,
                bound_results: Default::default(),
                indexed_error: true,
                exposure: Exposure::Full,
                positions: [Position::Expression(span, path)].into(),
            },
        );
        Ok(graph)
    }

    pub(super) fn closed_indexed_error(
        &mut self,
        wrapper: &CallHeader<'_>,
        values: &[Operand<'_>],
        projection: function_pointers::IndexedError,
        site: &CallSite,
    ) -> Result<Borrowing> {
        let span = site.span();
        let unsupported = || {
            Diagnostic::new(
                span,
                "T010",
                "indexed error projection needs a closed shared caller population",
            )
        };
        let source_ty = self
            .inference
            .ty(&wrapper.ty(&wrapper.signature.params[projection.source].ty));
        let item = self
            .inference
            .ty(&wrapper.ty(&Ty::Parameter(projection.item)));
        let result = self.inference.ty(&wrapper.ty(&wrapper.signature.result));
        if !super::finite_shared_layout(self.program, &item)
            || !super::finite_shared_layout(self.program, &result)
        {
            return Err(unsupported());
        }
        let Ty::FunctionPointer(contract) = self
            .inference
            .ty(&wrapper.ty(&wrapper.signature.params[projection.policy].ty))
        else {
            unreachable!("indexed policy parameter");
        };
        if contract.result != result
            || contract.bounds.iter().any(|(a, b)| {
                matches!(a, Origin::Bound { depth: 0, .. })
                    && !matches!(b, Origin::Bound { depth: 0, .. })
            })
            || crate::check::types::embedded_origins(&result)
                .into_iter()
                .any(|origin| matches!(origin, Origin::Bound { .. }))
        {
            return Err(unsupported());
        }
        let mut inputs = self.input_descriptors(
            projection.source,
            Passing::Shared,
            &source_ty,
            values[projection.source],
        );
        // Only the actual owned element graph behind the Slice can publish an
        // older result, not the fresh address of the Slice or selected element.
        inputs.retain(|input| {
            matches!(
                input.source.route.as_slice(),
                [Step::Dereference, Step::Component(Component::Element), ..]
            )
        });
        if inputs.iter().any(|input| {
            input.family_graph.is_some()
                || !input
                    .ty
                    .borrow()
                    .is_some_and(|(_, access)| access == Access::Shared)
                || input
                    .source
                    .route
                    .iter()
                    .skip(2)
                    .any(|step| *step == Step::Component(Component::Element))
        }) {
            return Err(unsupported());
        }
        let mut signature = crate::ir::Signature::pointer(&contract);
        for (a, b) in self.program.signatures[self.function].bounds.iter() {
            signature.bounds.require(a, b);
        }
        // No fresh access path is a supplier. Keep those origins rigid in this
        // boundary image rather than inventing row validity or equality.
        let method = CallHeader::pointer(
            &signature,
            (0..contract.origin_count)
                .map(|index| Origin::Bound { depth: 0, index })
                .collect(),
        );
        self.function_effects_inputs(&method, &inputs, site, None, vec![])
    }
}
