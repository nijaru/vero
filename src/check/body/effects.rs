#[cfg(test)]
mod families_tests;

mod disposition;
mod finite;
mod indexed_error;
mod projected;
mod reachable;
mod shapes;
mod transport;

use super::FunctionChecker;
use crate::{
    check::{call_header::CallHeader, families::OpaqueEffects},
    ir::{
        Passing, Place, PlaceRoot, Ty,
        borrowing::Borrowing,
        loans::{Access, Site, Target},
        origins::Origin,
    },
    source::{Diagnostic, Result},
};
use std::collections::BTreeSet;

// A checked whole-family image leaves ordinary descriptor ports to the common
// call logic. It must not transport or destroy those opaque owners a second time.
struct FamilyImage {
    result: Borrowing,
    slots: Vec<(Place, Ty, Borrowing)>,
    outgoing: Vec<super::capabilities::Outgoing>,
    images: Vec<(
        crate::ir::capabilities::Position,
        crate::ir::capabilities::Position,
    )>,
}

enum MapErrorPolicy<'a> {
    Indirect(&'a CallHeader<'a>),
    Deferred(&'a CallHeader<'a>),
    Construct(BTreeSet<crate::ir::Tag>),
}

fn wrap_cases(cases: &BTreeSet<crate::ir::Tag>, payload: &Borrowing) -> Borrowing {
    let mut result = Borrowing::default();
    // Only the outer tag varies. Keep the same complete payload graph in
    // each mutually exclusive case, including any nested tag coordinates.
    for case in cases {
        result.embed(case.component(), payload);
    }
    result
        .presence
        .select_from(&[], cases.iter().map(|case| case.number()).collect());
    result
}

struct FamilyTransport {
    graph: Borrowing,
    outgoing: Vec<super::capabilities::Outgoing>,
    images: Vec<(
        crate::ir::capabilities::Position,
        crate::ir::capabilities::Position,
    )>,
}

fn finite_shared_layout(program: &crate::ir::CheckedProgram, ty: &Ty) -> bool {
    use crate::ir::borrowing::{Component, Leaf};
    !ty.has_parameters()
        && program.borrow_leaves(ty).iter().all(|(path, leaf)| {
            !path.contains(&Component::Element)
                && matches!(leaf, Leaf::Descriptor(ty) if ty.borrow().is_some_and(|(_, access)| access == Access::Shared))
        })
}

