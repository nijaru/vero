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
        explicit: Option<&[ast::TypeArg]>,
        prefix: Option<Ty>,
        mut receiver: Option<(Expr, Span)>,
        args: &[ast::Expr],
        span: Span,
    ) -> Result<Expr> {
        let signature = self.program.signatures[id].clone();
        let supplied = args.len() + usize::from(receiver.is_some());
        if signature.params.len() != supplied {
            return Err(Diagnostic::new(
                span,
                "T001",
                format!(
                    "{} expects {} argument(s), found {}",
                    signature.name,
                    signature.params.len() - usize::from(receiver.is_some()),
                    args.len()
                ),
            ));
        }
        if explicit.is_some_and(|arguments| arguments.len() != signature.origins.len()) {
            return Err(Diagnostic::new(
                span,
                "T001",
                "wrong number of function origin arguments",
            ));
        }
        let inferred = |index| {
            let parameter = Origin::Parameter {
                owner: Owner::Function(id),
                index,
            };
            if signature.bounds.outlives(parameter, Origin::Static) {
                Origin::Static
            } else {
                Origin::inferred(self.function, span, index)
            }
        };
        let origins = if let Some(arguments) = explicit {
            let scope = crate::check::types::Origins::body(
                self.function,
                &self.program.signatures[self.function].origins,
            );
            arguments
                .iter()
                .enumerate()
                .map(|(index, argument)| {
                    let argument = argument.origin()?;
                    if argument.name == "_" {
                        Ok(inferred(index))
                    } else {
                        scope.named(argument)
                    }
                })
                .collect::<Result<Vec<_>>>()?
        } else {
            (0..signature.origins.len()).map(inferred).collect()
        };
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
        if let Some(prefix) = prefix {
            let target = self
                .program
                .implementation_target(id)
                .expect("associated implementation")
                .substitute(&incoming);
            if !self.inference.applications(
                &prefix,
                &target,
                true,
                &self.program.signatures[self.function].bounds,
            ) {
                return Err(Diagnostic::new(
                    span,
                    "B003",
                    "type prefix does not match the implementation origins",
                ));
            }
            self.validate_inference(span)?;
        }
        let base = self.active_arguments.len();
        let mut values = Vec::new();
        let mut passes = Vec::new();
        let mut stopped = false;
        let mut isolated = None;
        let mut syntax_args = args.iter();
        for (parameter_id, parameter) in signature.params.iter().enumerate() {
            if stopped && isolated.is_none() {
                isolated = Some((self.hypothetical(), values.len()));
            }
            let contextual = parameter.ty.substitute(&incoming);
            let value = if let Some((value, receiver_span)) = receiver.take() {
                self.adjust_receiver(value, &contextual, parameter.passing, receiver_span)?
            } else {
                self.expr(
                    syntax_args.next().expect("checked call arity"),
                    if parameter.ty.borrow().is_some() {
                        None
                    } else {
                        Some(&contextual)
                    },
                )?
            };
            if self.program.inhabited(&value.ty)
                && !self.inference.numeric_equations(&value.ty, &contextual)
            {
                return Err(self.mismatch(value.span, &self.inference.ty(&value.ty), &contextual));
            }
            self.expect(&value, &contextual)?;
            if self.program.inhabited(&value.ty) {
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
                    (&value).into(),
                ) {
                    self.inference.supply(
                        incoming(input.ty.borrow().expect("incoming descriptor").0),
                        input.roots,
                    );
                }
            }
            self.validate_inference(value.span)?;
            let value = self.argument(value, parameter.passing)?;
            stopped |= !self.program.inhabited(&value.ty);
            values.push(value);
            passes.push(parameter.passing);
        }
        if let Some((scope, start)) = isolated {
            self.finish_hypothetical_operands(scope, &mut values[start..], span)?;
        }
        if stopped {
            self.active_arguments.truncate(base);
            return Ok(self.invocation(Call::Function(id), values, passes, Ty::Never, span));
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
        let output_ty = signature.result.substitute(&substitute);
        if !values.iter().all(|value| self.program.inhabited(&value.ty))
            || !self.program.inhabited(&output_ty)
        {
            self.active_arguments.truncate(base);
            let mut invocation =
                self.invocation(Call::Function(id), values, passes, output_ty, span);
            if let ExprKind::Call {
                origins: actual, ..
            } = &mut invocation.kind
            {
                *actual = origins;
            }
            return Ok(invocation);
        }
        let operands = values
            .iter()
            .map(super::inputs::Operand::from)
            .collect::<Vec<_>>();
        let result = self.function_effects(
            id,
            &origins,
            &operands,
            &crate::ir::capabilities::CallSite::Source(span),
        )?;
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
        invocation.borrowing = result;
        Ok(invocation)
    }

    pub(super) fn function_effects(
        &mut self,
        id: usize,
        origins: &[Origin],
        values: &[super::inputs::Operand<'_>],
        site: &crate::ir::capabilities::CallSite,
    ) -> Result<crate::ir::borrowing::Borrowing> {
        let span = site.span();
        let signature = self.program.signatures[id].clone();
        assert_eq!(
            values.len(),
            signature.params.len(),
            "checked call arguments"
        );
        assert_eq!(
            origins.len(),
            signature.origins.len(),
            "instantiated call origins"
        );
        let substitute = |origin| match origin {
            Origin::Parameter {
                owner: Owner::Function(function),
                index,
            } if function == id => origins[index],
            other => other,
        };
        let mut inputs = vec![];
        for (parameter_id, (parameter, value)) in signature.params.iter().zip(values).enumerate() {
            inputs.extend(self.input_descriptors(
                parameter_id,
                parameter.passing,
                &parameter.ty,
                *value,
            ));
        }

        use super::capabilities::{Outgoing, Value};
        use crate::check::authority::proof::{Fact, Proof};
        use crate::ir::capabilities::{Port, Position};
        struct Store {
            destination: crate::ir::Place,
            source: crate::ir::incoming::Incoming,
            path: Vec<crate::ir::borrowing::Component>,
            access: Access,
            origin: Origin,
            candidates: super::inputs::Candidates,
        }
        let mut stored = vec![];
        for (parameter_id, (parameter, value)) in signature.params.iter().zip(values).enumerate() {
            if parameter.passing != Passing::Exclusive {
                continue;
            }
            let Some(destination) = value.place else {
                continue;
            };
            for (path, leaf) in self.program.borrow_components(&parameter.ty) {
                let access = leaf.borrow().expect("caller-slot descriptor").1;
                let candidates = self.candidate_parents(
                    &inputs,
                    &signature.bounds,
                    &leaf,
                    site,
                    stored.len(),
                    None,
                );
                stored.push(Store {
                    destination: destination.clone(),
                    source: crate::ir::incoming::Incoming::new(parameter_id, path.clone()),
                    path,
                    access,
                    origin: substitute(leaf.borrow().expect("caller-slot descriptor").0),
                    candidates,
                });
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
                    positions: input.positions.iter().cloned().collect(),
                    access: Access::Exclusive,
                    holder: None,
                },
                fields: vec![],
            };
            for (path, leaf) in self.program.borrow_components(referent) {
                let candidates = self.candidate_parents(
                    &inputs,
                    &signature.bounds,
                    &leaf,
                    site,
                    stored.len(),
                    Some(&input.source),
                );
                stored.push(Store {
                    destination: destination.clone(),
                    source: input.source.contents(&path),
                    path,
                    access: leaf.borrow().expect("referent descriptor").1,
                    origin: substitute(leaf.borrow().expect("referent descriptor").0),
                    candidates,
                });
            }
        }
        let mut output = vec![];
        for (path, leaf) in self.program.borrow_components(&signature.result) {
            let candidates = self.candidate_parents(
                &inputs,
                &signature.bounds,
                &leaf,
                site,
                stored.len() + output.len(),
                None,
            );
            output.push((
                path,
                leaf.borrow().expect("result descriptor").1,
                substitute(leaf.borrow().expect("result descriptor").0),
                candidates,
            ));
        }
        if stored.iter().any(|store| {
            self.loans
                .temporary(self.retained_loans(store.candidates.roots.iter().copied()))
        }) {
            return Err(Diagnostic::new(
                span,
                "B003",
                "writable storage cannot retain a temporary owner; bind the owner first",
            ));
        }
        for store in &stored {
            self.check_storage_retention(
                &store.destination,
                store.candidates.roots.iter().copied(),
                span,
            )?;
        }

        // All before-call candidates and relationships are computed before any
        // current slot changes. Fresh sibling permissions never attach to an
        // older value merely because its issuance site is reused.
        let mut outgoing = vec![];
        let mut writes = vec![];
        for store in stored {
            let constant = store.access == Access::Shared && store.origin == Origin::Static;
            let target = store.candidates.roots.is_empty().then_some(if constant {
                Target::Static
            } else {
                Target::Lifetime(store.origin)
            });
            let port = Port::Slot(store.source.clone());
            let root = self.loans.issue_output(
                Site::Stored(site.clone(), store.source),
                store.access,
                target,
                store.candidates.roots,
                (id, port.clone()),
            );
            let targets = self.physical(&store.destination);
            let exact = targets.len() == 1
                && targets.iter().all(|target| {
                    target.fields.iter().chain(&store.path).all(|part| {
                        !matches!(
                            part,
                            crate::ir::borrowing::Component::Element
                                | crate::ir::borrowing::Component::Variant(_)
                        )
                    })
                });
            for target in targets {
                let mut prefix = target.fields.clone();
                prefix.extend_from_slice(&store.path);
                let position = Self::storage_position(&target.root, prefix);
                let port = exact.then_some(port.clone());
                let mut sources = store.candidates.positions.clone();
                let mut places = store.candidates.places.clone();
                if self.capabilities.values.contains_key(&position) {
                    sources.insert(position.clone());
                    places.extend(self.capabilities.value(&position).places.iter().cloned());
                }
                let mut derived = port.as_ref().map_or_else(Proof::no, |port| {
                    Proof::fact(Fact::Derived(id, port.clone()))
                });
                for source in sources
                    .iter()
                    .filter(|source| self.capabilities.value(source).supplied)
                {
                    derived = derived.and(&self.capabilities.value(source).derived);
                }
                outgoing.push(Outgoing {
                    position: position.clone(),
                    port,
                    value: Value {
                        supplied: (constant && store.candidates.positions.is_empty())
                            || sources
                                .iter()
                                .any(|source| self.capabilities.value(source).supplied),
                        access: store.access,
                        places,
                        derived,
                    },
                    sources,
                });
                let mut borrowing = crate::ir::borrowing::Borrowing::default();
                borrowing.insert(vec![], [root]);
                borrowing.locate(&[], [position]);
                writes.push((
                    target,
                    store.path.clone(),
                    borrowing,
                    store.access == Access::Shared,
                ));
            }
        }
        let mut result = crate::ir::borrowing::Borrowing::default();
        for (index, (path, access, origin, candidates)) in output.into_iter().enumerate() {
            let port = Port::Result(path.clone());
            let constant = access == Access::Shared && origin == Origin::Static;
            let root = self.loans.issue_output(
                Site::Output(site.clone(), index),
                access,
                candidates.roots.is_empty().then_some(if constant {
                    Target::Static
                } else {
                    Target::Lifetime(origin)
                }),
                candidates.roots,
                (id, port.clone()),
            );
            let position = Position::Expression(span, path.clone());
            let mut derived = Proof::fact(Fact::Derived(id, port.clone()));
            for source in candidates
                .positions
                .iter()
                .filter(|source| self.capabilities.value(source).supplied)
            {
                derived = derived.and(&self.capabilities.value(source).derived);
            }
            outgoing.push(Outgoing {
                position: position.clone(),
                port: Some(port),
                value: Value {
                    supplied: (constant && candidates.positions.is_empty())
                        || candidates
                            .positions
                            .iter()
                            .any(|source| self.capabilities.value(source).supplied),
                    access,
                    places: candidates.places,
                    derived,
                },
                sources: candidates.positions,
            });
            result.insert(path.clone(), [root]);
            result.locate(&path, [position]);
        }
        self.capabilities.invoke(id, outgoing);
        for (target, path, borrowing, weak) in writes {
            self.store_contents(&target, &path, &borrowing, weak, span)?;
        }
        Ok(result)
    }
}
