use super::FunctionChecker;
use crate::{
    check::typing::ResolvedPattern,
    ir::{
        self, Place,
        borrowing::{Borrowing, Component},
        loans::{Access, Site},
    },
    source::{Diagnostic, Result, Span},
};

impl FunctionChecker<'_> {
    pub(super) fn check_pattern(
        &mut self,
        pattern: &ResolvedPattern,
        consuming: bool,
    ) -> Result<()> {
        for (span, ty) in &pattern.records {
            if let Some(application) = self.typing.optional_use(*span).cloned() {
                self.admit_type_use(&application)?;
            }
            if consuming && self.program.destructor(ty).is_some() {
                return Err(Diagnostic::new(
                    *span,
                    "B001",
                    "cannot destructure a type with custom Drop",
                ));
            }
        }
        Ok(())
    }

    pub(super) fn bind_pattern(
        &mut self,
        pattern: ResolvedPattern,
        source_ty: &ir::Ty,
        borrowing: &Borrowing,
        place: Option<&Place>,
    ) -> Result<Vec<ir::PatternBinding>> {
        for binding in &pattern.bindings {
            let components: Vec<_> = binding
                .fields
                .iter()
                .copied()
                .map(Component::Field)
                .collect();
            let source = self.program.component_type(source_ty, &components);
            let borrowing = if binding.passing.borrowed() {
                let mut place = place.expect("borrowed pattern storage").clone();
                place.fields.extend(components.iter().cloned());
                self.borrow_site(
                    &place,
                    if binding.passing == ir::Passing::Exclusive {
                        Access::Exclusive
                    } else {
                        Access::Shared
                    },
                    Site::Pattern(binding.local),
                    ir::capabilities::Position::Expression(binding.span, components),
                )
            } else {
                let mut borrowing = borrowing.clone();
                for component in components {
                    borrowing = borrowing.project(component);
                }
                borrowing
            };
            let ty = self.typing.local(binding.local).clone();
            if binding.passing.borrowed() {
                let ir::Ty::Reference {
                    origin, referent, ..
                } = &ty
                else {
                    unreachable!("borrowed pattern binding")
                };
                self.inference.witness_type(self.program, referent, *origin);
            } else {
                self.relate_reference_validity(&source, &ty);
            }
            if ty.borrow().is_some() {
                self.retain_origin_evidence(&ty, &borrowing, true);
                self.require_type(&ty, binding.span)?;
                self.validate_inference(binding.span)?;
            }
            self.bind(binding.local, borrowing);
        }
        Ok(pattern.bindings)
    }

    pub(super) fn discard_pattern(
        &mut self,
        bindings: &[ir::PatternBinding],
        span: Span,
        continuing: bool,
    ) -> Result<()> {
        self.cleanup_owners(
            ir::PatternBinding::discarded(bindings)
                .into_iter()
                .map(|binding| super::cleanup::Owner::Local(binding.local)),
            span,
            continuing,
        )?;
        if continuing {
            self.validate_cleanup_retention(span)?;
        }
        Ok(())
    }

    pub(super) fn destructure(
        &mut self,
        syntax: &crate::ast::Expr,
        span: Span,
    ) -> Result<ir::Stmt> {
        let facts = self.typing.destructure(span).clone();
        self.check_pattern(&facts.pattern, true)?;
        let value = self.expr(syntax, facts.expected.as_ref())?;
        let continuing = self.program.inhabited(&value.ty);
        let value = self.own(value)?;
        if !continuing {
            return Ok(ir::Stmt::Expr(value));
        }
        let bindings = self.bind_pattern(facts.pattern, &value.ty, &value.borrowing, None)?;
        self.consume_temporary(&value);
        for binding in bindings.iter().filter(|binding| !binding.discard) {
            if self
                .loans
                .temporary(self.retained_loans(self.states[&binding.local].borrowing.loans()))
            {
                return Err(Diagnostic::new(
                    binding.span,
                    "B003",
                    "a view cannot retain a temporary owner; bind the owner first",
                ));
            }
        }
        self.live = self.flow.after[&span].clone();
        self.discard_pattern(&bindings, span, true)?;
        Ok(ir::Stmt::Destructure { bindings, value })
    }
}
