use super::FunctionChecker;
use crate::{
    ast,
    ir::{self, Ty, borrowing::Component},
    source::{Diagnostic, Result, Span},
};

impl FunctionChecker<'_> {
    pub(super) fn destructure(
        &mut self,
        fields: &[ast::FieldBinding],
        syntax: &ast::Expr,
        span: Span,
    ) -> Result<ir::Stmt> {
        let facts = self.typing.destructure(span).clone();
        if let Some(application) = self.typing.optional_use(span).cloned() {
            self.admit_type_use(&application)?;
        }
        let record = facts.record;
        let expected = facts.expected;
        let selected = facts.fields;
        if self.program.records[record].destructor.is_some() {
            return Err(Diagnostic::new(
                span,
                "B001",
                "cannot destructure a type with custom Drop",
            ));
        }
        let value = self.expr(syntax, expected.as_ref())?;
        let continuing = self.program.inhabited(&value.ty);
        if continuing && !matches!(value.ty,Ty::Record(id,_) if id==record) {
            return Err(Diagnostic::new(
                value.span,
                "T001",
                "record pattern does not match the value type",
            ));
        }
        let value = self.own(value)?;
        if self
            .loans
            .temporary(self.retained_loans(value.borrowing.loans()))
        {
            return Err(Diagnostic::new(
                value.span,
                "B003",
                "a view cannot retain a temporary owner; bind the owner first",
            ));
        }
        if !continuing {
            return Ok(ir::Stmt::Expr(value));
        }
        let mut bindings = vec![];
        for (field, index) in fields.iter().zip(selected) {
            let ty = self.typing.local(self.flow.bindings[&field.span]).clone();
            let borrowing = value.borrowing.project(Component::Field(index));
            if ty.borrow().is_some() {
                // Like an unannotated ordinary binding, a standalone descriptor
                // gets its own inferred outer origin; its referent stays invariant.
                self.retain_origin_evidence(&ty, &borrowing, true);
                self.require_type(&ty, field.span)?;
                self.validate_inference(field.span)?;
            }
            let local = self.bind(self.flow.bindings[&field.span], borrowing);
            bindings.push((index, local));
        }
        Ok(ir::Stmt::Destructure {
            fields: bindings,
            value,
        })
    }
}
