use super::{FunctionChecker, Symbol};
use crate::{
    ast,
    ir::{
        self, Ty,
        borrowing::{Borrowing, Component},
    },
    source::{Diagnostic, Result, Span},
};
use std::collections::BTreeSet;

impl FunctionChecker<'_> {
    pub(super) fn destructure(
        &mut self,
        path: &ast::Expr,
        fields: &[ast::FieldBinding],
        mutable: bool,
        syntax: &ast::Expr,
        span: Span,
    ) -> Result<ir::Stmt> {
        let path = path.path().expect("destructuring has a parsed path");
        let explicit = path.arguments(path.names.len(), span)?;
        let (record, expected) = match self.names.symbol(self.module, &path.names, span)? {
            Symbol::Record(record) => (
                record,
                if explicit.is_some() {
                    Some(self.nominal_type(
                        crate::ir::origins::Owner::Record(record),
                        explicit,
                        None,
                        span,
                    )?)
                } else {
                    None
                },
            ),
            Symbol::Alias(alias) => {
                let ty = self.alias_value_type(alias, explicit, None, span)?;
                let Ty::Record(record, _) = &ty else {
                    return Err(Diagnostic::new(
                        span,
                        "T001",
                        "destructuring needs a record type",
                    ));
                };
                (*record, Some(ty))
            }
            _ => {
                return Err(Diagnostic::new(
                    span,
                    "T001",
                    "destructuring needs a record type",
                ));
            }
        };
        if self.program.records[record].destructor.is_some() {
            return Err(Diagnostic::new(
                span,
                "B001",
                "cannot destructure a type with custom Drop",
            ));
        }
        for field in 0..self.program.records[record].fields.len() {
            self.value_types().field_access(record, field, span)?;
        }
        let mut seen = BTreeSet::new();
        let mut selected = vec![];
        for field in fields {
            let index = self.program.records[record]
                .fields
                .iter()
                .position(|member| member.name == field.field)
                .ok_or_else(|| {
                    Diagnostic::new(field.span, "N002", format!("unknown field {}", field.field))
                })?;
            if !seen.insert(index) {
                return Err(Diagnostic::new(
                    field.span,
                    "N001",
                    "duplicate destructured field",
                ));
            }
            selected.push(index);
        }
        if seen.len() != self.program.records[record].fields.len() {
            return Err(Diagnostic::new(
                span,
                "T001",
                "record pattern must list every field",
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
        let mut bindings = vec![];
        for (field, index) in fields.iter().zip(selected) {
            let (mut ty, borrowing) = if continuing {
                (
                    self.program.field_type(&value.ty, index),
                    value.borrowing.project(Component::Field(index)),
                )
            } else {
                (Ty::Never, Borrowing::default())
            };
            if continuing && ty.borrow().is_some() {
                // Like an unannotated ordinary binding, a standalone descriptor
                // gets its own inferred outer origin; its referent stays invariant.
                ty = self.open_descriptor(&ty, field.span);
                self.retain_origin_evidence(&ty, &borrowing, true);
                self.require_type(&ty, field.span)?;
                self.validate_inference(field.span)?;
            }
            let local = self.bind(
                self.flow.bindings[&field.span],
                &field.binding,
                ty,
                mutable,
                None,
                borrowing,
            );
            bindings.push((index, local));
        }
        Ok(if continuing {
            ir::Stmt::Destructure {
                fields: bindings,
                value,
            }
        } else {
            ir::Stmt::Expr(value)
        })
    }
}
