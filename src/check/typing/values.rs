use super::{Destructure, Elaborator, Field, Symbol};
use crate::{
    ast::{self, MatchMode},
    ir::{
        Passing, Tag, Ty,
        loans::Access,
        origins::{Origin, Owner},
    },
    source::{Diagnostic, Result, Span},
};
use std::collections::BTreeSet;

impl Elaborator<'_> {
    fn nominal(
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
            Symbol::Alias(id) => self.values.alias(id, explicit, expected, span)?,
            _ => {
                return Err(Diagnostic::new(
                    span,
                    "T001",
                    "record construction needs a record type",
                ));
            }
        };
        let ty = application.application.ty.clone();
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
            continuing &= self.values.program.inhabited(&value);
            selected.push(index);
        }
        if seen.len() != self.values.program.records[record].fields.len() {
            return Err(Diagnostic::new(
                span,
                "T001",
                "record initializer is missing fields",
            ));
        }
        self.facts.records.insert(span, selected);
        Ok(if continuing { ty } else { Ty::Never })
    }

    fn field_index(&self, record: usize, name: &str, span: Span) -> Result<usize> {
        self.values.program.records[record]
            .fields
            .iter()
            .position(|field| field.name == name)
            .ok_or_else(|| Diagnostic::new(span, "N002", format!("unknown field {name}")))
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
                    self.facts.uses.insert(span, application);
                }
                self.facts.fields.insert(span, Field::Float(bits));
                return Ok(Ty::Float(kind));
            }
            if let Some(constructor) = self.values.constructor(&path, span, expected)? {
                if constructor.payload.is_some() {
                    return Err(Diagnostic::new(span, "T001", "variant needs a payload"));
                }
                let ty = constructor.owner.application.ty.clone();
                self.facts.constructors.insert(span, constructor);
                self.facts.fields.insert(span, Field::Constructor);
                return Ok(ty);
            }
        }
        let mut ty = self.expr(base, None, true, admitted)?;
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
        if !self.values.program.inhabited(&ty) {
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

    pub(super) fn destructure(
        &mut self,
        path: &ast::Expr,
        fields: &[ast::FieldBinding],
        value: &ast::Expr,
        span: Span,
        admitted: bool,
    ) -> Result<Ty> {
        let path = path.path().expect("parsed destructuring path");
        let explicit = path.arguments(path.names.len(), span)?;
        let (record, expected) =
            match self
                .values
                .names
                .symbol(self.values.module, &path.names, span)?
            {
                Symbol::Record(record) => (
                    record,
                    if explicit.is_some() {
                        Some(self.nominal(&path, None, span)?)
                    } else {
                        None
                    },
                ),
                Symbol::Alias(_) => {
                    let ty = self.nominal(&path, None, span)?;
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
        for index in 0..self.values.program.records[record].fields.len() {
            self.values.field_access(record, index, span)?;
        }
        let mut selected = Vec::new();
        let mut seen = BTreeSet::new();
        for field in fields {
            let index = self.field_index(record, &field.field, field.span)?;
            if !seen.insert(index) {
                return Err(Diagnostic::new(
                    field.span,
                    "N001",
                    "duplicate destructured field",
                ));
            }
            selected.push(index);
        }
        if seen.len() != self.values.program.records[record].fields.len() {
            return Err(Diagnostic::new(
                span,
                "T001",
                "record pattern must list every field",
            ));
        }
        let ty = self.expr(value, expected.as_ref(), true, admitted)?;
        let continuing = self.values.program.inhabited(&ty);
        if continuing && !matches!(ty, Ty::Record(id, _) if id == record) {
            return Err(Diagnostic::new(
                value.span,
                "T001",
                "record pattern does not match the value type",
            ));
        }
        for (field, &index) in fields.iter().zip(&selected) {
            let mut ty = if continuing {
                self.values.program.field_type(&ty, index)
            } else {
                Ty::Never
            };
            if ty.borrow().is_some() {
                ty = self.open_descriptor(&ty, field.span);
            }
            self.facts
                .locals
                .insert(self.flow.bindings[&field.span], ty);
        }
        self.facts.destructures.insert(
            span,
            Destructure {
                record,
                expected,
                fields: selected,
            },
        );
        Ok(ty)
    }

    fn tags(&self, ty: &Ty, span: Span) -> Result<Vec<Tag>> {
        Ok(match ty {
            Ty::Result(ok, error) => [(Tag::Ok, ok), (Tag::Err, error)]
                .into_iter()
                .filter(|(_, ty)| self.values.program.inhabited(ty))
                .map(|(tag, _)| tag)
                .collect(),
            Ty::Enum(id, _) => (0..self.values.program.enums[*id].variants.len())
                .filter(|&variant| {
                    self.values
                        .program
                        .variant_type(ty, variant)
                        .as_ref()
                        .is_none_or(|ty| self.values.program.inhabited(ty))
                })
                .map(|variant| Tag::Variant { id: *id, variant })
                .collect(),
            Ty::BuiltinEnum(kind) => kind.variants().iter().copied().map(Tag::Builtin).collect(),
            _ if !self.values.program.inhabited(ty) => Vec::new(),
            _ => {
                return Err(Diagnostic::new(
                    span,
                    "T001",
                    "match requires a Result or enum",
                ));
            }
        })
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "match context and structural continuation are independent"
    )]
    pub(super) fn matching(
        &mut self,
        mode: MatchMode,
        value: &ast::Expr,
        arms: &[ast::Arm],
        expected: Option<&Ty>,
        required: bool,
        span: Span,
        admitted: bool,
    ) -> Result<Ty> {
        let mut value_ty = self.expr(value, None, true, admitted)?;
        if mode == MatchMode::Read {
            while let Ty::Reference { referent, .. } = value_ty {
                value_ty = *referent;
            }
        } else if matches!(value_ty, Ty::Reference { .. }) {
            return Err(Diagnostic::new(
                span,
                "B001",
                "match move and match mut require a nominal value; dereference explicitly to access its referent",
            ));
        }
        let tags = self.tags(&value_ty, span)?;
        self.facts.match_tags.insert(span, tags.clone());
        let mut seen = Vec::new();
        let mut ty = Ty::Never;
        for arm in arms {
            let constructor = self
                .values
                .constructor(
                    &arm.pattern.path.path().expect("parsed pattern path"),
                    arm.pattern.span,
                    Some(&value_ty),
                )?
                .ok_or_else(|| {
                    Diagnostic::new(arm.pattern.span, "N002", "unknown match constructor")
                })?;
            self.constrain(
                &constructor.owner.application.ty,
                &value_ty,
                arm.pattern.span,
            )?;
            if seen.contains(&constructor.tag) {
                return Err(Diagnostic::new(
                    arm.pattern.span,
                    "T004",
                    "duplicate match arm",
                ));
            }
            seen.push(constructor.tag);
            let reachable =
                self.values.program.inhabited(&value_ty) && tags.contains(&constructor.tag);
            match (&constructor.payload, &arm.pattern.binding) {
                (Some(payload), Some(_)) => {
                    let passing = match mode {
                        MatchMode::Move => Passing::Take,
                        MatchMode::Mut => Passing::Exclusive,
                        MatchMode::Read if self.values.program.copyable(payload) => {
                            Passing::ReadCopy
                        }
                        MatchMode::Read => Passing::Shared,
                    };
                    self.facts.pattern_passes.insert(arm.pattern.span, passing);
                    let binding = if passing.borrowed() {
                        Ty::Reference {
                            origin: Origin::inferred(self.values.function, arm.pattern.span, 0),
                            access: if passing == Passing::Exclusive {
                                Access::Exclusive
                            } else {
                                Access::Shared
                            },
                            referent: Box::new(payload.clone()),
                        }
                    } else {
                        payload.clone()
                    };
                    self.facts
                        .locals
                        .insert(self.flow.bindings[&arm.pattern.span], binding);
                }
                (None, None) => {
                    self.facts
                        .pattern_passes
                        .insert(arm.pattern.span, Passing::ReadCopy);
                }
                _ => {
                    return Err(Diagnostic::new(
                        arm.pattern.span,
                        "T001",
                        "pattern payload does not match the variant",
                    ));
                }
            }
            self.facts
                .constructors
                .insert(arm.pattern.span, constructor);
            let inferred = (ty != Ty::Never).then_some(&ty);
            let body = self.block(
                &arm.body,
                if reachable {
                    expected.or(inferred)
                } else {
                    None
                },
                required && reachable,
                admitted && reachable,
            )?;
            if reachable {
                ty = self.joined(&ty, &body, arm.pattern.span)?;
            }
        }
        if tags.iter().any(|tag| !seen.contains(tag)) {
            return Err(Diagnostic::new(
                span,
                "T004",
                "match must handle every variant",
            ));
        }
        Ok(ty)
    }
}
