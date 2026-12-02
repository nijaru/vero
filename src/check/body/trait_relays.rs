//! A checked requirement plus the original activated receiver is a deferred
//! whole transition, not an ordinary result with an empty borrowing graph.
mod flow;

use super::{FunctionChecker, inputs::Operand};
use crate::{
    ast,
    check::{
        call_header::CallHeader, traits::relay_limit, type_application::TypeApplication, typing,
    },
    ir::{
        self, Call, ExprKind, OperandStorage, Tag, Ty,
        borrowing::Borrowing,
        capabilities::{CallSite, Position},
        loans::{Access, Site},
        traits::{BoundRelay, RelayKind},
    },
    source::{Diagnostic, Result, Span},
};

impl<'a> FunctionChecker<'a> {
    pub(in crate::check) fn check_consuming_relay(
        &mut self,
        syntax: &ast::Block,
        relay: BoundRelay,
    ) -> Result<ir::Block> {
        let call = match (syntax.statements.as_slice(), syntax.tail.as_deref()) {
            ([], Some(tail)) => tail,
            (
                [
                    ast::Stmt {
                        kind: ast::StmtKind::Return(value),
                        ..
                    },
                ],
                None,
            ) => value,
            _ => return Err(relay_limit(syntax.span)),
        };
        let result = &self.program.signatures[self.function].result;
        if let Some(typing::Call::Function {
            function,
            types,
            origins,
            prefix: None,
            receiver: None,
            slots,
        }) = self.typing.optional_call(call.span).cloned()
        {
            let ast::ExprKind::Call { args, .. } = &call.kind else {
                return Err(relay_limit(call.span));
            };
            let [argument] = args.as_slice() else {
                return Err(relay_limit(call.span));
            };
            let Some(target) = self.program.traits.bound_relays.get(&function) else {
                return Err(relay_limit(call.span));
            };
            let header = CallHeader::new(self.program, function, types, origins);
            let original = &self.program.signatures[self.function].params[0].ty;
            let input = header.ty(&header.signature.params[0].ty);
            if target.kind != RelayKind::Consume
                || target.reborrow != relay.reborrow
                || target.method.trait_id != relay.method.trait_id
                || target.method.requirement != relay.method.requirement
                || !matches!(argument.kind, ast::ExprKind::Name(_))
                || self.flow.local(argument) != Some(0)
                || input != *original
                || header.ty(&header.signature.result) != *result
            {
                return Err(relay_limit(call.span));
            }
            if let Some(application) = self.typing.optional_use(call.span).cloned() {
                self.admit_type_use(&application)?;
            }
            self.admit_call_contract(&header, None, call.span)?;
            let value = self.prepared_call(
                header.defer_relay_effects(),
                Call::Function(function),
                None,
                args,
                slots,
                call.span,
            )?;
            Self::admit_relay_operand(&value, relay)?;
            return Ok(self.relay_tail(syntax.span, value));
        }
        let Some(typing::Call::Bound {
            method,
            receiver: site,
            contract,
            origins,
        }) = self.typing.optional_call(call.span).cloned()
        else {
            return Err(relay_limit(call.span));
        };
        let ast::ExprKind::Call { callee, args, .. } = &call.kind else {
            unreachable!("checked bound call site");
        };
        if method != relay.method || !args.is_empty() {
            return Err(relay_limit(call.span));
        }
        let receiver = self.call_receiver(callee)?;
        let signature = ir::Signature::pointer(&contract);
        let header = CallHeader::pointer(&signature, origins);
        let mut value = self.prepared_call(
            header.defer_relay_effects(),
            Call::Bound(method),
            Some((receiver, site)),
            args,
            vec![],
            call.span,
        )?;
        Self::admit_relay_operand(&value, relay)?;
        Self::erase_bound_call_arguments(&mut value);
        Ok(self.relay_tail(syntax.span, value))
    }

    pub(super) fn step_relay(&self) -> Option<BoundRelay> {
        self.program
            .traits
            .bound_relays
            .get(&self.function)
            .copied()
            .filter(|relay| relay.kind == RelayKind::Step)
    }

