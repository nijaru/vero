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

#[derive(Clone, Copy, Default)]
pub(super) struct PatternContext {
    pub borrow: Option<Access>,
    pub uncertain: bool,
}

impl Elaborator<'_> {
    pub(super) fn destructure(
        &mut self,
        pattern: &ast::BindingPattern,
        value: &ast::Expr,
        span: Span,
        admitted: bool,
    ) -> Result<Ty> {
        // The initializer may be a record or any safe reference shell around
        // it. Constrain the tested record shape, not the acquired head shape.
        let ty = self.expr(value, None, true, admitted)?;
        let resolved = self.resolve_pattern(pattern, &ty, PatternContext::default())?;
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
        let BindingPatternKind::Record { path, fields } = &pattern.kind else {
            let local = self.flow.bindings[&pattern.span];
            self.pattern_leaf(local, pattern.span, ty, context, projection, resolved)?;
            return Ok(());
        };
        // Decomposition peels reference shells only to reach the tested
        // record shape; each shell clamps nested access read-only.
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
        let ty = &ty;
        let previous = self.pattern_shapes.get(&pattern.span).cloned();
        let nominal = self.nominal(
            &path.path().expect("parsed record pattern path"),
            (ty != &Ty::Never && !matches!(ty, Ty::TypeVariable(_))).then_some(ty),
            pattern.span,
        )?;
        let Ty::Record(record, _) = &nominal else {
            return Err(Diagnostic::new(
                pattern.span,
                "T001",
                "destructuring needs a record type",
            ));
        };
        let record = *record;
        if let Some(previous) = previous {
            self.constrain(&nominal, &previous, pattern.span)?;
        }
        let unresolved = matches!(ty, Ty::TypeVariable(_));
        if unresolved {
            self.pattern_shapes.insert(pattern.span, nominal.clone());
            self.defer_match(ty.clone(), nominal.clone(), pattern.span);
        } else {
            self.constrain(ty, &nominal, pattern.span)?;
        }
        context.uncertain |= unresolved;
        resolved.records.push(PatternRecord {
            span: pattern.span,
            ty: nominal.clone(),
            projection: projection.clone(),
            borrow: context.borrow,
        });
        let count = self.values.program.records[record].fields.len();
        // A remainder still accesses the complete representation; it never
        // bypasses private omitted fields or creates an uninitialized hole.
        for index in 0..count {
            self.values.field_access(record, index, pattern.span)?;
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
                pattern.span,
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
        projection.truncate(prefix);
        Ok(())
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
