use super::{FunctionChecker, unify};
use crate::{
    ast::{self, MatchMode},
    ir::{self, Expr, ExprKind, Passing, Ty, loans::Access, origins::Origin},
    source::{Diagnostic, Result, Span},
};

impl FunctionChecker<'_> {
    pub(super) fn matching(
        &mut self,
        mode: MatchMode,
        syntax: &ast::Expr,
        arms: &[ast::Arm],
        expected: Option<&Ty>,
        required: bool,
        span: Span,
    ) -> Result<Expr> {
        let mut value = self.expr(syntax, None)?;
        if mode == MatchMode::Read {
            while matches!(value.ty, Ty::Reference { .. }) {
                value = self.dereference(value, span, true)?;
            }
        } else if matches!(value.ty, Ty::Reference { .. }) {
            return Err(Diagnostic::new(
                span,
                "B001",
                "match move and match mut require a nominal value; dereference explicitly to access its referent",
            ));
        }
        let tags = self.tags(&value.ty, span)?;
        let consuming = mode == MatchMode::Move;
        if consuming {
            if self.program.destructor(&value.ty).is_some() {
                return Err(Diagnostic::new(
                    span,
                    "B001",
                    "cannot destructure a type with custom Drop",
                ));
            }
            value = self.extract(value)?;
            self.consume_temporary(&value);
        } else if let Some(place) = &value.place {
            self.available(place, span)?;
            if mode == MatchMode::Mut {
                self.writable(place, span)?;
            } else {
                self.conflict(place, false, span)?;
            }
        } else if mode == MatchMode::Mut {
            return Err(Diagnostic::new(
                span,
                "B004",
                "match mut requires writable nominal storage",
            ));
        }
        let place =
            if consuming {
                None
            } else {
                Some(value.place.clone().unwrap_or_else(|| {
                    self.temporary_place(value.span, &value.ty, &value.borrowing)
                }))
            };
        let output_region = self.cleanup_regions.len() - 1;
        let output_depth = self.depth;
        let before = self.snapshot();
        let mut paths = Vec::new();
        let mut checked_arms = Vec::new();
        let mut seen = Vec::new();
        let mut ty = Ty::Never;
        for arm in arms {
            self.restore(before.clone());
            let (tag, owner, payload) = self
                .constructor(
                    &arm.pattern.path.path().expect("pattern has a parsed path"),
                    arm.pattern.span,
                    Some(&value.ty),
                )?
                .ok_or_else(|| {
                    Diagnostic::new(arm.pattern.span, "N002", "unknown match constructor")
                })?;
            // An explicit pattern may anchor a still-inferred scrutinee argument.
            // Compare their current constraints; Draft canonicalization happens once.
            if self.inference.ty(&owner) != self.inference.ty(&value.ty) {
                return Err(self.mismatch(arm.pattern.span, &owner, &value.ty));
            }
            if seen.contains(&tag) {
                return Err(Diagnostic::new(
                    arm.pattern.span,
                    "T004",
                    "duplicate match arm",
                ));
            }
            seen.push(tag);
            let reachable = self.program.inhabited(&value.ty) && tags.contains(&tag);
            let isolated = (!reachable).then(|| self.hypothetical());
            if let Some(place) = &place {
                self.select_variant(place, tag.component());
            }
            self.depth += 1;
            self.cleanup_regions.push();
            let mut passing = Passing::ReadCopy;
            let binding = match (payload, &arm.pattern.binding) {
                (Some(payload), Some(name)) => {
                    let contents = self.complete_projection(
                        &payload,
                        value.borrowing.project(tag.component()),
                        arm.pattern.span,
                    );
                    passing = match mode {
                        MatchMode::Move => Passing::Take,
                        MatchMode::Mut => Passing::Exclusive,
                        MatchMode::Read if self.program.copyable(&payload) => Passing::ReadCopy,
                        MatchMode::Read => Passing::Shared,
                    };
                    let (binding_ty, borrowing) = if passing.borrowed() {
                        let mut payload_place = place.clone().expect("nonconsuming match storage");
                        payload_place.fields.push(tag.component());
                        // Populate only the selected payload. Lifetime-only leaves
                        // preserve its declaration facts without supplying DATA.
                        self.store_contents(
                            &payload_place,
                            &[],
                            &contents,
                            false,
                            arm.pattern.span,
                        )?;
                        let access = if passing == Passing::Exclusive {
                            Access::Exclusive
                        } else {
                            Access::Shared
                        };
                        // The binding addresses the payload, not its own descriptor slot.
                        let borrowing = self.borrow_place(&payload_place, access, arm.pattern.span);
                        (
                            Ty::Reference {
                                origin: Origin::inferred(self.function, arm.pattern.span, 0),
                                access,
                                referent: Box::new(payload),
                            },
                            borrowing,
                        )
                    } else {
                        (payload, contents)
                    };
                    Some(self.bind(
                        self.flow.bindings[&arm.pattern.span],
                        name,
                        binding_ty,
                        false,
                        None,
                        borrowing,
                    ))
                }
                (None, None) => None,
                _ => {
                    return Err(Diagnostic::new(
                        arm.pattern.span,
                        "T001",
                        "pattern payload does not match the variant",
                    ));
                }
            };
            if let Some(local) = binding {
                self.cleanup_regions
                    .register(super::cleanup::Owner::Local(local));
            }
            let inferred = if ty == Ty::Never { None } else { Some(&ty) };
            let mut body = self.block_context(
                &arm.body,
                if reachable {
                    expected.or(inferred)
                } else {
                    None
                },
                required && reachable,
            )?;
            if reachable {
                ty = unify(&self.inference.ty(&ty), &self.inference.ty(&body.ty))
                    .ok_or_else(|| self.mismatch(arm.pattern.span, &body.ty, &ty))?;
            }
            if let Some(local) = binding
                && body.ty != Ty::Never
            {
                let escapes = body.tail.as_ref().is_some_and(|tail| {
                    self.loans
                        .places(self.retained_loans(tail.borrowing.loans()))
                        .iter()
                        .any(|place| place.local() == Some(local))
                });
                let stored = self.flow.after[&arm.body.span].iter().any(|holder| {
                    self.states.get(holder).is_some_and(|state| {
                        state.alive
                            && !state.moved
                            && self
                                .loans
                                .places(self.retained_loans(state.borrowing.loans()))
                                .iter()
                                .any(|place| place.local() == Some(local))
                    })
                });
                if escapes || stored {
                    return Err(Diagnostic::new(
                        arm.pattern.span,
                        "B003",
                        "borrowed value escapes its pattern binding",
                    ));
                }
            }
            if reachable && body.ty != Ty::Never {
                self.transfer_block_result(&body, span, output_region, output_depth);
            }
            for owner in self.cleanup_regions.pop().into_iter().rev() {
                match owner {
                    super::cleanup::Owner::Local(local) => {
                        self.states.get_mut(&local).expect("pattern state").alive = false;
                    }
                    super::cleanup::Owner::Temporary(owner) => {
                        self.temporary_contents.remove(&owner);
                    }
                }
            }
            if reachable && body.ty != Ty::Never {
                paths.push(self.snapshot());
            }
            if let Some(isolated) = isolated {
                self.finish_hypothetical(isolated, &mut body, arm.pattern.span)?;
            }
            self.depth -= 1;
            checked_arms.push(ir::Arm {
                tag,
                reachable,
                binding,
                passing,
                body,
            });
        }
        if tags.iter().any(|tag| !seen.contains(tag)) {
            return Err(Diagnostic::new(
                span,
                "T004",
                "match must handle every variant",
            ));
        }
        let values = checked_arms
            .iter()
            .filter(|arm| arm.reachable && arm.body.ty != Ty::Never)
            .map(|arm| arm.body.tail.as_ref().map(|tail| &tail.borrowing))
            .collect::<Vec<_>>();
        let borrowing = self.join(&before, &paths, span, &values);
        let mut expression = self.expression(
            ty,
            ExprKind::Match {
                value: Box::new(value),
                consuming,
                arms: checked_arms,
            },
            span,
        );
        expression.borrowing = borrowing;
        Ok(expression)
    }
}
