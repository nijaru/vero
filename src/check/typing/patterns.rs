use super::{Destructure, Elaborator, PatternNode, ResolvedPattern};
use crate::{
    ast::{self, BindingPatternKind, RecordPatternField},
    ir::{
        Passing, PatternBinding, PatternProjection, Ty, TypeVariable, loans::Access,
        origins::Origin,
    },
    source::{Diagnostic, Result, Span},
};
use std::collections::BTreeSet;

// Bound charged pattern/coverage work and operational continuation replay.
// Exhaustion is an implementation limit, not a refutability judgment.
pub(in crate::check) struct Budget(usize);

impl Budget {
    pub fn new() -> Self {
        Self(262_144)
    }

    pub fn charge(&mut self, cells: usize, span: Span) -> Result<()> {
        self.0 = self.0.checked_sub(cells.max(1)).ok_or_else(|| {
            Diagnostic::new(
                span,
                "T010",
                "pattern checking exceeds the implementation budget",
            )
        })?;
        Ok(())
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum PatternMode {
    #[default]
    Declaration,
    Selection,
}

#[derive(Clone, Copy, Default)]
pub(super) struct PatternContext<'a> {
    pub choices: Option<&'a std::collections::BTreeMap<Span, usize>>,
    pub borrow: Option<Access>,
    pub uncertain: bool,
    pub mode: PatternMode,
}

pub(super) fn validate_acquisitions<'a>(
    patterns: impl IntoIterator<Item = &'a ResolvedPattern>,
) -> Result<()> {
    let mut contracts = std::collections::BTreeMap::new();
    for pattern in patterns {
        for binding in pattern.bindings.iter().filter(|binding| !binding.discard) {
            if contracts
                .insert(binding.local, binding.passing)
                .is_some_and(|previous| previous != binding.passing)
            {
                return Err(Diagnostic::new(
                    binding.span,
                    "T001",
                    "alternative patterns must use the same acquisition kind",
                ));
            }
        }
    }
    Ok(())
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
        if !kind.native() && self.low == (*kind).min() && self.high == (*kind).max() {
            return Ok(());
        }
        Err(Diagnostic::new(
            span,
            "T004",
            "integer declaration pattern must cover the entire scrutinee type",
        ))
    }
}

enum FieldLabels<'a> {
    Record(usize),
    Variant(&'a [String]),
}

impl FieldLabels<'_> {
    fn len(&self, program: &crate::ir::CheckedProgram) -> usize {
        match self {
            Self::Record(record) => program.records[*record].fields.len(),
            Self::Variant(fields) => fields.len(),
        }
    }

    fn index(&self, typer: &Elaborator<'_>, name: &str, span: Span) -> Result<usize> {
        match self {
            Self::Record(record) => typer.field_index(*record, name, span),
            Self::Variant(fields) => {
                fields
                    .iter()
                    .position(|field| field == name)
                    .ok_or_else(|| {
                        Diagnostic::new(span, "N002", format!("unknown variant field {name}"))
                    })
            }
        }
    }
}

struct NamedPatternShape<'a> {
    layout: &'a Ty,
    labels: FieldLabels<'a>,
    bottom: bool,
}

