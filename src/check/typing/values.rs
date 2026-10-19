use super::{Elaborator, Field, Symbol};
use crate::{
    ast,
    ir::{Ty, origins::Owner},
    source::{Diagnostic, Result, Span},
};
use std::collections::BTreeSet;

impl Elaborator<'_> {
    pub(super) fn nominal(
        &mut self,
        path: &ast::ValuePath<'_>,
        expected: Option<&Ty>,
        span: Span,
    ) -> Result<Ty> {
        let explicit = path.arguments(path.names.len(), span)?;
        let application = match self
            .values
            .names
            .symbol(self.values.module, &path.names, span)?
        {
            Symbol::Record(id) => {
                self.values
                    .nominal(Owner::Record(id), explicit, expected, span)?
            }
            Symbol::Alias(id) => {
                let expected = expected.map(|mut ty| {
                    while let Ty::Reference { referent, .. } = ty {
                        ty = referent;
                    }
                    ty
                });
                self.values.alias(id, explicit, expected, span)?
            }
            _ => {
                return Err(Diagnostic::new(
                    span,
                    "T001",
                    "record construction needs a record type",
                ));
            }
        };
        self.prepare_use(&application)?;
        let ty = self.resolved(&application.application.ty);
        self.facts.uses.insert(span, application);
        Ok(ty)
    }

    pub(super) fn record(
        &mut self,
        path: &ast::Expr,
        fields: &[(String, ast::Expr)],
        span: Span,
        expected: Option<&Ty>,
        admitted: bool,
    ) -> Result<Ty> {
        let ty = self.nominal(&path.path().expect("parsed record path"), expected, span)?;
        let Ty::Record(record, _) = &ty else {
            return Err(Diagnostic::new(
                span,
                "T001",
                "record construction needs a record type",
            ));
        };
        let record = *record;
        for index in 0..self.values.program.records[record].fields.len() {
            self.values.field_access(record, index, span)?;
        }
        let mut seen = BTreeSet::new();
        let mut selected = Vec::new();
        let mut continuing = true;
        for (name, syntax) in fields {
            let index = self.field_index(record, name, syntax.span)?;
            if !seen.insert(index) {
                return Err(Diagnostic::new(
                    syntax.span,
                    "N001",
                    "duplicate field initializer",
                ));
            }
            let expected = self.values.program.field_type(&ty, index);
            let value = self.expr(syntax, Some(&expected), true, admitted && continuing)?;
            continuing &= self.inhabited(&value) != Some(false);
            selected.push(index);
        }
        if seen.len() != self.values.program.records[record].fields.len() {
            let missing = self.values.program.records[record]
                .fields
                .iter()
                .enumerate()
                .filter(|(index, _)| !seen.contains(index))
                .map(|(_, field)| field.name.as_str())
                .collect::<Vec<_>>()
                .join(", ");
            return Err(Diagnostic::new(
                span,
                "T001",
                format!("record initializer is missing fields: {missing}"),
            ));
        }
        self.facts.records.insert(span, selected);
        Ok(if continuing { ty } else { Ty::Never })
    }

    pub(super) fn field_index(&self, record: usize, name: &str, span: Span) -> Result<usize> {
        self.values.program.records[record]
            .fields
            .iter()
            .position(|field| field.name == name)
            .ok_or_else(|| {
                let available = self.values.program.records[record]
                    .fields
                    .iter()
                    .map(|field| field.name.as_str())
                    .collect::<Vec<_>>();
                let message = if available.is_empty() {
                    format!("unknown field {name}; the record has no fields")
                } else {
                    format!(
                        "unknown field {name}; available fields: {}",
                        available.join(", ")
                    )
                };
                Diagnostic::new(span, "N002", message)
            })
    }

    pub(super) fn field(
        &mut self,
        syntax: &ast::Expr,
        base: &ast::Expr,
        name: &str,
        expected: Option<&Ty>,
        admitted: bool,
    ) -> Result<Ty> {
        let span = syntax.span;
        if let Some(path) = syntax.path()
            && self.flow.local(syntax).is_none()
        {
            if let Some((kind, bits, application)) = self.values.float_constant(&path, span)? {
                if let Some(application) = application {
                    self.prepare_use(&application)?;
                    self.facts.uses.insert(span, application);
                }
                self.facts.fields.insert(span, Field::Float(bits));
                return Ok(Ty::Float(kind));
            }
            if let Some(constructor) = self.values.constructor(&path, span, expected)? {
                self.prepare_use(&constructor.owner)?;
                if constructor.payload.is_some() {
                    return Err(Diagnostic::new(span, "T001", "variant needs a payload"));
                }
                let ty = self.resolved(&constructor.owner.application.ty);
                self.facts.constructors.insert(span, constructor);
                self.facts.fields.insert(span, Field::Constructor);
                return Ok(ty);
            }
        }
        let mut ty = self.expr(base, None, true, admitted)?;
        ty = self.resolved(&ty);
        let mut root = &ty;
        while let Ty::Reference { referent, .. } = root {
            root = referent;
        }
        if matches!(root, Ty::TypeVariable(_)) {
            return Ok(self.deferred(span));
        }
        if self.values.member(&ty, name, span)?.is_some() {
            return Err(Diagnostic::new(
                span,
                "T010",
                "taking a method as a value requires an explicit closure",
            ));
        }
        while let Ty::Reference { referent, .. } = ty {
            ty = *referent;
        }
        if !(self.inhabited(&ty) != Some(false)) {
            self.facts.fields.insert(span, Field::Terminal);
            return Ok(ty);
        }
        let Ty::Record(record, _) = &ty else {
            return Err(Diagnostic::new(
                span,
                "T001",
                "field access requires a record",
            ));
        };
        let index = self.field_index(*record, name, span)?;
        self.values.field_access(*record, index, span)?;
        self.facts.fields.insert(span, Field::Record(index));
        Ok(self.values.program.field_type(&ty, index))
    }
}
