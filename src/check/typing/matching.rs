use super::Elaborator;
use crate::{
    ast,
    ir::{IntegerType, MatchTest, Tag, Ty, TypeVariable, loans::Access},
    source::{Diagnostic, Result, Span},
};

// Disjoint remaining intervals avoid enumerating fixed-width integer values.
// Endpoints are mathematical values; numeric inference checks representability,
// rather than clipping literals or choosing a width that fits them.
struct Coverage(Vec<MatchTest>);

impl Coverage {
    fn take(&mut self, test: MatchTest) -> bool {
        let mut reached = false;
        let mut remaining = Vec::new();
        for case in self.0.drain(..) {
            if let (
                MatchTest::Integer { low, high },
                MatchTest::Integer {
                    low: start,
                    high: end,
                },
            ) = (case, test)
            {
                let start = start.max(low);
                let end = end.min(high);
                if start <= end {
                    reached = true;
                    if low < start {
                        remaining.push(MatchTest::Integer {
                            low,
                            high: start - 1,
                        });
                    }
                    if end < high {
                        remaining.push(MatchTest::Integer { low: end + 1, high });
                    }
                } else {
                    remaining.push(case);
                }
            } else if case == test || test == MatchTest::Catchall {
                reached = true;
            } else {
                remaining.push(case);
            }
        }
        self.0 = remaining;
        reached
    }
}

