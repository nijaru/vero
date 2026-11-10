use super::FunctionChecker;
use crate::ast;
use crate::check::typing::Field;
use crate::ir::{Expr, ExprKind, Ty, borrowing::Component};
use crate::source::Result;

impl FunctionChecker<'_> {
    pub(super) fn field(
        &mut self,
        syntax: &ast::Expr,
        base: &ast::Expr,
        reading: bool,
    ) -> Result<Expr> {
        let span = syntax.span;
        let field = match self.typing.field(span).clone() {
            Field::Numeric(bits) => {
                if let Some(application) = self.typing.optional_use(span).cloned() {
                    self.admit_type_use(&application)?;
                }
                let ty = self.typing.ty(span).clone();
                let kind = match &ty {
                    Ty::Integer(_) => ExprKind::Int(bits),
                    Ty::Float(_) => ExprKind::Float(bits),
                    _ => unreachable!("checked numeric constant"),
                };
                return Ok(self.expression(ty, kind, span));
            }
            Field::Constructor => {
                let (tag, ty, _) = self.constructor(span)?;
                return Ok(self.expression(ty, ExprKind::Construct { tag, payload: None }, span));
            }
            resolved @ (Field::Record(_) | Field::Terminal) => resolved,
        };
        let mut base = self.expr_access(base, None, false)?;
        while matches!(base.ty, Ty::Reference { .. }) {
            base = self.dereference(base, span, false)?;
        }
        if let Some(place) = &base.place {
            self.storage_available(place, span)?;
        }
        if !self.program.inhabited(&base.ty) {
            return Ok(base);
        }
        let Field::Record(field) = field else {
            unreachable!("continuing resolved record field")
        };
        let ty = self.program.field_type(&base.ty, field);
        let storage = base.place.clone().or_else(|| {
            if base.is_value() || self.temporary_contents.contains_key(&base.span) {
                if !self.temporary_contents.contains_key(&base.span) {
                    self.register_temporary(base.span, &base.ty, &base.borrowing);
                    base.temporary = Some(base.span);
                    base.borrowing = self.temporary_contents[&base.span].borrowing.clone();
                }
                Some(crate::ir::Place {
                    root: crate::ir::PlaceRoot::Temporary(base.span),
                    fields: vec![],
                })
            } else {
                None
            }
        });
        let place = storage.as_ref().map(|place| {
            let mut place = place.clone();
            place.fields.push(Component::Field(field));
            place
        });
        if reading && let Some(place) = &place {
            self.available(place, span)?;
        }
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
