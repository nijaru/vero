use super::{FunctionChecker, Symbol};
use crate::ast;
use crate::check::methods::{Member, owner};
use crate::ir::{Expr, ExprKind, Passing, Ty, loans::Access, origins::Owner};
use crate::source::{Diagnostic, Result, Span};

impl FunctionChecker<'_> {
    pub(super) fn associated_member(
        &mut self,
        path: &ast::ValuePath<'_>,
        callee: &ast::Expr,
        span: Span,
    ) -> Result<Option<Member>> {
        let Some((name, prefix)) = path.names.split_last() else {
            return Ok(None);
        };
        let nominal = match self.type_symbol(prefix) {
            Some(Symbol::Record(id)) => Some(Owner::Record(id)),
            Some(Symbol::Enum(id)) => Some(Owner::Enum(id)),
            Some(Symbol::Alias(id)) => {
                self.names.symbol(self.module, prefix, span)?;
                owner(&self.names.alias_template(self.program, id, span)?.ty)
            }
            _ => None,
        };
        let Some(nominal) = nominal else {
            return Ok(None);
        };
        let Some(member) = self.names.member(nominal, name, self.module, span)? else {
            return Ok(None);
        };
        self.names.symbol(self.module, prefix, span)?;
        let application = path.application.as_ref();
        if application.is_some_and(|application| {
            application.prefix != prefix.len() && application.prefix != path.names.len()
        }) {
            return Err(Diagnostic::new(
                span,
                "T001",
                "origin arguments must follow the declaration name",
            ));
        }
        let type_arguments = application
            .filter(|application| application.prefix == prefix.len())
            .map(|application| application.arguments);
        if let Some(Symbol::Alias(id)) = self.type_symbol(prefix) {
            let field = if let ast::ExprKind::Specialize { base, .. } = &callee.kind {
                base.as_ref()
            } else {
                callee
            };
            let ast::ExprKind::Field(base, _) = &field.kind else {
                unreachable!("associated member path")
            };
            // Type-prefix application and function application are different
            // inference sites, even when they occur in one source call.
            self.alias_value_type(id, type_arguments, None, base.span)?;
        } else if type_arguments.is_some() {
            return Err(Diagnostic::new(
                span,
                "T001",
                "origin-free nominal takes no origin arguments",
            ));
        }
        if member.receiver {
            return Err(Diagnostic::new(
                span,
                "T001",
                "method requires a value receiver",
            ));
        }
        Ok(Some(member))
    }

    pub(super) fn value_member(&self, ty: &Ty, name: &str, span: Span) -> Result<Option<Member>> {
        let mut ty = ty;
        while let Ty::Reference { referent, .. } = ty {
            ty = referent;
        }
        let Some(nominal) = owner(ty) else {
            return Ok(None);
        };
        let Some(member) = self.names.member(nominal, name, self.module, span)? else {
            return Ok(None);
        };
        if !member.receiver {
            return Err(Diagnostic::new(
                span,
                "T001",
                "associated function requires a type prefix",
            ));
        }
        Ok(Some(member))
    }

    pub(super) fn adjust_receiver(
        &mut self,
        mut value: Expr,
        expected: &Ty,
        passing: Passing,
        span: Span,
    ) -> Result<Expr> {
        if !self.program.inhabited(&value.ty) {
            return Ok(value);
        }
        let Ty::Reference {
            access, referent, ..
        } = expected
        else {
            while matches!(value.ty, Ty::Reference { .. }) {
                value = self.dereference(value, span, false)?;
            }
            if passing == Passing::Take && value.place.is_some() {
                return Err(Diagnostic::new(
                    span,
                    "B001",
                    "taking an existing receiver requires move",
                ));
            }
            return Ok(value);
        };
        // Find the descriptor immediately above the implementing nominal,
        // retaining each read-only clamp along deeper reference routes.
        while let Ty::Reference {
            referent: inner, ..
        } = &value.ty
        {
            if owner(inner) == owner(referent) {
                break;
            }
            value = self.dereference(value, span, false)?;
        }
        if *access == Access::Shared {
            if matches!(
                &value.ty,
                Ty::Reference {
                    access: Access::Shared,
                    ..
                }
            ) {
                return Ok(value);
            }
            if matches!(value.ty, Ty::Reference { .. }) {
                value = self.dereference(value, span, false)?;
            }
            return self.borrow_value(value, false, span);
        }
        if passing != Passing::Take {
            // Read/exclusive slot contracts require an existing descriptor.
            // In particular, mut self cannot receive an invented writable slot.
            return Ok(value);
        }
        if matches!(value.kind, ExprKind::Move(_)) {
            return Ok(value);
        }
        if matches!(value.ty, Ty::Reference { .. }) {
            value = self.dereference(value, span, false)?;
        }
        self.borrow_value(value, true, span)
    }
}
