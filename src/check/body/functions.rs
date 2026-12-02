use super::FunctionChecker;
use super::preparation::CallOperand;
use crate::ast;
use crate::check::call_header::CallHeader;
use crate::ir::{
    Call, Expr, ExprKind, ParameterDefault, Passing, PreparedOperand, Ty, origins::Origin,
};
use crate::source::{Diagnostic, Result, Span};

fn forwarded_local(mut value: &Expr) -> Option<usize> {
    while let ExprKind::Move(inner) | ExprKind::Copy(inner) = &value.kind {
        value = inner;
    }
    if let ExprKind::Local(local) = value.kind {
        Some(local)
    } else {
        None
    }
}

fn literal_metadata(value: &Expr) -> bool {
    matches!(
        value.kind,
        ExprKind::Int(_)
            | ExprKind::NumericLiteral
            | ExprKind::Float(_)
            | ExprKind::Bool(_)
            | ExprKind::Unit
    )
}

fn policy_block_result(block: &crate::ir::Block) -> Option<(Option<(usize, &Expr)>, &Expr)> {
    use crate::ir::Stmt;
    let (statements, value) = match (block.statements.as_slice(), block.tail.as_deref()) {
        (statements, Some(tail)) => (statements, tail),
        (statements, None) => {
            let (Stmt::Return(value), before) = statements.split_last()? else {
                return None;
            };
            (before, value)
        }
    };
    match statements {
        [] => Some((None, value)),
        [
            Stmt::Let {
                local,
                value: saved,
            },
        ] => Some((Some((*local, saved)), value)),
        _ => None,
    }
}

fn policy_binding(arm: &crate::ir::Arm, tag: crate::ir::Tag) -> Option<usize> {
    use crate::ir::{MatchTest, PatternProjection};
    let [binding] = arm.bindings.as_slice() else {
        return None;
    };
    if arm.test != MatchTest::Variant(tag)
        || arm.guard.is_some()
        || binding.discard
        || binding.passing != Passing::Take
        || binding.projection != [PatternProjection::Variant(tag)]
        || arm.tests.iter().any(|test| {
            !test.projection.is_empty()
                || test.borrow.is_some()
                || test.kind != MatchTest::Variant(tag)
        })
    {
        return None;
    }
    Some(binding.local)
}

fn policy_payload(value: &Expr, tag: crate::ir::Tag) -> Option<&Expr> {
    let ExprKind::Construct {
        tag: output,
        payload: Some(payload),
    } = &value.kind
    else {
        return None;
    };
    (*output == tag).then_some(payload.as_ref())
}

fn policy_arm(arm: &crate::ir::Arm, tag: crate::ir::Tag) -> Option<(usize, &Expr)> {
    if !arm.body.statements.is_empty() {
        return None;
    }
    Some((
        policy_binding(arm, tag)?,
        policy_payload(arm.body.tail.as_deref()?, tag)?,
    ))
}

fn maps_error(body: &crate::ir::Block, input: usize, policy: usize) -> Option<()> {
    use crate::ir::{OperandStorage, Tag};
    let (saved, value) = policy_block_result(body)?;
    let ExprKind::Match {
        value,
        dereferences: 0,
        consuming: true,
        arms,
        ..
    } = &value.kind
    else {
        return None;
    };
    let local = match saved {
        Some((local, saved)) if forwarded_local(saved) == Some(input) => local,
        Some(_) => return None,
        None => input,
    };
    if arms.len() != 2 || forwarded_local(value) != Some(local) {
        return None;
    }
    for tag in [Tag::Ok, Tag::Err] {
        let arm = arms
            .iter()
            .find(|arm| arm.test == crate::ir::MatchTest::Variant(tag))?;
        let binding = policy_binding(arm, tag)?;
        let (saved, value) = policy_block_result(&arm.body)?;
        let payload = policy_payload(value, tag)?;
        let payload = match saved {
            Some((local, value)) if forwarded_local(payload) == Some(local) => value,
            Some(_) => return None,
            None => payload,
        };
        if tag == Tag::Ok {
            if forwarded_local(payload) != Some(binding) {
                return None;
            }
        } else {
            let ExprKind::Call {
                target: Call::Pointer(callee),
                args,
                ..
            } = &payload.kind
            else {
                return None;
            };
            let [arg] = args.as_slice() else { return None };
            if forwarded_local(callee) != Some(policy)
                || arg.storage != OperandStorage::Owned
                || forwarded_local(&arg.value) != Some(binding)
            {
                return None;
            }
        }
    }
    Some(())
}