impl<'program> Elaborator<'program> {
    // These obligations do not control flow. Select widths through all ordinary
    // contexts and numeric defaults before proving that a range is irrefutable.
    pub(super) fn validate_declaration_patterns(&mut self) -> Result<()> {
        for (&span, integer) in &self.integer_bindings {
            integer.validate(&self.resolved(&integer.ty), span)?;
        }
        let mut updates = Vec::new();
        for (&span, destructure) in &self.facts.destructures {
            if let Some(failure) = &destructure.failure
                && self.inhabited(&self.resolved(self.facts.ty(failure.span))) != Some(false)
            {
                return Err(Diagnostic::new(
                    failure.span,
                    "T005",
                    "declaration else block must not continue",
                ));
            }
            if destructure.candidates.len() > 1 || destructure.failure.is_some() {
                let coverage = self.declaration_coverage(
                    &destructure.head,
                    &destructure.candidates,
                    span,
                    destructure.failure.is_none(),
                )?;
                updates.push((
                    span,
                    coverage.successes,
                    coverage.failure,
                    coverage.irrefutable,
                ));
                continue;
            }
            for test in &destructure.candidates[0].pattern.tests {
                let crate::ir::MatchTest::Variant(selected) = test.kind else {
                    continue;
                };
                let ty = self.resolved(&test.ty);
                for tag in self.values.program.variant_tags(&ty) {
                    if tag != selected
                        && self
                            .values
                            .program
                            .payload_type(&ty, tag)
                            .as_ref()
                            .is_none_or(|payload| self.inhabited(payload) != Some(false))
                    {
                        return Err(Diagnostic::new(
                            test.span,
                            "T004",
                            "constructor declaration pattern is refutable",
                        ));
                    }
                }
            }
        }
        for (span, reachable, failure, irrefutable) in updates {
            let declaration = self
                .facts
                .destructures
                .get_mut(&span)
                .expect("resolved declaration");
            declaration.irrefutable = irrefutable;
            if let Some(exit) = &mut declaration.failure {
                exit.reachable = failure;
            }
            for (candidate, reachable) in declaration.candidates.iter_mut().zip(reachable) {
                candidate.reachable = reachable;
            }
        }
        Ok(())
    }

