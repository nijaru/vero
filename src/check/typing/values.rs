use super::{Elaborator, Field, Symbol};
use crate::{
    ast,
    ir::{Tag, Ty, TypeVariable, loans::Access, origins::Owner},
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

    fn tags(&self, ty: &Ty, span: Span) -> Result<Vec<Tag>> {
        Ok(match ty {
            Ty::Result(ok, error) => [(Tag::Ok, ok), (Tag::Err, error)]
                .into_iter()
                .filter(|(_, ty)| self.inhabited(ty) != Some(false))
                .map(|(tag, _)| tag)
                .collect(),
            Ty::Enum(id, _) => (0..self.values.program.enums[*id].variants.len())
                .filter(|&variant| {
                    self.values
                        .program
                        .variant_type(ty, variant)
                        .as_ref()
                        .is_none_or(|ty| self.inhabited(ty) != Some(false))
                })
                .map(|variant| Tag::Variant { id: *id, variant })
                .collect(),
            Ty::BuiltinEnum(kind) => kind.variants().iter().copied().map(Tag::Builtin).collect(),
            _ if !(self.inhabited(ty) != Some(false)) => Vec::new(),
            _ => {
                return Err(Diagnostic::new(
                    span,
                    "T001",
                    "match requires a Result or enum",
                ));
            }
        })
    }

    pub(super) fn matching(
        &mut self,
        value: &ast::Expr,
        arms: &[ast::Arm],
        expected: Option<&Ty>,
        required: bool,
        span: Span,
        admitted: bool,
    ) -> Result<Ty> {
        let mut value_ty = self.expr(value, None, true, admitted)?;
        let scrutinee_ty = value_ty.clone();
        let reference = matches!(value_ty, Ty::Reference { .. });
        let structural = arms
            .iter()
            .any(|arm| matches!(arm.pattern.kind, ast::PatternKind::Constructor { .. }));
        if structural
            && arms
                .iter()
                .any(|arm| matches!(arm.pattern.kind, ast::PatternKind::Binding(_)))
        {
            return Err(Diagnostic::new(
                span,
                "T010",
                "whole-binding arms cannot coexist with structural match arms yet",
            ));
        }
        let mut borrow = None;
        if structural {
            // A structural pattern peels reference shells only to reach its
            // tested shape; whole/wildcard patterns never do.
            while let Ty::Reference {
                access, referent, ..
            } = value_ty
            {
                borrow = Some(match (borrow, access) {
                    (Some(Access::Shared), _) | (_, Access::Shared) => Access::Shared,
                    _ => Access::Exclusive,
                });
                value_ty = *referent;
            }
        }
        let unresolved = matches!(value_ty, Ty::TypeVariable(_));
        if unresolved {
            let Some((arm, path)) = arms.iter().find_map(|arm| match &arm.pattern.kind {
                ast::PatternKind::Constructor { path, .. } => Some((arm, path)),
                ast::PatternKind::Wildcard | ast::PatternKind::Binding(_) => None,
            }) else {
                // A catchall covers variants, but cannot guess a scrutinee type.
                return Ok(self.deferred(span));
            };
            let shape = if let Some(shape) = self.match_shapes.get(&span) {
                self.resolved(shape)
            } else {
                let path = path.path().expect("parsed pattern path");
                let shape =
                    if path.names.len() == 1 && matches!(path.names[0].as_str(), "Ok" | "Err") {
                        Ty::Result(
                            Box::new(self.components.variable(TypeVariable::Result(span, false))),
                            Box::new(self.components.variable(TypeVariable::Result(span, true))),
                        )
                    } else {
                        let constructor = self
                            .values
                            .constructor(&path, arm.pattern.span, None)?
                            .ok_or_else(|| {
                            Diagnostic::new(arm.pattern.span, "N002", "unknown match constructor")
                        })?;
                        self.prepare_use(&constructor.owner)?;
                        self.resolved(&constructor.owner.application.ty)
                    };
                self.match_shapes.insert(span, shape.clone());
                shape
            };
            self.defer_match(value_ty, shape.clone(), span);
            value_ty = shape;
        } else if let Some(shape) = self.match_shapes.get(&span).cloned() {
            self.constrain(&value_ty, &shape, span)?;
        }
        if arms.is_empty() && !structural && self.inhabited(&value_ty) != Some(false) {
            let nominal = matches!(value_ty, Ty::Result(..) | Ty::Enum(..))
                || matches!(&value_ty, Ty::Reference { referent, .. }
                    if matches!(referent.as_ref(), Ty::Result(..) | Ty::Enum(..)));
            return Err(Diagnostic::new(
                span,
                if nominal { "T004" } else { "T001" },
                "empty match requires a proved-uninhabited scrutinee",
            ));
        }
        let tags = if structural {
            self.tags(&value_ty, span)?
        } else {
            Vec::new()
        };
        self.facts.match_tags.insert(span, tags.clone());
        let mut uncertain = unresolved
            || match &value_ty {
                Ty::Result(ok, error) => {
                    self.inhabited(ok).is_none() || self.inhabited(error).is_none()
                }
                _ => false,
            };
        let mut seen = Vec::new();
        let mut catchall = false;
        let mut ty = Ty::Never;
        for arm in arms {
            if catchall {
                return Err(Diagnostic::new(
                    arm.pattern.span,
                    "T004",
                    "a catchall must be the final match arm",
                ));
            }
            let (reachable, pattern) = if let ast::PatternKind::Constructor { path, payload } =
                &arm.pattern.kind
            {
                let constructor = self
                    .values
                    .constructor(
                        &path.path().expect("parsed pattern path"),
                        arm.pattern.span,
                        Some(&value_ty),
                    )?
                    .ok_or_else(|| {
                        Diagnostic::new(arm.pattern.span, "N002", "unknown match constructor")
                    })?;
                self.prepare_use(&constructor.owner)?;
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
                let readiness = if unresolved {
                    None
                } else {
                    constructor
                        .payload
                        .as_ref()
                        .map_or(Some(true), |ty| self.inhabited(ty))
                };
                uncertain |= readiness.is_none();
                let reachable = readiness == Some(true)
                    && self.inhabited(&value_ty) != Some(false)
                    && tags.contains(&constructor.tag);
                let pattern = match (&constructor.payload, payload) {
                    (Some(payload), Some(pattern)) => {
                        self.resolve_pattern(pattern, payload, borrow, false)?
                    }
                    (None, None) => super::ResolvedPattern::default(),
                    _ => {
                        return Err(Diagnostic::new(
                            arm.pattern.span,
                            "T001",
                            "pattern payload does not match the variant",
                        ));
                    }
                };
                self.facts
                    .constructors
                    .insert(arm.pattern.span, constructor);
                (reachable, pattern)
            } else if matches!(arm.pattern.kind, ast::PatternKind::Binding(_)) {
                catchall = true;
                let reachable = !unresolved
                    && self.inhabited(&value_ty) != Some(false)
                    && (!structural || tags.iter().any(|tag| !seen.contains(tag)));
                let mut pattern = super::ResolvedPattern::default();
                let local = self.flow.bindings[&arm.pattern.span];
                self.pattern_leaf(local, arm.pattern.span, &value_ty, None, &[], &mut pattern)?;
                (reachable, pattern)
            } else {
                catchall = true;
                let reachable = !unresolved
                    && self.inhabited(&value_ty) != Some(false)
                    && (!structural || tags.iter().any(|tag| !seen.contains(tag)));
                let mut pattern = super::ResolvedPattern::default();
                let local = self.flow.bindings[&arm.pattern.span];
                if reference {
                    // The wildcard matches the descriptor without peeling it;
                    // record the local's type but acquire no referent binding.
                    self.facts.locals.insert(local, scrutinee_ty.clone());
                } else {
                    self.pattern_leaf(local, arm.pattern.span, &value_ty, None, &[], &mut pattern)?;
                }
                (reachable, pattern)
            };
            self.facts.patterns.insert(arm.pattern.span, pattern);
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
                ty = self.joined(&ty, &body, span)?;
            }
        }
        if !uncertain && !catchall && tags.iter().any(|tag| !seen.contains(tag)) {
            return Err(Diagnostic::new(
                span,
                "T004",
                "match must handle every variant",
            ));
        }
        Ok(if uncertain { self.deferred(span) } else { ty })
    }
}
