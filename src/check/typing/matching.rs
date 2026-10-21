mod products;

use super::Elaborator;
use crate::{
    ast,
    ir::{IntegerType, MatchTest, Tag, Ty, TypeVariable, loans::Access},
    source::{Diagnostic, Result, Span},
};
use products::{Budget, ProductCoverage};

// Disjoint remaining intervals avoid enumerating fixed-width integer values.
// Endpoints are mathematical values; numeric inference checks representability,
// rather than clipping literals or choosing a width that fits them.
struct Coverage(Vec<MatchTest>);

struct PreparedArm {
    test: MatchTest,
    readiness: Option<bool>,
    pattern: super::ResolvedPattern,
}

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
            Ty::Record(..) => {
                if self.inhabited(ty) == Some(false) {
                    Vec::new()
                } else {
                    vec![MatchTest::Record]
                }
            }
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
                    "structural patterns require an integer, Bool, record, Result, or enum",
                ));
            }
        })
    }

    fn case_readiness(&self, ty: &Ty, test: MatchTest) -> Option<bool> {
        let payload = match (ty, test) {
            (Ty::Result(ok, _), MatchTest::Variant(Tag::Ok)) => return self.inhabited(ok),
            (Ty::Result(_, error), MatchTest::Variant(Tag::Err)) => return self.inhabited(error),
            (Ty::Enum(_, _), MatchTest::Variant(Tag::Variant { variant, .. })) => {
                self.values.program.variant_type(ty, variant)
            }
            (Ty::BuiltinEnum(_), MatchTest::Variant(Tag::Builtin(variant))) => variant.payload(),
            (_, MatchTest::Variant(_)) => unreachable!("checked variant domain"),
            _ => return self.inhabited(ty),
        };
        payload.as_ref().map_or(Some(true), |ty| self.inhabited(ty))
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
                } else if let ast::PatternKind::Record(record) = &arm.pattern.kind {
                    self.nominal(
                        &record.path.path().expect("parsed record pattern path"),
                        None,
                        arm.pattern.span,
                    )?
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

        // Resolve every candidate before selection. Its predicates and binding
        // plans are separate: a failed predicate must acquire no payload leaf.
        let mut prepared = Vec::new();
        for arm in arms {
            prepared.push(self.prepare_match_arm(
                arm,
                &value_ty,
                &scrutinee_ty,
                borrow,
                unresolved,
                reference,
            )?);
        }
        let mut coverage = Coverage(if structural {
            self.match_cases(&value_ty, span)?
        } else {
            Vec::new()
        });
        let mut products = std::collections::BTreeMap::<_, ProductCoverage>::new();
        let mut product_numbers =
            std::collections::BTreeMap::<_, std::collections::BTreeSet<_>>::new();
        let mut budget = Budget::new();
        let mut numeric_sites = std::collections::BTreeSet::new();
        if let Ty::NumericVariable(site) = value_ty
            && structural
        {
            numeric_sites.insert(site);
        }
        for candidate in &prepared {
            if matches!(candidate.test, MatchTest::Variant(_) | MatchTest::Record) {
                for filter in &candidate.pattern.scalar_tests {
                    let tested_ty = self.resolved(&filter.ty);
                    products
                        .entry(candidate.test)
                        .or_default()
                        .axis(filter, &tested_ty);
                    if candidate.readiness == Some(true)
                        && let Ty::NumericVariable(site) = tested_ty
                    {
                        product_numbers
                            .entry(candidate.test)
                            .or_default()
                            .insert(site);
                        numeric_sites.insert(site);
                    }
                }
            }
        }
        for product in products.values_mut() {
            product.initialize();
        }
        let uncertain = unresolved
            || !numeric_sites.is_empty()
            || prepared
                .iter()
                .any(|candidate| candidate.readiness.is_none())
            || coverage
                .0
                .iter()
                .any(|test| self.case_readiness(&value_ty, *test).is_none());
        let mut filtered = std::collections::BTreeSet::new();
        let mut contexts = std::collections::BTreeMap::<_, Vec<Ty>>::new();
        let mut seen = std::collections::BTreeSet::new();
        let mut catchall = false;
        let mut ty = Ty::Never;
        for (arm, candidate) in arms.iter().zip(prepared) {
            if catchall {
                return Err(Diagnostic::new(
                    arm.pattern.span,
                    "T004",
                    "a catchall must be the final match arm",
                ));
            }
            let PreparedArm {
                test,
                readiness,
                pattern,
            } = candidate;
            let filters = &pattern.scalar_tests;
            // Integer intervals overlap in source order. Bool and unfiltered
            // constructor duplicates retain their existing diagnostics. Field
            // order does not change a conjunction's selection condition.
            if !matches!(test, MatchTest::Integer { .. } | MatchTest::Catchall)
                && !filters
                    .iter()
                    .any(|filter| matches!(filter.kind, MatchTest::Integer { .. }))
            {
                let mut key = filters
                    .iter()
                    .map(|filter| (filter.projection.clone(), filter.kind))
                    .collect::<Vec<_>>();
                key.sort_by(|a, b| a.0.cmp(&b.0));
                if !seen.insert((test, key)) {
                    return Err(Diagnostic::new(
                        arm.pattern.span,
                        "T004",
                        "duplicate match arm",
                    ));
                }
            }
            let mut waiting = std::collections::BTreeSet::new();
            let mut catchall_ready = true;
            let covered = if matches!(test, MatchTest::Variant(_) | MatchTest::Record) {
                if !filters.is_empty() {
                    if coverage.0.contains(&test) {
                        let remaining = products
                            .get_mut(&test)
                            .expect("prepared product predicates");
                        let covered = remaining.take(
                            filters,
                            &self.numbers,
                            &mut budget,
                            arm.pattern.span,
                        )?;
                        if covered {
                            filtered.insert(test);
                        }
                        if remaining.empty() {
                            coverage.take(test);
                        }
                        covered
                    } else {
                        false
                    }
                } else {
                    if filtered.contains(&test)
                        && let Some(sites) = product_numbers.get(&test)
                        && !products[&test].definitely_remaining(
                            &self.numbers,
                            &mut budget,
                            arm.pattern.span,
                        )?
                    {
                        waiting.extend(sites.iter().copied());
                    }
                    if let Some(remaining) = products.get_mut(&test) {
                        remaining.clear();
                    }
                    coverage.take(test)
                }
            } else if test == MatchTest::Catchall {
                catchall = true;
                catchall_ready = !structural;
                let numeric_ready = matches!(value_ty, Ty::NumericVariable(_))
                    && !coverage.0.is_empty()
                    && self.numbers.integer_kinds(&value_ty).all(|kind| {
                        coverage.0.iter().any(|case| {
                            let MatchTest::Integer { low, high } = case else {
                                unreachable!("numeric match interval")
                            };
                            kind.min().max(*low) <= kind.max().min(*high)
                        })
                    });
                for remaining in &coverage.0 {
                    if matches!(remaining, MatchTest::Variant(_) | MatchTest::Record) {
                        if filtered.contains(remaining)
                            && let Some(sites) = product_numbers.get(remaining)
                        {
                            if products[remaining].definitely_remaining(
                                &self.numbers,
                                &mut budget,
                                arm.pattern.span,
                            )? {
                                catchall_ready = true;
                            } else {
                                waiting.extend(sites.iter().copied());
                            }
                        } else if self.case_readiness(&value_ty, *remaining) == Some(true) {
                            catchall_ready = true;
                        }
                    } else if let Ty::NumericVariable(site) = value_ty {
                        if numeric_ready {
                            catchall_ready = true;
                        } else {
                            waiting.insert(site);
                        }
                    } else {
                        catchall_ready = true;
                    }
                }
                // One definitely remaining case admits this body's context.
                // Widths of already sealed variants cannot withhold it.
                if catchall_ready {
                    waiting.clear();
                }
                !structural || !coverage.0.is_empty()
            } else {
                coverage.take(test)
            };
            let reachable = readiness == Some(true)
                && self.inhabited(&value_ty) != Some(false)
                && covered
                && waiting.is_empty()
                && (!catchall || catchall_ready);
            self.facts
                .match_arms
                .insert(arm.pattern.span, (test, reachable));
            self.facts.patterns.insert(arm.pattern.span, pattern);
            let inferred = (ty != Ty::Never).then_some(&ty);
            let numeric_depth = self.numeric_contexts.len();
            if !reachable {
                self.numeric_contexts.extend(waiting.iter().copied());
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
            if !reachable {
                for site in waiting {
                    let types = contexts.entry(site).or_default();
                    types.push(body.clone());
                    types.extend(expected.or(inferred).cloned());
                }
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
            self.constrain(&ty, &deferred, span)?;
            for site in numeric_sites {
                let types = contexts.entry(site).or_default();
                types.push(deferred.clone());
                self.numeric_matches
                    .entry(site)
                    .or_default()
                    .extend(std::mem::take(types));
            }
            deferred
        } else {
            ty
        })
    }

    fn prepare_match_arm(
        &mut self,
        arm: &ast::Arm,
        value_ty: &Ty,
        scrutinee_ty: &Ty,
        borrow: Option<Access>,
        unresolved: bool,
        reference: bool,
    ) -> Result<PreparedArm> {
        let mut pattern = super::ResolvedPattern::default();
        let (test, readiness) = match &arm.pattern.kind {
            ast::PatternKind::Record(record) => {
                pattern = self.resolve_record_pattern(
                    record,
                    arm.pattern.span,
                    value_ty,
                    super::patterns::PatternContext {
                        borrow,
                        uncertain: unresolved,
                        mode: super::patterns::PatternMode::ScalarTest,
                    },
                )?;
                (
                    MatchTest::Record,
                    if unresolved {
                        None
                    } else {
                        self.inhabited(value_ty)
                    },
                )
            }
            ast::PatternKind::Constructor { path, payload } => {
                let constructor = self
                    .values
                    .constructor(
                        &path.path().expect("parsed pattern path"),
                        arm.pattern.span,
                        Some(value_ty),
                    )?
                    .ok_or_else(|| {
                        Diagnostic::new(arm.pattern.span, "N002", "unknown match constructor")
                    })?;
                self.prepare_use(&constructor.owner)?;
                self.constrain(
                    &constructor.owner.application.ty,
                    value_ty,
                    arm.pattern.span,
                )?;
                pattern = match (&constructor.payload, payload) {
                    (Some(ty), Some(payload)) => self.resolve_pattern(
                        payload,
                        ty,
                        super::patterns::PatternContext {
                            borrow,
                            uncertain: unresolved,
                            mode: super::patterns::PatternMode::ScalarTest,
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
                let readiness = if unresolved {
                    None
                } else {
                    constructor
                        .payload
                        .as_ref()
                        .map_or(Some(true), |ty| self.inhabited(ty))
                };
                let test = MatchTest::Variant(constructor.tag);
                self.facts
                    .constructors
                    .insert(arm.pattern.span, constructor);
                (test, readiness)
            }
            ast::PatternKind::Integer(ast::IntegerPattern { low, high }) => {
                let (literal_ty, low) = self.numbers.integer_pattern(low)?;
                self.constrain(&literal_ty, value_ty, arm.pattern.span)?;
                let high = if let Some(high) = high {
                    let (literal_ty, high) = self.numbers.integer_pattern(high)?;
                    self.constrain(&literal_ty, value_ty, arm.pattern.span)?;
                    high
                } else {
                    low
                };
                (
                    MatchTest::Integer { low, high },
                    (!unresolved).then_some(true),
                )
            }
            ast::PatternKind::Bool(value) => {
                self.constrain(&Ty::Bool, value_ty, arm.pattern.span)?;
                (MatchTest::Bool(*value), (!unresolved).then_some(true))
            }
            ast::PatternKind::Binding { .. } | ast::PatternKind::Wildcard => {
                let local = self.flow.bindings[&arm.pattern.span];
                if reference && matches!(arm.pattern.kind, ast::PatternKind::Wildcard) {
                    self.facts.locals.insert(local, scrutinee_ty.clone());
                } else {
                    self.pattern_leaf(
                        local,
                        arm.pattern.span,
                        scrutinee_ty,
                        super::patterns::PatternContext::default(),
                        &[],
                        &mut pattern,
                    )?;
                }
                (MatchTest::Catchall, Some(true))
            }
        };
        Ok(PreparedArm {
            test,
            readiness,
            pattern,
        })
    }
}
