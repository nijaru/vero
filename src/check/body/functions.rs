use super::FunctionChecker;
use crate::ast;
use crate::check::call_header::CallHeader;
use crate::ir::{
    Call, Expr, ExprKind, Passing, Ty,
    loans::{Access, Site, Target},
    origins::Origin,
};
use crate::source::{Diagnostic, Result, Span};

impl FunctionChecker<'_> {
    pub(super) fn function_call(
        &mut self,
        id: usize,
        origins: Vec<Origin>,
        prefix: Option<Ty>,
        mut receiver: Option<(Expr, Span)>,
        args: &[ast::Expr],
        span: Span,
    ) -> Result<Expr> {
        let mut header = CallHeader::new(self.program, id, origins);
        let signature = header.signature;
        for (longer, shorter) in header.requirements() {
            self.inference.require(longer, shorter);
        }
        if let Some(prefix) = prefix {
            let target = header.ty(&self
                .program
                .implementation_target(id)
                .expect("associated implementation"));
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
            let contextual = header.ty(&parameter.ty);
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
                && !self.inference.numeric_compatible(&value.ty, &contextual)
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
                        header.origin(input.ty.borrow().expect("incoming descriptor").0),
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
        for origin in &mut header.origins {
            *origin = self.inference.resolve(*origin);
        }
        let values = signature
            .params
            .iter()
            .zip(values)
            .map(|(parameter, value)| self.coerce(value, &header.ty(&parameter.ty)))
            .collect::<crate::source::Result<Vec<_>>>()?;
        let output_ty = header.ty(&signature.result);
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
                *actual = header.origins;
            }
            return Ok(invocation);
        }
        let operands = values
            .iter()
            .map(super::inputs::Operand::from)
            .collect::<Vec<_>>();
        let result = self.function_effects(
            &header,
            &operands,
            &crate::ir::capabilities::CallSite::Source(span),
        )?;
        self.active_arguments.truncate(base);
        let mut invocation = self.invocation(Call::Function(id), values, passes, output_ty, span);
        if let ExprKind::Call {
            origins: actual, ..
        } = &mut invocation.kind
        {
            *actual = header.origins;
        }
        invocation.borrowing = result;
        Ok(invocation)
    }

    pub(super) fn function_effects(
        &mut self,
        header: &CallHeader<'_>,
        values: &[super::inputs::Operand<'_>],
        site: &crate::ir::capabilities::CallSite,
    ) -> Result<crate::ir::borrowing::Borrowing> {
        // Select one implicit mutable argument's address for the entire call.
        // Preparation and reservations have already covered every alternative.
        // Independent argument choices need their own value correlation.
        let mut selected = None;
        for (index, (parameter, value)) in header.signature.params.iter().zip(values).enumerate() {
            if parameter.passing == Passing::Exclusive
                && let Some(place) = value.place
                && let Some(choices) = self.address_choices(place)
            {
                if selected.is_some() {
                    return self.function_effects_once(header, values, site);
                }
                selected = Some((index, choices));
            }
        }
        let Some((index, choices)) = selected else {
            return self.function_effects_once(header, values, site);
        };
        self.selected_address_effects(choices, site.span(), |checker, place| {
            // The original acquisition merged candidate owners. Reload only
            // this world's current contents, preserving ancestor DATA checks.
            // Frozen argument reservations remain unchanged.
            let mut operands = values.to_vec();
            let borrowing = checker.contents(place, operands[index].ty, operands[index].span);
            operands[index].borrowing = &borrowing;
            operands[index].place = Some(place);
            checker.function_effects_once(header, &operands, site)
        })
    }

    fn function_effects_once(
        &mut self,
        header: &CallHeader<'_>,
        values: &[super::inputs::Operand<'_>],
        site: &crate::ir::capabilities::CallSite,
    ) -> Result<crate::ir::borrowing::Borrowing> {
        let span = site.span();
        let id = header.function;
        let signature = header.signature;
        assert_eq!(
            values.len(),
            signature.params.len(),
            "checked call arguments"
        );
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
                    origin: header.origin(leaf.borrow().expect("caller-slot descriptor").0),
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
                    origin: header.origin(leaf.borrow().expect("referent descriptor").0),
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
                header.origin(leaf.borrow().expect("result descriptor").0),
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
            let written_data = store.candidates.data(constant).called(
                &Proof::fact(Fact::Data(id, Port::Slot(store.source.clone()))),
                &Proof::fact(Fact::DataWhenPresent(id, Port::Slot(store.source.clone()))),
                &store.candidates.when_present(),
            );
            let candidate_derivation = store.candidates.derived();
            let genuine_constant = constant && store.candidates.supply.is_none();
            let target = store
                .candidates
                .roots
                .is_empty()
                .then_some(if genuine_constant {
                    Target::Static
                } else {
                    Target::Lifetime(store.origin)
                });
            let port = Port::Slot(store.source.clone());
            let root = self.loans.issue_output(
                Site::Stored(site.clone(), store.source.clone()),
                store.access,
                target,
                store.candidates.roots,
                (id, port.clone()),
            );
            let targets = self.physical(&store.destination);
            let weak = targets.len() != 1
                || targets.iter().any(|target| {
                    target
                        .fields
                        .contains(&crate::ir::borrowing::Component::Element)
                });
            let exact = targets.len() == 1
                && targets.iter().all(|target| {
                    target
                        .fields
                        .iter()
                        .chain(&store.path)
                        .all(|part| !matches!(part, crate::ir::borrowing::Component::Element))
                });
            for target in targets {
                let mut prefix = target.fields.clone();
                prefix.extend_from_slice(&store.path);
                let position = Self::storage_position(&target.root, prefix);
                let port = exact.then_some(port.clone());
                let inactive = self.position_inactive(&position);
                let mut sources = store.candidates.positions.clone();
                let mut places = store.candidates.places.clone();
                let mut supply = written_data.clone();
                if weak {
                    let previous = if inactive {
                        super::capabilities::Supply::absent()
                    } else {
                        self.capabilities
                            .values
                            .get(&position)
                            .map_or_else(super::capabilities::Supply::lifetime, |value| {
                                value.supply.clone()
                            })
                    };
                    supply = super::capabilities::Supply::alternatives([&supply, &previous]);
                }
                if !inactive && self.capabilities.values.contains_key(&position) {
                    sources.insert(position.clone());
                    places.extend(self.capabilities.value(&position).places.iter().cloned());
                }
                let mut derived = port
                    .as_ref()
                    .map_or_else(Proof::no, |port| {
                        Proof::fact(Fact::Derived(id, port.clone()))
                    })
                    .and(&candidate_derivation);
                if !inactive && let Some(previous) = self.capabilities.values.get(&position) {
                    derived = derived.and(&previous.derived);
                }
                outgoing.push(Outgoing {
                    position: position.clone(),
                    port,
                    value: Value {
                        supply,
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
            let supply = candidates.data(constant).called(
                &Proof::fact(Fact::Data(id, Port::Result(path.clone()))),
                &Proof::fact(Fact::DataWhenPresent(id, Port::Result(path.clone()))),
                &candidates.when_present(),
            );
            let candidate_derivation = candidates.derived();
            let genuine_constant = constant && candidates.supply.is_none();
            let root = self.loans.issue_output(
                Site::Output(site.clone(), index),
                access,
                candidates.roots.is_empty().then_some(if genuine_constant {
                    Target::Static
                } else {
                    Target::Lifetime(origin)
                }),
                candidates.roots,
                (id, port.clone()),
            );
            let position = Position::Expression(span, path.clone());
            let derived = Proof::fact(Fact::Derived(id, port.clone())).and(&candidate_derivation);
            outgoing.push(Outgoing {
                position: position.clone(),
                port: Some(port),
                value: Value {
                    supply,
                    access,
                    places: candidates.places,
                    derived,
                },
                sources: candidates.positions,
            });
            result.insert(path.clone(), [root]);
            result.locate(&path, [position]);
        }
        // A mutable interface may replace any reachable owned sum, including
        // borrow-free nodes with no descriptor-slot write. Keep before-call
        // candidates frozen, then invalidate the entire destination shape.
        for (parameter, value) in signature.params.iter().zip(values) {
            if parameter.passing == Passing::Exclusive
                && let Some(place) = value.place
            {
                self.unknown_presence(place, value.ty);
            }
        }
        for input in &inputs {
            if input.passing != Passing::Shared
                && let Ty::Reference {
                    access: Access::Exclusive,
                    referent,
                    ..
                } = &input.ty
                && !input.roots.is_empty()
            {
                let place = crate::ir::Place {
                    root: crate::ir::PlaceRoot::Through {
                        loans: input.roots.clone(),
                        positions: input.positions.iter().cloned().collect(),
                        access: Access::Exclusive,
                        holder: None,
                    },
                    fields: vec![],
                };
                self.unknown_presence(&place, referent);
            }
        }
        self.capabilities.invoke(id, outgoing);
        for (target, path, borrowing, weak) in writes {
            self.store_contents(&target, &path, &borrowing, weak, span)?;
        }
        Ok(result)
    }
}
