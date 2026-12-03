use super::FunctionChecker;
use crate::ast;
use crate::check::typing;
use crate::ir::loans::{Access, Site, Target};
use crate::ir::{
    Builtin, Call, Expr, ExprKind, Passing, Place, PlaceRoot, PreparedOperand, Tag, Ty,
};
use crate::source::{Result, Span};

impl FunctionChecker<'_> {
    #[allow(clippy::too_many_arguments)]
    fn bound_step_call(
        &mut self,
        callee: &ast::Expr,
        args: &[ast::Expr],
        span: Span,
        method: crate::ir::traits::BoundMethod,
        receiver_site: Span,
        contract: &crate::ir::PointerContract,
        origins: Vec<crate::ir::origins::Origin>,
    ) -> Result<Expr> {
        let relay = self
            .step_relay()
            .ok_or_else(|| crate::check::traits::relay_limit(span))?;
        let signature = crate::ir::Signature::pointer(contract);
        let header = crate::check::call_header::CallHeader::pointer(&signature, origins);
        let receiver = self.call_receiver(callee)?;
        self.prepare_sealed_step(
            header,
            Call::Bound(method),
            Some((receiver, receiver_site)),
            args,
            vec![],
            span,
            relay,
        )
    }

    pub(super) fn constructor(&mut self, span: Span) -> Result<(Tag, Ty, Option<Ty>)> {
        let header = self.typing.constructor(span).clone();
        self.admit_type_use(&header.owner)?;
        let ty = self.inference.ty(&header.owner.application.ty);
        let payload = header.payload.map(|ty| self.inference.ty(&ty));
        Ok((header.tag, ty, payload))
    }

    pub(super) fn call(
        &mut self,
        callee: &ast::Expr,
        args: &[ast::Expr],
        span: Span,
    ) -> Result<Expr> {
        let facts = self.typing.call(span).clone();
        let mut activation_types = Vec::new();
        if let Some(mut application) = self.typing.optional_use(span).cloned() {
            if matches!(
                facts,
                typing::Call::DirectBound {
                    projected: Some(_),
                    ..
                }
            ) {
                // These type-outlives premises come only from opening the
                // inferred invocation. Prepared (but cancelled) operands
                // still validate their own types, not a never-created call loan.
                activation_types =
                    std::mem::take(&mut application.application.obligations.type_requirements);
            }
            self.admit_type_use(&application)?;
        }
        match facts {
            typing::Call::Bound {
                method,
                receiver,
                contract,
                origins,
            } => self.bound_step_call(callee, args, span, method, receiver, &contract, origins),
            typing::Call::DirectBound {
                method,
                projected,
                receiver: site,
                contract,
                origins,
                slots,
            } => {
                let receiver = self.call_receiver(callee)?;
                let mut signature = crate::ir::Signature::pointer(&contract);
                let requirement = &self.program.trait_signatures[method.requirement];
                for (applied, published) in signature.params.iter_mut().zip(&requirement.params) {
                    applied.default.clone_from(&published.default);
                }
                let mut header =
                    crate::check::call_header::CallHeader::pointer(&signature, origins);
                if let Some(projected) = projected {
                    header.types = Vec::from(projected.types);
                    header.activation_types = activation_types;
                    header.writable_receiver = Some(
                        crate::ir::traits::WritableReceiver::Projected(projected.effect),
                    );
                } else if let Ty::Reference {
                    access: Access::Exclusive,
                    referent,
                    ..
                } = &signature.params[0].ty
                {
                    let Ty::Parameter(subject) = **referent else {
                        unreachable!("opaque bound receiver");
                    };
                    use crate::ir::traits::{ProjectedOutput, ProjectedReceiver, WritableReceiver};
                    let effect = if let Some((output, Ty::Parameter(error))) =
                        ProjectedOutput::method(&signature.result)
                    {
                        WritableReceiver::Projected(ProjectedReceiver {
                            independent_shared: None,
                            parameter: 0,
                            subject,
                            error: *error,
                            output,
                            method_output: output,
                            method,
                        })
                    } else {
                        WritableReceiver::Direct {
                            parameter: 0,
                            subject,
                        }
                    };
                    header.writable_receiver = Some(effect);
                }
                self.admit_call_contract(&header, None, span)?;
                self.prepared_call(
                    header,
                    Call::Bound(method),
                    Some((receiver, site)),
                    args,
                    slots,
                    span,
                )
            }
            typing::Call::Callable {
                subject,
                contract,
                origins,
            } => self.bounded_callable_call(subject, &contract, origins, callee, args, span),
            typing::Call::Pointer { origins } => {
                let callee = self.expr(callee, None)?;
                let callee = self.own(callee)?;
                if !self.program.inhabited(&callee.ty) {
                    let scope = self.hypothetical();
                    let mut hypothetical = Vec::new();
                    for syntax in args {
                        if self.pipe_inputs.remove(&syntax.span).is_some() {
                            // The input was already checked; no callee exists
                            // to activate it on this divergent path.
                            continue;
                        }
                        let value = self.expr(syntax, None)?;
                        hypothetical.push(self.own(value)?);
                    }
                    self.finish_hypothetical_operands(scope, hypothetical.iter_mut(), span)?;
                    return Ok(callee);
                }
                let Ty::FunctionPointer(contract) = &callee.ty else {
                    unreachable!("resolved indirect callee")
                };
                let signature = crate::ir::Signature::pointer(contract);
                let header = crate::check::call_header::CallHeader::pointer(&signature, origins);
                self.admit_call_contract(&header, None, span)?;
                self.prepared_call(
                    header,
                    Call::Pointer(Box::new(callee)),
                    None,
                    args,
                    vec![],
                    span,
                )
            }
            typing::Call::Exchange {
                builtin,
                annotation,
            } => self.exchange(builtin, annotation, args, span),
            typing::Call::Function {
                function,
                types,
                origins,
                prefix,
                receiver,
                slots,
            } => {
                let receiver = match receiver {
                    Some(typing::Receiver::Member(site)) => {
                        Some((self.call_receiver(callee)?, site))
                    }
                    Some(typing::Receiver::Value(site)) => {
                        Some((self.expr_access(callee, None, false)?, site))
                    }
                    None => None,
                };
                self.function_call(
                    function, types, origins, prefix, receiver, args, slots, span,
                )
            }
            typing::Call::Builtin {
                builtin,
                header,
                receiver,
            } => {
                let receiver = if receiver {
                    Some(self.call_receiver(callee)?)
                } else {
                    None
                };
                self.builtin(builtin, header, receiver, args, span)
            }
            typing::Call::Constructor => self.construct(args, span),
        }
    }

    pub(super) fn variant_value(&mut self, span: Span) -> Result<Expr> {
        let constructor = self
            .typing
            .variant_value(span)
            .expect("checked constructor value")
            .clone();
        self.admit_type_use(&constructor.owner)?;
        let result = self.inference.ty(&constructor.owner.application.ty);
        crate::check::value_types::require_fixed_constructor_origins(&result, span)?;
        let payload = self
            .program
            .payload_type(&result, constructor.tag)
            .expect("unary constructor payload");
        let pointer = Ty::FunctionPointer(Box::new(crate::ir::PointerContract::closed(
            vec![payload],
            result,
        )));
        // The constructor transfers its whole payload into the selected case,
        // including any rigid family it carries. Validate the constructed
        // pointer's own contract; its consumers see only that contract.
        crate::check::function_pointers::validate(self.program, &pointer, span, true)?;
        Ok(self.expression(pointer, ExprKind::VariantFunction(constructor.tag), span))
    }

    pub(super) fn construct(&mut self, args: &[ast::Expr], span: Span) -> Result<Expr> {
        let (tag, ty, payload) = self.constructor(span)?;
        let payload = match payload {
            Some(ty) => {
                let syntax = &args[0];
                let value = if self.pipe_inputs.contains_key(&syntax.span) {
                    let base = self.active_arguments.len();
                    let mut staged = Vec::new();
                    let (operand, _) = self.prepare_written_argument(syntax, &mut staged)?;
                    let mut operands = self.unpack_call_operands(base, vec![operand]);
                    let continuing = self.program.inhabited(&operands[0].value.ty);
                    if continuing {
                        self.activate_call_operands(&mut operands)?;
                        self.deliver_staged_arguments(staged);
                    }
                    self.active_arguments.truncate(base);
                    let value = operands.pop().expect("constructor payload").value;
                    if continuing {
                        self.coerce(value, &ty)?
                    } else {
                        value
                    }
                } else {
                    let value = self.expr(syntax, Some(&ty))?;
                    self.own(value)?
                };
                if !self.program.inhabited(&value.ty) {
                    return Ok(value);
                }
                Some(Box::new(value))
            }
            None => None,
        };
        let ty = match (tag, ty, &payload) {
            (Tag::Ok, Ty::Result(_, error), Some(payload)) => {
                Ty::Result(Box::new(payload.ty.clone()), error)
            }
            (Tag::Err, Ty::Result(ok, _), Some(payload)) => {
                Ty::Result(ok, Box::new(payload.ty.clone()))
            }
            (_, ty, _) => ty,
        };
        Ok(self.wrap_variant(tag, ty, payload, span))
    }

    pub(super) fn wrap_variant(
        &self,
        tag: Tag,
        ty: Ty,
        payload: Option<Box<Expr>>,
        span: Span,
    ) -> Expr {
        let mut borrowing = crate::ir::borrowing::Borrowing::default();
        if let Some(payload) = &payload {
            borrowing.embed(tag.component(), &payload.borrowing);
        }
        let mut value = self.expression(ty, ExprKind::Construct { tag, payload }, span);
        value.borrowing = borrowing;
        value
    }

    pub(super) fn list_operation(
        &mut self,
        operation: crate::ir::ListOperation,
        receiver: &Expr,
        value: Option<&Expr>,
        output: &Ty,
        span: Span,
    ) -> Result<crate::ir::borrowing::Borrowing> {
        use crate::ir::{
            ListOperation,
            borrowing::{Borrowing, Component},
        };
        let place = self.referent_place(receiver);
        // Require exclusive access even on no-op paths: reserve can relocate
        // slots, push can initialize them, and pop can move from them.
        self.writable(&place, receiver.span)?;
        let Ty::Reference { referent, .. } = &receiver.ty else {
            unreachable!("checked List receiver")
        };
        if matches!(
            operation,
            ListOperation::Push | ListOperation::TryPush { .. }
        ) {
            self.check_drop_write(&place, referent, receiver.span)?;
        }
        let item = match operation {
            ListOperation::Pop { some, none, front } => {
                return self.pop_list_member(&place, referent, (some, none), front, output, span);
            }
            ListOperation::Remove { swap } => {
                return self.remove_list_member(
                    &place,
                    referent,
                    value.expect("checked index"),
                    swap,
                    span,
                );
            }
            ListOperation::Clear => {
                return self.clear_list_members(&place, referent, span);
            }
            ListOperation::Reserve | ListOperation::TryReserve(_) => {
                return Ok(Borrowing::default());
            }
            ListOperation::Push => {
                let value = value.expect("checked push item");
                // Only insertion returns. The fatal path never cleans up.
                self.consume_temporary(value);
                let order = self.before_list_append(&place, referent);
                self.append_list_member(&place, referent, value, order)?;
                return Ok(Borrowing::default());
            }
            ListOperation::TryPush { item, .. } => item,
        };

        let value = value.expect("checked try_push item");
        // Both returning exits transfer the acquired input. Neither destroys it.
        self.consume_temporary(value);
        let before = self.before_list_append(&place, referent);
        let base = self.snapshot();
        let witness = value.borrowing.has_capabilities().then(|| {
            crate::ir::capabilities::Position::Discriminant(
                self.member_position(crate::ir::capabilities::Position::Expression(span, vec![]))
                    .into(),
            )
        });
        let mut success = Borrowing::default();
        let mut error = Borrowing::default();
        if let Some(witness) = &witness {
            self.capabilities
                .set_discriminant(witness.clone(), Tag::Err.number());
            error.locate_discriminant(vec![], witness.clone());
        }
        let refusal = self.snapshot();
        let stored = self.append_list_member(&place, referent, value, before)?;
        let order = witness
            .as_ref()
            .and(stored)
            .and_then(|base| self.finite_append_order(&base).map(|order| (base, order)));
        if let Some(witness) = &witness {
            self.capabilities
                .set_discriminant(witness.clone(), Tag::Ok.number());
            success.locate_discriminant(vec![], witness.clone());
        }
        let appended = self.snapshot();

        success.presence.select(&[], Tag::Ok.number());
        let mut payload = Borrowing::default();
        payload.embed(Component::Field(item), &value.borrowing);
        error.embed(Tag::Err.component(), &payload);
        error.presence.select(&[], Tag::Err.number());
        // Use the ordinary synchronized value/storage join. An unresolved
        // receiver remains conservative, as in source reserve + push branches.
        let result = self.join(
            &base,
            &[appended, refusal],
            span,
            &[Some(&success), Some(&error)],
            Some(output),
        );
        if let (Some((base, order)), Some(witness)) = (order, witness) {
            self.record_conditional_append(base, order, &witness);
        }
        Ok(result)
    }

    fn bounded_callable_call(
        &mut self,
        subject: usize,
        contract: &crate::ir::PointerContract,
        origins: Vec<crate::ir::origins::Origin>,
        callee: &ast::Expr,
        args: &[ast::Expr],
        span: Span,
    ) -> Result<Expr> {
        let receiver = self.expr_access(callee, None, false)?;
        let signature = crate::ir::Signature::pointer(contract);
        let mut header = crate::check::call_header::CallHeader::pointer(&signature, origins);
        if let Ty::Reference {
            access: Access::Exclusive,
            referent,
            ..
        } = &signature.params[0].ty
        {
            let Ty::Parameter(parameter) = **referent else {
                unreachable!("checked mutable callable receiver");
            };
            header.writable_receiver = Some(crate::ir::traits::WritableReceiver::Direct {
                parameter: 0,
                subject: parameter,
            });
        }
        self.admit_call_contract(&header, None, span)?;
        self.prepared_call(
            header,
            Call::Callable(subject),
            Some((receiver, callee.span)),
            args,
            vec![],
            span,
        )
    }

    pub(super) fn call_receiver(&mut self, callee: &ast::Expr) -> Result<Expr> {
        let callee = match &callee.kind {
            ast::ExprKind::Bracket { base, .. } => base.as_ref(),
            _ => callee,
        };
        let ast::ExprKind::Field(receiver, _) = &callee.kind else {
            unreachable!("elaborated receiver site")
        };
        self.expr_access(receiver, None, false)
    }

    pub(super) fn own_argument(&mut self, value: Expr) -> Result<Expr> {
        if !self.program.inhabited(&value.ty) {
            return Ok(value);
        }
        let mut value = self.own(value)?;
        if value.place.is_none()
            && let Some(source) = value.temporary
        {
            // Keep acquired owners registered until invocation or abandoned
            // preparation cleanup; their current roles are still observable.
            value.place = Some(crate::ir::Place {
                root: PlaceRoot::Temporary(source),
                fields: vec![],
            });
        }
        self.prepare_operand(
            (&value).into(),
            Passing::Take,
            &crate::ir::capabilities::CallSite::Source(value.span),
        )?;
        Ok(value)
    }

    pub(super) fn prepare_operand(
        &mut self,
        value: super::inputs::Operand<'_>,
        passing: Passing,
        site: &crate::ir::capabilities::CallSite,
    ) -> Result<()> {
        let inputs = self.require_ready(value, passing)?;
        let mut positions = std::collections::BTreeSet::new();
        let mut evaluated = value
            .borrowing
            .positions()
            .cloned()
            .collect::<std::collections::BTreeSet<_>>();
        for input in inputs {
            evaluated.extend(input.positions.iter().cloned());
            if let Some(graph) = &input.family_graph {
                // Opaque whole-family preparation preserves its graph rather
                // than manufacturing individually exercisable hidden roots.
                let frozen = self.freeze_family_output(
                    graph,
                    value.span,
                    &crate::ir::capabilities::Port::Slot(input.source.clone()),
                );
                positions.extend(frozen.positions().cloned());
            } else if !input.inactive && !input.roots.is_empty() {
                let (_, capability) = input.ty.borrow().expect("prepared descriptor");
                let access = if capability == Access::Exclusive
                    && matches!(input.passing, Passing::Take | Passing::Exclusive)
                {
                    Access::Exclusive
                } else {
                    Access::Shared
                };
                let position =
                    crate::ir::capabilities::Position::Prepared(site.clone(), input.source.route);
                self.capabilities
                    .prepare_reference(position.clone(), &input.positions, access);
                positions.insert(position);
            }
        }
        if !positions.is_empty() || !evaluated.is_empty() {
            self.active_arguments
                .push(super::preparation::Preparation::Actual {
                    positions,
                    evaluated,
                });
        }
        Ok(())
    }

    pub(super) fn invocation(
        &self,
        target: Call,
        mut args: Vec<PreparedOperand>,
        output: Ty,
        span: Span,
    ) -> Expr {
        if let Some(index) = args
            .iter()
            .position(|operand| !self.program.inhabited(&operand.value.ty))
        {
            args.truncate(index + 1);
            let terminal = args.pop().expect("diverging argument").value;
            if let Call::Pointer(callee) = target {
                args.insert(
                    0,
                    PreparedOperand {
                        value: *callee,
                        storage: crate::ir::OperandStorage::Owned,
                    },
                );
            }
            self.expression(
                Ty::Never,
                ExprKind::Sequence {
                    prefix: args,
                    terminal: Box::new(terminal),
                },
                span,
            )
        } else {
            self.expression(
                output,
                ExprKind::Call {
                    target,
                    types: vec![],
                    origins: vec![],
                    delivery: vec![],
                    args,
                },
                span,
            )
        }
    }

    pub(super) fn shared_list_view(&mut self, value: Expr, span: Span) -> Result<Expr> {
        let header = crate::check::builtin_header::BuiltinHeader::sequence_view(
            self.function,
            span,
            value.ty.clone(),
            Access::Shared,
        );
        self.builtin(Builtin::View, header, Some(value), &[], span)
    }

    pub(super) fn exclusive_list_view(&mut self, value: Expr, span: Span) -> Result<Expr> {
        if !self.program.inhabited(&value.ty) {
            return Ok(value);
        }
        let Ty::Reference { referent, .. } = &value.ty else {
            unreachable!("selected exclusive List descriptor");
        };
        let header = crate::check::builtin_header::BuiltinHeader::sequence_view(
            self.function,
            span,
            *referent.clone(),
            Access::Exclusive,
        );
        self.builtin(Builtin::ViewMut, header, Some(value), &[], span)
    }

    fn builtin(
        &mut self,
        builtin: Builtin,
        header: crate::check::builtin_header::BuiltinHeader,
        receiver: Option<Expr>,
        syntax_args: &[ast::Expr],
        span: Span,
    ) -> Result<Expr> {
        let base = self.active_arguments.len();
        let mut args = Vec::new();
        let mut formal = Vec::new();
        if let Some(receiver) = receiver {
            let ty = header.receiver.as_ref().expect("checked builtin receiver");
            let receiver = self.prepare_receiver(receiver, ty, span)?;
            let receiver = match receiver {
                super::preparation::CallOperand::Value(value) => {
                    let value = self.coerce(*value, ty)?;
                    super::preparation::CallOperand::Value(Box::new(self.own_argument(value)?))
                }
                pending => pending,
            };
            args.push(receiver);
            formal.push(ty.clone());
        }
        let mut stopped = args
            .iter()
            .any(|operand| !self.program.inhabited(&self.call_operand_type(operand).0));
        let mut isolated = None;
        let mut staged_preparations = Vec::new();
        for (syntax, ty) in syntax_args.iter().zip(&header.parameters) {
            if stopped && isolated.is_none() {
                isolated = Some((self.hypothetical(), args.len()));
            }
            let (value, staged) =
                self.prepare_written_argument(syntax, &mut staged_preparations)?;
            let (actual, source) = self.call_operand_type(&value);
            if self.program.inhabited(&actual)
                && !self.compatible_contents(&actual, &Default::default(), ty, false)
            {
                return Err(self.mismatch(source, &actual, ty));
            }
            let value = match value {
                super::preparation::CallOperand::Value(value) if !staged => {
                    let value = self.coerce(*value, ty)?;
                    super::preparation::CallOperand::Value(Box::new(self.own_argument(value)?))
                }
                pending => pending,
            };
            stopped |= !self.program.inhabited(&actual);
            args.push(value);
            formal.push(ty.clone());
        }
        let mut args = self.unpack_call_operands(base, args);
        if let Some((scope, start)) = isolated {
            self.finish_hypothetical_operands(
                scope,
                args[start..].iter_mut().map(|operand| &mut operand.value),
                span,
            )?;
        }
        if !stopped {
            self.activate_call_operands(&mut args)?;
            self.deliver_staged_arguments(staged_preparations);
            for (index, (argument, ty)) in args.iter().zip(&formal).enumerate() {
                for input in
                    self.input_descriptors(index, Passing::Take, ty, (&argument.value).into())
                {
                    if let Some((origin, _)) = input.ty.borrow()
                        && !input.inactive
                    {
                        self.supply_origin(origin, input.positions);
                    }
                }
            }
            self.validate_inference(span)?;
            args = args
                .into_iter()
                .zip(&formal)
                .map(|(operand, ty)| self.coerce_call_operand(operand, ty))
                .collect::<Result<Vec<_>>>()?;
        }
        self.active_arguments.truncate(base);
        let mut expression = self.invocation(Call::Builtin(builtin), args, header.output, span);
        if let ExprKind::Call { args, .. } = &mut expression.kind {
            if let Builtin::ListOperation(operation) = builtin {
                expression.borrowing = self.list_operation(
                    operation,
                    &args[0].value,
                    args.get(1).map(|arg| &arg.value),
                    &expression.ty,
                    span,
                )?;
            }
            if matches!(builtin, Builtin::SplitAtMut) {
                let region = self.referent_place(&args[0].value);
                let mut children = Vec::new();
                for index in 0..2 {
                    let path = vec![crate::ir::borrowing::Component::Field(index)];
                    let position =
                        crate::ir::capabilities::Position::Expression(span, path.clone());
                    let child = self.borrow_site(
                        &region,
                        Access::Exclusive,
                        Site::Partition(span, index),
                        position.clone(),
                    );
                    expression
                        .borrowing
                        .embed(crate::ir::borrowing::Component::Field(index), &child);
                    children.push(position);
                }
                self.capabilities.partition(&children[0], &children[1]);
                self.capture_referents(&expression.ty, &expression.borrowing, span, true);
            }
            if matches!(
                builtin,
                Builtin::View
                    | Builtin::ViewMut
                    | Builtin::Slice
                    | Builtin::TrySlice
                    | Builtin::TrySliceElements
                    | Builtin::AsBytes
                    | Builtin::ValidateText
                    | Builtin::TrustedTextView
                    | Builtin::FrozenTextView
            ) {
                let path = if matches!(
                    builtin,
                    Builtin::ValidateText | Builtin::TrySlice | Builtin::TrySliceElements
                ) {
                    vec![Tag::Ok.component()]
                } else {
                    vec![]
                };
                let owner = &mut args[0].value;
                let owned_view = matches!(builtin, Builtin::View | Builtin::ViewMut)
                    && matches!(&owner.ty, Ty::Reference { referent, .. } if matches!(referent.as_ref(), Ty::List(_) | Ty::Array(..)));
                let access = if matches!(builtin, Builtin::ViewMut) {
                    Access::Exclusive
                } else {
                    Access::Shared
                };
                let descriptor = !owned_view
                    && matches!(
                        owner.ty,
                        Ty::ByteView(_) | Ty::TextView(_) | Ty::Reference { .. }
                    );
                let owner_place = if owned_view {
                    Some(self.referent_place(owner))
                } else if descriptor {
                    None
                } else {
                    Some(
                        owner
                            .place
                            .clone()
                            .unwrap_or_else(|| self.materialize_temporary(owner)),
                    )
                };
                let (target, parents) = if descriptor {
                    (None, owner.borrowing.roots().to_vec())
                } else {
                    (
                        owner_place.clone().map(Target::Storage),
                        owner_place
                            .as_ref()
                            .map_or(vec![], |place| match &place.root {
                                PlaceRoot::Through { loans, .. } => loans.clone(),
                                _ => vec![],
                            }),
                    )
                };
                let loan = self
                    .loans
                    .issue(Site::Descriptor(span), access, target, parents);
                if let Some(crate::ir::Place {
                    root: PlaceRoot::Through { storage, .. },
                    ..
                }) = &owner_place
                {
                    self.loans.retain_storage(loan, storage.iter().copied());
                }
                let position = crate::ir::capabilities::Position::Expression(span, path.clone());
                let region = if descriptor {
                    Place {
                        root: PlaceRoot::Through {
                            storage: vec![],
                            loans: owner.borrowing.roots().to_vec(),
                            positions: owner.borrowing.positions_at(&[]).cloned().collect(),
                            access: Access::Shared,
                            holder: None,
                        },
                        fields: vec![],
                    }
                } else {
                    owner_place.expect("owned buffer storage")
                };
                self.capabilities
                    .borrow(position.clone(), [loan].into(), access, &region);
                expression.borrowing.insert(path.clone(), [loan]);
                expression.borrowing.locate(&path, [position]);
            }
        }
        if matches!(builtin, Builtin::List)
            && matches!(expression.kind, ExprKind::Call { .. })
            && (self.program.contains_borrow(&expression.ty)
                || self.program.has_drop_hook(&expression.ty))
        {
            expression.borrowing.presence.empty_collection();
        }
        Ok(expression)
    }
}
