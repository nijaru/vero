use super::{Destructure, Elaborator, ResolvedPattern, Symbol};
use crate::{
    ast::{self, BindingPatternKind, MatchMode, RecordPatternField},
    ir::{Passing, PatternBinding, Ty, TypeVariable, loans::Access, origins::Origin},
    source::{Diagnostic, Result, Span},
};
use std::collections::BTreeSet;

impl Elaborator<'_> {
    pub(super) fn destructure(
        &mut self,
        pattern: &ast::BindingPattern,
        value: &ast::Expr,
        span: Span,
        admitted: bool,
    ) -> Result<Ty> {
        let BindingPatternKind::Record { path, .. } = &pattern.kind else {
            unreachable!("record binding syntax");
        };
        let path = path.path().expect("parsed record pattern path");
        let explicit = path.arguments(path.names.len(), pattern.span)?;
        let expected =
            match self
                .values
                .names
                .symbol(self.values.module, &path.names, pattern.span)?
            {
                Symbol::Record(_) if explicit.is_none() => None,
                Symbol::Record(_) | Symbol::Alias(_) => {
                    Some(self.nominal(&path, None, pattern.span)?)
                }
                _ => {
                    return Err(Diagnostic::new(
                        pattern.span,
                        "T001",
                        "destructuring needs a record type",
                    ));
                }
            };
        let ty = self.expr(value, expected.as_ref(), true, admitted)?;
        let resolved = self.resolve_pattern(pattern, &ty, MatchMode::Move)?;
        self.facts.destructures.insert(
            span,
            Destructure {
                expected,
                pattern: resolved,
            },
        );
        Ok(ty)
    }

    pub(super) fn resolve_pattern(
        &mut self,
        pattern: &ast::BindingPattern,
        ty: &Ty,
        mode: MatchMode,
    ) -> Result<ResolvedPattern> {
        let mut resolved = ResolvedPattern::default();
        self.pattern_at(pattern, ty, mode, &mut Vec::new(), &mut resolved)?;
        Ok(resolved)
    }

    fn pattern_at(
        &mut self,
        pattern: &ast::BindingPattern,
        ty: &Ty,
        mode: MatchMode,
        projection: &mut Vec<usize>,
        resolved: &mut ResolvedPattern,
    ) -> Result<()> {
        let BindingPatternKind::Record { path, fields } = &pattern.kind else {
            let local = self.flow.bindings[&pattern.span];
            self.pattern_leaf(local, pattern.span, ty, mode, projection, resolved)?;
            return Ok(());
        };
        let nominal = self.nominal(
            &path.path().expect("parsed record pattern path"),
            (ty != &Ty::Never).then_some(ty),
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
        self.constrain(ty, &nominal, pattern.span)?;
        resolved.records.push((pattern.span, nominal.clone()));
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
                    projection.push(index);
                    self.pattern_at(pattern, &field_ty, mode, projection, resolved)?;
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
                        projection.push(index);
                        self.pattern_leaf(local, *span, &field_ty, mode, projection, resolved)?;
                        projection.pop();
                    }
                }
            }
        }
        Ok(())
    }

    pub(super) fn pattern_leaf(
        &mut self,
        local: usize,
        span: Span,
        ty: &Ty,
        mode: MatchMode,
        projection: &[usize],
        resolved: &mut ResolvedPattern,
    ) -> Result<()> {
        let ty = self.resolved(ty);
        let variable = TypeVariable::Pattern(span, local);
        let passing = match mode {
            MatchMode::Move => Passing::Take,
            MatchMode::Mut => Passing::Exclusive,
            MatchMode::Read => match self.copyable(&ty) {
                Some(true) => Passing::ReadCopy,
                Some(false) => Passing::Shared,
                None => {
                    self.pending = true;
                    let binding = self.components.pattern(variable, ty);
                    self.facts.locals.insert(local, binding);
                    return Ok(());
                }
            },
        };
        let binding_ty = if passing.borrowed() {
            Ty::Reference {
                // One remainder may introduce several independent descriptors
                // at its real source span, so use local identity as the slot.
                origin: Origin::inferred(self.values.function, span, local),
                access: if passing == Passing::Exclusive {
                    Access::Exclusive
                } else {
                    Access::Shared
                },
                referent: Box::new(ty.clone()),
            }
        } else if ty.borrow().is_some() && mode == MatchMode::Move {
            self.open_descriptor(&ty, span, local)
        } else {
            ty.clone()
        };
        if self.components.has(variable) {
            let previous = self.components.ty(&Ty::TypeVariable(variable));
            self.constrain_shape(&binding_ty, &previous, span)?;
        }
        self.facts.locals.insert(local, binding_ty);
        resolved.bindings.push(PatternBinding {
            fields: projection.to_vec(),
            local,
            passing,
            discard: self.flow.declarations[&local].name == "_",
            span,
        });
        Ok(())
    }
}