    pub(super) fn admit_step_forwarding(
        &self,
        relay: BoundRelay,
        header: &CallHeader<'_>,
        span: Span,
    ) -> Result<()> {
        let target = self.program.traits.bound_relays[&header.function()];
        let signature = &self.program.signatures[self.function];
        let input = header.ty(&header.signature.params[0].ty);
        if target.kind != RelayKind::Step
            || target.reborrow != relay.reborrow
            || target.method.trait_id != relay.method.trait_id
            || target.method.requirement != relay.method.requirement
            || !matches!((&input, &signature.params[0].ty),
                (Ty::Reference { referent: a, .. }, Ty::Reference { referent: b, .. }) if a == b)
            || header.ty(&header.signature.result) != signature.result
        {
            return Err(relay_limit(span));
        }
        Ok(())
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "checked call operands and relay application"
    )]
    pub(super) fn prepare_sealed_step(
        &mut self,
        header: CallHeader<'_>,
        target: Call,
        receiver: Option<(ir::Expr, Span)>,
        args: &[ast::Expr],
        slots: Vec<usize>,
        span: Span,
        relay: BoundRelay,
    ) -> Result<ir::Expr> {
        if matches!(&target, Call::Bound(method) if *method != relay.method) {
            return Err(relay_limit(span));
        }
        let mut value = self.prepared_call(
            header.defer_relay_effects(),
            target,
            receiver,
            args,
            slots,
            span,
        )?;
        Self::admit_relay_operand(&value, relay)?;
        Self::erase_bound_call_arguments(&mut value);
        // No ordinary family lineage: this output may only be moved as a
        // whole outcome and published by the separate checked exit relation.
        value.borrowing.presence.complete(self.program, &value.ty);
        Ok(value)
    }

    fn erase_bound_call_arguments(value: &mut ir::Expr) {
        if let ExprKind::Call {
            target: Call::Bound(_),
            types,
            origins,
            ..
        } = &mut value.kind
        {
            // The edge carries the checked subject, not method-local arguments.
            types.clear();
            origins.clear();
        }
    }

    fn relay_receiver_type(ty: &Ty, relay: BoundRelay) -> Ty {
        if !relay.reborrow {
            return ty.clone();
        }
        let Ty::Reference {
            origin, referent, ..
        } = ty
        else {
            unreachable!("checked forwarding receiver");
        };
        let Ty::Reference {
            access, referent, ..
        } = referent.as_ref()
        else {
            unreachable!("checked forwarding descriptor");
        };
        Ty::Reference {
            origin: *origin,
            access: *access,
            referent: referent.clone(),
        }
    }

    fn admit_relay_operand(value: &ir::Expr, relay: BoundRelay) -> Result<()> {
        let ExprKind::Call { args, delivery, .. } = &value.kind else {
            // A terminal argument cancels the invocation and leaves a checked
            // sequence. It supplies no activated original receiver to relay.
            return Err(relay_limit(value.span));
        };
        let [operand] = args.as_slice() else {
            return Err(relay_limit(value.span));
        };
        let original = match (relay.kind, &operand.storage, &operand.value.kind) {
            (
                RelayKind::Step,
                OperandStorage::ReservedReference { adjusted: true },
                ExprKind::Borrow(address),
            ) => {
                let mut base = address.as_ref();
                for _ in 0..=usize::from(relay.reborrow) {
                    let ExprKind::Deref(inner) = &base.kind else {
                        return Err(relay_limit(value.span));
                    };
                    base = inner;
                }
                matches!(base.kind, ExprKind::Local(0))
            }
            (RelayKind::Consume, OperandStorage::Owned, ExprKind::Move(base)) => {
                matches!(base.kind, ExprKind::Local(0))
            }
            _ => false,
        };
        if original && (delivery.is_empty() || delivery == &[0]) {
            Ok(())
        } else {
            Err(relay_limit(value.span))
        }
    }

    fn relay_tail(&mut self, span: Span, value: ir::Expr) -> ir::Block {
        self.deferred_relay_tail = true;
        ir::Block {
            span,
            ty: value.ty.clone(),
            statements: vec![],
            tail: Some(Box::new(value)),
        }
    }

    fn bound_empty_tag(&self, output: &Ty) -> Tag {
        let Ty::Enum(id, _) = output else {
            unreachable!("checked relay Option")
        };
        Tag::Variant {
            id: *id,
            variant: self.program.enums[*id]
                .variants
                .iter()
                .position(|(name, _)| name == "None")
                .expect("standard Option None"),
        }
    }

    pub(super) fn bound_effects(
        &mut self,
        method: &CallHeader<'_>,
        operands: &[super::inputs::Operand<'_>],
        site: &CallSite,
        output: &Ty,
    ) -> Result<Borrowing> {
        // Neither a body inspection nor the runtime tag can choose the
        // abstract caller transition. A body may immediately return None.
        let untouched = self.snapshot();
        let mut next = self.function_effects(method, operands, site, None)?;
        // A call can leave the sum's tags implicit. Complete them before
        // joining, or the idle branch's explicit None would become the only
        // known tag and erase the advancing branch's live payload.
        next.presence
            .complete(self.program, &self.inference.ty(output));
        let witness = Position::Discriminant(
            self.member_position(Position::Expression(site.span(), vec![]))
                .into(),
        );
        if let Some(source) = next.discriminant(&[]) {
            self.capabilities.copy_discriminant(witness.clone(), source);
        }
        next.locate_discriminant(vec![], witness.clone());
        let advanced = self.snapshot();
        self.restore(untouched.clone());
        let tag = self.bound_empty_tag(output).number();
        self.capabilities.set_discriminant(witness.clone(), tag);
        let mut absent = Borrowing::default();
        absent.presence.select(&[], tag);
        absent.locate_discriminant(vec![], witness);
        let idle = self.snapshot();
        Ok(self.join(
            &untouched,
            &[advanced, idle],
            site.span(),
            &[Some(&next), Some(&absent)],
            Some(output),
        ))
    }

    pub(super) fn bound_call_effects(
        &mut self,
        wrapper: &CallHeader<'_>,
        values: &[Operand<'_>],
        site: &CallSite,
        output: &Ty,
    ) -> Result<Option<Borrowing>> {
        let span = site.span();
        let Some((relay, mut effect)) = self.bound_effect_header(wrapper, span)? else {
            return Ok(None);
        };
        if relay.kind == RelayKind::Consume {
            return Ok(Some(self.function_effects(&effect, values, site, None)?));
        }
        let [original] = values else {
            unreachable!("checked step receiver")
        };
        let mut projected: Option<(Ty, Borrowing)> = None;
        let mut project = relay.reborrow;
        for depth in 0..=original.ty.reference_depth() {
            if project {
                let receiver = projected
                    .as_ref()
                    .map_or(*original, |(ty, borrowing)| Operand {
                        ty,
                        borrowing,
                        place: None,
                        temporary: None,
                        span,
                    });
                let borrowing = self.reborrow_step_receiver(receiver, span, depth)?;
                let ty = self
                    .inference
                    .ty(&effect.ty(&effect.signature.params[0].ty));
                projected = Some((ty, borrowing));
            }
            let Some((next, inner)) = self.bound_effect_header(&effect, span)? else {
                let supplied = projected
                    .as_ref()
                    .map_or(*original, |(ty, borrowing)| Operand {
                        ty,
                        borrowing,
                        place: None,
                        temporary: None,
                        span,
                    });
                return Ok(Some(self.bound_effects(
                    &effect,
                    &[supplied],
                    site,
                    output,
                )?));
            };
            assert!(
                next.reborrow && next.kind == RelayKind::Step,
                "strictly descending forwarding step"
            );
            effect = inner;
            project = next.reborrow;
        }
        unreachable!("checked forwarding reduces receiver depth")
    }

    fn reborrow_step_receiver(
        &mut self,
        receiver: Operand<'_>,
        span: Span,
        depth: usize,
    ) -> Result<Borrowing> {
        let ty = self.inference.ty(receiver.ty);
        let Ty::Reference {
            referent: descriptor,
            access: Access::Exclusive,
            ..
        } = ty
        else {
            unreachable!("checked forwarding receiver");
        };
        let Ty::Reference {
            referent: cursor,
            access: Access::Exclusive,
            ..
        } = descriptor.as_ref()
        else {
            unreachable!("checked forwarding descriptor");
        };
        // Load the captured descriptor and follow it through the ordinary DATA
        // and slot-guard checks. Its enclosing loan does not point at the cursor.
        let mut outer = receiver.borrowing.clone();
        let slot =
            self.dereference_storage(Access::Exclusive, &mut outer, receiver.place, span, false)?;
        let mut contents = self.contents(&slot, &descriptor, span);
        let place =
            self.dereference_storage(Access::Exclusive, &mut contents, Some(&slot), span, false)?;
        self.writable(&place, span)?;
        let contents = self.contents(&place, cursor, span);
        self.require_ready(
            Operand {
                ty: cursor,
                borrowing: &contents,
                place: Some(&place),
                temporary: None,
                span,
            },
            ir::Passing::Exclusive,
        )?;
        Ok(self.borrow_site(
            &place,
            Access::Exclusive,
            Site::RelayReceiver(span, depth),
            Position::RelayReceiver(span, depth),
        ))
    }

    fn bound_effect_header(
        &mut self,
        wrapper: &CallHeader<'_>,
        span: Span,
    ) -> Result<Option<(BoundRelay, CallHeader<'a>)>> {
        let Some(relay) = wrapper
            .declaration
            .and_then(|id| self.program.traits.bound_relays.get(&id))
        else {
            return Ok(None);
        };
        let method = relay.method;
        let subject = self.inference.ty(&wrapper.types[method.subject]);
        if matches!(subject, Ty::Parameter(_)) {
            return Err(Diagnostic::new(
                span,
                "T010",
                "a bound method relay needs a fixed implementation head at the calling boundary",
            ));
        }
        let assumptions = &self.program.signatures[self.function].type_requirements;
        let (selected, types, mut origins) = method
            .select(self.program, &subject, assumptions)
            .ok_or_else(|| {
                Diagnostic::new(
                    span,
                    "T001",
                    "bound method relay has no implementation for its subject",
                )
            })?;
        // Registration matches the requirement's invocation binders to the
        // wrapper in order. Selection only supplies the implementation's
        // inherited origins; never infer missing invocation binders from a
        // substituted receiver or a concrete associated type.
        origins.extend(
            wrapper
                .origins
                .iter()
                .copied()
                .skip(usize::from(relay.reborrow)),
        );
        let effect = CallHeader::new(self.program, selected, types, origins);
        effect.check_contract_size([], span)?;
        let output = self.inference.ty(&wrapper.ty(&wrapper.signature.result));
        if effect.signature.params.len() != wrapper.signature.params.len()
            || effect
                .signature
                .params
                .iter()
                .zip(&wrapper.signature.params)
                .any(|(actual, declared)| {
                    self.inference.ty(&effect.ty(&actual.ty))
                        != Self::relay_receiver_type(
                            &self.inference.ty(&wrapper.ty(&declared.ty)),
                            *relay,
                        )
                })
            || self.inference.ty(&effect.ty(&effect.signature.result)) != output
        {
            return Err(Diagnostic::new(
                span,
                "B003",
                "bound method input or output does not match the instantiated relay contract",
            ));
        }
        let mut application = TypeApplication {
            ty: output,
            arguments: effect.types.clone(),
            type_requirements: effect.type_requirements(),
            obligations: Default::default(),
        };
        for (a, b) in effect.requirements() {
            application.obligations.requirements.require(a, b);
        }
        application.close(
            self.program,
            self.function,
            &|ty| self.inference.ty(ty),
            span,
        )?;
        self.admit_type_use(&crate::check::value_types::TypeUse {
            span,
            application,
            context: None,
        })?;
        self.validate_inference(span)?;
        Ok(Some((*relay, effect)))
    }
}
