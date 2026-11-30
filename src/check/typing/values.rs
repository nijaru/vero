use super::{Elaborator, Field, Symbol};
use crate::{
    ast,
    ir::{Ty, TypeVariable, origins::Owner},
    source::{Diagnostic, Result, Span},
};
use std::collections::BTreeSet;

pub(super) fn variant_context(expected: Option<&Ty>) -> Option<&Ty> {
    expected.map(|ty| {
        let mut value = ty;
        while let Ty::Reference { referent, .. } = value {
            value = referent;
        }
        match value {
            Ty::FunctionPointer(callback) => &callback.result,
            _ => ty,
        }
    })
}

impl Elaborator<'_> {
    pub(super) fn contextual_case(
        &mut self,
        name: &str,
        args: Option<&[ast::Expr]>,
        span: Span,
        expected: Option<&Ty>,
        admitted: bool,
    ) -> Result<Ty> {
        let context = self.contextual_case_identity(span, expected)?;
        let owner = if args.is_none() {
            variant_context(Some(&context)).expect("context term")
        } else {
            &context
        };
        if matches!(owner, Ty::TypeVariable(_)) {
            self.contextual_cases.insert(span);
            self.pending_initializers(args.unwrap_or_default().iter(), admitted)?;
            return Ok(self.deferred_result(context, span));
        }
        let constructor = self.values.contextual_constructor(name, owner, span)?;
        match args {
            Some(args) => self.construct(constructor, args, span, admitted),
            None if constructor.payload.is_some() && !matches!(context, Ty::FunctionPointer(_)) => {
                Err(Diagnostic::new(
                    span,
                    "T001",
                    "variant needs a payload in this value context",
                ))
            }
            None => self.bare_variant(constructor, span, admitted),
        }
    }

    fn contextual_case_identity(&mut self, span: Span, expected: Option<&Ty>) -> Result<Ty> {
        // Identity is a stable source hole, distinct from the computed result:
        // a payload may diverge, and pending calls cannot establish control flow.
        let identity = self.components.variable(TypeVariable::Case(span));
        if let Some(mut expected) = expected {
            // A case constructs its nominal owner. A shared input may view that
            // owner afterwards; it does not make the constructor reference-valued.
            while let Ty::Reference { referent, .. } = expected {
                expected = referent;
            }
            if matches!(self.resolved(&identity), Ty::TypeVariable(_))
                && !matches!(expected, Ty::TypeVariable(_))
            {
                self.constrain_shape(&identity, expected, span)?;
            } else {
                self.defer_hint(identity.clone(), expected.clone(), span);
            }
        }
        Ok(self.resolved(&identity))
    }

    fn pending_initializers<'s>(
        &mut self,
        arguments: impl Iterator<Item = &'s ast::Expr>,
        admitted: bool,
    ) -> Result<()> {
        let mut continuing = true;
        for argument in arguments {
            let ty = self.expr(argument, None, true, admitted && continuing)?;
            continuing &= self.inhabited(&ty) != Some(false);
        }
        Ok(())
    }

    pub(super) fn bare_variant(
        &mut self,
        constructor: super::Constructor,
        span: Span,
        admitted: bool,
    ) -> Result<Ty> {
        let Some(payload) = &constructor.payload else {
            return self.construct(constructor, &[], span, admitted);
        };
        if self
            .values
            .program
            .variant_fields(constructor.tag)
            .is_some()
        {
            return Err(Diagnostic::new(
                span,
                "T010",
                "named variant constructors need a field initializer",
            ));
        }
        self.values.variant_value_access(constructor.tag, span)?;
        // The applied constructor fixes its nominal arguments at formation.
        // A fresh origin bound by the expected pointer belongs to invocation,
        // not to the type of the value this constructor can capture.
        crate::check::value_types::require_fixed_constructor_origins(
            &constructor.owner.application.ty,
            span,
        )?;
        self.prepare_use(&constructor.owner)?;
        let ty = Ty::FunctionPointer(Box::new(crate::ir::PointerContract::closed(
            vec![payload.clone()],
            constructor.owner.application.ty.clone(),
        )));
        self.facts.variant_values.insert(span, constructor);
        Ok(ty)
    }

    pub(super) fn construct(
        &mut self,
        constructor: super::Constructor,
        args: &[ast::Expr],
        span: Span,
        admitted: bool,
    ) -> Result<Ty> {
        if self
            .values
            .program
            .variant_fields(constructor.tag)
            .is_some()
        {
            return Err(Diagnostic::new(
                span,
                "T001",
                "named variant requires brace-delimited fields",
            ));
        }
        self.prepare_use(&constructor.owner)?;
        let mut ty = self.resolved(&constructor.owner.application.ty);
        let payload = match (&constructor.payload, args) {
            (Some(expected), [syntax]) => {
                self.prepare_input(syntax.span, expected);
                Some(self.expr(syntax, Some(expected), true, admitted)?)
            }
            (None, []) => None,
            _ => {
                return Err(Diagnostic::new(
                    span,
                    "T001",
                    "wrong number of variant arguments",
                ));
            }
        };
        if let Some(payload) = payload {
            ty = match self.inhabited(&payload) {
                Some(false) => Ty::Never,
                None => self.deferred_result(ty, span),
                Some(true) => match (constructor.tag, ty) {
                    (crate::ir::Tag::Ok, Ty::Result(_, error)) => {
                        Ty::Result(Box::new(payload), error)
                    }
                    (crate::ir::Tag::Err, Ty::Result(ok, _)) => Ty::Result(ok, Box::new(payload)),
                    (_, ty) => ty,
                },
            };
        }
        self.facts.constructors.insert(span, constructor);
        self.facts.calls.insert(span, super::Call::Constructor);
        Ok(ty)
    }

    pub(super) fn nominal(
        &mut self,
        path: &ast::ValuePath<'_>,
        expected: Option<&Ty>,
        span: Span,
    ) -> Result<Ty> {
        let explicit = path.arguments(path.names.len(), span)?;
        let application =
            if let Some(application) = self.values.lexical_self(&path.names, explicit, span)? {
                application
            } else {
                match self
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
                }
            };
        self.prepare_use(&application)?;
        if let Some(previous) = self.facts.uses.get(&span) {
            let previous = previous.application.ty.clone();
            self.constrain_shape(&previous, &application.application.ty, span)?;
        }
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
        if let ast::ExprKind::ContextualCase(name) = &path.kind {
            let context = self.contextual_case_identity(span, expected)?;
            if matches!(context, Ty::TypeVariable(_)) {
                self.contextual_cases.insert(span);
                self.pending_initializers(fields.iter().map(|(_, expr)| expr), admitted)?;
                return Ok(self.deferred_result(context, span));
            }
            let constructor = self.values.contextual_constructor(name, &context, span)?;
            return self.named_variant(constructor, fields, span, admitted);
        }
        let resolved = self.declaration_path(path)?;
        if resolved.names.len() > 1
            && let Some(constructor) = self.values.constructor(&resolved, span, expected)?
        {
            return self.named_variant(constructor, fields, span, admitted);
        }
        let ty = self.nominal(&resolved, expected, span)?;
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
        for (name, syntax) in fields {
            let index = self.field_index(record, name, syntax.span)?;
            let expected = self.values.program.field_type(&ty, index);
            self.prepare_input(syntax.span, &expected);
        }
        let mut seen = BTreeSet::new();
        let mut selected = Vec::new();
        let mut continuing = true;
        let mut unknown = false;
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
            unknown |= self.inhabited(&value).is_none();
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
        Ok(if !continuing {
            Ty::Never
        } else if unknown {
            self.deferred_result(ty, span)
        } else {
            ty
        })
    }

    fn named_variant(
        &mut self,
        constructor: super::Constructor,
        fields: &[(String, ast::Expr)],
        span: Span,
        admitted: bool,
    ) -> Result<Ty> {
        let program = self.values.program;
        let labels = program
            .variant_fields(constructor.tag)
            .ok_or_else(|| Diagnostic::new(span, "T001", "variant has no named fields"))?;
        self.values.variant_value_access(constructor.tag, span)?;
        self.prepare_use(&constructor.owner)?;
        let ty = self.resolved(&constructor.owner.application.ty);
        let payload = self.resolved(constructor.payload.as_ref().expect("named product"));
        let mut selected = Vec::with_capacity(fields.len());
        let mut seen = BTreeSet::new();
        for (name, syntax) in fields {
            let index = labels
                .iter()
                .position(|label| label == name)
                .ok_or_else(|| {
                    Diagnostic::new(syntax.span, "N002", format!("unknown variant field {name}"))
                })?;
            if !seen.insert(index) {
                return Err(Diagnostic::new(
                    syntax.span,
                    "N001",
                    "duplicate field initializer",
                ));
            }
            let field = program.field_type(&payload, index);
            self.prepare_input(syntax.span, &field);
            selected.push((index, field));
        }
        if seen.len() != labels.len() {
            let missing = labels
                .iter()
                .enumerate()
                .filter(|(index, _)| !seen.contains(index))
                .map(|(_, name)| name.as_str())
                .collect::<Vec<_>>()
                .join(", ");
            return Err(Diagnostic::new(
                span,
                "T001",
                format!("variant initializer is missing fields: {missing}"),
            ));
        }
        let mut continuing = true;
        let mut unknown = false;
        for ((_, syntax), (_, expected)) in fields.iter().zip(&selected) {
            let value = self.expr(syntax, Some(expected), true, admitted && continuing)?;
            unknown |= self.inhabited(&value).is_none();
            continuing &= self.inhabited(&value) != Some(false);
        }
        self.facts
            .records
            .insert(span, selected.into_iter().map(|(index, _)| index).collect());
        self.facts.constructors.insert(span, constructor);
        Ok(if !continuing {
            Ty::Never
        } else if unknown {
            self.deferred_result(ty, span)
        } else {
            ty
        })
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
            if let Some((ty, bits, application)) = self.values.numeric_constant(&path, span)? {
                if let Some(application) = application {
                    self.prepare_use(&application)?;
                    self.facts.uses.insert(span, application);
                }
                self.facts.fields.insert(span, Field::Numeric(bits));
                return Ok(ty);
            }
            if let Some(constructor) =
                self.values
                    .constructor(&path, span, variant_context(expected))?
            {
                self.facts.fields.insert(span, Field::Constructor);
                return self.bare_variant(constructor, span, admitted);
            }
        }
        if let Some(ty) = self.function_value(syntax, expected)? {
            return Ok(ty);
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
        if let Ty::Tuple(items) = &ty {
            if !name.bytes().all(|byte| byte.is_ascii_digit()) {
                return Err(Diagnostic::new(
                    span,
                    "T001",
                    "tuple fields require a decimal positional selector",
                ));
            }
            let index = name
                .parse::<usize>()
                .ok()
                .filter(|index| *index < items.len())
                .ok_or_else(|| {
                    Diagnostic::new(
                        span,
                        "T001",
                        "tuple selector is out of bounds for its arity",
                    )
                })?;
            self.facts.fields.insert(span, Field::Record(index));
            return Ok(items[index].clone());
        }
        let Ty::Record(record, _) = &ty else {
            return Err(Diagnostic::new(
                span,
                "T001",
                "field access requires a record or tuple",
            ));
        };
        let index = self.field_index(*record, name, span)?;
        self.values.field_access(*record, index, span)?;
        self.facts.fields.insert(span, Field::Record(index));
        Ok(self.values.program.field_type(&ty, index))
    }
}
