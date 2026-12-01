//! An associated error is a distinct produced family. Only a closed call
//! can expand its actual descriptor sources and continuing receiver storage.
use super::super::{FunctionChecker, inputs::Operand};
use crate::{
    check::call_header::CallHeader,
    ir::{
        Passing, Tag, Ty,
        borrowing::{Borrowing, Exposure, Family},
        capabilities::{CallSite, Position},
        loans::Access,
        origins::Origin,
        traits::{ProjectedReceiver, WritableReceiver},
    },
    source::{Diagnostic, Result},
};

impl FunctionChecker<'_> {
    pub(super) fn projected_effects(
        &mut self,
        header: &CallHeader<'_>,
        effect: ProjectedReceiver,
        receiver: Operand<'_>,
        site: &CallSite,
    ) -> Result<Borrowing> {
        let span = site.span();
        let parameter = effect.parameter;
        let inputs = self.input_descriptors(
            parameter,
            Passing::Take,
            &header.signature.params[parameter].ty,
            receiver,
        );
        if let Some(shared) = effect.independent_shared {
            let value = self.inference.ty(&header.ty(&Ty::Parameter(shared)));
            let carried = self.program.traits.writable_receivers.get(&self.function).is_some_and(|effect| {
                matches!(effect, WritableReceiver::Projected(outer)
                    if outer.independent_shared.is_some_and(|parameter| value == Ty::Parameter(parameter)))
            });
            let shared_input = self
                .inference
                .ty(&header.ty(&header.signature.params[0].ty));
            let Ty::Reference { referent, .. } = shared_input else {
                unreachable!("projected formatter's shared input");
            };
            if !carried && self.program.contains_borrow(&referent) {
                return Err(Diagnostic::new(
                    span,
                    "T010",
                    "a projected writer call needs a loan-free shared value",
                ));
            }
        }
        if self
            .exposed_receiver(effect.subject, &inputs, span)?
            .is_some()
        {
            return self.closed_projected_effects(header, effect, receiver, site);
        }
        let applied_subject = self
            .inference
            .ty(&header.ty(&Ty::Parameter(effect.subject)));
        let applied_error = self.inference.ty(&header.ty(&Ty::Parameter(effect.error)));
        let Some(WritableReceiver::Projected(outer)) =
            self.program.traits.writable_receivers.get(&self.function)
        else {
            return Err(Diagnostic::new(
                span,
                "T010",
                "an opaque bound result needs a matching associated error interface",
            ));
        };
        if applied_subject != Ty::Parameter(outer.subject)
            || applied_error != Ty::Parameter(outer.error)
            || effect.method.trait_id != outer.method.trait_id
            || effect.method.requirement != outer.method.requirement
        {
            return Err(Diagnostic::new(
                span,
                "T010",
                "a projected error must belong to the original receiver's trait",
            ));
        }

        let mut result = Borrowing::default();
        let path = vec![Tag::Err.component()];
        result.insert_family(
            path.clone(),
            Family {
                parameter: outer.error,
                alternatives: Default::default(),
                policy_result: false,
                bound_results: [outer.method].into(),
                indexed_error: false,
                exposure: Exposure::Full,
                positions: [Position::Expression(span, path)].into(),
            },
        );
        Ok(result)
    }

    fn closed_projected_effects(
        &mut self,
        wrapper: &CallHeader<'_>,
        projection: ProjectedReceiver,
        receiver: Operand<'_>,
        site: &CallSite,
    ) -> Result<Borrowing> {
        let unsupported = || {
            Diagnostic::new(
                site.span(),
                "T010",
                "projected bound errors require a finite shared descriptor interface",
            )
        };
        let subject = self
            .inference
            .ty(&wrapper.ty(&Ty::Parameter(projection.subject)));
        let expected = self.inference.ty(&wrapper.ty(&wrapper.signature.result));
        if !super::finite_shared_layout(self.program, &expected) {
            return Err(unsupported());
        }
        let (method, types, mut origins) = projection
            .method
            .select(self.program, &subject)
            .ok_or_else(unsupported)?;
        let signature = &self.program.signatures[method];
        let [self_param, request] = signature.params.as_slice() else {
            return Err(unsupported());
        };
        let Some((self_origin @ Origin::Parameter { index, .. }, Access::Exclusive)) =
            self_param.ty.borrow()
        else {
            return Err(unsupported());
        };
        let Ty::ByteView(
            request @ Origin::Parameter {
                index: request_index,
                ..
            },
        ) = request.ty
        else {
            return Err(unsupported());
        };
        if !types.is_empty()
            || signature.parameters.origins.len() != origins.len() + 2
            || index == request_index
            || index < origins.len()
            || request_index < origins.len()
            || signature.bounds.outlives(request, self_origin)
            || crate::check::types::embedded_origins(&self_param.ty)
                .into_iter()
                .chain(crate::check::types::embedded_origins(&signature.result))
                .any(|origin| signature.bounds.outlives(request, origin))
        {
            return Err(unsupported());
        }
        let receiver_origin = receiver.ty.borrow().expect("prepared receiver").0;
        origins.extend(
            (origins.len()..signature.parameters.origins.len()).map(|slot| {
                if slot == index {
                    receiver_origin
                } else {
                    request
                }
            }),
        );
        let method = CallHeader::new(self.program, method, types, origins);
        if self.inference.ty(&method.ty(&signature.result)) != expected
            || self.inference.ty(&method.ty(&signature.params[0].ty)) != *receiver.ty
        {
            return Err(unsupported());
        }
        method.check_contract_size([], site.span())?;
        // Only the original receiver supplies the published output. The
        // request's independent rigid origin gives no older result or slot
        // supplier, even when actual caller applications happen to coincide.
        // The finite shared graph closes over all compatible receiver sources
        // before updating stores. Each possible write uses that same envelope;
        // a sequence cannot add a non-static source from outside it.
        let inputs = self.input_descriptors(0, Passing::Take, &signature.params[0].ty, receiver);
        self.function_effects_inputs(&method, &inputs, site, None, vec![])
    }
}
