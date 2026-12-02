use super::{BuiltinHeader, Call, CallHeader, Elaborator, Receiver, Symbol};
use crate::{
    ast,
    ir::{Builtin, Ty, TypeVariable, origins::Origin, parameters::TypeRequirement},
    source::{Diagnostic, Result, Span},
};
use std::collections::BTreeSet;

fn uses_pending_projection(ty: &Ty, pending: &BTreeSet<TypeVariable>) -> bool {
    !pending.is_empty()
        && (matches!(ty, Ty::TypeVariable(variable) if pending.contains(variable))
            || ty
                .terms()
                .any(|term| uses_pending_projection(term, pending)))
}

fn argument_slots(
    params: &[crate::ir::Param],
    first: usize,
    arity: usize,
    labels: &[(usize, String, Span)],
    span: Span,
) -> Result<Vec<usize>> {
    if labels.is_empty() && params.iter().all(|param| param.default.is_none()) {
        return Ok(vec![]);
    }
    let positional = labels.first().map_or(arity, |(index, _, _)| *index);
    if first + positional > params.len() {
        return Err(Diagnostic::new(
            span,
            "T001",
            format!("too many positional arguments: found {positional}"),
        ));
    }
    let mut slots: Vec<_> = (first..first + arity).collect();
    let mut seen = vec![false; params.len()];
    seen[..first + positional].fill(true);
    for (argument, label, site) in labels {
        let slot = params
            .iter()
            .position(|param| param.name == *label)
            .ok_or_else(|| {
                Diagnostic::new(*site, "T001", format!("unknown argument label `{label}`"))
            })?;
        if std::mem::replace(&mut seen[slot], true) {
            return Err(Diagnostic::new(
                *site,
                "T001",
                format!("argument `{label}` is already supplied"),
            ));
        }
        slots[*argument] = slot;
    }
    for (slot, (param, supplied)) in params.iter().zip(seen).enumerate() {
        if !supplied {
            if param.default.is_none() {
                return Err(Diagnostic::new(
                    span,
                    "T001",
                    format!("missing argument `{}`", param.name),
                ));
            }
            // Append omitted constants after written operands, in slot order.
            slots.push(slot);
        }
    }
    Ok(slots)
}

fn require_positional(labels: &[(usize, String, Span)]) -> Result<()> {
    if let Some((_, _, label)) = labels.first() {
        Err(Diagnostic::new(
            *label,
            "T001",
            "this callable does not publish argument labels",
        ))
    } else {
        Ok(())
    }
}

