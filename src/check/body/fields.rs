use super::{FunctionChecker, path};
use crate::ast;
use crate::ir::{Expr, ExprKind, Ty, borrowing::Component};
use crate::source::{Diagnostic, Result};

impl FunctionChecker<'_> {
    pub(super) fn field(
        &mut self,
        syntax: &ast::Expr,
        base: &ast::Expr,
        name: &str,
        expected: Option<&Ty>,
        reading: bool,
    ) -> Result<Expr> {
        let span = syntax.span;
        if let Some(path) = path(syntax)
            && self.flow.local(syntax).is_none()
            && let Some((tag, ty, payload)) = self.constructor(&path, span, expected)?
        {
            if payload.is_some() {
                return Err(Diagnostic::new(span, "T001", "variant needs a payload"));
            }
            return Ok(self.expression(ty, ExprKind::Construct { tag, payload: None }, span));
        }
        let mut base = self.expr_access(base, None, false)?;
        while matches!(base.ty, Ty::Reference { .. }) {
            base = self.dereference(base, span, false)?;
        }
        if let Some(place) = &base.place {
            self.available(place, span)?;
        }
        let Ty::Record(id, _) = &base.ty else {
            return Err(Diagnostic::new(
                span,
                "T001",
                "field access requires a record",
            ));
        };
        let field = self.program.records[*id]
            .fields
            .iter()
            .position(|(field, _)| field == name)
            .ok_or_else(|| Diagnostic::new(span, "N002", format!("unknown field {name}")))?;
        let ty = self.program.field_type(&base.ty, field);
        let place = base.place.as_ref().map(|place| {
            let mut place = place.clone();
            place.fields.push(Component::Field(field));
            place
        });
        if reading
            && self.program.copyable(&ty)
            && let Some(place) = &place
        {
            self.conflict(place, false, span)?;
        }
        let borrowing = base.borrowing.project(Component::Field(field));
        let mut value = self.expression(ty, ExprKind::Field(Box::new(base), field), span);
        value.borrowing = borrowing;
        value.place = place;
        Ok(value)
    }
}
