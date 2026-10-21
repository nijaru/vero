use super::{Destructure, Elaborator, PatternRecord, ResolvedPattern};
use crate::{
    ast::{self, BindingPatternKind, RecordPatternField},
    ir::{
        Passing, PatternBinding, PatternProjection, Ty, TypeVariable, loans::Access,
        origins::Origin,
    },
    source::{Diagnostic, Result, Span},
};
use std::collections::BTreeSet;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum PatternMode {
    #[default]
    Declaration,
    ScalarTest,
}

#[derive(Clone, Copy, Default)]
pub(super) struct PatternContext {
    pub borrow: Option<Access>,
    pub uncertain: bool,
    pub mode: PatternMode,
}

pub(super) struct IntegerBinding {
    ty: Ty,
    low: i128,
    high: i128,
}

impl IntegerBinding {
    fn validate(&self, ty: &Ty, span: Span) -> Result<()> {
        let Ty::Integer(kind) = ty else {
            unreachable!("integer bounds have a selected integer type")
        };
        if self.low == (*kind).min() && self.high == (*kind).max() {
            return Ok(());
        }
        Err(Diagnostic::new(
            span,
            "T004",
            "integer declaration pattern must cover the entire scrutinee type",
        ))
    }
}

impl Elaborator<'_> {
    // These obligations do not control flow. Select widths through all ordinary
    // contexts and numeric defaults before proving that a range is irrefutable.
    pub(super) fn validate_integer_bindings(&self) -> Result<()> {
        for (&span, integer) in &self.integer_bindings {
            integer.validate(&self.resolved(&integer.ty), span)?;
        }
        Ok(())
    }

    pub(super) fn destructure(
        &mut self,
        pattern: &ast::BindingPattern,
        value: &ast::Expr,
        span: Span,
        admitted: bool,
    ) -> Result<Ty> {
        // The initializer may be a record or any safe reference shell around
        // it. Constrain the tested shape, not the acquired head shape.
        let ty = self.expr(value, None, true, admitted)?;
        let resolved = self.resolve_pattern(
            pattern,
            &ty,
            PatternContext {
                mode: PatternMode::Declaration,
                ..PatternContext::default()
            },
        )?;
        self.facts.destructures.insert(
            span,
            Destructure {
                head: ty.clone(),
                pattern: resolved,
            },
        );
        Ok(ty)
    }

    pub(super) fn resolve_pattern(
        &mut self,
        pattern: &ast::BindingPattern,
        ty: &Ty,
        context: PatternContext,
    ) -> Result<ResolvedPattern> {
        let mut resolved = ResolvedPattern::default();
        self.pattern_at(pattern, ty, context, &mut Vec::new(), &mut resolved)?;
        Ok(resolved)
    }

    fn pattern_at(
        &mut self,
        pattern: &ast::BindingPattern,
        ty: &Ty,
        mut context: PatternContext,
        projection: &mut Vec<PatternProjection>,
        resolved: &mut ResolvedPattern,
    ) -> Result<()> {
        if matches!(pattern.kind, BindingPatternKind::Name { .. }) {
            let local = self.flow.bindings[&pattern.span];
            self.pattern_leaf(local, pattern.span, ty, context, projection, resolved)?;
            return Ok(());
        }
        // A test or decomposition peels shells only to reach its shape; each
        // shell clamps nested access read-only.
        let mut ty = self.resolved(ty);
        let prefix = projection.len();
        while let Ty::Reference {
            access, referent, ..
        } = ty
        {
            projection.push(PatternProjection::Deref);
            context.borrow = Some(match (context.borrow, access) {
                (Some(Access::Shared), _) | (_, Access::Shared) => Access::Shared,
                _ => Access::Exclusive,
            });
            ty = *referent;
        }
        if let BindingPatternKind::Bool(value) = pattern.kind {
            if matches!(ty, Ty::TypeVariable(_)) {
                self.defer_match(ty, Ty::Bool, pattern.span);
                ty = Ty::Bool;
                context.uncertain = true;
            } else {
                self.constrain(&Ty::Bool, &ty, pattern.span)?;
            }
            if context.mode != PatternMode::ScalarTest {
                return Err(Diagnostic::new(
                    pattern.span,
                    "T004",
                    "Bool declaration pattern is refutable",
                ));
            }
            resolved.scalar_tests.push(crate::ir::PatternTest {
                projection: projection.clone(),
                ty: ty.clone(),
                borrow: context.borrow,
                kind: crate::ir::MatchTest::Bool(value),
                span: pattern.span,
            });
            self.pattern_leaf(
                self.flow.bindings[&pattern.span],
                pattern.span,
                &ty,
                context,
                projection,
                resolved,
            )?;
            projection.truncate(prefix);
            return Ok(());
        }
        if let BindingPatternKind::Integer(integer) = &pattern.kind {
            self.integer_binding(pattern.span, integer, ty, context, projection, resolved)?;
            projection.truncate(prefix);
            return Ok(());
        }
        let BindingPatternKind::Record(record) = &pattern.kind else {
            unreachable!("scalar and name patterns handled above")
        };
        self.record_pattern_at(record, pattern.span, &ty, context, projection, resolved)?;
        projection.truncate(prefix);
        Ok(())
    }

    pub(super) fn resolve_record_pattern(
        &mut self,
        record: &ast::RecordPattern,
        span: Span,
        ty: &Ty,
        context: PatternContext,
    ) -> Result<ResolvedPattern> {
        let mut resolved = ResolvedPattern::default();
        self.record_pattern_at(record, span, ty, context, &mut Vec::new(), &mut resolved)?;
        Ok(resolved)
    }

    fn record_pattern_at(
        &mut self,
        record: &ast::RecordPattern,
        span: Span,
        ty: &Ty,
        mut context: PatternContext,
        projection: &mut Vec<PatternProjection>,
        resolved: &mut ResolvedPattern,
    ) -> Result<()> {
        let ast::RecordPattern { path, fields } = record;
        let previous = self.pattern_shapes.get(&span).cloned();
        let nominal = self.nominal(
            &path.path().expect("parsed record pattern path"),
            (ty != &Ty::Never && !matches!(ty, Ty::TypeVariable(_))).then_some(ty),
            span,
        )?;
        let Ty::Record(record, _) = &nominal else {
            return Err(Diagnostic::new(
                span,
                "T001",
                "destructuring needs a record type",
            ));
        };
        let record = *record;
        if let Some(previous) = previous {
            self.constrain(&nominal, &previous, span)?;
        }
        let unresolved = matches!(ty, Ty::TypeVariable(_));
        if unresolved {
            self.pattern_shapes.insert(span, nominal.clone());
            self.defer_match(ty.clone(), nominal.clone(), span);
        } else if ty != &Ty::Never {
            // Value-bottom coercion cannot select another representation's
            // fields. Even an empty nominal head must match this layout.
            self.constrain_shape(ty, &nominal, span)?;
        }
        context.uncertain |= unresolved;
        resolved.records.push(PatternRecord {
            span,
            ty: nominal.clone(),
            projection: projection.clone(),
            borrow: context.borrow,
        });
        let count = self.values.program.records[record].fields.len();
        // A remainder still accesses the complete representation; it never
        // bypasses private omitted fields or creates an uninitialized hole.
        for index in 0..count {
            self.values.field_access(record, index, span)?;
        }
        let mut seen = BTreeSet::new();
        let mut selected = Vec::new();
        let mut remainder = false;
        for field in fields {
            match field {
                RecordPatternField::Field { name, span, .. } => {
                    let index = self.field_index(record, name, *span)?;
                    if !seen.insert(index) {
                        return Err(Diagnostic::new(
                            *span,
                            "N001",
                            "duplicate destructured field",
                        ));
                    }
                    selected.push(Some(index));
                }
                RecordPatternField::Remainder(_) => {
                    remainder = true;
                    selected.push(None);
                }
            }
        }
        if !remainder && seen.len() != count {
            return Err(Diagnostic::new(
                span,
                "T001",
                "record pattern must list every field or use '..'",
            ));
        }
        for (field, index) in fields.iter().zip(selected) {
            match field {
                RecordPatternField::Field { pattern, .. } => {
                    let index = index.expect("resolved named field");
                    let field_ty = if ty == &Ty::Never {
                        Ty::Never
                    } else {
                        self.values.program.field_type(&nominal, index)
                    };
                    projection.push(PatternProjection::Field(index));
                    self.pattern_at(pattern, &field_ty, context, projection, resolved)?;
                    projection.pop();
                }
                RecordPatternField::Remainder(span) => {
                    for index in (0..count).filter(|index| !seen.contains(index)) {
                        let local = self.flow.anonymous(*span, index);
                        let field_ty = if ty == &Ty::Never {
                            Ty::Never
                        } else {
                            self.values.program.field_type(&nominal, index)
                        };
                        projection.push(PatternProjection::Field(index));
                        self.pattern_leaf(local, *span, &field_ty, context, projection, resolved)?;
                        projection.pop();
                    }
                }
            }
        }
        Ok(())
    }

    fn integer_binding(
        &mut self,
        span: Span,
        integer: &ast::IntegerPattern,
        mut ty: Ty,
        mut context: PatternContext,
        projection: &[PatternProjection],
        resolved: &mut ResolvedPattern,
    ) -> Result<()> {
        if matches!(ty, Ty::TypeVariable(_)) {
            let shape = self
                .pattern_shapes
                .get(&span)
                .cloned()
                .unwrap_or_else(|| self.numbers.integer_variable(span));
            self.pattern_shapes.insert(span, shape.clone());
            self.defer_match(ty, shape.clone(), span);
            ty = shape;
            context.uncertain = true;
        } else if let Some(previous) = self.pattern_shapes.get(&span).cloned() {
            self.constrain(&ty, &previous, span)?;
        }
        let (literal_ty, low) = self.numbers.integer_pattern(&integer.low)?;
        self.constrain(&literal_ty, &ty, integer.low.span)?;
        let high = if let Some(high) = &integer.high {
            let (literal_ty, value) = self.numbers.integer_pattern(high)?;
            self.constrain(&literal_ty, &ty, high.span)?;
            value
        } else {
            low
        };
        if context.mode == PatternMode::ScalarTest {
            resolved.scalar_tests.push(crate::ir::PatternTest {
                projection: projection.to_vec(),
                ty: ty.clone(),
                borrow: context.borrow,
                kind: crate::ir::MatchTest::Integer { low, high },
                span,
            });
        } else {
            self.integer_bindings.insert(
                span,
                IntegerBinding {
                    ty: ty.clone(),
                    low,
                    high,
                },
            );
        }
        self.pattern_leaf(
            self.flow.bindings[&span],
            span,
            &ty,
            context,
            projection,
            resolved,
        )
    }

    pub(super) fn pattern_leaf(
        &mut self,
        local: usize,
        span: Span,
        ty: &Ty,
        context: PatternContext,
        projection: &[PatternProjection],
        resolved: &mut ResolvedPattern,
    ) -> Result<()> {
        let ty = self.resolved(ty);
        let variable = TypeVariable::Pattern(span, local);
        let passing = match context.borrow {
            None => Passing::Take,
            Some(Access::Shared) => Passing::Shared,
            Some(Access::Exclusive) => Passing::Exclusive,
        };
        let binding_ty = if context.uncertain {
            self.pending = true;
            self.components.variable(variable)
        } else if passing.borrowed() {
            Ty::Reference {
                // One remainder may introduce several independent descriptors
                // at its real source span, so use local identity as the slot.
                origin: Origin::inferred(self.values.function, span, local),
                access: context.borrow.expect("borrowed pattern access"),
                referent: Box::new(ty.clone()),
            }
        } else if ty.borrow().is_some() {
            self.open_descriptor(&ty, span, local)
        } else {
            ty.clone()
        };
        if !context.uncertain && self.components.has(variable) {
            let previous = self.components.ty(&Ty::TypeVariable(variable));
            self.constrain_shape(&binding_ty, &previous, span)?;
        }
        self.facts.locals.insert(local, binding_ty);
        resolved.bindings.push(PatternBinding {
            projection: projection.to_vec(),
            local,
            passing,
            discard: self.flow.declarations[&local].name == "_",
            span,
        });
        Ok(())
    }
}
