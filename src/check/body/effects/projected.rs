//! An associated error is a distinct produced family. Only a closed call
//! can expand its actual descriptor sources and continuing receiver storage.
use super::super::{FunctionChecker, inputs::Operand};
use crate::{
    check::{call_header::CallHeader, traits::closed_shared_view_layout},
    ir::{
        Passing, Ty,
        borrowing::{Borrowing, Component, Exposure, Family},
        capabilities::{CallSite, Position},
        loans::Access,
        origins::Origin,
        parameters::{Parameter, TypeParameter, TypeRequirement},
        traits::{ProjectedOutput, ProjectedReceiver, WritableReceiver},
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
            if !carried
                && self.program.contains_borrow(&referent)
                && !self.projected_view_input(header, effect, shared, &referent)
            {
                return Err(Diagnostic::new(
                    span,
                    "T010",
                    "a projected writer call needs a loan-free shared value or independent byte/text views",
                ));
            }
        }
        if self
            .exposed_receiver(WritableReceiver::Projected(effect), &inputs, span)?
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
        let path = effect.output.error_path();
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

    // This aperture uses only the declared independent receiver and writer
    // ports. Closed shared byte/text descriptors can send a fresh request,
    // but grant no writable reachability; they are not sources for W.Error
    // or for replacement of the original writer's contents.
    fn projected_view_input(
        &self,
        header: &CallHeader<'_>,
        effect: ProjectedReceiver,
        shared: TypeParameter,
        referent: &Ty,
    ) -> bool {
        let signature = header.signature;
        if header.declaration.is_none()
            || effect.parameter != 1
            || signature.params.len() != 2
            || match signature.implementation {
                Some(id) => {
                    self.program.implementations[id].parameters.types.len() != 1
                        || shared.index != 0
                }
                None => !matches!(&signature.params[0].ty,
                    Ty::Reference { access: Access::Shared, referent, .. }
                    if **referent == Ty::Parameter(shared)),
            }
            || signature.parameters.origins.len() != 2
            || signature.bounds.iter().next().is_some()
            || signature
                .parameters
                .order
                .iter()
                .any(|parameter| matches!(parameter, Parameter::Origin(_)))
            || referent.has_parameters()
        {
            return false;
        }
        let input_origin = signature.params[0]
            .ty
            .borrow()
            .expect("projected shared reference")
            .0;
        let writer_origin = signature.params[1]
            .ty
            .borrow()
            .expect("projected exclusive reference")
            .0;
        let writer = Ty::Parameter(effect.subject);
        if input_origin == writer_origin
            || signature.type_requirements.iter().any(|r| {
                matches!(r, TypeRequirement::Outlives { ty, origin } if *origin !=
                if *ty == writer { writer_origin } else { input_origin })
            })
        {
            return false;
        }
        closed_shared_view_layout(self.program, referent, |_| true)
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
        let result = self.inference.ty(&wrapper.ty(&wrapper.signature.result));
        if !super::finite_shared_layout(self.program, &result) {
            return Err(unsupported());
        }
        let (method, types, mut origins) = projection
            .method
            .select(
                self.program,
                &subject,
                &self.program.signatures[self.function].type_requirements,
            )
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
        let (Ty::ByteView(request) | Ty::TextView(request)) = request.ty else {
            return Err(unsupported());
        };
        let Origin::Parameter {
            index: request_index,
            ..
        } = request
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
        let error = self
            .inference
            .ty(&wrapper.ty(&Ty::Parameter(projection.error)));
        let method_result = self.inference.ty(&method.ty(&signature.result));
        if !ProjectedOutput::method(&method_result)
            .is_some_and(|(shape, payload)| shape == projection.method_output && *payload == error)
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
        let mut graph = self.function_effects_inputs(&method, &inputs, site, None, vec![])?;
        if projection.output == projection.method_output {
            return Ok(graph);
        }
        let method_path = projection.method_output.error_path();
        let error = graph.subtree(&method_path);
        if let ProjectedOutput::Record(field) = projection.output {
            // The plain Write envelope keeps the outer Result shape.
            let mut record = Borrowing::default();
            record.embed(Component::Field(field), &error);
            graph.replace(&method_path, &record);
            return Ok(graph);
        }
        // Carry the actual error graph with its positions. Do not inherit the
        // method's surrounding tags: e.g. zero-success can construct a
        // wrapper refusal with no sink error at all.
        let mut result = error;
        for component in projection.output.error_path().into_iter().rev() {
            let mut parent = Borrowing::default();
            parent.embed(component, &result);
            result = parent;
        }
        Ok(result)
    }
}
