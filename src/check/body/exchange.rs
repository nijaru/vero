use super::{FunctionChecker, preparation::CallOperand};
use crate::ast;
use crate::ir::{Builtin, Call, Expr, ExprKind, Ty, loans::Access};
use crate::source::{Diagnostic, Result, Span};

impl FunctionChecker<'_> {
    pub(super) fn exchange(
        &mut self,
        builtin: Builtin,
        annotation: Option<Ty>,
        syntax: &[ast::Expr],
        span: Span,
    ) -> Result<Expr> {
        let base = self.active_arguments.len();
        let values = self.active_values.len();
        let left = self.exchange_call_operand(&syntax[0])?;
        let (left_ty, left_span) = self.call_operand_type(&left);
        let continuing = self.program.inhabited(&left_ty);
        let referent = if continuing {
            Some(self.exchange_referent(&left_ty, left_span)?)
        } else {
            None
        };
        let expected = annotation.as_ref().or(referent.as_ref());
        if let Some(ty) = expected {
            let signature = &self.program.signatures[self.function];
            crate::check::parameters::prove_requirements(
                self.program,
                &[crate::ir::parameters::TypeRequirement::Sized(ty.clone())],
                &signature.type_requirements,
                &signature.bounds,
                span,
            )?;
        }
        let left = self.prepare_exchange_target(left, expected)?;
        if continuing {
            // Keep displaced DATA live during preparation. Full readiness is
            // checked at activation against the then-current contents.
            let place = match &left {
                CallOperand::Value(value) => self.referent_place(value),
                CallOperand::Reserved(index) => {
                    let super::preparation::Preparation::Reservation(pending) =
                        &self.active_arguments[*index]
                    else {
                        unreachable!()
                    };
                    pending.address.place.clone().expect("exchange address")
                }
            };
            let contents = self.contents(&place, referent.as_ref().unwrap(), left_span);
            self.active_values.extend(contents.positions().cloned());
        }
        let isolated = (!continuing).then(|| self.hypothetical());
        self.capabilities.forget_expression(syntax[1].span);
        let right = if matches!(builtin, Builtin::Swap) {
            let right = self.exchange_call_operand(&syntax[1])?;
            self.prepare_exchange_target(right, expected)?
        } else {
            let right = self.exchange_call_operand(&syntax[1])?;
            match right {
                CallOperand::Value(mut value) => {
                    if let Some(expected) = expected {
                        *value = self.exchange_operand(*value, expected)?;
                    }
                    if self.program.inhabited(&value.ty) {
                        *value = self.own_argument(*value)?;
                    }
                    CallOperand::Value(value)
                }
                CallOperand::Reserved(index) => {
                    let (ty, span) = self.call_operand_type(&CallOperand::Reserved(index));
                    if let Some(expected) = expected {
                        self.exchange_type(&ty, expected, span)?;
                    }
                    CallOperand::Reserved(index)
                }
            }
        };
        let mut args = self.unpack_call_operands(base, vec![left, right]);
        if let Some(scope) = isolated {
            self.finish_hypothetical_operands(scope, [&mut args[1].value], span)?;
        }
        let stopped = args
            .iter()
            .any(|arg| !self.program.inhabited(&arg.value.ty));
        let output = if matches!(builtin, Builtin::Replace) {
            expected.cloned().unwrap_or(Ty::Never)
        } else {
            Ty::Unit
        };
        if !stopped {
            self.activate_call_operands(&mut args)?;
            // Embedded origins are invariant; outer descriptor regions remain
            // independent. Coercion preserves the canonical captured recipe.
            if let Some(expected) = expected {
                args = args
                    .into_iter()
                    .enumerate()
                    .map(|(index, arg)| {
                        let target = index == 0 || matches!(builtin, Builtin::Swap);
                        let ty = if target {
                            let mut ty = arg.value.ty.clone();
                            let Ty::Reference { referent, .. } = &mut ty else {
                                unreachable!()
                            };
                            **referent = expected.clone();
                            ty
                        } else {
                            expected.clone()
                        };
                        self.coerce_call_operand(arg, &ty)
                    })
                    .collect::<Result<Vec<_>>>()?;
            }
        }
        self.active_arguments.truncate(base);
        self.active_values.truncate(values);
        let mut value = self.invocation(Call::Builtin(builtin), args, output, span);
        let ExprKind::Call { args, .. } = &value.kind else {
            return Ok(value);
        };
        let mut left_place = self.referent_place(&args[0].value);
        self.freeze_place_address(&mut left_place, args[0].value.span);
        let right = &args[1].value;
        let mut right_place = matches!(builtin, Builtin::Swap).then(|| self.referent_place(right));
        if let Some(place) = &mut right_place {
            self.freeze_place_address(place, right.span);
        }
        value.borrowing = self.exchange_contents(
            builtin,
            &output_for_target(&args[0].value.ty),
            &left_place,
            right,
            right_place.as_ref(),
            span,
        )?;
        Ok(value)
    }

    fn exchange_contents(
        &mut self,
        builtin: Builtin,
        ty: &Ty,
        left: &crate::ir::Place,
        right: &Expr,
        right_place: Option<&crate::ir::Place>,
        span: Span,
    ) -> Result<crate::ir::borrowing::Borrowing> {
        // Each captured target denotes one actual initialized slot. Keep both
        // sides in the same address world rather than scattering their old and
        // replacement inventories independently into every possible target.
        if let Some(choices) = self.exchange_address_choices(left, right_place, span)? {
            return self.selected_address_effects(choices, span, |checker, selected| {
                checker.exchange_contents(builtin, ty, selected, right, right_place, span)
            });
        }
        if let Some(place) = right_place
            && let Some(choices) = self.exchange_address_choices(place, Some(left), span)?
        {
            return self.selected_address_effects(choices, span, |checker, selected| {
                checker.exchange_contents(builtin, ty, left, right, Some(selected), span)
            });
        }
        let left_contents = self.contents(left, ty, span);
        if matches!(builtin, Builtin::Replace) {
            if self.ephemeral_borrow(self.retained_places(right.borrowing.positions().cloned())) {
                return Err(Diagnostic::new(
                    right.span,
                    "B003",
                    "writable storage cannot retain a temporary owner; bind the owner first",
                ));
            }
            self.check_storage_retention(
                left,
                self.retained_places(right.borrowing.positions().cloned()),
                span,
            )?;
            let displaced = self.freeze_value(&left_contents, span);
            self.store_contents(left, &[], &right.borrowing, false, span)?;
            Ok(displaced)
        } else {
            let right_place = right_place.expect("swap has two captured targets");
            let left_addresses = self.physical(left);
            let right_addresses = self.physical(right_place);
            // Sibling slice elements can have overlapping *summaries* despite
            // having disjoint activated access. This does not distinguish the
            // stored graphs of two elements, so only use it for borrow-free
            // payloads. Keep normal invalidation and stores either way.
            if left_addresses
                .iter()
                .any(|left| right_addresses.iter().any(|right| left.overlaps(right)))
                && (self.program.contains_borrow(ty)
                    || self.joint_place_access(left, right_place)
                        != crate::check::authority::proof::Proof::yes())
            {
                return Err(Diagnostic::new(
                    span,
                    "B002",
                    "swap requires nonoverlapping storage",
                ));
            }
            let right_contents = self.contents(right_place, ty, span);
            self.check_storage_retention(
                left,
                self.retained_places(right_contents.positions().cloned()),
                span,
            )?;
            self.check_storage_retention(
                right_place,
                self.retained_places(left_contents.positions().cloned()),
                span,
            )?;
            // A getter's &mut T carrier and its loaded T have different
            // lifecycles; their snapshots must not share expression coordinates.
            use crate::ir::capabilities::ExchangeSide;
            let left_contents = self.freeze_exchange(&left_contents, span, ExchangeSide::Left);
            let right_contents = self.freeze_exchange(&right_contents, span, ExchangeSide::Right);
            self.store_contents(left, &[], &right_contents, false, span)?;
            self.store_contents(right_place, &[], &left_contents, false, span)?;
            Ok(Default::default())
        }
    }

    fn exchange_address_choices(
        &self,
        place: &crate::ir::Place,
        other: Option<&crate::ir::Place>,
        span: Span,
    ) -> Result<Option<super::selection::AddressChoices>> {
        use super::capabilities::Opaque;
        use crate::{check::authority::proof::Proof, ir::PlaceRoot};
        let Some(mut choices) = self.address_choices(place) else {
            return Ok(None);
        };
        if let Some(other) = other
            && let PlaceRoot::Through {
                positions: left, ..
            } = &place.root
            && let PlaceRoot::Through {
                positions: right, ..
            } = &other.root
            && let ([left], [right]) = (left.as_slice(), right.as_slice())
            && [left, right].iter().all(|position| {
                let value = self.capabilities.value(position);
                value.access == Access::Exclusive && value.opaque == Opaque::None
            })
            && self.capabilities.permission(left, right) == Proof::yes()
            && self.capabilities.permission(right, left) == Proof::yes()
            && self.whole_storage_targets(place).is_some()
            && let Some(targets) = self.whole_storage_targets(other)
        {
            // Joint Ex DATA excludes an actual overlapping pair, not every
            // overlap in its marginal candidate sets. Discard only impossible
            // finite address worlds; never infer Q from MAY target equality.
            if !choices.retain_targets(|target| targets.iter().any(|other| !target.overlaps(other)))
            {
                return Err(Diagnostic::new(
                    span,
                    "B002",
                    "swap requires nonoverlapping storage",
                ));
            }
        }
        Ok(Some(choices))
    }

    fn exchange_call_operand(&mut self, syntax: &ast::Expr) -> Result<CallOperand> {
        if let ast::ExprKind::Borrow {
            place,
            exclusive: true,
        } = &syntax.kind
        {
            let address = self.expr_access(place, None, false)?;
            self.reserve_call_address(address, syntax.span, false)
        } else {
            Ok(CallOperand::Value(Box::new(self.expr(syntax, None)?)))
        }
    }

    fn exchange_referent(&self, ty: &Ty, span: Span) -> Result<Ty> {
        match ty {
            Ty::Reference {
                access: Access::Exclusive,
                referent,
                ..
            } => Ok(*referent.clone()),
            _ => Err(Diagnostic::new(
                span,
                "T001",
                "exchange target requires an explicit exclusive reference",
            )),
        }
    }

    fn prepare_exchange_target(
        &mut self,
        operand: CallOperand,
        expected: Option<&Ty>,
    ) -> Result<CallOperand> {
        let (ty, span) = self.call_operand_type(&operand);
        if !self.program.inhabited(&ty) {
            return Ok(operand);
        }
        let referent = self.exchange_referent(&ty, span)?;
        if let Some(expected) = expected {
            self.exchange_type(&referent, expected, span)?;
        }
        match operand {
            CallOperand::Value(value) => {
                let value = self.own_argument(*value)?;
                Ok(CallOperand::Value(Box::new(value)))
            }
            reserved => Ok(reserved),
        }
    }

    fn exchange_type(&mut self, actual: &Ty, expected: &Ty, span: Span) -> Result<()> {
        if !self.inference.numeric_compatible(actual, expected)
            || self.inference.ty(actual).physical() != self.inference.ty(expected).physical()
        {
            return Err(self.mismatch(
                span,
                &self.inference.ty(actual),
                &self.inference.ty(expected),
            ));
        }
        if !self.inference.applications(
            self.program,
            actual,
            expected,
            true,
            &self.program.signatures[self.function].bounds,
        ) {
            return Err(Diagnostic::new(
                span,
                "B003",
                "exchange requires invariant embedded origins",
            ));
        }
        Ok(())
    }

    fn exchange_operand(&mut self, value: Expr, expected: &Ty) -> Result<Expr> {
        if self.program.inhabited(&value.ty) {
            self.exchange_type(&value.ty, expected, value.span)?;
        }
        self.coerce(value, expected)
    }
}

fn output_for_target(ty: &Ty) -> Ty {
    let Ty::Reference { referent, .. } = ty else {
        unreachable!("exchange reference target")
    };
    *referent.clone()
}