impl FunctionChecker<'_> {
    pub(super) fn verify_declared_builtin(
        &self,
        body: &crate::ir::Block,
        span: Span,
    ) -> Result<()> {
        let signature = &self.program.signatures[self.function];
        let Some(declared) = signature.list_operation else {
            return Ok(());
        };
        // The declaration has the primitive contract before any body is checked.
        // Its emitted implementation must be that primitive on the original
        // inputs and cannot perform arbitrary code under the delegated effect.
        if let ([], Some(tail)) = (body.statements.as_slice(), body.tail.as_deref())
            && let ExprKind::Call {
                target: Call::Builtin(crate::ir::Builtin::ListOperation(operation)),
                args,
                delivery,
                ..
            } = &tail.kind
            && *operation == declared
            && delivery.is_empty()
            && args.len() == declared.arity()
            && args
                .iter()
                .enumerate()
                .all(|(id, arg)| forwarded_local(&arg.value) == Some(id))
            && (!matches!(
                declared,
                crate::ir::ListOperation::Pop { .. }
                    | crate::ir::ListOperation::Clear
                    | crate::ir::ListOperation::Remove { .. }
            ) || (args[0].storage == crate::ir::OperandStorage::Owned
                && matches!(&args[0].value.kind, ExprKind::Move(value)
                        if matches!(value.kind, ExprKind::Local(0)))))
        {
            return Ok(());
        }
        Err(Diagnostic::new(
            span,
            "T001",
            format!(
                "standard List.{} must delegate directly to its compiler primitive",
                signature.name
            ),
        ))
    }

    fn delegates_error_relay(
        &self,
        body: &crate::ir::Block,
        input: usize,
        policy: usize,
    ) -> Option<()> {
        use crate::{check::function_pointers::RelayResult, ir::OperandStorage};
        let (saved, value) = policy_block_result(body)?;
        let (input, value) = match saved {
            Some((id, saved)) if forwarded_local(saved) == Some(input) => (id, value),
            Some((id, saved)) if forwarded_local(value) == Some(id) => (input, saved),
            Some(_) => return None,
            None => (input, value),
        };
        let ExprKind::Call {
            target: Call::Function(function),
            args,
            delivery,
            ..
        } = &value.kind
        else {
            return None;
        };
        let callee = self.suppliers.relay(*function)?;
        if !matches!(callee.result, RelayResult::MapError) || args.len() != 2 {
            return None;
        }
        // Declaration coordinates, not written argument order. Each original
        // whole operand must be delivered to its corresponding role.
        [(callee.inputs[0], input), (callee.parameter, policy)]
            .into_iter()
            .all(|(slot, local)| {
                let operand = &args[delivery.get(slot).copied().unwrap_or(slot)];
                operand.storage == OperandStorage::Owned
                    && forwarded_local(&operand.value) == Some(local)
            })
            .then_some(())
    }

    pub(super) fn verify_policy_relay(&self, body: &crate::ir::Block, span: Span) -> Result<()> {
        use crate::check::function_pointers::RelayResult;
        let Some(relay) = self.suppliers.relay(self.function) else {
            return Ok(());
        };
        let policy = relay.parameter;
        fn forwarded(value: &Expr, index: usize) -> bool {
            forwarded_local(value) == Some(index)
        }
        use crate::ir::Stmt;
        fn ok_payload(value: &Expr) -> Option<&Expr> {
            match &value.kind {
                ExprKind::Construct {
                    tag: crate::ir::Tag::Ok,
                    payload: Some(payload),
                } => Some(payload.as_ref()),
                _ => None,
            }
        }
        fn unwrap_bool_propagation(value: &Expr) -> &Expr {
            match ok_payload(value) {
                Some(payload) if payload.ty == Ty::Bool => match &payload.kind {
                    ExprKind::Try { operand, plan } if plan.residual == crate::ir::Tag::Err => {
                        operand
                    }
                    _ => value,
                },
                _ => value,
            }
        }
        let call = match &relay.result {
            RelayResult::MapError => {
                return maps_error(body, relay.inputs[0], policy)
                    .or_else(|| self.delegates_error_relay(body, relay.inputs[0], policy))
                    .ok_or_else(|| {
                    Diagnostic::new(span, "T010", "conditional policy relay must forward Ok unchanged and call its callback once on the original Err")
                });
            }
            RelayResult::DiscardBool => match (body.statements.as_slice(), body.tail.as_deref()) {
                ([Stmt::Discard { value, .. }], Some(tail))
                    if ok_payload(tail)
                        .is_some_and(|payload| matches!(payload.kind, ExprKind::Unit)) =>
                {
                    match &value.kind {
                        ExprKind::Try { operand, plan } if plan.residual == crate::ir::Tag::Err => {
                            Some(operand.as_ref())
                        }
                        _ => None,
                    }
                }
                _ => None,
            },
            RelayResult::Same => {
                match (body.statements.as_slice(), body.tail.as_deref()) {
                    ([], tail) => tail.map(unwrap_bool_propagation),
                    ([Stmt::Return(value)], None) => Some(unwrap_bool_propagation(value)),
                    ([Stmt::Let { local, value }], Some(tail)) if forwarded(tail, *local) => {
                        Some(value)
                    }
                    // A scalar success can be unpacked with `?` and immediately
                    // rewrapped. Both paths publish exactly the callback result.
                    ([Stmt::Let { local, value }], Some(tail)) if value.ty == Ty::Bool => {
                        match (&value.kind, ok_payload(tail)) {
                            (ExprKind::Try { operand, plan }, Some(payload))
                                if plan.residual == crate::ir::Tag::Err
                                    && forwarded(payload, *local) =>
                            {
                                Some(operand.as_ref())
                            }
                            _ => None,
                        }
                    }
                    _ => None,
                }
            }
            RelayResult::Wrap(_) | RelayResult::Carry(_) => (|| {
                let (seed, matched) = match (body.statements.as_slice(), body.tail.as_deref()) {
                    ([], Some(tail)) => (None, tail),
                    ([Stmt::Return(value)], None) => (None, value),
                    ([Stmt::Let { local, value }], Some(tail)) => (Some((*local, value)), tail),
                    _ => return None,
                };
                let ExprKind::Match {
                    value,
                    dereferences: 0,
                    consuming: true,
                    arms,
                    ..
                } = &matched.kind
                else {
                    return None;
                };
                if arms.len() != 2
                    || ![crate::ir::Tag::Ok, crate::ir::Tag::Err]
                        .into_iter()
                        .all(|tag| {
                            arms.iter().any(|arm| {
                                arm.test == crate::ir::MatchTest::Variant(tag)
                                    && match &relay.result {
                                        RelayResult::Carry(fields) => self
                                            .verify_carried_policy_arm(
                                                arm,
                                                tag,
                                                fields[tag.number()],
                                                policy,
                                            ),
                                        RelayResult::Wrap(paths) => {
                                            self.verify_policy_arm(arm, tag, &paths[tag.number()])
                                        }
                                        _ => unreachable!(),
                                    }
                            })
                        })
                {
                    return None;
                }
                match seed {
                    Some((local, call)) if forwarded(value, local) => Some(call),
                    None => Some(value.as_ref()),
                    _ => None,
                }
            })(),
        };
        let valid = call.is_some_and(|call| {
            let ExprKind::Call {
                target: Call::Pointer(callee),
                args,
                ..
            } = &call.kind
            else {
                return false;
            };
            let mut inputs = relay.inputs.iter().copied();
            if matches!(relay.result, RelayResult::Carry(_)) {
                let [arg] = args.as_slice() else {
                    return false;
                };
                if !forwarded(callee, policy) || arg.storage != crate::ir::OperandStorage::Owned {
                    return false;
                }
                return inputs.any(|i| {
                    forwarded(&arg.value, i) && self.check_carried_policy_inputs(body, i, policy)
                });
            }
            forwarded(callee, policy)
                && args.len() == relay.inputs.len()
                && args.iter().zip(inputs).all(|(arg, i)| {
                    arg.storage == crate::ir::OperandStorage::Owned && forwarded(&arg.value, i)
                })
        });
        if !valid {
            return Err(Diagnostic::new(
                span,
                "T010",
                "opaque policy output currently requires forwarding the owned parameters directly to the callback and returning or wrapping its result",
            ));
        }
        Ok(())
    }

    fn check_carried_policy_inputs(
        &self,
        body: &crate::ir::Block,
        consumed: usize,
        policy: usize,
    ) -> bool {
        use crate::ir::Stmt;
        let Some(tail) = body.tail.as_deref().or(match body.statements.as_slice() {
            [Stmt::Return(value)] => Some(value),
            _ => None,
        }) else {
            return false;
        };
        let ExprKind::Match { arms, .. } = &tail.kind else {
            return false;
        };
        for arm in arms {
            let Some(ExprKind::Construct {
                payload: Some(payload),
                ..
            }) = arm.body.tail.as_deref().map(|tail| &tail.kind)
            else {
                return false;
            };
            let ExprKind::Record { fields } = &payload.kind else {
                return false;
            };
            let sources = fields
                .iter()
                .filter_map(|(_, operand)| forwarded_local(&operand.value))
                .filter(|local| *local != arm.bindings[0].local)
                .collect::<std::collections::BTreeSet<_>>();
            if sources
                != (0..self.program.signatures[self.function].params.len())
                    .filter(|i| *i != policy && *i != consumed)
                    .collect()
            {
                return false;
            }
        }
        true
    }

    fn verify_carried_policy_arm(
        &self,
        arm: &crate::ir::Arm,
        tag: crate::ir::Tag,
        owners: [usize; 3],
        policy: usize,
    ) -> bool {
        let Some((local, payload)) = policy_arm(arm, tag) else {
            return false;
        };
        let ExprKind::Record { fields } = &payload.kind else {
            return false;
        };
        let mut unique = std::collections::BTreeSet::new();
        for (field, operand) in fields {
            let value = &operand.value;
            if owners.contains(field) {
                let Some(source) = forwarded_local(value) else {
                    return false;
                };
                if !(source == local
                    || (source < self.program.signatures[self.function].params.len()
                        && source != policy))
                    || !unique.insert(source)
                {
                    return false;
                }
            } else if !literal_metadata(value) {
                return false;
            }
        }
        unique.len() == 3 && unique.contains(&local)
    }

    fn verify_policy_arm(
        &self,
        arm: &crate::ir::Arm,
        tag: crate::ir::Tag,
        path: &[crate::ir::borrowing::Component],
    ) -> bool {
        use crate::ir::borrowing::Component;
        let Some((local, mut owner)) = policy_arm(arm, tag) else {
            return false;
        };
        for field in path {
            let (Component::Field(index), ExprKind::Record { fields }) = (field, &owner.kind)
            else {
                return false;
            };
            let mut next = None;
            for (field, operand) in fields {
                let value = &operand.value;
                if field == index {
                    next = Some(value);
                } else if !literal_metadata(value) {
                    return false;
                }
            }
            let Some(next) = next else {
                return false;
            };
            owner = next;
        }
        forwarded_local(owner) == Some(local)
    }

    pub(super) fn function_value(&mut self, span: Span) -> Result<Expr> {
        let facts = self
            .typing
            .function_value(span)
            .expect("resolved named function value")
            .clone();
        let application = self.typing.type_use(span).clone();
        self.admit_type_use(&application)?;
        if self
            .program
            .traits
            .bound_relays
            .contains_key(&facts.function)
        {
            return Err(Diagnostic::new(
                span,
                "T010",
                "function values of bound method relays are not supported yet",
            ));
        }
        let header = CallHeader::new(
            self.program,
            facts.function,
            facts.types.clone(),
            facts.origins.clone(),
        );
        if let Some(crate::ir::traits::WritableReceiver::Projected(effect)) =
            header.writable_receiver
            && effect.independent_shared.is_some()
        {
            let Ty::Reference { referent, .. } = header.ty(&header.signature.params[0].ty) else {
                unreachable!("projected formatter's shared input");
            };
            if self.program.contains_borrow(&referent) {
                return Err(Diagnostic::new(
                    span,
                    "T010",
                    "a projected writer function value needs a loan-free shared value",
                ));
            }
        }
        if facts
            .types
            .iter()
            .any(crate::check::callable::free_invocation_origins)
        {
            return Err(Diagnostic::new(
                span,
                "T010",
                "function-value type arguments cannot depend on a fresh invocation origin",
            ));
        }
        self.admit_prefix(&header, facts.prefix, span)?;
        // Expression facts include the contextual destination. Formation must
        // retain the producer's independent contract until adaptation is proved.
        let ty = application.application.ty;
        self.require_pointer_outputs(&header, &ty, span)?;
        Ok(self.expression(
            ty,
            ExprKind::Function {
                function: facts.function,
                types: facts.types,
                origins: facts.origins,
            },
            span,
        ))
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "checked call vectors and source operands"
    )]
    pub(super) fn function_call(
        &mut self,
        id: usize,
        types: Vec<Ty>,
        origins: Vec<Origin>,
        prefix: Option<Ty>,
        receiver: Option<(Expr, Span)>,
        args: &[ast::Expr],
        slots: Vec<usize>,
        span: Span,
    ) -> Result<Expr> {
        let header = CallHeader::new(self.program, id, types, origins);
        self.admit_call_contract(&header, prefix, span)?;
        if let Some(relay) = self.step_relay()
            && self.program.traits.bound_relays.contains_key(&id)
        {
            self.admit_step_forwarding(relay, &header, span)?;
            return self.prepare_sealed_step(
                header,
                Call::Function(id),
                receiver,
                args,
                slots,
                span,
                relay,
            );
        }
        self.prepared_call(header, Call::Function(id), receiver, args, slots, span)
    }

    pub(super) fn admit_call_contract(
        &mut self,
        header: &CallHeader<'_>,
        prefix: Option<Ty>,
        span: Span,
    ) -> Result<()> {
        for (longer, shorter) in header.requirements() {
            self.inference.require(longer, shorter);
        }
        self.admit_prefix(header, prefix, span)
    }

    fn admit_prefix(
        &mut self,
        header: &CallHeader<'_>,
        prefix: Option<Ty>,
        span: Span,
    ) -> Result<()> {
        if let Some(prefix) = prefix {
            let target = header.ty(&self
                .program
                .implementation_target(header.function())
                .expect("associated implementation"));
            if !self.inference.applications(
                self.program,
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
        Ok(())
    }

    fn require_pointer_outputs(
        &mut self,
        header: &CallHeader<'_>,
        ty: &Ty,
        span: Span,
    ) -> Result<()> {
        use crate::ir::{borrowing::Leaf, capabilities::Port};
        let Ty::FunctionPointer(contract) = ty else {
            unreachable!("checked function value type")
        };
        if crate::check::function_pointers::has_family_result(self.program, contract) {
            return Err(Diagnostic::new(
                span,
                "T010",
                "function item adaptation is not supported for a pointer with a still-opaque result family",
            ));
        }
        let actual = crate::ir::Signature::pointer(contract);
        let mut ports = self
            .program
            .returnable_borrow_leaves(&actual.result)
            .into_iter()
            .map(|(path, leaf)| (Port::Result(path), leaf.ty()))
            .collect::<Vec<_>>();
        ports.extend(
            self.program
                .writable_slots(&actual)
                .into_iter()
                .map(|(source, ty)| (Port::Slot(source), ty)),
        );
        if ports.is_empty() {
            return Ok(());
        }
        // Whole, owned inputs only. A single active result family can
        // publish its concrete descriptor leaves using its checked
        // publication fact. The pointer call still accounts for all inputs
        // and their possible cleanup, not just this item's formal suppliers.
        let signature = header.signature;
        let supplies = |ty: &Ty| signature.params.iter().any(|input| &input.ty == ty);
        let whole_paths = if signature
            .params
            .iter()
            .all(|input| matches!(input.ty, Ty::Parameter(_)))
        {
            self.pointer_family_paths(&signature.result, &supplies)
        } else {
            vec![]
        };
        let mut declared = self
            .program
            .borrow_leaves(&header.signature.result)
            .into_iter()
            .filter_map(|(path, leaf)| match leaf {
                Leaf::Descriptor(ty) => Some((Port::Result(path), ty)),
                Leaf::Family(_) => None,
            })
            .collect::<std::collections::BTreeMap<_, _>>();
        declared.extend(
            self.program
                .writable_slots(header.signature)
                .into_iter()
                .filter(|(_, ty)| ty.borrow().is_some())
                .map(|(source, ty)| (Port::Slot(source), ty)),
        );
        let mut whole_results = std::collections::BTreeSet::new();
        for (port, ty) in ports {
            let access = ty.borrow().expect("admitted finite descriptor output").1;
            let exact_descriptor = declared
                .get(&port)
                .is_some_and(|ty| ty.borrow().is_some_and(|(_, declared)| declared == access));
            if port.finite() && exact_descriptor {
                continue;
            }
            if port.finite()
                && let Port::Result(path) = &port
                && let Some(whole) = whole_paths.iter().find(|whole| path.starts_with(whole))
            {
                whole_results.insert(Port::Result(whole.clone()));
            } else {
                return Err(Diagnostic::new(
                    span,
                    "T010",
                    "borrowed function-value outputs require checked descriptor ports; opaque-family and repeated output adaptation is not supported yet",
                ));
            }
        }
        use crate::check::authority::{
            Access, Requirement,
            proof::{Fact, Proof},
        };
        for port in whole_results {
            self.proofs.accesses.push(Access {
                kind: Requirement::Family,
                permission: Proof::fact(Fact::Family(crate::ir::borrowing::FamilyContract {
                    function: header.function(),
                    port,
                    exposure: crate::ir::borrowing::Exposure::Full,
                })),
                span,
            });
        }
        Ok(())
    }

    // Peel record shells with one borrowing field and ordinary metadata.
    // The top-level Result keeps its arms disjoint. Coexisting borrowing
    // fields and repeated paths still need a joint publication proof.
    fn pointer_family_paths(
        &self,
        result: &Ty,
        supplies: &impl Fn(&Ty) -> bool,
    ) -> Vec<Vec<crate::ir::borrowing::Component>> {
        use crate::ir::borrowing::Component;
        let alternatives = match result {
            Ty::Result(ok, error) => vec![
                (vec![Component::Variant(0)], ok.as_ref().clone()),
                (vec![Component::Variant(1)], error.as_ref().clone()),
            ],
            result => vec![(vec![], result.clone())],
        };
        let mut paths = vec![];
        for (mut path, mut ty) in alternatives {
            while let Ty::Record(id, _) = &ty {
                if self.program.destructor(&ty).is_some() {
                    break;
                }
                let mut field = None;
                for index in 0..self.program.records[*id].fields.len() {
                    let child = self.program.field_type(&ty, index);
                    if self.program.contains_borrow(&child) {
                        if field.is_some() {
                            return vec![];
                        }
                        field = Some((index, child));
                    } else if self.program.needs_drop(&child) {
                        return vec![];
                    }
                }
                let Some((index, child)) = field else { break };
                ty = child;
                path.push(Component::Field(index));
            }
            if matches!(ty, Ty::Parameter(_)) && supplies(&ty) {
                paths.push(path);
            } else if self.program.contains_borrow(&ty) {
                // Do not combine this bounded proof with a descriptor or
                // opaque result outside the supported shell.
                return vec![];
            }
        }
        paths
    }

    pub(super) fn prepared_call(
        &mut self,
        mut header: CallHeader<'_>,
        target: Call,
        receiver: Option<(Expr, Span)>,
        args: &[ast::Expr],
        slots: Vec<usize>,
        span: Span,
    ) -> Result<Expr> {
        let signature = header.signature;
        // This primitive uses the user's operation span for bounds failures.
        // Selection still comes from the checked standard declaration; a
        // function pointer to the method enters its ordinary forwarding body.
        let target = match (&target, signature.list_operation) {
            (Call::Function(_), Some(operation @ crate::ir::ListOperation::Remove { .. })) => {
                Call::Builtin(crate::ir::Builtin::ListOperation(operation))
            }
            _ => target,
        };
        let base = self.active_arguments.len();
        let mut values = Vec::new();
        let mut stopped = false;
        let mut isolated = None;
        let mut staged_preparations = Vec::new();
        let first = usize::from(receiver.is_some());
        let slot_of = |index| {
            if index < first {
                0
            } else {
                slots.get(index - first).copied().unwrap_or(index)
            }
        };
        let written = receiver
            .map(|(receiver, site)| (0, Err((receiver, site))))
            .into_iter()
            .chain(
                args.iter()
                    .enumerate()
                    .map(|(index, arg)| (slot_of(first + index), Ok(arg))),
            );
        let mut delivery = if slots.is_empty() {
            vec![]
        } else {
            vec![0; signature.params.len()]
        };
        for (index, (parameter_id, operand)) in written.enumerate() {
            if !delivery.is_empty() {
                delivery[parameter_id] = index;
            }
            let parameter = &signature.params[parameter_id];
            if stopped && isolated.is_none() {
                isolated = Some((self.hypothetical(), values.len()));
            }
            let contextual = header.ty(&parameter.ty);
            let (value, staged) = if let Err((value, receiver_span)) = operand {
                (
                    self.prepare_receiver(value, &contextual, receiver_span)?,
                    false,
                )
            } else {
                self.prepare_written_argument(
                    operand.ok().expect("written operand"),
                    &mut staged_preparations,
                )?
            };
            let (ty, value_span) = self.call_operand_type(&value);
            let ty = ty.clone();
            if self.program.inhabited(&ty) && !self.inference.numeric_compatible(&ty, &contextual) {
                return Err(self.mismatch(value_span, &self.inference.ty(&ty), &contextual));
            }
            if let CallOperand::Value(actual) = &value {
                self.inference.infer_pointer_application_origins(
                    self.program,
                    &actual.ty,
                    &contextual,
                    &self.program.signatures[self.function].bounds,
                );
                self.expect(actual, &contextual)?;
                self.retain_origin_evidence(&actual.ty, &actual.borrowing, false);
            } else if !self.compatible_contents(&ty, &Default::default(), &contextual, false) {
                return Err(self.mismatch(value_span, &ty, &contextual));
            }
            if self.program.inhabited(&ty) {
                if !self.inference.applications(
                    self.program,
                    &ty,
                    &contextual,
                    false,
                    &self.program.signatures[self.function].bounds,
                ) {
                    return Err(Diagnostic::new(
                        value_span,
                        "B003",
                        "borrow-containing applications require invariant origins",
                    ));
                }
                // Keep evidence for the call's variables even for ordinary root
                // descriptors, whose local slots may independently shorten later.
                if let CallOperand::Value(actual) = &value {
                    for input in self.input_descriptors(
                        parameter_id,
                        Passing::Take,
                        &parameter.ty,
                        actual.as_ref().into(),
                    ) {
                        if let Some((origin, _)) = input.ty.borrow()
                            && !input.inactive
                        {
                            self.supply_origin(header.origin(origin), input.positions);
                        }
                    }
                }
            }
            if let CallOperand::Reserved(index) = &value {
                self.admit_reserved_call_origin(*index, &contextual);
            }
            self.validate_inference(value_span)?;
            let value = match value {
                CallOperand::Value(value) if !staged => {
                    CallOperand::Value(Box::new(self.own_argument(*value)?))
                }
                prepared => prepared,
            };
            stopped |= !self.program.inhabited(&ty);
            values.push(value);
        }
        let mut values = self.unpack_call_operands(base, values);
        if let Some((scope, start)) = isolated {
            self.finish_hypothetical_operands(
                scope,
                values[start..].iter_mut().map(|operand| &mut operand.value),
                span,
            )?;
        }
        if stopped {
            self.active_arguments.truncate(base);
            return Ok(self.invocation(target, values, Ty::Never, span));
        }
        for &slot in slots.iter().skip(args.len()) {
            let param = &signature.params[slot];
            let default = param.default.as_ref().expect("checked omitted argument");
            let ty = header.ty(&param.ty);
            let value = match default {
                ParameterDefault::Scalar(value) => {
                    self.expression(ty, value.expression_kind(), span)
                }
                ParameterDefault::View(bytes) => {
                    self.static_view(ty, bytes.clone(), span, Some(slot))
                }
            };
            delivery[slot] = values.len();
            values.push(PreparedOperand {
                value,
                storage: crate::ir::OperandStorage::Owned,
            });
        }
        self.activate_call_operands(&mut values)?;
        for requirement in &header.activation_types {
            self.inference.require_type(requirement, span);
        }
        self.deliver_staged_arguments(staged_preparations);
        let argument_at = |slot| delivery.get(slot).copied().unwrap_or(slot);
        for (id, parameter) in signature.params.iter().enumerate() {
            let operand = &values[argument_at(id)];
            for input in
                self.input_descriptors(id, Passing::Take, &parameter.ty, (&operand.value).into())
            {
                if let Some((origin, _)) = input.ty.borrow()
                    && !input.inactive
                {
                    self.supply_origin(header.origin(origin), input.positions);
                }
            }
        }
        self.validate_inference(span)?;
        for origin in &mut header.origins {
            *origin = self.inference.resolve(*origin);
        }
        let values = values
            .into_iter()
            .enumerate()
            .map(|(index, operand)| {
                self.coerce_call_operand(operand, &header.ty(&signature.params[slot_of(index)].ty))
            })
            .collect::<crate::source::Result<Vec<_>>>()?;
        let output_ty = header.ty(&signature.result);
        let invoked = values
            .iter()
            .all(|operand| self.program.inhabited(&operand.value.ty));
        if invoked && signature.list_operation.is_none() {
            // A terminal result can still perform writes before it stops.
            self.check_drop_call(&values, span)?;
        }
        if header.defers_relay_effects() || !invoked || !self.program.inhabited(&output_ty) {
            self.active_arguments.truncate(base);
            let mut invocation = self.invocation(target, values, output_ty, span);
            if let ExprKind::Call {
                origins: actual,
                types,
                delivery: order,
                ..
            } = &mut invocation.kind
            {
                *actual = header.origins;
                *types = header.types;
                *order = delivery;
            }
            return Ok(invocation);
        }
        // Activation transferred the operands. Only enclosing calls still
        // reserve them; this call's prepared copies are not extra owners while
        // its checked effects (including destruction) run.
        self.active_arguments.truncate(base);
        let result = if let Some(operation) = signature.list_operation {
            self.list_operation(
                operation,
                &values[argument_at(0)].value,
                (operation.arity() == 2).then(|| &values[argument_at(1)].value),
                &output_ty,
                span,
            )?
        } else {
            let operands = (0..values.len())
                .map(|slot| super::inputs::Operand::from(&values[argument_at(slot)].value))
                .collect::<Vec<_>>();
            let callable_operand = match &target {
                Call::Pointer(callee) => Some(callee.as_ref()),
                _ => header
                    .declaration
                    .and_then(|declaration| self.suppliers.relay(declaration))
                    .filter(|relay| {
                        matches!(
                            relay.result,
                            crate::check::function_pointers::RelayResult::MapError
                        )
                    })
                    .map(|relay| &values[argument_at(relay.parameter)].value),
            };
            let site = crate::ir::capabilities::CallSite::Source(span);
            if let Some(result) = self.bound_call_effects(&header, &operands, &site, &output_ty)? {
                result
            } else {
                self.function_effects(&header, &operands, &site, callable_operand)?
            }
        };
        let mut invocation = self.invocation(target, values, output_ty, span);
        if let ExprKind::Call {
            origins: actual,
            types,
            delivery: order,
            ..
        } = &mut invocation.kind
        {
            *actual = header.origins;
            *types = header.types;
            *order = delivery;
        }
        invocation.borrowing = result;
        self.capture_referents(&invocation.ty, &invocation.borrowing, span, true);
        // A completed source call no longer observes its internal hook and
        // preparation history. Keep current storage, the result and every
        // enclosing preparation, including their transitive dependencies.
        let mut current = self.snapshot();
        current.retain_current(
            self.context_roots(self.active_arguments.len(), self.active_values.len()),
            &invocation.borrowing,
        );
        self.restore(current);
        Ok(invocation)
    }
}
