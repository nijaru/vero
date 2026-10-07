use super::FunctionChecker;
use crate::ast;
use crate::ir::{
    Call, Expr, ExprKind, Passing, Ty,
    loans::{Access, Site, Target},
    origins::{Origin, Owner},
};
use crate::source::{Diagnostic, Result, Span};

impl FunctionChecker<'_> {
    pub(super) fn function_call(
        &mut self,
        id: usize,
        args: &[ast::Expr],
        span: Span,
    ) -> Result<Expr> {
        let signature = self.program.signatures[id].clone();
        if signature.params.len() != args.len() {
            return Err(Diagnostic::new(
                span,
                "T001",
                format!(
                    "{} expects {} argument(s), found {}",
                    signature.name,
                    signature.params.len(),
                    args.len()
                ),
            ));
        }
        let origins = (0..signature.origins.len())
            .map(|index| {
                let parameter = Origin::Parameter {
                    owner: Owner::Function(id),
                    index,
                };
                if signature.bounds.outlives(parameter, Origin::Static) {
                    Origin::Static
                } else {
                    Origin::inferred(self.function, span, index)
                }
            })
            .collect::<Vec<_>>();
        let incoming = |origin| match origin {
            Origin::Parameter {
                owner: Owner::Function(function),
                index,
            } if function == id => origins[index],
            other => other,
        };
        for (longer, shorter) in signature.bounds.iter() {
            self.inference.require(incoming(longer), incoming(shorter));
        }
        let base = self.active_arguments.len();
        let mut values = Vec::new();
        let mut passes = Vec::new();
        for (parameter_id, (syntax, parameter)) in args.iter().zip(&signature.params).enumerate() {
            let contextual = parameter.ty.substitute(&incoming);
            let value = self.expr(
                syntax,
                if parameter.ty.borrow().is_some() {
                    None
                } else {
                    Some(&contextual)
                },
            )?;
            self.expect(&value, &contextual)?;
            self.retain_origin_evidence(&value.ty, &value.borrowing, false);
            if !self.inference.applications(
                &value.ty,
                &contextual,
                false,
                &self.program.signatures[self.function].bounds,
            ) {
                return Err(Diagnostic::new(
                    value.span,
                    "B003",
                    "borrow-containing applications require invariant origins",
                ));
            }
            if parameter.passing == Passing::Exclusive
                && let (Some((supplied, _)), Some((required, _))) =
                    (value.ty.borrow(), contextual.borrow())
            {
                // A writable standalone descriptor slot constrains this call,
                // not all future replacements of a local inferred descriptor.
                let supplied = self.inference.resolve(supplied);
                if !matches!(supplied, Origin::Inferred { .. })
                    && !self.inference.equate(
                        required,
                        supplied,
                        &self.program.signatures[self.function].bounds,
                    )
                {
                    return Err(Diagnostic::new(
                        value.span,
                        "B003",
                        "borrow-containing applications require invariant origins",
                    ));
                }
            }
            // Keep evidence for the call's variables even for ordinary root
            // descriptors, whose local slots may independently shorten later.
            for input in self.input_descriptors(
                parameter_id,
                parameter.passing,
                &parameter.ty,
                &value.borrowing,
            ) {
                self.inference.supply(
                    incoming(input.ty.borrow().expect("incoming descriptor").0),
                    input.roots,
                );
            }
            self.validate_inference(value.span)?;
            let value = self.argument(value, parameter.passing)?;
            values.push(value);
            passes.push(parameter.passing);
        }
        let origins = origins
            .into_iter()
            .map(|origin| self.inference.resolve(origin))
            .collect::<Vec<_>>();
        let substitute = |origin| match origin {
            Origin::Parameter {
                owner: Owner::Function(function),
                index,
            } if function == id => origins[index],
            other => other,
        };
        let values = signature
            .params
            .iter()
            .zip(values)
            .map(|(parameter, value)| self.coerce(value, &parameter.ty.substitute(&substitute)))
            .collect::<crate::source::Result<Vec<_>>>()?;
        let mut inputs = vec![];
        for (parameter_id, (parameter, value)) in signature.params.iter().zip(&values).enumerate() {
            inputs.extend(self.input_descriptors(
                parameter_id,
                parameter.passing,
                &parameter.ty,
                &value.borrowing,
            ));
        }
        let mut stored = vec![];
        for (parameter_id, (parameter, value)) in signature.params.iter().zip(&values).enumerate() {
            if parameter.passing == Passing::Exclusive
                && let Some(destination) = &value.place
            {
                for (index, (path, leaf)) in self
                    .program
                    .borrow_components(&parameter.ty)
                    .into_iter()
                    .enumerate()
                {
                    let (_, access) = leaf.borrow().expect("borrow component");
                    // Exclusive descriptor slots remain immutable at this boundary.
                    if access == Access::Shared {
                        stored.push((
                            destination.clone(),
                            parameter_id,
                            index,
                            path,
                            self.candidate_parents(
                                &inputs,
                                &signature.bounds,
                                &leaf,
                                span,
                                stored.len(),
                                None,
                            ),
                        ));
                    }
                }
            }
        }
        for input in &inputs {
            let Ty::Reference {
                access: Access::Exclusive,
                referent,
                ..
            } = &input.ty
            else {
                continue;
            };
            if input.passing == Passing::Shared || input.roots.is_empty() {
                continue;
            }
            let destination = crate::ir::Place {
                root: crate::ir::PlaceRoot::Through {
                    loans: input.roots.clone(),
                    access: Access::Exclusive,
                    holder: None,
                },
                fields: vec![],
            };
            let offset = self
                .program
                .borrow_components(&signature.params[input.source.parameter].ty)
                .len();
            for (index, (path, leaf)) in self
                .program
                .borrow_components(referent)
                .into_iter()
                .enumerate()
            {
                let parents = self.candidate_parents(
                    &inputs,
                    &signature.bounds,
                    &leaf,
                    span,
                    stored.len(),
                    Some(&input.source),
                );
                stored.push((
                    destination.clone(),
                    input.source.parameter,
                    offset + index,
                    path,
                    parents,
                ));
            }
        }
        let mut output = vec![];
        for (path, leaf) in self.program.borrow_components(&signature.result) {
            let (_, access) = leaf.borrow().expect("borrow component");
            let parents = self.candidate_parents(
                &inputs,
                &signature.bounds,
                &leaf,
                span,
                stored.len() + output.len(),
                None,
            );
            output.push((path, access, parents));
        }
        let returning = values.iter().all(|value| value.ty != Ty::Never);
        if returning
            && stored.iter().any(|(_, _, _, _, parents)| {
                self.loans
                    .temporary(self.retained_loans(parents.iter().copied()))
            })
        {
            return Err(Diagnostic::new(
                span,
                "B003",
                "writable storage cannot retain a temporary owner; bind the owner first",
            ));
        }
        if returning {
            for (destination, _, _, _, parents) in &stored {
                self.check_storage_retention(destination, parents.iter().copied(), span)?;
            }
        }
        let stored = stored
            .into_iter()
            .map(|(destination, parameter, index, path, parents)| {
                let target = parents.is_empty().then_some(Target::Static);
                let root = self.loans.issue(
                    Site::Stored(span, parameter, index),
                    Access::Shared,
                    target,
                    parents,
                );
                (destination, path, root)
            })
            .collect::<Vec<_>>();
        let borrowed_inputs = signature
            .params
            .iter()
            .zip(&values)
            .filter(|(parameter, _)| {
                parameter.passing == Passing::Exclusive
                    && parameter
                        .ty
                        .borrow()
                        .is_some_and(|(_, access)| access == Access::Exclusive)
            })
            .flat_map(|(_, value)| value.borrowing.roots().iter().copied())
            .collect::<Vec<_>>();
        let output = output
            .into_iter()
            .enumerate()
            .map(|(index, (path, access, parents))| {
                let target = parents.is_empty().then_some(Target::Static);
                let root = self.loans.issue_output(
                    Site::Output(span, index),
                    access,
                    target,
                    parents,
                    (id, crate::ir::capabilities::Port::Result(path.clone())),
                    borrowed_inputs.iter().copied(),
                );
                (path, root)
            })
            .collect::<Vec<_>>();
        if returning {
            for (destination, path, root) in stored {
                let mut borrowing = crate::ir::borrowing::Borrowing::default();
                borrowing.insert(vec![], [root]);
                self.store_contents(&destination, &path, &borrowing, true, span)?;
            }
        }
        self.active_arguments.truncate(base);
        let mut invocation = self.invocation(
            Call::Function(id),
            values,
            passes,
            signature.result.substitute(&substitute),
            span,
        );
        if let ExprKind::Call {
            origins: actual, ..
        } = &mut invocation.kind
        {
            *actual = origins;
        }
        if invocation.ty != Ty::Never {
            for (path, root) in output {
                invocation.borrowing.insert(path, [root]);
            }
        }
        Ok(invocation)
    }
}
