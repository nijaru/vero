//! A checked requirement plus the original activated receiver is a deferred
//! whole transition, not an ordinary result with an empty borrowing graph.
use super::FunctionChecker;
use crate::{
    ast,
    check::{
        call_header::CallHeader, traits::relay_limit, type_application::TypeApplication, typing,
    },
    ir::{
        self, Call, ExprKind, OperandStorage, Tag, Ty,
        borrowing::Borrowing,
        capabilities::{CallSite, Position},
        origins::{Origin, Owner},
        traits::{BoundRelay, RelayKind},
    },
    source::{Diagnostic, Result, Span},
};

impl<'a> FunctionChecker<'a> {
    pub(in crate::check) fn check_bound_relay(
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
            let same_input = match (&input, original) {
                (Ty::Reference { referent: a, .. }, Ty::Reference { referent: b, .. })
                    if relay.kind == RelayKind::Step =>
                {
                    a == b
                }
                _ => input == *original,
            };
            if target.kind != relay.kind
                || target.method.trait_id != relay.method.trait_id
                || target.method.requirement != relay.method.requirement
                || !matches!(argument.kind, ast::ExprKind::Name(_))
                || self.flow.local(argument) != Some(0)
                || !same_input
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
            Self::admit_relay_operand(&value, relay.kind)?;
            return Ok(self.relay_tail(syntax.span, value));
        }
        let Some(&typing::Call::Bound {
            method: selected,
            receiver: site,
        }) = self.typing.optional_call(call.span)
        else {
            if relay.kind != RelayKind::Step {
                return Err(relay_limit(call.span));
            }
            // An untouched cursor and immediate absence already work for this
            // signature. Keep that case without granting private-body purity
            // to callers: the public transition admits either path.
            let body = self.block(syntax, Some(result))?;
            let output = match (body.statements.as_slice(), body.tail.as_deref()) {
                ([], Some(tail)) | ([ir::Stmt::Return(tail)], None) => tail,
                _ => return Err(relay_limit(call.span)),
            };
            if matches!(output.kind, ExprKind::Construct { tag, payload: None }
                if tag == self.bound_empty_tag(result))
            {
                return Ok(body);
            }
            return Err(relay_limit(call.span));
        };
        let ast::ExprKind::Call { callee, args, .. } = &call.kind else {
            unreachable!("checked bound call site");
        };
        let ast::ExprKind::Field(receiver, _) = &callee.kind else {
            return Err(relay_limit(call.span));
        };
        if selected != relay.method || !args.is_empty() || self.flow.local(receiver) != Some(0) {
            return Err(relay_limit(call.span));
        }
        let receiver = self.call_receiver(callee)?;
        let signature = &self.program.signatures[self.function];
        let owner = Owner::Function(self.function);
        let types = (0..signature.parameters.types.len())
            .map(|index| Ty::Parameter(ir::parameters::TypeParameter { owner, index }))
            .collect();
        let origins = (0..signature.parameters.origins.len())
            .map(|index| Origin::Parameter { owner, index })
            .collect();
        let header = CallHeader::new(self.program, self.function, types, origins);
        let mut value = self.prepared_call(
            header.defer_relay_effects(),
            Call::Bound(relay.method),
            Some((receiver, site)),
            &[],
            vec![],
            call.span,
        )?;
        Self::admit_relay_operand(&value, relay.kind)?;
        let ExprKind::Call { types, origins, .. } = &mut value.kind else {
            unreachable!("checked bound invocation")
        };
        // The edge carries the rigid subject identity, not a second application
        // of the wrapper itself. Native closure supplies the override arguments.
        types.clear();
        origins.clear();
        Ok(self.relay_tail(syntax.span, value))
    }

    fn admit_relay_operand(value: &ir::Expr, kind: RelayKind) -> Result<()> {
        let ExprKind::Call { args, delivery, .. } = &value.kind else {
            unreachable!("prepared whole relay")
        };
        let [operand] = args.as_slice() else {
            return Err(relay_limit(value.span));
        };
        let original = match (kind, &operand.storage, &operand.value.kind) {
            (
                RelayKind::Step,
                OperandStorage::ReservedReference { adjusted: true },
                ExprKind::Borrow(address),
            ) => matches!(&address.kind, ExprKind::Deref(base)
                if matches!(base.kind, ExprKind::Local(0))),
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

    pub(super) fn bound_effect_header(
        &mut self,
        wrapper: &CallHeader<'_>,
        span: Span,
    ) -> Result<Option<(RelayKind, CallHeader<'a>)>> {
        let Some(relay) = wrapper
            .declaration
            .and_then(|id| self.program.traits.bound_relays.get(&id))
        else {
            return Ok(None);
        };
        let method = relay.method;
        let subject = self.inference.ty(&wrapper.types[method.subject]);
        if crate::ir::traits::Head::of(&subject).is_none() {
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
        origins.extend(wrapper.origins.iter().copied());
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
                        != self.inference.ty(&wrapper.ty(&declared.ty))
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
        Ok(Some((relay.kind, effect)))
    }
}