    pub(super) fn destructure(
        &mut self,
        pattern: &ast::BindingPattern,
        annotation: Option<&ast::TypeExpr>,
        value: &ast::Expr,
        otherwise: Option<&ast::Block>,
        span: Span,
        admitted: bool,
    ) -> Result<Ty> {
        // The initializer may be a record or any safe reference shell around
        // it. Constrain the tested shape, not the acquired head shape.
        let annotation = annotation
            .map(|syntax| self.local_type(syntax))
            .transpose()?;
        let ty = self.expr_input(
            value,
            annotation.as_ref(),
            super::InputMode::VALUE,
            admitted,
        )?;
        let head = annotation.unwrap_or_else(|| ty.clone());
        let mut budget = super::PatternBudget::new();
        let selections = super::matching::candidates::declaration_selections(pattern, &mut budget)?;
        let alternatives = selections.len() > 1;
        let mut candidates = Vec::new();
        for choices in &selections {
            let resolved = self.resolve_pattern(
                pattern,
                &head,
                PatternContext {
                    choices: Some(choices),
                    mode: if alternatives || otherwise.is_some() {
                        PatternMode::Selection
                    } else {
                        PatternMode::Declaration
                    },
                    ..PatternContext::default()
                },
            )?;
            budget.charge(
                resolved.tests.len() + resolved.nodes.len() + resolved.bindings.len() + 1,
                span,
            )?;
            candidates.push(super::DeclarationCandidate {
                pattern: resolved,
                reachable: true,
            });
        }
        if candidates.iter().any(|candidate| candidate.pattern.pending) {
            if let Some(otherwise) = otherwise {
                self.block(otherwise, None, false, false)?;
            }
            return Ok(ty);
        }
        validate_acquisitions(candidates.iter().map(|candidate| &candidate.pattern))?;
        let mut continuing = self.inhabited(&ty) != Some(false);
        if let Some(otherwise) = otherwise {
            // An impossible else is source-checked but cannot supply escaping
            // loop-result equations. Width-dependent failures use the same
            // deferred numeric-control mechanism as match catchalls.
            let coverage = self.declaration_coverage(&head, &candidates, span, false)?;
            continuing &= coverage.successes.iter().any(|success| *success);
            let mut pending = vec![self.resolved(&head)];
            pending.extend(
                candidates
                    .iter()
                    .flat_map(|candidate| candidate.pattern.tests.iter())
                    .map(|test| self.resolved(&test.ty)),
            );
            let mut uncertain = false;
            let mut numbers = std::collections::BTreeSet::new();
            while let Some(ty) = pending.pop() {
                match ty {
                    Ty::TypeVariable(_) => uncertain = true,
                    Ty::NumericVariable(site) => {
                        uncertain = true;
                        numbers.insert(site);
                    }
                    _ => pending.extend(ty.terms().cloned()),
                }
            }
            let reachable = coverage.failure
                && (!uncertain || coverage.definite_failure)
                && self.inhabited(&ty) != Some(false);
            let numeric_depth = self.numeric_contexts.len();
            if !reachable {
                self.numeric_contexts.extend(numbers);
            }
            // Do not constrain to Never: divergence must follow ordinary
            // structural control flow, not inference from this obligation.
            self.block(otherwise, None, false, admitted && reachable)?;
            self.numeric_contexts.truncate(numeric_depth);
        }
        self.facts.destructures.insert(
            span,
            Destructure {
                head,
                irrefutable: false,
                candidates,
                failure: otherwise.map(|block| super::DeclarationExit {
                    span: block.span,
                    reachable: true,
                }),
            },
        );
        Ok(if continuing { ty } else { Ty::Never })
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
        if let BindingPatternKind::Alternatives(alternatives) = &pattern.kind {
            let choices = context.choices.expect("enumerated pattern alternatives");
            return self.pattern_at(
                &alternatives[choices[&pattern.span]],
                ty,
                context,
                projection,
                resolved,
            );
        }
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
            if context.mode != PatternMode::Selection {
                return Err(Diagnostic::new(
                    pattern.span,
                    "T004",
                    "bool declaration pattern is refutable",
                ));
            }
            resolved.tests.push(crate::ir::PatternTest {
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
        if matches!(pattern.kind, BindingPatternKind::Constructor { .. }) {
            self.constructor_pattern_at(pattern, &ty, context, projection, resolved)?;
            projection.truncate(prefix);
            return Ok(());
        }
        if let BindingPatternKind::Tuple(items) = &pattern.kind {
            self.tuple_pattern_at(items, pattern.span, &ty, context, projection, resolved)?;
            projection.truncate(prefix);
            return Ok(());
        }
        let BindingPatternKind::Record(record) = &pattern.kind else {
            unreachable!("scalar, constructor and name patterns handled above")
        };
        self.record_pattern_at(record, pattern.span, &ty, context, projection, resolved)?;
        projection.truncate(prefix);
        Ok(())
    }

    pub(super) fn tuple_shape(&mut self, count: usize, span: Span) -> Ty {
        if count == 0 {
            Ty::Unit
        } else {
            Ty::Tuple(
                (0..count)
                    .map(|index| self.components.variable(TypeVariable::Pattern(span, index)))
                    .collect(),
            )
        }
    }

    pub(super) fn resolve_tuple_pattern(
        &mut self,
        items: &[ast::BindingPattern],
        span: Span,
        ty: &Ty,
        context: PatternContext,
    ) -> Result<ResolvedPattern> {
        let mut resolved = ResolvedPattern::default();
        self.tuple_pattern_at(items, span, ty, context, &mut Vec::new(), &mut resolved)?;
        Ok(resolved)
    }

    fn tuple_pattern_at(
        &mut self,
        items: &[ast::BindingPattern],
        span: Span,
        ty: &Ty,
        mut context: PatternContext,
        projection: &mut Vec<PatternProjection>,
        resolved: &mut ResolvedPattern,
    ) -> Result<()> {
        let shape = if ty == &Ty::Never {
            if items.is_empty() {
                Ty::Unit
            } else {
                Ty::Tuple(vec![Ty::Never; items.len()])
            }
        } else if matches!(ty, Ty::TypeVariable(_)) {
            let shape = self.tuple_shape(items.len(), span);
            self.pattern_shapes.insert(span, shape.clone());
            self.defer_match(ty.clone(), shape.clone(), span);
            context.uncertain = true;
            shape
        } else {
            ty.clone()
        };
        if let Some(previous) = self.pattern_shapes.get(&span).cloned() {
            self.constrain_shape(&shape, &previous, span)?;
        }
        let components = match &shape {
            Ty::Unit if items.is_empty() => &[][..],
            Ty::Tuple(components) if components.len() == items.len() => components.as_slice(),
            _ => {
                return Err(Diagnostic::new(
                    span,
                    "T001",
                    "tuple pattern requires a tuple of exactly the same arity",
                ));
            }
        };
        resolved.nodes.push(PatternNode {
            span,
            ty: shape.clone(),
            projection: projection.clone(),
            borrow: context.borrow,
        });
        for (index, (item, ty)) in items.iter().zip(components).enumerate() {
            projection.push(PatternProjection::Field(index));
            self.pattern_at(item, ty, context, projection, resolved)?;
            projection.pop();
        }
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
        if matches!(path.kind, ast::ExprKind::ContextualCase(_))
            && matches!(ty, Ty::TypeVariable(_))
        {
            return self.pending_braced_payload(record, span, context, projection, resolved);
        }
        let previous = self.pattern_shapes.get(&span).cloned();
        let expected = (ty != &Ty::Never && !matches!(ty, Ty::TypeVariable(_))).then_some(ty);
        let constructor = self.braced_constructor(path, span, expected.or(previous.as_ref()))?;
        let nominal = if let Some(constructor) = &constructor {
            self.prepare_use(&constructor.owner)?;
            self.resolved(&constructor.owner.application.ty)
        } else {
            let nominal = self.nominal(&self.declaration_path(path)?, expected, span)?;
            if !matches!(nominal, Ty::Record(..)) {
                return Err(Diagnostic::new(
                    span,
                    "T001",
                    "destructuring needs a record type",
                ));
            }
            nominal
        };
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
        resolved.nodes.push(PatternNode {
            span,
            ty: nominal.clone(),
            projection: projection.clone(),
            borrow: context.borrow,
        });
        if let Some(constructor) = constructor {
            resolved.tests.push(crate::ir::PatternTest {
                projection: projection.clone(),
                ty: nominal,
                borrow: context.borrow,
                kind: crate::ir::MatchTest::Variant(constructor.tag),
                span,
            });
            projection.push(PatternProjection::Variant(constructor.tag));
            let payload = self.named_payload(&constructor, span, ty == &Ty::Never)?;
            self.named_product_at(fields, span, payload, context, projection, resolved)?;
            projection.pop();
            self.facts.constructors.insert(span, constructor);
            return Ok(());
        }
        let Ty::Record(record, _) = nominal else {
            unreachable!("checked record pattern");
        };
        let labels = FieldLabels::Record(record);
        // A remainder still accesses the complete representation; it never
        // bypasses private omitted fields or creates an uninitialized hole.
        for index in 0..labels.len(self.values.program) {
            self.values.field_access(record, index, span)?;
        }
        self.named_product_at(
            fields,
            span,
            NamedPatternShape {
                layout: &nominal,
                labels,
                bottom: ty == &Ty::Never,
            },
            context,
            projection,
            resolved,
        )
    }

    fn named_product_at(
        &mut self,
        fields: &[RecordPatternField],
        span: Span,
        shape: NamedPatternShape<'_>,
        context: PatternContext,
        projection: &mut Vec<PatternProjection>,
        resolved: &mut ResolvedPattern,
    ) -> Result<()> {
        let count = shape.labels.len(self.values.program);
        let mut seen = BTreeSet::new();
        let mut selected = Vec::new();
        let mut remainder = false;
        for field in fields {
            match field {
                RecordPatternField::Field { name, span, .. } => {
                    let index = shape.labels.index(self, name, *span)?;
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
                match shape.labels {
                    FieldLabels::Record(_) => "record pattern must list every field or use '..'",
                    FieldLabels::Variant(_) => "variant pattern must list every field or use '..'",
                },
            ));
        }
        let field_type = |index| {
            if shape.bottom {
                Ty::Never
            } else {
                self.values.program.field_type(shape.layout, index)
            }
        };
        for (written, (field, index)) in fields.iter().zip(selected).enumerate() {
            match field {
                RecordPatternField::Field { pattern, .. } => {
                    let index = index.expect("resolved named field");
                    let field_ty = field_type(index);
                    let pending = TypeVariable::Pattern(span, written);
                    if self.components.has(pending) {
                        self.constrain_shape(&field_ty, &Ty::TypeVariable(pending), pattern.span)?;
                    }
                    projection.push(PatternProjection::Field(index));
                    self.pattern_at(pattern, &field_ty, context, projection, resolved)?;
                    projection.pop();
                }
                RecordPatternField::Remainder(span) => {
                    for index in (0..count).filter(|index| !seen.contains(index)) {
                        let local = self.flow.anonymous(*span, index);
                        let field_ty = field_type(index);
                        projection.push(PatternProjection::Field(index));
                        self.pattern_leaf(local, *span, &field_ty, context, projection, resolved)?;
                        projection.pop();
                    }
                }
            }
        }
        Ok(())
    }

    pub(super) fn braced_constructor(
        &self,
        path: &ast::Expr,
        span: Span,
        expected: Option<&Ty>,
    ) -> Result<Option<super::Constructor>> {
        if let ast::ExprKind::ContextualCase(name) = &path.kind {
            let ty = expected.ok_or_else(|| {
                Diagnostic::new(span, "T001", "a contextual case requires an enum type")
            })?;
            self.values.contextual_constructor(name, ty, span).map(Some)
        } else {
            let path = self.declaration_path(path)?;
            if path.names.len() > 1 {
                self.values.constructor(&path, span, expected)
            } else {
                Ok(None)
            }
        }
    }

    pub(super) fn pending_braced_payload(
        &mut self,
        record: &ast::RecordPattern,
        span: Span,
        mut context: PatternContext,
        projection: &mut Vec<PatternProjection>,
        resolved: &mut ResolvedPattern,
    ) -> Result<()> {
        self.pending = true;
        self.contextual_cases.insert(span);
        resolved.pending = true;
        context.uncertain = true;
        for (written, field) in record.fields.iter().enumerate() {
            if let RecordPatternField::Field { pattern, .. } = field {
                let ty = self
                    .components
                    .variable(TypeVariable::Pattern(span, written));
                self.pattern_at(pattern, &ty, context, projection, resolved)?;
            }
        }
        Ok(())
    }

    fn named_payload<'a>(
        &self,
        constructor: &'a super::Constructor,
        span: Span,
        bottom: bool,
    ) -> Result<NamedPatternShape<'a>>
    where
        'program: 'a,
    {
        self.values.variant_value_access(constructor.tag, span)?;
        let labels = self
            .values
            .program
            .variant_fields(constructor.tag)
            .ok_or_else(|| Diagnostic::new(span, "T001", "variant has no named fields"))?;
        Ok(NamedPatternShape {
            layout: constructor.payload.as_ref().expect("checked named product"),
            labels: FieldLabels::Variant(labels),
            bottom,
        })
    }

    pub(super) fn resolve_named_pattern(
        &mut self,
        record: &ast::RecordPattern,
        constructor: &super::Constructor,
        span: Span,
        context: PatternContext,
    ) -> Result<ResolvedPattern> {
        let mut resolved = ResolvedPattern::default();
        let payload = self.named_payload(constructor, span, false)?;
        self.named_product_at(
            &record.fields,
            span,
            payload,
            context,
            &mut Vec::new(),
            &mut resolved,
        )?;
        Ok(resolved)
    }

    pub(super) fn require_positional_pattern(
        &self,
        constructor: &super::Constructor,
        span: Span,
    ) -> Result<()> {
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
        Ok(())
    }

    fn constructor_pattern_at(
        &mut self,
        pattern: &ast::BindingPattern,
        ty: &Ty,
        mut context: PatternContext,
        projection: &mut Vec<PatternProjection>,
        resolved: &mut ResolvedPattern,
    ) -> Result<()> {
        let BindingPatternKind::Constructor { path, payload } = &pattern.kind else {
            unreachable!("constructor pattern")
        };
        let span = pattern.span;
        let payload = payload.as_deref();
        if matches!(path, ast::ConstructorPath::Contextual(_)) && matches!(ty, Ty::TypeVariable(_))
        {
            return self.pending_constructor_payload(payload, span, context, projection, resolved);
        }
        let unresolved = matches!(ty, Ty::TypeVariable(_));
        let shape = if unresolved {
            let path = self.qualified_pattern_path(path, span)?;
            let shape = if path.names.len() == 1 && matches!(path.names[0].as_str(), "Ok" | "Err") {
                Ty::Result(
                    Box::new(self.components.variable(TypeVariable::Result(span, false))),
                    Box::new(self.components.variable(TypeVariable::Result(span, true))),
                )
            } else {
                self.values
                    .constructor(&path, span, None)?
                    .ok_or_else(|| Diagnostic::new(span, "N002", "unknown match constructor"))?
                    .owner
                    .application
                    .ty
            };
            self.defer_match(ty.clone(), shape.clone(), span);
            context.uncertain = true;
            shape
        } else {
            ty.clone()
        };
        let constructor = self.pattern_constructor(path, &shape, span)?;
        self.require_positional_pattern(&constructor, span)?;
        self.resolve_pending_payload(span, constructor.payload.as_ref())?;
        self.prepare_use(&constructor.owner)?;
        self.constrain_shape(&shape, &constructor.owner.application.ty, span)?;
        resolved.nodes.push(PatternNode {
            span,
            ty: shape.clone(),
            projection: projection.clone(),
            borrow: context.borrow,
        });
        resolved.tests.push(crate::ir::PatternTest {
            projection: projection.clone(),
            ty: shape,
            borrow: context.borrow,
            kind: crate::ir::MatchTest::Variant(constructor.tag),
            span,
        });
        match (&constructor.payload, payload) {
            (Some(ty), Some(payload)) => {
                projection.push(PatternProjection::Variant(constructor.tag));
                self.pattern_at(payload, ty, context, projection, resolved)?;
                projection.pop();
            }
            (None, None) => {}
            _ => {
                return Err(Diagnostic::new(
                    span,
                    "T001",
                    "pattern payload does not match the variant",
                ));
            }
        }
        self.facts.constructors.insert(span, constructor);
        Ok(())
    }

    pub(super) fn pattern_constructor(
        &self,
        path: &ast::ConstructorPath,
        ty: &Ty,
        span: Span,
    ) -> Result<super::Constructor> {
        match path {
            ast::ConstructorPath::Contextual(name) => {
                self.values.contextual_constructor(name, ty, span)
            }
            ast::ConstructorPath::Qualified(path) => self
                .values
                .constructor(&self.declaration_path(path)?, span, Some(ty))?
                .ok_or_else(|| Diagnostic::new(span, "N002", "unknown match constructor")),
        }
    }

    pub(super) fn resolve_pending_payload(
        &mut self,
        span: Span,
        payload: Option<&Ty>,
    ) -> Result<()> {
        if self.components.has(TypeVariable::Payload(span))
            && let Some(payload) = payload
        {
            self.constrain_shape(
                payload,
                &Ty::TypeVariable(TypeVariable::Payload(span)),
                span,
            )?;
        }
        Ok(())
    }

    pub(super) fn pending_constructor_payload(
        &mut self,
        payload: Option<&ast::BindingPattern>,
        span: Span,
        mut context: PatternContext,
        projection: &mut Vec<PatternProjection>,
        resolved: &mut ResolvedPattern,
    ) -> Result<()> {
        self.pending = true;
        self.contextual_cases.insert(span);
        resolved.pending = true;
        context.uncertain = true;
        if let Some(payload) = payload {
            // No tag, projection or acquisition is established yet. Stable
            // local variables let independent sibling/guard/body uses proceed.
            let ty = self.components.variable(TypeVariable::Payload(span));
            self.pattern_at(payload, &ty, context, projection, resolved)?;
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
        if context.mode == PatternMode::Selection {
            resolved.tests.push(crate::ir::PatternTest {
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
        let site = self.flow.declarations[&local].site;
        let variable = TypeVariable::Pattern(site, local);
        let passing = match context.borrow {
            None => Passing::Take,
            Some(Access::Shared) => Passing::Shared,
            Some(Access::Exclusive) => Passing::Exclusive,
        };
        let binding_ty = if context.uncertain {
            self.pending = true;
            None
        } else if passing.borrowed() {
            Some(Ty::Reference {
                // One remainder may introduce several independent descriptors
                // at its real source span, so use local identity as the slot.
                origin: Origin::inferred(self.values.function, site, local),
                access: context.borrow.expect("borrowed pattern access"),
                referent: Box::new(ty.clone()),
            })
        } else if ty.borrow().is_some() {
            Some(self.open_descriptor(&ty, site, local))
        } else {
            Some(ty)
        };
        let common = self.components.variable(variable);
        if let Some(binding_ty) = &binding_ty {
            self.constrain_shape(binding_ty, &common, span)?;
        }
        self.facts.locals.insert(local, common);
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