impl Elaborator<'_> {
    fn match_cases(&self, ty: &Ty, span: Span) -> Result<Vec<MatchTest>> {
        Ok(match ty {
            Ty::Bool => vec![MatchTest::Bool(false), MatchTest::Bool(true)],
            Ty::Integer(kind) => vec![MatchTest::Integer {
                low: (*kind).min(),
                high: (*kind).max(),
            }],
            // All bounds must fit the eventual selected type. Range-arm
            // reachability is therefore width-independent, but catchall and
            // exhaustiveness decisions must wait for numeric selection.
            Ty::NumericVariable(_) => vec![MatchTest::Integer {
                low: IntegerType::I64.min(),
                high: IntegerType::U64.max(),
            }],
            Ty::Result(ok, error) => [(Tag::Ok, ok), (Tag::Err, error)]
                .into_iter()
                .filter(|(_, ty)| self.inhabited(ty) != Some(false))
                .map(|(tag, _)| MatchTest::Variant(tag))
                .collect(),
            Ty::Enum(id, _) => (0..self.values.program.enums[*id].variants.len())
                .filter(|&variant| {
                    self.values
                        .program
                        .variant_type(ty, variant)
                        .as_ref()
                        .is_none_or(|ty| self.inhabited(ty) != Some(false))
                })
                .map(|variant| MatchTest::Variant(Tag::Variant { id: *id, variant }))
                .collect(),
            Ty::BuiltinEnum(kind) => kind
                .variants()
                .iter()
                .copied()
                .map(|variant| MatchTest::Variant(Tag::Builtin(variant)))
                .collect(),
            _ if self.inhabited(ty) == Some(false) => Vec::new(),
            _ => {
                return Err(Diagnostic::new(
                    span,
                    "T001",
                    "literal or constructor patterns require an integer, Bool, Result, or enum",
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
        let structural = arms.iter().any(|arm| {
            !matches!(
                arm.pattern.kind,
                ast::PatternKind::Wildcard | ast::PatternKind::Binding { .. }
            )
        });
        let mut borrow = None;
        if structural {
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
            let Some(arm) = arms.iter().find(|arm| {
                !matches!(
                    arm.pattern.kind,
                    ast::PatternKind::Wildcard | ast::PatternKind::Binding { .. }
                )
            }) else {
                return Ok(self.deferred(span));
            };
            let shape = if let Some(shape) = self.pattern_shapes.get(&span) {
                self.resolved(shape)
            } else {
                let shape = if let ast::PatternKind::Constructor { path, .. } = &arm.pattern.kind {
                    let path = path.path().expect("parsed pattern path");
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
                    }
                } else if matches!(arm.pattern.kind, ast::PatternKind::Integer(_)) {
                    self.numbers.integer_variable(span)
                } else {
                    Ty::Bool
                };
                self.pattern_shapes.insert(span, shape.clone());
                shape
            };
            self.defer_match(value_ty, shape.clone(), span);
            value_ty = shape;
        } else if let Some(shape) = self.pattern_shapes.get(&span).cloned() {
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
        let mut coverage = Coverage(if structural {
            self.match_cases(&value_ty, span)?
        } else {
            Vec::new()
        });
        let mut uncertain = unresolved
            || (structural && matches!(value_ty, Ty::NumericVariable(_)))
            || match &value_ty {
                Ty::Result(ok, error) => {
                    self.inhabited(ok).is_none() || self.inhabited(error).is_none()
                }
                _ => false,
            };
        let numeric_site = match value_ty {
            Ty::NumericVariable(site) if structural => Some(site),
            _ => None,
        };
        let mut contexts = Vec::new();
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
            let (test, reachable, pattern) = match &arm.pattern.kind {
                ast::PatternKind::Constructor { path, payload } => {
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
                    let test = MatchTest::Variant(constructor.tag);
                    if seen.contains(&test) {
                        return Err(Diagnostic::new(
                            arm.pattern.span,
                            "T004",
                            "duplicate match arm",
                        ));
                    }
                    seen.push(test);
                    let readiness = if unresolved {
                        None
                    } else {
                        constructor
                            .payload
                            .as_ref()
                            .map_or(Some(true), |ty| self.inhabited(ty))
                    };
                    uncertain |= readiness.is_none();
                    let covered = coverage.take(test);
                    let reachable = readiness == Some(true)
                        && self.inhabited(&value_ty) != Some(false)
                        && covered;
                    let pattern = match (&constructor.payload, payload) {
                        (Some(payload), Some(pattern)) => self.resolve_pattern(
                            pattern,
                            payload,
                            super::patterns::PatternContext {
                                borrow,
                                uncertain: unresolved,
                                declaration: false,
                            },
                        )?,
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
                    (test, reachable, pattern)
                }
                ast::PatternKind::Integer(ast::IntegerPattern { low, high }) => {
                    let (literal_ty, low) = self.numbers.integer_pattern(low)?;
                    self.constrain(&literal_ty, &value_ty, arm.pattern.span)?;
                    let high = if let Some(high) = high {
                        let (literal_ty, high) = self.numbers.integer_pattern(high)?;
                        self.constrain(&literal_ty, &value_ty, arm.pattern.span)?;
                        high
                    } else {
                        low
                    };
                    let test = MatchTest::Integer { low, high };
                    let covered = coverage.take(test);
                    (
                        test,
                        !unresolved && self.inhabited(&value_ty) != Some(false) && covered,
                        super::ResolvedPattern::default(),
                    )
                }
                ast::PatternKind::Bool(value) => {
                    self.constrain(&Ty::Bool, &value_ty, arm.pattern.span)?;
                    let test = MatchTest::Bool(*value);
                    if seen.contains(&test) {
                        return Err(Diagnostic::new(
                            arm.pattern.span,
                            "T004",
                            "duplicate match arm",
                        ));
                    }
                    seen.push(test);
                    let covered = coverage.take(test);
                    (
                        test,
                        !unresolved && covered,
                        super::ResolvedPattern::default(),
                    )
                }
                ast::PatternKind::Binding { .. } | ast::PatternKind::Wildcard => {
                    catchall = true;
                    let reachable = !uncertain
                        && self.inhabited(&value_ty) != Some(false)
                        && (!structural || !coverage.0.is_empty());
                    let mut pattern = super::ResolvedPattern::default();
                    let local = self.flow.bindings[&arm.pattern.span];
                    if reference && matches!(arm.pattern.kind, ast::PatternKind::Wildcard) {
                        self.facts.locals.insert(local, scrutinee_ty.clone());
                    } else {
                        self.pattern_leaf(
                            local,
                            arm.pattern.span,
                            &scrutinee_ty,
                            super::patterns::PatternContext::default(),
                            &[],
                            &mut pattern,
                        )?;
                    }
                    (MatchTest::Catchall, reachable, pattern)
                }
            };
            self.facts
                .match_arms
                .insert(arm.pattern.span, (test, reachable));
            self.facts.patterns.insert(arm.pattern.span, pattern);
            let inferred = (ty != Ty::Never).then_some(&ty);
            let numeric_depth = self.numeric_contexts.len();
            if !reachable
                && catchall
                && let Some(site) = numeric_site
            {
                self.numeric_contexts.push(site);
            }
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
            self.numeric_contexts.truncate(numeric_depth);
            if !reachable && catchall && numeric_site.is_some() {
                contexts.push(body.clone());
                contexts.extend(expected.or(inferred).cloned());
            }
            if reachable {
                ty = self.joined(&ty, &body, span)?;
            }
        }
        if !uncertain && !catchall && !coverage.0.is_empty() {
            return Err(Diagnostic::new(
                span,
                "T004",
                "match must handle every case",
            ));
        }
        Ok(if uncertain {
            let deferred = self.deferred(span);
            if let Some(site) = numeric_site {
                contexts.push(deferred.clone());
                self.numeric_matches
                    .entry(site)
                    .or_default()
                    .extend(contexts);
            }
            deferred
        } else {
            ty
        })
    }
}