impl Elaborator<'_> {
    fn value_call(
        &mut self,
        callee: &ast::Expr,
        args: &[ast::Expr],
        labels: &[(usize, String, Span)],
        span: Span,
        expected: Option<&Ty>,
        admitted: bool,
    ) -> Result<Ty> {
        let ty = self.expr(callee, None, true, admitted)?;
        self.close_ready_pointers()?;
        let ty = self.resolved(&ty);
        if matches!(ty, Ty::TypeVariable(_)) {
            for arg in args {
                self.expr(arg, None, false, admitted)?;
            }
            return Ok(self.deferred(span));
        }
        if let Some(member) = self.values.names.callable_member(&ty) {
            return self.function_call(
                member.function,
                None,
                None,
                Some((ty, Receiver::Value(callee.span), None)),
                args,
                labels,
                span,
                expected,
                admitted,
            );
        }
        require_positional(labels)?;
        let mut candidate = &ty;
        while let Ty::Reference { referent, .. } = candidate {
            candidate = referent;
        }
        if let Ty::Parameter(subject) = candidate {
            let requirements =
                &self.values.program.signatures[self.values.function].type_requirements;
            let mut domains = requirements
                .iter()
                .filter_map(|requirement| match requirement {
                    TypeRequirement::Callable {
                        ty,
                        contract,
                        access,
                    } if ty == candidate => {
                        let Ty::FunctionPointer(contract) = contract.as_ref() else {
                            unreachable!("checked shared callable contract");
                        };
                        Some((contract.as_ref(), *access))
                    }
                    _ => None,
                });
            if let Some(domain) = domains.next() {
                if domains.any(|other| other != domain) {
                    return Err(Diagnostic::new(
                        span,
                        "T010",
                        "a call needs one callable contract",
                    ));
                }
                return self.bounded_callable_call(
                    *subject,
                    &ty,
                    (domain.0.clone(), domain.1),
                    args,
                    span,
                    admitted,
                );
            }
        }
        if crate::check::invocation::pending(&ty) {
            let Ty::FunctionPointer(contract) = &ty else {
                unreachable!("pending pointer")
            };
            for (arg, expected) in args.iter().zip(&contract.params) {
                self.prepare_call_input(arg.span, expected);
            }
            for (index, arg) in args.iter().enumerate() {
                if let Some(expected) = contract.params.get(index) {
                    self.call_input(arg, expected, admitted)?;
                } else {
                    self.expr(arg, None, false, admitted)?;
                }
            }
            if let Some(expected) = expected {
                self.defer_hint(contract.result.clone(), expected.clone(), span);
            }
            return Ok(self.deferred_result(contract.result.clone(), span));
        }
        let origins = match &ty {
            Ty::FunctionPointer(contract) => (0..contract.origin_count)
                .map(|index| {
                    let binder = crate::ir::origins::Origin::Bound { depth: 0, index };
                    if contract
                        .bounds
                        .outlives(binder, crate::ir::origins::Origin::Static)
                    {
                        crate::ir::origins::Origin::Static
                    } else {
                        crate::ir::origins::Origin::inferred(self.values.function, span, index)
                    }
                })
                .collect::<Vec<_>>(),
            _ => vec![],
        };
        let (params, result, mut continuing) = match &ty {
            Ty::FunctionPointer(contract) => {
                let opened = contract.open(&origins);
                let obligations = crate::check::type_application::Obligations {
                    requirements: opened.bounds,
                    ..Default::default()
                };
                let application = crate::check::value_types::TypeUse {
                    span,
                    application: crate::check::type_application::TypeApplication {
                        ty: opened.result.clone(),
                        arguments: vec![],
                        type_requirements: opened.type_requirements,
                        obligations,
                    },
                    context: None,
                };
                self.prepare_use(&application)?;
                self.facts.uses.insert(span, application);
                (opened.params, opened.result, true)
            }
            _ if self.inhabited(&ty) == Some(false) => (vec![], Ty::Never, false),
            _ => {
                return Err(Diagnostic::new(
                    callee.span,
                    "T001",
                    "value is not a function pointer",
                ));
            }
        };
        if continuing && params.len() != args.len() {
            return Err(Diagnostic::new(
                span,
                "T001",
                format!(
                    "function pointer expects {} argument(s), found {}",
                    params.len(),
                    args.len()
                ),
            ));
        }
        for (arg, expected) in args.iter().zip(&params) {
            self.prepare_call_input(arg.span, expected);
        }
        let mut unknown = false;
        for (index, arg) in args.iter().enumerate() {
            let contextual = params.get(index);
            let actual = if let Some(contextual) = contextual {
                self.call_input(arg, contextual, admitted && continuing)?
            } else {
                self.expr(arg, None, false, admitted && continuing)?
            };
            unknown |= self.inhabited(&actual).is_none();
            continuing &= self.inhabited(&actual) != Some(false);
        }
        self.facts.calls.insert(span, Call::Pointer { origins });
        if !continuing {
            Ok(Ty::Never)
        } else if unknown {
            if let Some(expected) = expected {
                self.defer_hint(result.clone(), expected.clone(), span);
            }
            Ok(self.deferred_result(result, span))
        } else {
            Ok(result)
        }
    }

    fn bounded_callable_call(
        &mut self,
        subject: crate::ir::parameters::TypeParameter,
        receiver: &Ty,
        (mut contract, access): (crate::ir::PointerContract, crate::ir::loans::Access),
        args: &[ast::Expr],
        span: Span,
        admitted: bool,
    ) -> Result<Ty> {
        if contract.params.len() != args.len() {
            return Err(Diagnostic::new(
                span,
                "T001",
                "wrong number of callable arguments",
            ));
        }
        if !matches!(receiver, Ty::Reference { access: actual, referent, .. }
            if *actual == access && **referent == Ty::Parameter(subject))
        {
            let access = match access {
                crate::ir::loans::Access::Shared => "ref",
                crate::ir::loans::Access::Exclusive => "mut",
            };
            return Err(Diagnostic::new(
                span,
                "T010",
                format!("this bounded call currently requires a {access} F receiver"),
            ));
        }
        // Use the existing descriptor's validity, including if a later
        // argument exits. Only the contract's written inputs open fresh origins.
        contract.params.insert(0, receiver.shift_bound_origins(1));
        let origins = (0..contract.origin_count)
            .map(|index| {
                let binder = Origin::Bound { depth: 0, index };
                if contract.bounds.outlives(binder, Origin::Static) {
                    Origin::Static
                } else {
                    Origin::inferred(self.values.function, span, index)
                }
            })
            .collect::<Vec<_>>();
        let opened = contract.open(&origins);
        let application = crate::check::value_types::TypeUse {
            span,
            application: crate::check::type_application::TypeApplication {
                ty: opened.result.clone(),
                arguments: opened.params.clone(),
                type_requirements: opened.type_requirements,
                obligations: crate::check::type_application::Obligations {
                    requirements: opened.bounds,
                    ..Default::default()
                },
            },
            context: None,
        };
        self.prepare_use(&application)?;
        self.facts.uses.insert(span, application);
        let target = &opened.params[0];
        let receiver = self.receiver_type(receiver, target, span)?;
        self.constrain(&receiver, target, span)?;
        let mut continuing = self.inhabited(&receiver) != Some(false);
        let mut unknown = self.inhabited(&receiver).is_none();
        for (arg, ty) in args.iter().zip(&opened.params[1..]) {
            self.prepare_call_input(arg.span, ty);
        }
        for (arg, ty) in args.iter().zip(&opened.params[1..]) {
            let actual = self.call_input(arg, ty, admitted && continuing)?;
            unknown |= self.inhabited(&actual).is_none();
            continuing &= self.inhabited(&actual) != Some(false);
        }
        self.facts.calls.insert(
            span,
            Call::Callable {
                subject: subject.index,
                contract: Box::new(contract),
                origins,
            },
        );
        if !continuing {
            Ok(Ty::Never)
        } else if unknown {
            Ok(self.deferred_result(opened.result, span))
        } else {
            Ok(opened.result)
        }
    }

    pub(super) fn call(
        &mut self,
        callee: &ast::Expr,
        args: &[ast::Expr],
        labels: &[(usize, String, Span)],
        span: Span,
        expected: Option<&Ty>,
        admitted: bool,
    ) -> Result<Ty> {
        let positional_only = || require_positional(labels);
        if !self.classify_brackets(callee)? {
            for argument in args {
                self.expr(argument, None, true, admitted)?;
            }
            return Ok(self.deferred(span));
        }
        if self.facts.indices.contains(&callee.span) {
            return self.value_call(callee, args, labels, span, expected, admitted);
        }
        if let ast::ExprKind::ContextualCase(name) = &callee.kind {
            positional_only()?;
            return self.contextual_case(name, Some(args), span, expected, admitted);
        }
        if let Some(path) = callee.path()
            && self.flow.local(callee).is_none()
        {
            if path.names.len() == 1
                && let Some(builtin @ (Builtin::Replace | Builtin::Swap)) =
                    Builtin::free_function(&path.names[0])
            {
                positional_only()?;
                let explicit = path.arguments(1, span)?;
                if args.len() != 2 {
                    return Err(Diagnostic::new(
                        span,
                        "T001",
                        "exchange requires two arguments",
                    ));
                }
                let annotation = match explicit {
                    None => None,
                    Some([ast::TypeArg::Type(ty)]) => Some(self.local_type(ty)?),
                    Some(_) => {
                        return Err(Diagnostic::new(
                            span,
                            "T001",
                            "exchange requires one type argument",
                        ));
                    }
                };
                if let Some([ast::TypeArg::Type(syntax)]) = explicit {
                    self.facts
                        .uses
                        .insert(span, self.facts.type_use(syntax.span).clone());
                }
                let referent = annotation
                    .clone()
                    .unwrap_or_else(|| self.components.variable(TypeVariable::Call(span, 0)));
                let target = Ty::Reference {
                    origin: crate::ir::origins::Origin::inferred(
                        self.values.function,
                        args[0].span,
                        0,
                    ),
                    access: crate::ir::loans::Access::Exclusive,
                    referent: Box::new(referent.clone()),
                };
                let left = self.expr(&args[0], Some(&target), true, admitted)?;
                self.select_call_reborrow(&args[0], &left);
                let continuing = self.inhabited(&left) != Some(false);
                if continuing {
                    self.constrain_shape(&left, &target, args[0].span)?;
                }
                let right_context = if matches!(builtin, Builtin::Swap) {
                    Ty::Reference {
                        origin: crate::ir::origins::Origin::inferred(
                            self.values.function,
                            args[1].span,
                            0,
                        ),
                        access: crate::ir::loans::Access::Exclusive,
                        referent: Box::new(referent.clone()),
                    }
                } else {
                    referent.clone()
                };
                let right =
                    self.expr(&args[1], Some(&right_context), true, admitted && continuing)?;
                if matches!(builtin, Builtin::Swap) {
                    self.select_call_reborrow(&args[1], &right);
                }
                let output = if matches!(builtin, Builtin::Replace) {
                    self.resolved(&referent)
                } else {
                    Ty::Unit
                };
                let output = if !continuing || self.inhabited(&right) == Some(false) {
                    Ty::Never
                } else if self.inhabited(&left).is_none() || self.inhabited(&right).is_none() {
                    self.deferred_result(output, span)
                } else {
                    output
                };
                self.facts.calls.insert(
                    span,
                    Call::Exchange {
                        builtin,
                        annotation,
                    },
                );
                return Ok(output);
            }
            if let Some((builtin, application)) = self.values.associated_builtin(&path, callee)? {
                positional_only()?;
                if let Some(application) = &application {
                    self.prepare_use(application)?;
                }
                let context = if matches!(builtin, Builtin::List) {
                    // The applied type fixes the constructor result. Context may
                    // fill holes even when this expression need not supply a value.
                    let prefix = &application.as_ref().expect("List prefix").application.ty;
                    if let Some(expected) = expected {
                        self.infer_producer_arguments(prefix.clone(), expected, span, false)?;
                    }
                    Some(prefix)
                } else {
                    expected
                };
                let output = self.builtin(builtin, None, args, span, context, admitted)?;
                if let Some(mut application) = application {
                    if matches!(builtin, Builtin::ValidateText) {
                        let Call::Builtin { header, .. } = self.facts.call(span) else {
                            unreachable!("associated builtin contract")
                        };
                        let Ty::Result(text, _) = &header.output else {
                            unreachable!("validation result")
                        };
                        application.context = Some(crate::check::value_types::Context {
                            expected: *text.clone(),
                            message: "text alias origin does not match the validation input",
                        });
                    }
                    self.facts.uses.insert(span, application);
                }
                return Ok(output);
            }
            if let Some((method, prefix)) = path.names.split_last()
                && let Some(Symbol::Trait(trait_id)) = self.values.symbol(prefix)
            {
                self.values.names.symbol(self.values.module, prefix, span)?;
                path.check_applications(&[path.names.len()], span)?;
                let receiver = match labels.first() {
                    Some((0, _, _)) => labels
                        .iter()
                        .find_map(|(index, name, _)| (name == "self").then_some(*index)),
                    _ => (!args.is_empty()).then_some(0),
                }
                .ok_or_else(|| {
                    Diagnostic::new(span, "T001", "qualified trait call needs a receiver")
                })?;
                let ty = self.expr(&args[receiver], None, true, admitted)?;
                let ty = self.resolved(&ty);
                let mut head = &ty;
                while let Ty::Reference { referent, .. } = head {
                    head = referent;
                }
                if matches!(head, Ty::TypeVariable(_)) {
                    for (index, argument) in args.iter().enumerate() {
                        if index != receiver {
                            self.expr(argument, None, true, admitted)?;
                        }
                    }
                    return Ok(self.deferred(span));
                }
                let (function, _) = self
                    .values
                    .names
                    .trait_member(
                        self.values.program,
                        &ty,
                        method,
                        (self.values.module, self.values.function),
                        Some(trait_id),
                        span,
                    )?
                    .expect("qualified lookup selects a method or reports why not");
                return self.function_call(
                    function,
                    path.arguments_for(path.names.len()),
                    None,
                    None,
                    args,
                    labels,
                    span,
                    expected,
                    admitted,
                );
            }
            if let Some(associated) = self.values.associated(&path, callee, span)? {
                self.prepare_use(&associated.prefix)?;
                let prefix = associated.prefix.application.ty.clone();
                self.facts.uses.insert(span, associated.prefix);
                let explicit = path.arguments_for(path.names.len());
                return self.function_call(
                    associated.member.function,
                    explicit,
                    Some(prefix),
                    None,
                    args,
                    labels,
                    span,
                    expected,
                    admitted,
                );
            }
            let inferred_result = if path.names.len() == 1
                && matches!(path.names[0].as_str(), "Ok" | "Err")
                && (expected.is_none_or(|ty| matches!(ty, Ty::TypeVariable(_)))
                    || self.components.has(TypeVariable::Result(span, false)))
            {
                Some(Ty::Result(
                    Box::new(self.components.variable(TypeVariable::Result(span, false))),
                    Box::new(self.components.variable(TypeVariable::Result(span, true))),
                ))
            } else {
                None
            };
            if let (Some(inferred), Some(expected)) = (&inferred_result, expected) {
                self.constrain_shape(inferred, expected, span)?;
            }
            if let Some(constructor) =
                self.values
                    .constructor(&path, span, inferred_result.as_ref().or(expected))?
            {
                positional_only()?;
                return self.construct(constructor, args, span, admitted);
            }
            if path.names.len() == 1
                && path.applications.is_empty()
                && let Some(builtin) = Builtin::free_function(&path.names[0]).or_else(|| {
                    let name = &path.names[0];
                    self.values.program.signatures[self.values.function]
                        .list_operation
                        .filter(|operation| operation.intrinsic_name() == name)
                        .map(Builtin::ListOperation)
                        .or_else(|| {
                            self.values.names.inputs[self.values.module]
                                .standard
                                .and_then(|module| module.intrinsic(name))
                        })
                })
            {
                positional_only()?;
                return self.builtin(builtin, None, args, span, expected, admitted);
            }
            if let Ok(Symbol::Function(function)) =
                self.values
                    .names
                    .symbol(self.values.module, &path.names, span)
            {
                return self.function_call(
                    function,
                    path.arguments(path.names.len(), span)?,
                    None,
                    None,
                    args,
                    labels,
                    span,
                    expected,
                    admitted,
                );
            }
            if path.names.len() <= 2
                && (path.names.len() == 1
                    || self.values.names.inputs[self.values.module]
                        .imports
                        .contains_key(&path.names[0]))
            {
                self.values
                    .names
                    .symbol(self.values.module, &path.names, span)?;
                return Err(Diagnostic::new(span, "T001", "declaration is not callable"));
            }
        }
        let (method_callee, explicit) = match &callee.kind {
            ast::ExprKind::Bracket { base, arguments } => {
                (base.as_ref(), Some(arguments.application(callee.span)?))
            }
            _ => (callee, None),
        };
        if let ast::ExprKind::Field(receiver, method) = &method_callee.kind {
            let receiver_ty = self.expr(receiver, None, true, admitted)?;
            let receiver_ty = self.resolved(&receiver_ty);
            let mut base_ty = &receiver_ty;
            while let Ty::Reference { referent, .. } = base_ty {
                base_ty = referent;
            }
            if matches!(base_ty, Ty::TypeVariable(_)) {
                for argument in args {
                    self.expr(argument, None, true, admitted)?;
                }
                return Ok(self.deferred(span));
            }
            if let Ty::Parameter(subject) = base_ty
                && let Some(method) = self.values.names.bound_member(
                    self.values.program,
                    (self.values.module, self.values.function),
                    *subject,
                    method,
                    span,
                )?
            {
                let direct = crate::check::traits::direct_requirement(
                    self.values.names,
                    self.values.program,
                    method,
                    *subject,
                )
                .map(|contract| (contract, None))
                .or_else(|| {
                    crate::check::traits::projected_method_requirement(
                        self.values.program,
                        self.values.function,
                        method,
                        *subject,
                    )
                    .map(|(contract, application)| (contract, Some(Box::new(application))))
                });
                if let Some((contract, projected)) = direct {
                    let slots = argument_slots(
                        &self.values.program.trait_signatures[method.requirement].params,
                        1,
                        args.len(),
                        labels,
                        span,
                    )?;
                    return self.direct_bound_call(
                        (method, contract, projected),
                        (receiver_ty, method_callee.span),
                        (args, slots, explicit),
                        span,
                        expected,
                        admitted,
                    );
                }
                positional_only()?;
                let function = self.values.function;
                let Some(&relay) = self.values.program.traits.bound_relays.get(&function) else {
                    return Err(crate::check::traits::relay_limit(span));
                };
                if explicit.is_some() || !args.is_empty() || relay.method != method {
                    return Err(crate::check::traits::relay_limit(span));
                }
                let contract =
                    crate::check::traits::relay_requirement(self.values.program, function, relay);
                let origins = (0..contract.origin_count)
                    .map(|index| crate::ir::origins::Origin::Parameter {
                        owner: crate::ir::origins::Owner::Function(function),
                        index: index + usize::from(relay.reborrow),
                    })
                    .collect::<Vec<_>>();
                let opened = contract.open(&origins);
                self.receiver_type(&receiver_ty, &opened.params[0], span)?;
                self.facts.calls.insert(
                    span,
                    Call::Bound {
                        method,
                        receiver: method_callee.span,
                        contract: Box::new(contract),
                        origins,
                    },
                );
                return Ok(opened.result);
            }
            if matches!(base_ty, Ty::Tuple(_)) && method.bytes().all(|byte| byte.is_ascii_digit()) {
                return self.value_call(callee, args, labels, span, expected, admitted);
            }
            if explicit.is_none()
                && let Ty::Record(id, _) = base_ty
                && self.values.program.records[*id]
                    .fields
                    .iter()
                    .any(|field| field.name == *method)
            {
                return self.value_call(callee, args, labels, span, expected, admitted);
            }
            let selected = if let Some(member) = self.values.member(&receiver_ty, method, span)? {
                Some((member.function, None))
            } else {
                self.values
                    .names
                    .trait_member(
                        self.values.program,
                        &receiver_ty,
                        method,
                        (self.values.module, self.values.function),
                        None,
                        span,
                    )?
                    .map(|(function, subject)| (function, Some(subject.clone())))
            };
            if let Some((function, subject)) = selected {
                return self.function_call(
                    function,
                    explicit,
                    None,
                    Some((receiver_ty, Receiver::Member(method_callee.span), subject)),
                    args,
                    labels,
                    span,
                    expected,
                    admitted,
                );
            }
            if explicit.is_none() {
                let mut receiver_ty = receiver_ty;
                while let Ty::Reference { referent, .. } = receiver_ty {
                    receiver_ty = *referent;
                }
                let standard = self.values.names.inputs[self.values.module].standard;
                let builtin = match (standard, method.as_str()) {
                    (Some(crate::stdlib::Module::Slice), "_slice_elements") => Builtin::Slice,
                    (Some(crate::stdlib::Module::Slice), "_slice_try_slice") => {
                        Builtin::TrySliceElements
                    }
                    _ => BuiltinHeader::method(method, span)?,
                };
                positional_only()?;
                return self.builtin(builtin, Some(receiver_ty), args, span, expected, admitted);
            }
        }
        if callee
            .path()
            .is_some_and(|path| !path.applications.is_empty())
            || matches!(callee.kind, ast::ExprKind::Bracket { .. })
        {
            return Err(Diagnostic::new(
                span,
                "T010",
                "explicit origin arguments require a resolved function or type",
            ));
        }
        self.value_call(callee, args, labels, span, expected, admitted)
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "source call contract has independent prefix and receiver sites"
    )]
    fn function_call(
        &mut self,
        function: usize,
        explicit: Option<&[ast::TypeArg]>,
        prefix: Option<Ty>,
        receiver: Option<(Ty, Receiver, Option<Ty>)>,
        args: &[ast::Expr],
        labels: &[(usize, String, Span)],
        span: Span,
        expected_result: Option<&Ty>,
        admitted: bool,
    ) -> Result<Ty> {
        let first = usize::from(receiver.is_some());
        let params = if let Some(method) = self.values.names.traits.requirement(function) {
            &self.values.program.trait_signatures[method].params
        } else {
            &self.values.program.signatures[function].params
        };
        let slots = argument_slots(params, first, args.len(), labels, span)?;
        let (header, mut application) = CallHeader::source(
            self.values.program,
            self.values.names,
            self.values.module,
            self.values.function,
            function,
            explicit,
            if slots.is_empty() {
                args.len()
            } else {
                slots.len()
            },
            receiver.is_some(),
            crate::check::call_header::ApplicationKind::Call(&|ty| self.components.preview(ty)),
            span,
        )?;
        if prefix.is_some()
            && let Some(prefix_use) = self.facts.uses.remove(&span)
        {
            application.arguments.push(prefix_use.application.ty);
            application
                .arguments
                .extend(prefix_use.application.arguments);
            application
                .type_requirements
                .extend(prefix_use.application.type_requirements);
            application
                .obligations
                .extend(prefix_use.application.obligations);
        }
        let application = crate::check::value_types::TypeUse {
            span,
            application,
            context: None,
        };
        self.prepare_use(&application)?;
        // Inference may multiply an actual type in INPUT templates too, even
        // when the result erases it. Charge all instantiated validation terms.
        let terms = header
            .signature
            .params
            .iter()
            .map(|p| header.ty(&p.ty))
            .chain(std::iter::once(application.application.ty.clone()))
            .chain(application.application.arguments.iter().cloned())
            .chain(
                application
                    .application
                    .type_requirements
                    .iter()
                    .flat_map(TypeRequirement::terms)
                    .cloned(),
            )
            .collect();
        self.components.application(span, terms)?;
        let mut pending = BTreeSet::new();
        for slot in &header.signature.parameters.associated {
            let variable = TypeVariable::Call(span, slot.index);
            let projection = &header.types[slot.index];
            if *projection == Ty::TypeVariable(variable) {
                self.components.register_projection(variable);
                pending.insert(variable);
            } else {
                self.components.complete_projection(variable, projection)?;
            }
        }
        self.pending |= !pending.is_empty();
        let output = header.ty(&header.signature.result);
        let waits_for_projection = uses_pending_projection(&output, &pending);
        if waits_for_projection && let Some(context) = expected_result {
            // For (I.Item, T), an annotation can still fix T before inputs
            // vote for acquisition. It is not evidence for the equation.
            self.infer_producer_arguments(output.clone(), context, span, false)?;
        }
        self.facts.uses.insert(span, application);
        if let Some(prefix) = &prefix {
            let target = header.ty(&self
                .values
                .program
                .implementation_target(function)
                .expect("associated implementation"));
            self.constrain(prefix, &target, span)?;
        }
        // Register receiving schemas before walking their producers, except
        // where an unresolved equation would freeze the wrong acquisition
        // (for example, by-value instead of a shared reference). Independent
        // operands still contribute on this walk; runtime order is unchanged.
        let expected_inputs = args
            .iter()
            .enumerate()
            .map(|(index, syntax)| {
                let slot = slots.get(index).copied().unwrap_or(first + index);
                let ty = header.ty(&header.signature.params[slot].ty);
                if uses_pending_projection(&ty, &pending) {
                    None
                } else {
                    self.prepare_call_input(syntax.span, &ty);
                    Some(ty)
                }
            })
            .collect::<Vec<_>>();
        let mut continuing = true;
        let mut unknown = false;
        let mut blocked = false;
        if let Some((ty, _, selected_subject)) = &receiver {
            if let Some(subject) = selected_subject {
                let target = self
                    .values
                    .program
                    .implementation_target(function)
                    .expect("trait method target");
                // Commit the selected Self before using receiver depth to
                // plan acquisition. A binder can itself be a reference.
                self.constrain(subject, &header.ty(&target), span)?;
            }
            let expected = header.ty(&header.signature.params[0].ty);
            if uses_pending_projection(&expected, &pending) {
                unknown = true;
                blocked = true;
            } else {
                let actual = self.receiver_type(ty, &expected, span)?;
                self.constrain(&actual, &expected, span)?;
                unknown = self.inhabited(&actual).is_none();
                continuing = self.inhabited(&actual) != Some(false);
            }
        }
        for (syntax, expected) in args.iter().zip(&expected_inputs) {
            let Some(expected) = expected else {
                unknown = true;
                blocked = true;
                continue;
            };
            let actual = self.call_input(syntax, expected, admitted && continuing && !blocked)?;
            unknown |= self.inhabited(&actual).is_none();
            continuing &= self.inhabited(&actual) != Some(false);
        }
        let output = if !continuing {
            if !waits_for_projection && let Some(expected) = expected_result {
                self.defer_hint(output.clone(), expected.clone(), span);
            }
            Ty::Never
        } else if waits_for_projection {
            self.deferred_result(output, span)
        } else if unknown {
            // A pending argument may diverge. Its call's declared output is a
            // contextual hint, not yet a continuing result.
            if let Some(expected) = expected_result {
                self.defer_hint(output.clone(), expected.clone(), span);
            }
            self.deferred_result(output, span)
        } else {
            if output.has_variables()
                && let Some(expected) = expected_result
            {
                self.defer_hint(output.clone(), expected.clone(), span);
            }
            output
        };
        self.facts.calls.insert(
            span,
            Call::Function {
                function,
                types: header.types,
                origins: header.origins,
                prefix,
                receiver: receiver.map(|(_, receiver, _)| receiver),
                slots,
            },
        );
        Ok(output)
    }

    fn direct_bound_call(
        &mut self,
        (method, contract, projected): (
            crate::ir::traits::BoundMethod,
            crate::ir::PointerContract,
            Option<Box<crate::check::traits::AppliedProjectedMethod>>,
        ),
        (receiver, receiver_site): (Ty, Span),
        (args, slots, explicit): (&[ast::Expr], Vec<usize>, Option<&[ast::TypeArg]>),
        span: Span,
        expected: Option<&Ty>,
        admitted: bool,
    ) -> Result<Ty> {
        use crate::check::{parameters::Scope, types::Position};
        use crate::ir::{
            origins::{Origin, Owner},
            parameters::{Argument, Parameter},
        };
        if slots.is_empty() && args.len() + 1 != contract.params.len() {
            return Err(Diagnostic::new(
                span,
                "T001",
                format!(
                    "bound method expects {} argument(s), found {}",
                    contract.params.len() - 1,
                    args.len(),
                ),
            ));
        }
        let mut origins = (0..contract.origin_count)
            .map(|index| {
                let binder = Origin::Bound { depth: 0, index };
                if contract.bounds.outlives(binder, Origin::Static) {
                    Origin::Static
                } else {
                    Origin::inferred(self.values.function, span, index)
                }
            })
            .collect::<Vec<_>>();
        let owner = Owner::TraitMethod(method.requirement);
        let declaration = self.values.program.parameters(owner);
        if projected.is_some() && explicit.is_some() {
            return Err(crate::source::Diagnostic::new(
                span,
                "T010",
                "this bound method must infer its writer from the original slot",
            ));
        }
        // Only written method binders take explicit arguments. The structural
        // contract also opens elided operands and the receiver's borrow.
        if let Some(explicit) = explicit {
            let mut scope = Scope::checked_body(self.values.program, self.values.function);
            let resolved = self.values.names.type_arguments(
                self.values.program,
                self.values.module,
                owner,
                Some(explicit),
                &mut scope,
                Position::Local,
                span,
            )?;
            for (parameter, argument) in declaration.order.iter().zip(resolved.values) {
                let (Parameter::Origin(index), Argument::Origin(origin)) = (parameter, argument)
                else {
                    unreachable!("trait methods only declare origin parameters")
                };
                if !matches!(origin, Origin::Inferred { .. }) {
                    origins[*index] = origin;
                }
            }
        }
        let opened = contract.open(&origins);
        let visible = opened
            .params
            .iter()
            .chain([&opened.result])
            .flat_map(crate::check::types::embedded_origins)
            .collect::<BTreeSet<_>>();
        let applications = declaration
            .order
            .iter()
            .filter_map(|parameter| {
                let Parameter::Origin(index) = parameter else {
                    return None;
                };
                let origin = origins[*index];
                (matches!(origin, Origin::Inferred { .. }) && !visible.contains(&origin))
                    .then_some(origin)
            })
            .collect();
        let application = crate::check::value_types::TypeUse {
            span,
            application: crate::check::type_application::TypeApplication {
                ty: opened.result.clone(),
                arguments: opened.params.clone(),
                type_requirements: opened.type_requirements,
                obligations: crate::check::type_application::Obligations {
                    requirements: opened.bounds,
                    applications,
                    ..Default::default()
                },
            },
            context: None,
        };
        self.prepare_use(&application)?;
        self.facts.uses.insert(span, application);
        let wanted_receiver = &opened.params[0];
        let actual = self.receiver_type(&receiver, wanted_receiver, span)?;
        self.constrain(&actual, wanted_receiver, span)?;
        let mut continuing = self.inhabited(&actual) != Some(false);
        let mut unknown = self.inhabited(&actual).is_none();
        let inputs = args.iter().enumerate().map(|(index, arg)| {
            (
                arg,
                &opened.params[slots.get(index).copied().unwrap_or(index + 1)],
            )
        });
        for (arg, ty) in inputs.clone() {
            self.prepare_call_input(arg.span, ty);
        }
        for (arg, ty) in inputs {
            let actual = self.call_input(arg, ty, admitted && continuing)?;
            unknown |= self.inhabited(&actual).is_none();
            continuing &= self.inhabited(&actual) != Some(false);
        }
        self.facts.calls.insert(
            span,
            Call::DirectBound {
                method,
                projected,
                receiver: receiver_site,
                contract: Box::new(contract),
                origins,
                slots,
            },
        );
        if !continuing {
            Ok(Ty::Never)
        } else if unknown {
            if let Some(expected) = expected {
                self.defer_hint(opened.result.clone(), expected.clone(), span);
            }
            Ok(self.deferred_result(opened.result, span))
        } else {
            Ok(opened.result)
        }
    }

    fn builtin(
        &mut self,
        builtin: Builtin,
        receiver: Option<Ty>,
        args: &[ast::Expr],
        span: Span,
        expected: Option<&Ty>,
        admitted: bool,
    ) -> Result<Ty> {
        let header = BuiltinHeader::new(
            self.values.program,
            &mut self.numbers,
            self.values.function,
            builtin,
            receiver.as_ref(),
            expected,
            span,
        )?;
        if header.parameters.len() != args.len() {
            return Err(Diagnostic::new(
                span,
                "T001",
                "wrong number of builtin arguments",
            ));
        }
        let mut continuing = receiver
            .as_ref()
            .is_none_or(|ty| self.inhabited(ty) != Some(false));
        let mut unknown = receiver
            .as_ref()
            .is_some_and(|ty| self.inhabited(ty).is_none());
        for (syntax, expected) in args.iter().zip(&header.parameters) {
            self.prepare_call_input(syntax.span, expected);
        }
        for (syntax, expected) in args.iter().zip(&header.parameters) {
            let ty = self.call_input(syntax, expected, admitted && continuing)?;
            unknown |= self.inhabited(&ty).is_none();
            continuing &= self.inhabited(&ty) != Some(false);
        }
        let output = if !continuing {
            Ty::Never
        } else if unknown {
            self.deferred_result(header.output.clone(), span)
        } else {
            header.output.clone()
        };
        self.facts.calls.insert(
            span,
            Call::Builtin {
                builtin,
                header,
                receiver: receiver.is_some(),
            },
        );
        Ok(output)
    }
}