impl FunctionChecker<'_> {
    fn exposed_receiver<'a>(
        &self,
        effect: crate::ir::traits::WritableReceiver,
        inputs: &'a [super::inputs::Input],
        span: crate::source::Span,
    ) -> Result<Option<&'a crate::ir::incoming::Incoming>> {
        use crate::ir::incoming::Incoming;
        let slot = Incoming::new(effect.parameter(), vec![]).contents(&[]);
        let input = inputs
            .iter()
            .find(|input| {
                input.source == slot
                    && input.writable
                    && input.ty == Ty::Parameter(effect.subject())
            })
            .expect("checked receiver interface has one opaque slot");
        let Some(storage) = &input.storage else {
            return Err(Diagnostic::new(
                span,
                "T010",
                "bound receiver requires exact caller storage",
            ));
        };
        let place = storage.descriptor();
        if let Ty::Parameter(actual) = input.actual {
            use crate::ir::traits::{ProjectedOutput, WritableReceiver};
            let outer = self.program.traits.writable_receivers.get(&self.function);
            let covered = outer.is_some_and(|port| {
                let original = Place {
                    root: PlaceRoot::Incoming(Incoming::new(port.parameter(), vec![])),
                    fields: vec![],
                };
                port.subject() == actual
                    && self.physical(&place) == BTreeSet::from([original])
                    && self.exact_address(&place)
            });
            if !covered {
                return Err(Diagnostic::new(
                    span,
                    "T010",
                    "a writable bound call needs the original opaque receiver slot",
                ));
            }
            if matches!(outer, Some(WritableReceiver::Projected(projected))
                if projected.method_output == ProjectedOutput::CountAndStatus)
                && matches!(effect, WritableReceiver::Direct { .. })
            {
                return Err(Diagnostic::new(
                    span,
                    "T010",
                    "a projected progress receiver only admits its selected writable requirement",
                ));
            }
            // The caller-facing transition owns the effects of the unknown
            // representation. No concrete loans can be installed on this
            // symbolic type, and the interface does not return the owner.
            return Ok(None);
        }
        if !self.exact_address(&place) || !finite_shared_layout(self.program, &input.actual) {
            return Err(Diagnostic::new(
                span,
                "T010",
                "a writable bound call needs a finite shared-descriptor receiver layout",
            ));
        }
        Ok(Some(&input.source))
    }

    pub(super) fn function_effects(
        &mut self,
        header: &CallHeader<'_>,
        values: &[super::inputs::Operand<'_>],
        site: &crate::ir::capabilities::CallSite,
        callable_operand: Option<&crate::ir::Expr>,
    ) -> Result<crate::ir::borrowing::Borrowing> {
        if header.declaration.is_none()
            && let Some(callee) = callable_operand
            && let Ty::FunctionPointer(contract) = self.inference.ty(&callee.ty)
            && crate::check::function_pointers::has_family_result(self.program, &contract)
            && let Some(cases) = self.exact_case_targets(callee, &contract)
        {
            // The source call acquired and activated its argument normally.
            // This target transfers that whole operand without running cleanup.
            let [payload] = values else {
                unreachable!("checked unary constructor call");
            };
            return Ok(wrap_cases(&cases, payload.borrowing));
        }
        // Preparation covers every alternative before choosing one invocation
        // address. Independent arguments need their own value correlation.
        let mut selected = None;
        for (index, (parameter, value)) in header.signature.params.iter().zip(values).enumerate() {
            let choice = if matches!(parameter.ty, Ty::Reference { .. })
                && matches!(
                    value.ty,
                    Ty::Reference {
                        access: Access::Exclusive,
                        ..
                    }
                ) {
                let referent = Place {
                    root: PlaceRoot::Through {
                        storage: vec![],
                        loans: value.borrowing.roots().to_vec(),
                        positions: value.borrowing.positions_at(&[]).cloned().collect(),
                        access: Access::Exclusive,
                        holder: None,
                    },
                    fields: vec![],
                };
                self.address_choices(&referent)
            } else {
                None
            };
            if let Some(choices) = choice {
                if selected.is_some() {
                    return self.function_effects_once(header, values, site, callable_operand);
                }
                selected = Some((index, choices));
            }
        }
        let Some((index, choices)) = selected else {
            return self.function_effects_once(header, values, site, callable_operand);
        };
        self.selected_address_effects(choices, site.span(), |checker, place| {
            let mut operands = values.to_vec();
            let PlaceRoot::Through {
                loans, positions, ..
            } = &place.root
            else {
                unreachable!("selected reference value")
            };
            let mut borrowing = Borrowing::default();
            borrowing.presence = operands[index].borrowing.presence.clone();
            borrowing.insert(vec![], loans.iter().copied());
            borrowing.locate(&[], positions.iter().cloned());
            // Descendants follow the captured referent, never the callee's
            // owned descriptor slot or a later replacement of that slot.
            operands[index].borrowing = &borrowing;
            checker.function_effects_once(header, &operands, site, callable_operand)
        })
    }

    fn function_effects_once(
        &mut self,
        header: &CallHeader<'_>,
        values: &[super::inputs::Operand<'_>],
        site: &crate::ir::capabilities::CallSite,
        callable_operand: Option<&crate::ir::Expr>,
    ) -> Result<crate::ir::borrowing::Borrowing> {
        let span = site.span();
        let signature = header.signature;
        assert_eq!(
            values.len(),
            signature.params.len(),
            "checked call arguments"
        );
        if let Some(crate::ir::traits::WritableReceiver::Projected(projection)) =
            header.writable_receiver
        {
            return self.projected_effects(header, projection, values[projection.parameter], site);
        }
        use crate::check::function_pointers;
        if let Some(projection) = header
            .declaration
            .and_then(|id| function_pointers::indexed_error(&self.program.signatures[id]))
        {
            return self.closed_indexed_error(header, values, projection, site);
        } else if header.declaration.is_none()
            && let Some(callee) = callable_operand
            && let Ty::FunctionPointer(contract) = self.inference.ty(&callee.ty)
            && let Some((item, error)) = function_pointers::indexed_error_shape(&contract)
        {
            return self.open_indexed_error(header, values, &contract, (item, error), span);
        }
        if let Some(declaration) = header.declaration {
            if let Some(relay) = self.suppliers.relay(declaration) {
                let policy = relay.parameter;
                // Evaluate the relay's public envelope, not its selected target's
                // body or the type-equal subset of its arguments. In particular
                // concrete ports in the result can borrow from any input.
                // Component origins nested inside inferred type arguments
                // must be resolved before matching callback suppliers.
                let policy_type = self.inference.ty(&header.ty(&signature.params[policy].ty));
                let Ty::FunctionPointer(contract) = &policy_type else {
                    unreachable!("checked policy parameter shape");
                };
                let opaque = function_pointers::has_family_result(self.program, contract);
                let maps_error = matches!(relay.result, function_pointers::RelayResult::MapError);
                let constructor = if opaque && maps_error {
                    callable_operand.and_then(|operand| self.exact_case_targets(operand, contract))
                } else {
                    None
                };
                let map_output =
                    maps_error.then(|| self.inference.ty(&header.ty(&signature.result)));
                let deferred = opaque
                    && constructor.is_none()
                    && map_output.as_ref().is_some_and(|output| {
                        self.same_enclosing_error_relay(
                            values[relay.inputs[0]].ty,
                            &policy_type,
                            output,
                        )
                    });
                if opaque && constructor.is_none() && !deferred {
                    return Err(Diagnostic::new(
                        span,
                        "T010",
                        "policy relay calls require concrete result capabilities",
                    ));
                }
                function_pointers::validate(self.program, &policy_type, span, true)?;
                let projected = crate::ir::Signature::pointer(contract);
                let projected = CallHeader::pointer(&projected, vec![]);
                if let Some(result_ty) = map_output {
                    let policy = match constructor {
                        Some(cases) => MapErrorPolicy::Construct(cases),
                        None if deferred => MapErrorPolicy::Deferred(&projected),
                        None => MapErrorPolicy::Indirect(&projected),
                    };
                    return self.mapped_error_effects(
                        policy,
                        values[relay.inputs[0]],
                        &result_ty,
                        span,
                    );
                }
                if let function_pointers::RelayResult::Carry(fields) = relay.result {
                    return self.carried_policy_effects(
                        &projected,
                        values,
                        &relay.inputs,
                        fields,
                        &header.ty(&signature.result),
                        span,
                    );
                }
                let operands = relay.inputs.iter().map(|&i| values[i]).collect::<Vec<_>>();
                let mut result = self.function_effects(&projected, &operands, site, None)?;
                if let function_pointers::RelayResult::Wrap(paths) = &relay.result {
                    for (tag, fields) in paths.iter().enumerate() {
                        if fields.is_empty() {
                            continue;
                        }
                        let branch = crate::ir::borrowing::Component::Variant(tag);
                        if !result.may_contain(std::slice::from_ref(&branch)) {
                            continue;
                        }
                        let mut payload = result.project(branch.clone());
                        for field in fields.iter().rev() {
                            let mut wrapped = Borrowing::default();
                            wrapped.embed(field.clone(), &payload);
                            payload = wrapped;
                        }
                        result.replace(&[branch], &payload);
                    }
                }
                return Ok(result);
            }
        } else if signature.result.has_parameters()
            && self
                .program
                .returnable_borrow_leaves(&signature.result)
                .iter()
                .any(|(_, leaf)| matches!(leaf, crate::ir::borrowing::Leaf::Family(_)))
        {
            let enclosing = &self.program.signatures[self.function];
            let eligible = self.suppliers.relay(self.function).is_some_and(|relay| {
                let Ty::FunctionPointer(contract) = &enclosing.params[relay.parameter].ty else {
                    unreachable!()
                };
                contract.result == signature.result
                    && contract
                        .params
                        .iter()
                        .eq(signature.params.iter().map(|p| &p.ty))
            });
            if !eligible {
                return Err(Diagnostic::new(
                    span,
                    "T010",
                    "opaque policy results are supported only at a whole-value relay boundary",
                ));
            }
            let mut result = Borrowing::default();
            for (path, leaf) in self.program.returnable_borrow_leaves(&signature.result) {
                let crate::ir::borrowing::Leaf::Family(parameter) = leaf else {
                    return Err(Diagnostic::new(
                        span,
                        "T010",
                        "opaque policy results cannot share a boundary with explicit descriptor results yet",
                    ));
                };
                result.insert_family(
                    path.clone(),
                    crate::ir::borrowing::Family {
                        parameter,
                        alternatives: Default::default(),
                        policy_result: true,
                        bound_results: BTreeSet::new(),
                        indexed_error: false,
                        exposure: crate::ir::borrowing::Exposure::Full,
                        positions: [crate::ir::capabilities::Position::Expression(span, path)]
                            .into(),
                    },
                );
            }
            return Ok(result);
        }
        let opaque_effects = header.declaration.map_or(OpaqueEffects::General, |id| {
            self.suppliers.opaque_effects(id)
        });
        if let OpaqueEffects::Finite(effects) = opaque_effects {
            return self.finite_effects(header, values, effects, site);
        }
        let mut inputs = vec![];
        for (parameter_id, (parameter, value)) in signature.params.iter().zip(values).enumerate() {
            inputs.extend(self.input_descriptors(
                parameter_id,
                Passing::Take,
                &parameter.ty,
                *value,
            ));
        }

        // With no visible reference port and no surviving opaque owner, this
        // closed interface can only dispose its owned families. Instantiate
        // their checked cleanup interfaces, retaining actual member correlation
        // instead of flattening all occurrences into one reachable DATA value.
        // Two acquired owners require both complete disposal orders.
        if matches!(signature.params.len(), 1 | 2)
            && signature.result == Ty::Unit
            && opaque_effects == OpaqueEffects::Consumed
            && inputs.iter().all(|input| input.family_graph.is_some())
        {
            assert!(
                values.iter().all(|value| {
                    !self.program.needs_drop(value.ty)
                        || value
                            .temporary
                            .is_some_and(|owner| self.temporary_contents.contains_key(&owner))
                }),
                "consuming call owns its acquired temporaries"
            );
            return self.consumed_effects(values, span);
        }

        if opaque_effects == OpaqueEffects::General
            && let Some(result) = self.member_disposition(header, values, &inputs, site)
        {
            return result;
        }
        if header.declaration.is_some()
            && opaque_effects == OpaqueEffects::General
            && inputs.iter().any(|input| {
                input.family_graph.as_ref().is_some_and(|graph| {
                    graph.families().next().is_none() && self.program.has_drop_hook(&input.actual)
                })
            })
        {
            let before = self.snapshot();
            if let Some(result) = self.disposition_effects(header, &mut inputs, site) {
                return result;
            }
            self.restore(before);
        }
        let transports = header
            .declaration
            .filter(|_| header.writable_receiver.is_none())
            .map(|id| self.capture_transports(id, &mut inputs, site))
            .unwrap_or_default();
        let mut result = self.function_effects_inputs(header, &inputs, site, None, transports)?;
        if let Some(order) = self.whole_list_order(header, values, opaque_effects) {
            // The checked effect transports the canonical Element inventory.
            // Keep its ordinal observations until installation relocates them.
            result.set_member_order(vec![], order.to_vec());
        }
        Ok(result)
    }

    fn same_enclosing_error_relay(&self, input: &Ty, policy: &Ty, output: &Ty) -> bool {
        // Effects can remain symbolic only within an enclosing relay whose
        // checked IR must forward these same operands and the complete result.
        // At its caller the concrete contract accounts for the callback once.
        let signature = &self.program.signatures[self.function];
        self.suppliers.relay(self.function).is_some_and(|relay| {
            matches!(
                relay.result,
                crate::check::function_pointers::RelayResult::MapError
            ) && signature.params[relay.inputs[0]].ty == self.inference.ty(input)
                && signature.params[relay.parameter].ty == *policy
                && signature.result == *output
        })
    }

    pub(super) fn record_case_targets(&mut self, local: usize, value: &crate::ir::Expr) {
        let binding = &self.locals[local];
        if binding.mutable || !matches!(binding.ty, Ty::FunctionPointer(_)) {
            return;
        }
        let Ty::FunctionPointer(expected) = self.inference.ty(&binding.ty) else {
            unreachable!("checked binding has a pointer type");
        };
        let targets = self.exact_case_targets(value, &expected);
        self.states
            .get_mut(&local)
            .expect("bound local")
            .case_targets = targets;
    }

    pub(super) fn block_case_targets<'a>(
        &self,
        ty: &Ty,
        blocks: impl IntoIterator<Item = &'a crate::ir::Block>,
    ) -> Option<BTreeSet<crate::ir::Tag>> {
        let Ty::FunctionPointer(expected) = self.inference.ty(ty) else {
            return None;
        };
        let mut targets = BTreeSet::new();
        for block in blocks {
            if block.ty != Ty::Never {
                targets.extend(self.exact_case_targets(block.tail.as_deref()?, &expected)?);
            }
        }
        (!targets.is_empty()).then_some(targets)
    }

    fn exact_case_targets(
        &self,
        mut operand: &crate::ir::Expr,
        expected: &crate::ir::PointerContract,
    ) -> Option<BTreeSet<crate::ir::Tag>> {
        use crate::ir::ExprKind;
        while let ExprKind::Coerce(inner) | ExprKind::Copy(inner) | ExprKind::Move(inner) =
            &operand.kind
        {
            operand = inner;
        }
        let targets = match operand.kind {
            ExprKind::VariantFunction(tag) => BTreeSet::from([tag]),
            _ => operand.case_targets.clone()?,
        };
        let Ty::FunctionPointer(actual) = self.inference.ty(&operand.ty) else {
            unreachable!("checked case targets have a pointer type");
        };
        // The prepared conversion already checked the invocation domain.
        // Only exact components carry the constructor's transfer into this
        // call; a pointer of the same type alone supplies no such evidence.
        (actual.origin_count == 0
            && expected.origin_count == 0
            && actual.params == expected.params
            && actual.result == expected.result)
            .then_some(targets)
    }

    fn mapped_error_effects(
        &mut self,
        policy: MapErrorPolicy<'_>,
        input: super::inputs::Operand<'_>,
        output: &Ty,
        span: crate::source::Span,
    ) -> Result<Borrowing> {
        use super::inputs::Operand;
        use crate::ir::{
            Tag,
            capabilities::{CallSite, Position},
        };
        // Ok transfers its whole payload without exposing its capabilities to
        // the callback. Away from a checked forwarding boundary, an
        // unrestricted pointer needs concrete Err input capabilities; a
        // known case injection transfers the whole operand.
        let Ty::Result(_, error) = input.ty else {
            unreachable!("checked conditional policy input");
        };
        if matches!(policy, MapErrorPolicy::Indirect(_)) && error.has_parameters() {
            return Err(Diagnostic::new(
                span,
                "T010",
                "conditional policy relays require concrete Err input capabilities",
            ));
        }
        let before = self.snapshot();
        let witness = Position::Discriminant(
            self.member_position(Position::Expression(span, vec![]))
                .into(),
        );
        let mut branches = Vec::new();
        let mut results = Vec::new();
        for tag in [Tag::Ok, Tag::Err] {
            let variant = tag.component();
            let ty = self
                .program
                .payload_type(input.ty, tag)
                .expect("checked Result input");
            if !self.program.inhabited(&ty)
                || !input.borrowing.may_contain(std::slice::from_ref(&variant))
            {
                continue;
            }
            self.restore(before.clone());
            if let Some(source) = input.borrowing.discriminant(&[])
                && !self
                    .capabilities
                    .restrict_discriminant(source, tag.number())
            {
                continue;
            }
            // This is the tag of the already acquired value. Narrow its
            // owned temporary just as a consuming source match would.
            let (payload, place) = if let Some(owner) = input.temporary {
                let mut place = Place {
                    root: PlaceRoot::Temporary(owner),
                    fields: vec![],
                };
                self.select_variant(&place, variant.clone());
                let payload = self
                    .storage(&place.root)
                    .expect("acquired Result temporary")
                    .project(variant.clone());
                place.fields.push(variant.clone());
                (payload, Some(place))
            } else {
                (input.borrowing.project(variant.clone()), None)
            };
            let payload = if tag == Tag::Err {
                // The acquired Result still holds this exact payload. Preserve
                // its descriptor slot identity through readiness and effects;
                // a detached graph would conflict with its own cleanup holder.
                let operand = Operand {
                    ty: &ty,
                    borrowing: &payload,
                    place: place.as_ref(),
                    temporary: None,
                    span,
                };
                self.require_ready(operand, Passing::Take)?;
                match &policy {
                    MapErrorPolicy::Construct(cases) => wrap_cases(cases, &payload),
                    MapErrorPolicy::Indirect(callback) | MapErrorPolicy::Deferred(callback) => {
                        if !self.program.inhabited(&callback.signature.result) {
                            continue;
                        }
                        self.function_effects(
                            callback,
                            &[operand],
                            &CallSite::Policy {
                                call: span,
                                operand: 0,
                            },
                            None,
                        )?
                    }
                }
            } else {
                payload
            };
            let mut result = Borrowing::default();
            result.embed(variant, &payload);
            result.presence.select(&[], tag.number());
            self.capabilities
                .set_discriminant(witness.clone(), tag.number());
            result.locate_discriminant(vec![], witness.clone());
            branches.push(self.snapshot());
            results.push(result);
        }
        if branches.is_empty() {
            self.restore(before);
            return Err(Diagnostic::new(
                span,
                "T010",
                "conditional policy call has no returning owner image",
            ));
        }
        Ok(self.join(
            &before,
            &branches,
            span,
            &results.iter().map(Some).collect::<Vec<_>>(),
            Some(output),
        ))
    }

    fn carried_policy_effects(
        &mut self,
        callback: &CallHeader<'_>,
        values: &[super::inputs::Operand<'_>],
        inputs: &[usize],
        fields: [[usize; 3]; 2],
        result_ty: &Ty,
        span: crate::source::Span,
    ) -> Result<Borrowing> {
        use crate::ir::{Passing, borrowing::Component, capabilities::CallSite};
        let before = self.snapshot();
        let held = self.active_values.len();
        let mut states = vec![];
        let mut images = vec![];
        for &selected in inputs {
            self.restore(before.clone());
            let carried = inputs
                .iter()
                .copied()
                .filter(|i| *i != selected)
                .collect::<Vec<_>>();
            self.active_values.extend(
                carried
                    .iter()
                    .flat_map(|index| values[*index].borrowing.positions().cloned()),
            );
            let output = self.function_effects(
                callback,
                &[values[selected]],
                &CallSite::Policy {
                    call: span,
                    operand: selected,
                },
                None,
            );
            self.active_values.truncate(held);
            let output = output?;
            let tags = [crate::ir::Tag::Ok, crate::ir::Tag::Err]
                .into_iter()
                .filter(|tag| {
                    self.program
                        .payload_type(&callback.signature.result, *tag)
                        .is_some_and(|ty| self.program.inhabited(&ty))
                        && output.may_contain(&[tag.component()])
                })
                .map(crate::ir::Tag::number)
                .collect::<Vec<_>>();
            self.capabilities.seed_sum_at(&output, &[], &tags);
            let after = self.snapshot();
            for (tag, fields) in fields.into_iter().enumerate() {
                let branch = Component::Variant(tag);
                if !tags.contains(&tag) {
                    continue;
                }
                let payload = output.project(branch.clone());
                let sources = [
                    &payload,
                    values[carried[0]].borrowing,
                    values[carried[1]].borrowing,
                ];
                for perm in [
                    [0, 1, 2],
                    [0, 2, 1],
                    [1, 0, 2],
                    [1, 2, 0],
                    [2, 0, 1],
                    [2, 1, 0],
                ] {
                    self.alternative_work.charge(1, span)?;
                    self.restore(after.clone());
                    let mut reachable = true;
                    for (path, _) in output.components() {
                        if matches!(path.first(), Some(Component::Variant(other)) if *other != tag)
                        {
                            for position in output.positions_at(path) {
                                reachable &= self.capabilities.restrict_absent(position);
                            }
                        }
                    }
                    if !reachable {
                        continue;
                    }
                    let mut product = Borrowing::default();
                    for (field, source) in fields.into_iter().zip(perm) {
                        product.embed(Component::Field(field), sources[source]);
                    }
                    let mut result = Borrowing::default();
                    result.presence.select(&[], tag);
                    result.embed(branch.clone(), &product);
                    self.require_ready(
                        super::inputs::Operand {
                            ty: result_ty,
                            borrowing: &result,
                            temporary: None,
                            place: None,
                            span,
                        },
                        Passing::Take,
                    )?;
                    states.push(self.snapshot());
                    images.push(result);
                }
            }
        }
        if states.is_empty() {
            self.restore(before);
            return Err(Diagnostic::new(
                span,
                "T010",
                "policy call has no verified returning owner image",
            ));
        }
        Ok(self.join(
            &before,
            &states,
            span,
            &images.iter().map(Some).collect::<Vec<_>>(),
            Some(result_ty),
        ))
    }

    fn function_effects_inputs(
        &mut self,
        header: &CallHeader<'_>,
        inputs: &[super::inputs::Input],
        site: &crate::ir::capabilities::CallSite,
        planned: Option<FamilyImage>,
        transports: Vec<transport::Transport>,
    ) -> Result<Borrowing> {
        let span = site.span();
        let signature = header.signature;
        let declared_effects = header.declaration.map_or(OpaqueEffects::General, |id| {
            self.suppliers.opaque_effects(id)
        });
        let exact_families = planned.is_some();
        // The closed Owned grammar has only whole, unconstrained T operations
        // and closed metadata ports: T cannot expose a known descriptor.
        // This closes known result/slot sources, not publication through T's own
        // capabilities during actual cleanup. Other exact plans lack this fact.
        let closed_metadata_sources = exact_families
            && matches!(
                declared_effects,
                OpaqueEffects::Finite(crate::check::families::FiniteEffects::Owned)
            );
        let opaque_effects = if exact_families {
            OpaqueEffects::Preserved
        } else {
            declared_effects
        };
        let family_sources_absent = inputs.iter().all(|input| {
            input
                .family_graph
                .as_ref()
                .is_none_or(|graph| !graph.has_capabilities())
        });
        let transported = transports
            .iter()
            .flat_map(|plan| plan.outputs.iter().flatten())
            .cloned()
            .collect::<BTreeSet<_>>();
        // Whole-value conservation rules out destruction of opaque inputs, not
        // writes through known references. Results AND continuing slots may
        // require every T. Neither that inventory nor hook-free T is purity.
        let program = self.program;
        let open_slot = if let Some(effect) = header.writable_receiver {
            self.exposed_receiver(effect, inputs, span)?
        } else {
            None
        };
        let effect_inputs = inputs.iter().filter(|input| {
            open_slot == Some(&input.source)
                || input.family_graph.is_none()
                || (opaque_effects != OpaqueEffects::Preserved
                    && program.has_drop_hook(&input.actual))
        });
        let shape_writes = self.mutation_shapes(effect_inputs.clone(), span);
        let reachable = if header.permits_hidden_slot_transport() {
            self.reachable_effects(
                effect_inputs,
                site,
                opaque_effects == OpaqueEffects::Consumed,
                open_slot,
            )?
        } else {
            reachable::ReachableEffects::default()
        };

        use super::capabilities::{Outgoing, Value};
        use crate::check::authority::proof::Proof;
        use crate::ir::capabilities::{Port, Position};
        struct Store {
            destination: crate::ir::Place,
            source: crate::ir::incoming::Incoming,
            path: Vec<crate::ir::borrowing::Component>,
            access: Access,
            origin: Origin,
            candidates: super::inputs::Candidates,
        }
        struct Write {
            destination: Place,
            graph: Borrowing,
            weak: bool,
            population: Option<Place>,
            invalidation: Option<super::capabilities::ReferentWrite>,
        }
        let mut images = reachable.images;
        let mut family_outgoing = vec![];
        let mut family_writes = vec![];
        let mut family_result = Borrowing::default();
        let mut slot_images = vec![];
        if let Some(planned) = planned {
            family_result = planned.result;
            family_outgoing = planned.outgoing;
            images.extend(planned.images);
            slot_images = planned.slots;
        }
        for input in inputs {
            // Writable trait receivers use their own caller-slot projection,
            // not conservation of equal-coordinate opaque contents.
            if header.writable_receiver.is_none()
                && !exact_families
                && input.writable
                && header.permits_slot_transport(&input.source)
                && !input.address_absent
                && input.family_graph.is_some()
            {
                let storage = input.storage.as_ref().ok_or_else(|| {
                    Diagnostic::new(
                        span,
                        "T010",
                        "whole-family slot has no exact caller destination",
                    )
                })?;
                let targets = self.physical(&storage.destination);
                // Exact transport is needed for a possible borrowed graph,
                // not for a concrete borrow-free payload. The latter still
                // checks its family contract, uses alias-aware stores and
                // widens shape; empty current contents are not enough.
                if targets.is_empty()
                    || (self.program.contains_borrow(&input.actual)
                        && !self.exact_address(&storage.destination))
                {
                    return Err(Diagnostic::new(
                        span,
                        "T010",
                        "family slot transport requires exact caller storage",
                    ));
                }
                let weak = targets.len() != 1
                    || targets.iter().any(|target| {
                        target.fields.contains(&crate::ir::borrowing::Component::Element)
                            || matches!(&target.root, PlaceRoot::Incoming(source) if source.is_repeated())
                    });
                let effect = self.family_transport(
                    inputs,
                    &input.ty,
                    header.function(),
                    Port::Slot(input.source.clone()),
                    site,
                    &transported,
                )?;
                family_outgoing.extend(effect.outgoing);
                images.extend(effect.images);
                // A whole population still describes every member of one
                // exact base. Finite selected slots instead keep their logical
                // address, including when an uncertain update retains old DATA.
                let population = (!weak
                    && storage
                        .component
                        .contains(&crate::ir::borrowing::Component::Element))
                .then(|| targets.first().expect("one population base").clone());
                let mut destination = population.as_ref().unwrap_or(&storage.destination).clone();
                destination.fields.extend_from_slice(&storage.component);
                family_writes.push(Write {
                    destination,
                    graph: effect.graph,
                    weak,
                    population,
                    invalidation: Some(
                        self.capabilities
                            .capture_referent_write(&storage.descriptor()),
                    ),
                });
            }
        }
        let mut stored = vec![];
        for input in inputs {
            if !input.writable
                || !header.permits_slot_transport(&input.source)
                || input.address_absent
                || input.family_graph.is_some()
            {
                continue;
            }
            let Some(storage) = &input.storage else {
                continue;
            };
            let (origin, access) = input.ty.borrow().expect("caller-slot descriptor");
            let referent_destination = input.source.storage().map(|(source, _)| source);
            let candidates = self.candidate_parents(
                inputs,
                &signature.bounds,
                &input.ty,
                site,
                stored.len(),
                referent_destination.as_ref(),
            );
            stored.push(Store {
                destination: storage.destination.clone(),
                source: input.source.clone(),
                path: storage.component.clone(),
                access,
                origin: header.origin(origin),
                candidates,
            });
        }
        // A weak scatter also retains unselected old slots. Qualifying its
        // changed members does not by itself qualify those old alternatives.
        // Close the ENTIRE rigid-origin group against all exposed arguments
        // before using its producer's joint postcondition for ambiguous stores.
        let mut old_groups =
            std::collections::BTreeMap::<Origin, Option<BTreeSet<Position>>>::new();
        let mut weak_groups = BTreeSet::new();
        let mut frontier_types = std::collections::BTreeMap::new();
        for store in &stored {
            let Some(origin) = self.program.joint_storage_origin(signature, &store.source) else {
                continue;
            };
            let group = old_groups
                .entry(origin)
                .or_insert_with(|| Some(BTreeSet::new()));
            if !self.capabilities.exact_address(&store.destination) {
                *group = None;
                continue;
            }
            let targets = self.physical(&store.destination);
            if targets.len() != 1 || targets.iter().any(|target| {
                target
                    .fields
                    .contains(&crate::ir::borrowing::Component::Element)
                    || matches!(&target.root, PlaceRoot::Incoming(source) if source.is_repeated())
            }) {
                weak_groups.insert(origin);
            }
            for mut target in targets {
                target.fields.extend_from_slice(&store.path);
                if target
                    .fields
                    .contains(&crate::ir::borrowing::Component::Element)
                    || !(matches!(&target.root, PlaceRoot::Local(_) | PlaceRoot::Temporary(_))
                        || matches!(&target.root, PlaceRoot::Incoming(_)))
                {
                    *group = None;
                    break;
                }
                if let Some(group) = group {
                    let position = Self::storage_position(&target.root, target.fields);
                    frontier_types.insert(
                        position.clone(),
                        self.program.incoming_type(signature, &store.source),
                    );
                    group.insert(position);
                }
            }
        }
        let complete = !inputs.iter().any(|input| {
            input.family_graph.is_some() || (!input.inactive && input.positions.is_empty())
        });
        let exposed = inputs
            .iter()
            .filter(|input| !input.inactive)
            .flat_map(|input| input.positions.iter().cloned())
            .collect();
        let mut qualified_groups = std::collections::BTreeMap::new();
        let mut result_contexts = BTreeSet::new();
        for (origin, group) in old_groups {
            let Some(group) = group else {
                continue;
            };
            let closed = if complete && weak_groups.contains(&origin) {
                let mut frontier = BTreeSet::new();
                for position in &group {
                    let formal = &frontier_types[position];
                    let actual = header.ty(formal);
                    frontier.extend(self.joint_current_frontier(formal, &actual, position, span));
                }
                self.capabilities.current_group_closed(&frontier, &exposed)
            } else {
                false
            };
            if !weak_groups.contains(&origin) || closed {
                qualified_groups.insert(origin, group);
            } else if complete
                && self
                    .capabilities
                    .current_group_holds_inputs(&group, &exposed)
            {
                result_contexts.insert(origin);
            }
        }
        let mut output = vec![];
        let result_leaves = if header.declaration.is_some() {
            self.program.borrow_leaves(&signature.result)
        } else {
            self.program.returnable_borrow_leaves(&signature.result)
        };
        let opaque_result = result_leaves
            .iter()
            .any(|(_, leaf)| matches!(leaf, crate::ir::borrowing::Leaf::Family(_)));
        for (index, (path, leaf)) in result_leaves.into_iter().enumerate() {
            if exact_families && !family_result.may_contain(&path) {
                continue;
            }
            if let crate::ir::borrowing::Leaf::Family(parameter) = leaf {
                if exact_families {
                    continue;
                }
                let effect = self.family_transport(
                    inputs,
                    &Ty::Parameter(parameter),
                    header.function(),
                    Port::Result(path.clone()),
                    site,
                    &transported,
                )?;
                family_outgoing.extend(effect.outgoing);
                images.extend(effect.images);
                family_result.replace(&path, &effect.graph);
                continue;
            }
            let leaf = leaf.ty();
            let candidates = self.candidate_parents(
                inputs,
                &signature.bounds,
                &leaf,
                site,
                inputs.len() + index,
                None,
            );
            output.push((
                index,
                path,
                leaf.borrow().expect("result descriptor").1,
                header.origin(leaf.borrow().expect("result descriptor").0),
                candidates,
            ));
        }
        if stored.iter().any(|store| {
            let temporary = self.ephemeral_borrow(
                self.retained_targets(&store.candidates.places, &store.candidates.validity),
            );
            // Cleanup may rewrite its own dying storage while full-expression
            // suppliers still exist. Slots reached outside that owner survive
            // the hook and must keep the ordinary temporary-escape rejection.
            let dying_storage = if let Some(owner) = site.cleanup() {
                let root = match owner {
                    crate::ir::cleanup::Owner::Local(local) => PlaceRoot::Local(*local),
                    crate::ir::cleanup::Owner::Temporary(span) => PlaceRoot::Temporary(*span),
                };
                let destinations = self.physical(&store.destination);
                !destinations.is_empty()
                    && destinations.iter().all(|place| {
                        place.root == root
                            || matches!(&place.root,
                            PlaceRoot::Member(scope) if scope.site.cleanup() == Some(owner))
                    })
            } else {
                false
            };
            temporary && !dying_storage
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
                self.retained_targets(&store.candidates.places, &store.candidates.validity),
                span,
            )?;
        }

        // All before-call candidates and relationships are computed before any
        // current slot changes. Fresh sibling permissions never attach to an
        // older value merely because its issuance site is reused.
        let mut outgoing = family_outgoing;
        let mut writes = vec![];
        for store in stored {
            let port = Port::Slot(store.source.clone());
            let minimum = port.exclusive_minimum(store.access);
            let rooted = port.finite() && store.candidates.supply.is_some();
            let conditional = if minimum || rooted {
                store
                    .candidates
                    .supply
                    .as_ref()
                    .map_or_else(Proof::no, |supply| supply.when_present().clone())
            } else {
                header.conditional_data(&port)
            };
            let transport = if minimum {
                Proof::yes()
            } else {
                header.lineage(&port, store.access)
            };
            let constant = store.access == Access::Shared && store.origin == Origin::Static;
            let written_data = store.candidates.data(constant).called(
                &header.data(&port),
                &conditional,
                &store.candidates.when_present(),
                &if minimum || rooted {
                    store.candidates.established()
                } else {
                    header
                        .established_data(&port)
                        .and(&store.candidates.established())
                },
            );
            let candidate_derivation = store.candidates.derived();
            let preserved_sources = store.candidates.preserved();
            let genuine_constant = constant && store.candidates.supply.is_none();
            let opaque = store.candidates.provenance(
                family_sources_absent || closed_metadata_sources,
                genuine_constant,
                if store.access == Access::Exclusive {
                    conditional.and(&transport)
                } else {
                    conditional.clone()
                },
            );
            let target = store
                .candidates
                .roots
                .is_empty()
                .then_some(if genuine_constant {
                    Target::Static
                } else {
                    Target::Lifetime(store.origin)
                });
            let mut validity = store.candidates.validity;
            if let Some(target) = &target {
                validity.merge(&crate::check::validity::Validity::target(target.clone()));
            }
            let root = self.loans.issue_output(
                Site::Stored(site.clone(), store.source.clone()),
                store.access,
                target,
                store.candidates.roots,
                (header.interface(), port.clone()),
            );
            let targets = self.physical(&store.destination);
            let weak = targets.len() != 1 || targets.iter().any(|target| {
                target
                    .fields
                    .contains(&crate::ir::borrowing::Component::Element)
                    || matches!(&target.root, PlaceRoot::Incoming(source) if source.is_repeated())
            });
            // Keep ordinary finite port qualification independent of physical
            // holder evidence. A population port additionally needs one whole
            // base; ambiguous scatters cannot certify an unselected old group.
            let members = store
                .path
                .contains(&crate::ir::borrowing::Component::Element);
            let population =
                !weak && members && self.whole_storage_targets(&store.destination).is_some();
            let closed = !members
                && self
                    .program
                    .joint_storage_origin(signature, &store.source)
                    .is_some_and(|origin| qualified_groups.contains_key(&origin));
            // Actual destinations get the producer's result check; untouched
            // alternatives get the closed input context. This justifies access
            // toward the result, not an unconditional result-to-storage waiver.
            let declared = (!weak && (!members || population)) || closed;
            let result_context = weak
                && !members
                && self
                    .program
                    .joint_storage_origin(signature, &store.source)
                    .is_some_and(|origin| result_contexts.contains(&origin));
            for target in targets {
                let mut prefix = target.fields.clone();
                prefix.extend_from_slice(&store.path);
                let port = declared.then_some(port.clone());
                let mut sources = store.candidates.positions.clone();
                let mut preserved = preserved_sources.clone();
                let mut places = store.candidates.places.clone();
                let mut opaque = opaque.clone();
                let mut validity = validity.clone();
                let mut address = store.candidates.address;
                if !weak
                    && declared
                    && !members
                    && self
                        .program
                        .fixed_data_receiver(signature, &store.source)
                        .is_some()
                {
                    // The rigid last receiver cannot lend into this fixed-data
                    // slot, and every checked store rejects self-retention.
                    // Preserve that metadata separation, not general readiness.
                    opaque.separate_storage(target.clone());
                    if let PlaceRoot::Incoming(source) = &target.root
                        && self.program.fixed_data_frontier(
                            &self.program.signatures[self.function],
                            source,
                            &prefix,
                        )
                    {
                        // Separately qualify the enclosing captured metadata
                        // with THIS function's rigid origins. A short receiver
                        // cannot lend into its fixed longer data fields. This
                        // never crosses a dereference or assumes caller equality.
                        opaque.separate_storage(Place {
                            root: target.root.clone(),
                            fields: vec![],
                        });
                    }
                }
                let position = Self::storage_position(&target.root, prefix);
                let inactive = self.position_inactive(&position);
                let mut supply = written_data.clone();
                if weak {
                    let previous = if inactive {
                        super::capabilities::Supply::absent()
                    } else {
                        self.capabilities
                            .get(&position)
                            .map_or_else(super::capabilities::Supply::lifetime, |value| {
                                value.supply.clone()
                            })
                    };
                    supply = super::capabilities::Supply::alternatives([&supply, &previous]);
                }
                if !inactive && self.capabilities.get(&position).is_some() {
                    if !sources.contains(&position) {
                        preserved.insert(position.clone());
                    }
                    sources.insert(position.clone());
                    places.extend(self.capabilities.value(&position).places.iter().cloned());
                    opaque.merge(&self.capabilities.value(&position).opaque);
                    validity.merge(&self.capabilities.value(&position).validity);
                    address.merge(self.capabilities.value(&position).address);
                }
                let mut derived = port
                    .as_ref()
                    .map_or_else(Proof::no, |_| transport.clone())
                    .and(&candidate_derivation);
                if !inactive && let Some(previous) = self.capabilities.get(&position) {
                    derived = derived.and(&previous.derived);
                }
                outgoing.push(Outgoing {
                    position: position.clone(),
                    transport: transport.clone(),
                    preserved,
                    role: port
                        .map(|port| super::capabilities::BoundaryRole::Declared {
                            joint: self.program.joint_storage_origin(signature, &store.source),
                            port,
                        })
                        .or_else(|| {
                            result_context
                                .then_some(super::capabilities::BoundaryRole::ResultContext)
                        }),
                    value: Value {
                        opaque,
                        loans: [root].into(),
                        validity,
                        address,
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
                let population = population.then_some(target.clone());
                let mut destination = target;
                destination.fields.extend_from_slice(&store.path);
                writes.push(Write {
                    destination,
                    graph: borrowing,
                    weak: weak || store.access == Access::Shared,
                    population,
                    invalidation: Some(
                        self.capabilities.capture_referent_write(&Place {
                            root: store.destination.root.clone(),
                            fields: store
                                .destination
                                .fields
                                .iter()
                                .chain(&store.path)
                                .cloned()
                                .collect(),
                        }),
                    ),
                });
            }
        }
        let mut result = family_result;
        // A declaration port keeps its issuance identity across selected cases;
        // filtering inactive fields must not renumber another field's loan.
        for (index, path, access, origin, candidates) in output {
            let port = Port::Result(path.clone());
            let minimum = port.exclusive_minimum(access);
            let supplied = candidates.supply.is_some();
            // Finite normal-return readiness does not require an input pool.
            // Established publication below still needs candidate evidence or
            // a grounded named fact; neither proof predicts a private tag/length.
            let conditional = if supplied && (minimum || port.finite()) {
                candidates.when_present()
            } else {
                header.conditional_data(&port)
            };
            let transport = if minimum && supplied {
                Proof::yes()
            } else {
                header.lineage(&port, access)
            };
            let constant = access == Access::Shared && origin == Origin::Static;
            let supply = candidates.data(constant).called(
                &header.data(&port),
                &conditional,
                &candidates.when_present(),
                &if supplied && (minimum || port.finite()) {
                    candidates.established()
                } else {
                    header
                        .established_data(&port)
                        .and(&candidates.established())
                },
            );
            let candidate_derivation = candidates.derived();
            let genuine_constant = constant && candidates.supply.is_none();
            // A result with no captured supplier still obeys its return
            // origin. If that origin belongs to this caller's public interface,
            // its untracked backing cannot be owned by a local in this frame.
            // Do not use this to discard any known candidates or their leases.
            let shared_caller_origin = access == Access::Shared
                && matches!(origin, Origin::Parameter {
                    owner: crate::ir::origins::Owner::Function(function), ..
                } if function == self.function);
            let opaque = candidates.provenance(
                family_sources_absent || closed_metadata_sources || shared_caller_origin,
                genuine_constant,
                if access == Access::Exclusive {
                    conditional.and(&transport)
                } else {
                    conditional.clone()
                },
            );
            let target = candidates.roots.is_empty().then_some(if genuine_constant {
                Target::Static
            } else {
                Target::Lifetime(origin)
            });
            let mut validity = candidates.validity;
            if let Some(target) = &target {
                validity.merge(&crate::check::validity::Validity::target(target.clone()));
            }
            let root = self.loans.issue_output(
                Site::Output(site.clone(), index),
                access,
                target,
                candidates.roots,
                (header.interface(), port.clone()),
            );
            let position = if matches!(site, crate::ir::capabilities::CallSite::Policy { .. }) {
                Position::Effect(
                    site.clone(),
                    crate::ir::capabilities::EffectPort::Declared(port.clone(), vec![]),
                    crate::ir::capabilities::EffectPart::Outgoing,
                )
            } else {
                Position::Expression(span, path.clone())
            };
            let derived = transport.and(&candidate_derivation);
            outgoing.push(Outgoing {
                position: position.clone(),
                transport,
                preserved: BTreeSet::new(),
                role: Some(port.into()),
                value: Value {
                    opaque,
                    loans: [root].into(),
                    validity,
                    supply,
                    access,
                    places: candidates.places,
                    address: candidates.address,
                    derived,
                },
                sources: candidates.positions,
            });
            result.insert(path.clone(), [root]);
            result.locate(&path, [position]);
        }
        outgoing.extend(reachable.outgoing);
        let mut stores = family_writes;
        stores.extend(writes);
        stores.extend(
            reachable
                .writes
                .into_iter()
                .map(|(destination, graph, weak)| Write {
                    destination,
                    graph,
                    weak,
                    population: None,
                    invalidation: None,
                }),
        );
        // These are alternatives of one invocation, not ordered assignments.
        // Family outputs have distinct virtual positions even when their
        // captured physical destinations alias. Include ordinary/hidden writes
        // and ancestor/descendant overlaps, not just identical family ports.
        let targets = stores
            .iter()
            .map(|write| self.physical(&write.destination))
            .collect::<Vec<_>>();
        for index in 0..stores.len() {
            for previous in 0..index {
                if targets[index]
                    .iter()
                    .any(|left| targets[previous].iter().any(|right| left.overlaps(right)))
                {
                    stores[index].weak = true;
                    stores[previous].weak = true;
                }
            }
        }
        let exposed = inputs
            .iter()
            .flat_map(|input| input.positions.iter().cloned())
            .collect();
        // Canonical population stores also replace descriptor coordinates that
        // are not virtual outgoing ports. Old observation protection cannot be
        // reused for a newly installed value at any such coordinate.
        let mut replaced = targets
            .iter()
            .flatten()
            .flat_map(|target| {
                self.storage(&target.root).into_iter().flat_map(|stored| {
                    stored
                        .subtree(&target.fields)
                        .positions()
                        .cloned()
                        .collect::<Vec<_>>()
                })
            })
            .collect::<BTreeSet<_>>();
        replaced.extend(self.capabilities.invoke(&exposed, outgoing, images));
        for transport in transports {
            self.capabilities
                .transport_values(&transport.inputs, &transport.outputs);
        }
        // Plain symbolic reference results have no whole-family or hook image
        // carrying their shell choices. Seed those public alternatives, without
        // factoring apart the coupled graphs of opaque or hook-bearing results.
        if !self.program.has_drop_hook(&header.signature.result) && !opaque_result {
            self.capabilities
                .seed_sum_shapes(self.program, &header.signature.result, &result);
        }
        // Revoke old absence before installing effects. The new whole-family
        // vacancy is checked value evidence, not a private post-call tag.
        self.invalidate_vacancies(&shape_writes);
        for write in stores {
            if let Some(base) = write.population {
                let path = &write.destination.fields[base.fields.len()..];
                let mut invalidation = write.invalidation.expect("captured population write route");
                invalidation.replaced(&replaced);
                self.store_population(&base, path, &write.graph, write.weak, span, &invalidation)?;
            } else {
                self.store_contents(&write.destination, &[], &write.graph, write.weak, span)?;
            }
        }
        // Freeze addresses before stores; widen shape afterwards so transported
        // family contents cannot reinstall a pre-call tag refinement.
        self.widen_presence(shape_writes, &replaced);
        for (place, ty, graph) in slot_images {
            self.install_disposition_slot(&place, &ty, &graph, span)?;
        }
        // Apply the checked long-result/current-frontier minimum after all
        // stores. Exact targets receive the producer's guarantee; weak stores
        // additionally require closure of every untouched old alternative.
        // Displaced and outside holders keep their own DATA and storage guards.
        let result_groups = self.program.joint_result_origins(signature);
        for (origin, mut group) in qualified_groups {
            let mut results = BTreeSet::new();
            for (path, result_origins) in &result_groups {
                if result_origins.contains(&origin) {
                    let ty = self.program.component_type(&signature.result, path);
                    for position in result.positions_at(path) {
                        frontier_types.insert(position.clone(), ty.clone());
                        results.insert(position.clone());
                    }
                }
            }
            if !results.is_empty() {
                group.extend(results);
                let mut frontier = BTreeSet::new();
                for position in group {
                    let formal = &frontier_types[&position];
                    let actual = header.ty(formal);
                    frontier.extend(self.joint_current_frontier(formal, &actual, &position, span));
                }
                self.capabilities.qualify_joint_frontiers(&frontier);
            }
        }
        Ok(result)
    }

    fn joint_current_frontier(
        &mut self,
        formal: &Ty,
        actual: &Ty,
        position: &crate::ir::capabilities::Position,
        span: crate::source::Span,
    ) -> BTreeSet<crate::ir::capabilities::Position> {
        let mut graph = Borrowing::default();
        graph.insert(
            vec![],
            self.capabilities.value(position).loans.iter().copied(),
        );
        graph.locate(&[], [position.clone()]);
        self.joint_frontier(formal, actual, &graph, span)
    }

    fn require_family_contract(
        &mut self,
        function: usize,
        port: crate::ir::capabilities::Port,
        span: crate::source::Span,
    ) -> crate::ir::borrowing::FamilyContract {
        use crate::check::authority::{
            Access, Requirement,
            proof::{Fact, Proof},
        };
        use crate::ir::borrowing::{Exposure, FamilyContract};

        let contract = FamilyContract {
            function,
            port,
            exposure: Exposure::Full,
        };
        self.proofs.accesses.push(Access {
            kind: Requirement::Family,
            permission: Proof::fact(Fact::Family(contract.clone())),
            span,
        });
        contract
    }

    fn family_transport(
        &mut self,
        inputs: &[super::inputs::Input],
        ty: &Ty,
        function: usize,
        port: crate::ir::capabilities::Port,
        site: &crate::ir::capabilities::CallSite,
        transported: &BTreeSet<crate::ir::capabilities::Position>,
    ) -> Result<FamilyTransport> {
        let span = site.span();
        let mut outgoing = vec![];
        let mut images = vec![];
        use crate::check::authority::{Access as Obligation, Requirement, proof::Proof};
        use crate::ir::capabilities::Position;
        let Ty::Parameter(parameter) = ty else {
            unreachable!("whole-family formal type")
        };
        let suppliers = self.suppliers.get(function, *parameter);
        let candidates = inputs
            .iter()
            .filter(|input| {
                input.ty == *ty && input.family_graph.is_some() && suppliers.contains(&input.source)
            })
            .collect::<Vec<_>>();
        // Freeze current pointees before any caller storage changes. Whole
        // transport carries their supplier coupling, not just pointer bits.
        for input in &candidates {
            self.capture_referents(
                &input.actual,
                input.family_graph.as_ref().expect("family supplier"),
                span,
                false,
            );
        }
        // Full actual acquisition validates the whole graph, including every
        // coexistent member. Preserve that population obligation through opaque
        // transport; readonly capture does not erase the actual Ex frontier.
        for input in &candidates {
            let graph = input.family_graph.as_ref().expect("family supplier");
            for (path, _) in graph.components() {
                let positions = graph.positions_at(path).cloned().collect::<BTreeSet<_>>();
                if positions
                    .iter()
                    .any(|position| self.capabilities.value(position).access == Access::Exclusive)
                {
                    self.proofs.accesses.push(Obligation {
                        kind: Requirement::Authority,
                        permission: self.capabilities.combined_population(&positions),
                        span,
                    });
                }
            }
        }
        // Capture every declaration-compatible graph before any output or slot
        // changes. Provenance validates the producer, never selects a supplier.
        let contract = self.require_family_contract(function, port.clone(), span);
        if suppliers.is_empty() {
            // The checked whole-family minimum permits only supplied T graphs.
            // With no eligible formal supplier, this occurrence cannot exist.
            // Keep the obligation, not a private constructor choice or DATA.
            // Future callable/trait producers must extend the supplier universe
            // before relying on this closed whole-value implication.
            let mut graph = Borrowing::default();
            graph.vacate(&[], [contract].into());
            return Ok(FamilyTransport {
                graph,
                outgoing,
                images,
            });
        }
        if candidates.is_empty() {
            return Err(Diagnostic::new(
                span,
                "T010",
                "whole-family output has no captured declaration-compatible supplier",
            ));
        }
        let mut captured: Option<Borrowing> = None;
        for input in &candidates {
            let mut graph = input
                .family_graph
                .as_ref()
                .expect("family supplier")
                .clone();
            graph.called(contract.clone());
            if let Some(current) = &mut captured {
                current.merge(&graph);
            } else {
                captured = Some(graph);
            }
        }
        let mut graph = captured.expect("nonempty suppliers");
        for path in graph
            .families()
            .map(|(path, _)| path.to_vec())
            .collect::<Vec<_>>()
        {
            graph.locate_family(
                &path,
                [self.member_position(Position::Effect(
                    site.clone(),
                    crate::ir::capabilities::EffectPort::Declared(port.clone(), path.clone()),
                    crate::ir::capabilities::EffectPart::Outgoing,
                ))],
            );
        }
        for path in graph
            .components()
            .map(|(path, _)| path.to_vec())
            .collect::<Vec<_>>()
        {
            let suppliers = candidates
                .iter()
                .map(|input| {
                    (
                        input.source.clone(),
                        input
                            .family_graph
                            .as_ref()
                            .expect("family supplier")
                            .positions_at(&path)
                            .cloned()
                            .collect::<BTreeSet<_>>(),
                    )
                })
                .collect::<std::collections::BTreeMap<_, _>>();
            let sources = suppliers.values().flatten().cloned().collect();
            let position = self.member_position(Position::Effect(
                site.clone(),
                crate::ir::capabilities::EffectPort::Declared(port.clone(), path.clone()),
                crate::ir::capabilities::EffectPart::Outgoing,
            ));
            let value = if transported.contains(&position) {
                // The closed whole-tuple image is installed immediately after
                // invocation, before any output is observed or stored. Only
                // boundary metadata needs this marginal; constructing another
                // inventory image here would compute an unused weaker image.
                self.capabilities.supplied_value(&sources)
            } else {
                let image = self.member_position(Position::Effect(
                    site.clone(),
                    crate::ir::capabilities::EffectPort::Declared(port.clone(), path.clone()),
                    crate::ir::capabilities::EffectPart::Image,
                ));
                self.capabilities
                    .capture_value(image.clone(), &sources, |_| {});
                images.push((position.clone(), image.clone()));
                self.capabilities.value(&image).clone()
            };
            // DATA/guards/retention conjoin suppliers pointwise. Ready result
            // peers come from the public minimum, not private source Q.
            outgoing.push(super::capabilities::Outgoing {
                position: position.clone(),
                role: Some(super::capabilities::BoundaryRole::WholeFamily {
                    port: port.clone(),
                    parameter: *parameter,
                    suppliers,
                }),
                value,
                preserved: sources.clone(),
                sources,
                transport: Proof::yes(),
            });
            graph.locate(&path, [position]);
        }
        Ok(FamilyTransport {
            graph,
            outgoing,
            images,
        })
    }
}
