pub(super) mod candidates;
pub(super) mod domains;
mod products;

use super::Elaborator;
use super::patterns::Budget;
use crate::{
    ast,
    ir::{IntegerType, MatchTest, Ty, TypeVariable, loans::Access},
    source::{Diagnostic, Result, Span},
};
use products::{Exclusion, ProductCoverage};

// Disjoint remaining intervals avoid enumerating fixed-width integer values.
// Endpoints are mathematical values; numeric inference checks representability,
// rather than clipping literals or choosing a width that fits them.
#[derive(Clone)]
struct Coverage(Vec<MatchTest>);

pub(super) struct DeclarationCoverage {
    pub successes: Vec<bool>,
    pub failure: bool,
    // A residual exists for every unresolved numeric-width assignment using
    // publicly known inhabitants, independently of ordinary inference hints.
    pub definite_failure: bool,
    pub irrefutable: bool,
}

struct PreparedArm {
    span: Span,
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
            Ty::Unit | Ty::Tuple(_) | Ty::Record(..) => {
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
            Ty::Result(..) | Ty::Enum(..) | Ty::BuiltinEnum(..) => self
                .values
                .program
                .variant_tags(ty)
                .into_iter()
                .map(MatchTest::Variant)
                .filter(|test| self.case_readiness(ty, *test) != Some(false))
                .collect(),
            _ if self.inhabited(ty) == Some(false) => Vec::new(),
            _ => {
                return Err(Diagnostic::new(
                    span,
                    "T001",
                    "structural patterns require an integer, bool, record, Result, or enum",
                ));
            }
        })
    }

    fn case_readiness(&self, ty: &Ty, test: MatchTest) -> Option<bool> {
        if let MatchTest::Variant(tag) = test {
            self.values
                .program
                .payload_type(ty, tag)
                .as_ref()
                .map_or(Some(true), |payload| self.inhabited(payload))
        } else {
            self.inhabited(ty)
        }
    }

    pub(super) fn matching(
        &mut self,
        syntax: &ast::Expr,
        expected: Option<&Ty>,
        input: super::InputMode,
        admitted: bool,
    ) -> Result<Ty> {
        let ast::ExprKind::Match { value, arms, style } = &syntax.kind else {
            unreachable!("match syntax")
        };
        let span = syntax.span;
        let conditional = matches!(
            style,
            ast::MatchStyle::IfLet { .. } | ast::MatchStyle::WhileLet
        );
        let no_else = matches!(
            style,
            ast::MatchStyle::IfLet { has_else: false }
                | ast::MatchStyle::WhileLet
                | ast::MatchStyle::For
        );
        let unit = Ty::Unit;
        let expected = if no_else { Some(&unit) } else { expected };
        let input = if no_else {
            super::InputMode::ADAPT
        } else {
            input
        };
        let mut value_ty = self.expr(value, None, true, admitted)?;
        if *style == ast::MatchStyle::Catch {
            if matches!(value_ty, Ty::TypeVariable(_)) {
                let shape = Ty::Result(
                    Box::new(self.components.variable(TypeVariable::Result(span, false))),
                    Box::new(self.components.variable(TypeVariable::Result(span, true))),
                );
                self.defer_match(value_ty, shape.clone(), span);
                value_ty = shape;
            } else if !matches!(value_ty, Ty::Result(..)) {
                return Err(Diagnostic::new(
                    value.span,
                    "T001",
                    "catch requires a Result value",
                ));
            }
        }
        let scrutinee_ty = value_ty.clone();
        let structural = arms
            .iter()
            .any(|arm| candidates::first_structural(&arm.pattern).is_some());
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
        if unresolved && !structural {
            return Ok(self.deferred(span));
        }
        if unresolved
            && let Some(pattern) = arms
                .iter()
                .find_map(|arm| candidates::first_independent_shape(&arm.pattern))
        {
            let shape = if let Some(shape) = self.pattern_shapes.get(&span) {
                self.resolved(shape)
            } else {
                let shape = if let ast::PatternKind::Constructor { path, .. } = &pattern.kind {
                    let path = self.qualified_pattern_path(path, pattern.span)?;
                    if path.names.len() == 1 && matches!(path.names[0].as_str(), "Ok" | "Err") {
                        Ty::Result(
                            Box::new(self.components.variable(TypeVariable::Result(span, false))),
                            Box::new(self.components.variable(TypeVariable::Result(span, true))),
                        )
                    } else {
                        let constructor = self
                            .values
                            .constructor(&path, pattern.span, None)?
                            .ok_or_else(|| {
                                Diagnostic::new(pattern.span, "N002", "unknown match constructor")
                            })?;
                        self.prepare_use(&constructor.owner)?;
                        self.resolved(&constructor.owner.application.ty)
                    }
                } else if let ast::PatternKind::Tuple(items) = &pattern.kind {
                    self.tuple_shape(items.len(), pattern.span)
                } else if let ast::PatternKind::Record(record) = &pattern.kind {
                    if let Some(constructor) =
                        self.braced_constructor(&record.path, pattern.span, None)?
                    {
                        self.prepare_use(&constructor.owner)?;
                        self.resolved(&constructor.owner.application.ty)
                    } else {
                        self.nominal(&self.declaration_path(&record.path)?, None, pattern.span)?
                    }
                } else if matches!(pattern.kind, ast::PatternKind::Integer(_)) {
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
        let mut budget = Budget::new();
        let mut prepared = Vec::new();
        for arm in arms {
            let mut group = Vec::new();
            for choices in candidates::selections(&arm.pattern, &mut budget)? {
                let root = candidates::selected(&arm.pattern, &choices);
                let candidate = self.prepare_match_arm(
                    root,
                    &value_ty,
                    &scrutinee_ty,
                    super::patterns::PatternContext {
                        choices: Some(&choices),
                        borrow,
                        uncertain: unresolved,
                        mode: super::patterns::PatternMode::Selection,
                    },
                )?;
                budget.charge(
                    candidate.as_ref().map_or(1, |candidate| {
                        candidate.pattern.tests.len()
                            + candidate.pattern.nodes.len()
                            + candidate.pattern.bindings.len()
                            + 1
                    }),
                    root.span,
                )?;
                group.push(candidate);
            }
            if group.iter().all(Option::is_some) {
                super::patterns::validate_acquisitions(
                    group.iter().flatten().map(|candidate| &candidate.pattern),
                )?;
            }
            prepared.push(group);
        }
        if prepared.iter().flatten().any(Option::is_none) {
            // Incomplete case identities have no predicate/domain yet. Visit
            // all source bodies for independent equations, but do not publish
            // selection-dependent results, exits or coverage from placeholders.
            let result = self.deferred(span);
            for arm in arms {
                if let Some(guard) = &arm.guard {
                    self.expr(guard, Some(&Ty::Bool), true, false)?;
                }
                let body = self.block(&arm.body, None, false, false)?;
                // Public result contexts may fill source argument holes, but
                // cannot assert that this pending selection actually returns.
                self.result_producer(&result, body, arm.body.span);
            }
            return Ok(result);
        }
        let prepared = prepared
            .into_iter()
            .map(|group| group.into_iter().flatten().collect::<Vec<_>>())
            .collect::<Vec<_>>();
        let mut coverage = Coverage(if structural {
            self.match_cases(&value_ty, span)?
        } else {
            Vec::new()
        });
        let mut products = std::collections::BTreeMap::<_, ProductCoverage>::new();
        let mut product_numbers =
            std::collections::BTreeMap::<_, std::collections::BTreeSet<_>>::new();
        let mut numeric_sites = std::collections::BTreeSet::new();
        if let Ty::NumericVariable(site) = value_ty
            && structural
        {
            numeric_sites.insert(site);
        }
        for candidate in prepared.iter().flatten() {
            if matches!(candidate.test, MatchTest::Variant(_) | MatchTest::Record) {
                for filter in &candidate.pattern.tests {
                    budget.charge(filter.projection.len() + 1, filter.span)?;
                    let tested_ty = self.resolved(&filter.ty);
                    let product = products.entry(candidate.test).or_default();
                    if matches!(filter.kind, MatchTest::Variant(_)) {
                        product.tag_axis(
                            filter,
                            &tested_ty,
                            self.values.program.variant_tags(&tested_ty).len(),
                        );
                    } else {
                        product.axis(filter, &tested_ty);
                    }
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
        let mut uncertain = unresolved
            || !numeric_sites.is_empty()
            || prepared
                .iter()
                .flatten()
                .any(|candidate| candidate.readiness.is_none())
            || coverage
                .0
                .iter()
                .any(|test| self.case_readiness(&value_ty, *test).is_none());
        self.input_patterns_pending |= uncertain;
        let mut contexts = std::collections::BTreeMap::<_, Vec<Ty>>::new();
        let mut seen = std::collections::BTreeMap::new();
        let mut covering_pattern: Option<&ast::Pattern> = None;
        let mut ty = Ty::Never;
        for (group_index, (arm, group)) in arms.iter().zip(prepared).enumerate() {
            if let Some(previous) = covering_pattern
                && !conditional
            {
                let error = Diagnostic::new(
                    arm.pattern.span,
                    "T004",
                    "a catchall must be the final match arm",
                );
                let note = match &previous.kind {
                    ast::PatternKind::Binding { name, .. }
                        if self
                            .values
                            .contextual_constructor(name, &self.resolved(&value_ty), previous.span)
                            .is_ok_and(|case| case.payload.is_none()) =>
                    {
                        format!(
                            "`{name}` binds a variable here; write `.{name}` to match the variant"
                        )
                    }
                    _ => "this pattern matches all remaining values".into(),
                };
                return Err(error.related(previous.span, note));
            }
            let mut checked = Vec::new();
            let mut group_reachable = false;
            let mut group_waiting = std::collections::BTreeSet::new();
            for candidate in group {
                let guarded = arm.guard.is_some();
                let residual = if guarded {
                    for product in products.values() {
                        product.charge_clone(&mut budget, arm.pattern.span)?;
                    }
                    Some((coverage.clone(), products.clone(), covering_pattern))
                } else {
                    None
                };
                let was_catchall = covering_pattern.is_some();
                uncertain |= self.refresh_products(
                    &mut products,
                    &mut coverage,
                    &mut budget,
                    arm.pattern.span,
                )?;
                let PreparedArm {
                    test,
                    pattern,
                    span: candidate_span,
                    ..
                } = candidate;
                let mut readiness = if unresolved {
                    None
                } else {
                    self.case_readiness(&self.resolved(&value_ty), test)
                };
                for filter in &pattern.tests {
                    if matches!(filter.kind, MatchTest::Variant(_)) {
                        readiness = match (
                            readiness,
                            self.case_readiness(&self.resolved(&filter.ty), filter.kind),
                        ) {
                            (Some(false), _) | (_, Some(false)) => Some(false),
                            (Some(true), Some(true)) => Some(true),
                            _ => None,
                        };
                    }
                }
                let filters = &pattern.tests;
                // Integer intervals overlap in source order. Bool and unfiltered
                // constructor duplicates retain their existing diagnostics. Field
                // order does not change a conjunction's selection condition.
                if !guarded
                    && !matches!(test, MatchTest::Integer { .. } | MatchTest::Catchall)
                    && !filters
                        .iter()
                        .any(|filter| matches!(filter.kind, MatchTest::Integer { .. }))
                {
                    let mut key = filters
                        .iter()
                        .map(|filter| (filter.projection.clone(), filter.kind))
                        .collect::<Vec<_>>();
                    key.sort_by(|a, b| a.0.cmp(&b.0));
                    if seen
                        .insert((test, key), group_index)
                        .is_some_and(|previous| previous != group_index)
                    {
                        return Err(Diagnostic::new(
                            arm.pattern.span,
                            "T004",
                            "duplicate match arm",
                        ));
                    }
                }
                let mut waiting = std::collections::BTreeSet::new();
                let mut selection_ready = true;
                let covered = if matches!(test, MatchTest::Variant(_) | MatchTest::Record) {
                    if !filters.is_empty() {
                        if coverage.0.contains(&test) {
                            let remaining = products
                                .get_mut(&test)
                                .expect("prepared product predicates");
                            let (covered, known) = remaining.take(
                                filters,
                                &self.numbers,
                                &mut budget,
                                arm.pattern.span,
                            )?;
                            selection_ready = known;
                            if remaining.empty() {
                                coverage.take(test);
                            }
                            covered
                        } else {
                            false
                        }
                    } else {
                        if let Some(product) = products.get(&test)
                            && !product.definitely_remaining(
                                &self.numbers,
                                &mut budget,
                                arm.pattern.span,
                            )?
                        {
                            selection_ready = false;
                            if let Some(sites) = product_numbers.get(&test) {
                                waiting.extend(sites.iter().copied());
                            }
                        }
                        if let Some(remaining) = products.get_mut(&test) {
                            remaining.clear();
                        }
                        coverage.take(test)
                    }
                } else if test == MatchTest::Catchall {
                    covering_pattern = Some(&arm.pattern);
                    selection_ready = !structural;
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
                            if let Some(product) = products.get(remaining) {
                                if self.case_readiness(&self.resolved(&value_ty), *remaining)
                                    == Some(true)
                                    && product.definitely_remaining(
                                        &self.numbers,
                                        &mut budget,
                                        arm.pattern.span,
                                    )?
                                {
                                    selection_ready = true;
                                } else if let Some(sites) = product_numbers.get(remaining) {
                                    waiting.extend(sites.iter().copied());
                                }
                            } else if self.case_readiness(&self.resolved(&value_ty), *remaining)
                                == Some(true)
                            {
                                selection_ready = true;
                            }
                        } else if let Ty::NumericVariable(site) = value_ty {
                            if numeric_ready {
                                selection_ready = true;
                            } else {
                                waiting.insert(site);
                            }
                        } else {
                            selection_ready = true;
                        }
                    }
                    // One definitely remaining case admits this body's context.
                    // Widths of already sealed variants cannot withhold it.
                    if selection_ready {
                        waiting.clear();
                    }
                    !structural || !coverage.0.is_empty()
                } else {
                    coverage.take(test)
                };
                let reachable = readiness == Some(true)
                    && self.inhabited(&value_ty) != Some(false)
                    && covered
                    && !was_catchall
                    && waiting.is_empty()
                    && selection_ready;
                group_reachable |= reachable;
                group_waiting.extend(waiting);
                checked.push(super::MatchCandidate {
                    test,
                    span: candidate_span,
                    pattern,
                });
                if test == MatchTest::Catchall {
                    coverage.0.clear();
                    for product in products.values_mut() {
                        product.clear();
                    }
                }
                if let Some((previous_coverage, previous_products, previous_pattern)) = residual {
                    coverage = previous_coverage;
                    products = previous_products;
                    covering_pattern = previous_pattern;
                }
            }
            let candidate_count = checked.len();
            self.facts.match_arms.insert(arm.pattern.span, checked);
            let guard_ty = arm
                .guard
                .as_ref()
                .map(|guard| self.expr(guard, Some(&Ty::Bool), true, admitted && group_reachable))
                .transpose()?;
            let reachable = group_reachable && guard_ty != Some(Ty::Never);
            let waiting = group_waiting;
            let inferred = (ty != Ty::Never).then_some(&ty);
            let numeric_depth = self.numeric_contexts.len();
            if !reachable {
                self.numeric_contexts.extend(waiting.iter().copied());
            }
            let body = self.block_input(
                &arm.body,
                if reachable {
                    expected.or(inferred)
                } else {
                    None
                },
                input.when(reachable),
                admitted && reachable,
            )?;
            self.numeric_contexts.truncate(numeric_depth);
            let nodes = self
                .facts
                .types
                .range(
                    Span {
                        source: arm.body.span.source,
                        start: arm
                            .guard
                            .as_ref()
                            .map_or(arm.body.span.start, |guard| guard.span.start),
                        end: 0,
                    }..=Span {
                        source: arm.body.span.source,
                        start: arm.body.span.end,
                        end: usize::MAX,
                    },
                )
                .count()
                + 1;
            self.facts.match_work.insert(arm.pattern.span, nodes);
            if candidate_count > 1 {
                // Bound static expansion using the once-typed expression graph.
                budget.charge(nodes.saturating_mul(candidate_count), arm.pattern.span)?;
            }
            if !reachable {
                for site in waiting {
                    let types = contexts.entry(site).or_default();
                    types.push(body.clone());
                    types.extend(expected.or(inferred).cloned());
                }
            }
            if reachable {
                if no_else {
                    self.constrain(&body, &Ty::Unit, arm.body.span)?;
                }
                ty = self.joined(&ty, &body, span)?;
            }
        }
        if !uncertain
            && covering_pattern.is_none()
            && (!coverage.0.is_empty()
                || (!structural && self.inhabited(&value_ty) != Some(false))
                || !self.portable_match_covered(&value_ty, arms, &mut budget, span)?)
        {
            let (site, reason) = match style {
                ast::MatchStyle::Catch => (span, "catch pattern must cover every error case"),
                ast::MatchStyle::For => {
                    let ast::PatternKind::Constructor {
                        payload: Some(pattern),
                        ..
                    } = &arms[0].pattern.kind
                    else {
                        unreachable!("for item pattern");
                    };
                    (pattern.span, "for pattern must cover every item")
                }
                _ => (span, "match must handle every case"),
            };
            return Err(Diagnostic::new(site, "T004", reason));
        }
        if *style == ast::MatchStyle::Catch
            && let Ty::Result(ok, _) = &value_ty
            && let Some(context) = expected.or_else(|| (ty != Ty::Never).then_some(&ty))
        {
            // Forwarding success is a public result producer even while a
            // source type hole prevents deciding whether that case returns.
            // A nonreturning handler is not evidence that T itself is empty.
            self.defer_hint(*ok.clone(), context.clone(), span);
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

    // Portability is a source exhaustiveness obligation, not an extra runtime
    // world. Keep actual selection/retry domains finite and target-exact.
    fn native_test(&self, pattern: &super::ResolvedPattern) -> bool {
        pattern.tests.iter().any(|test| {
            matches!(test.kind, MatchTest::Integer { .. })
                && matches!(self.resolved(&test.ty), Ty::Integer(kind) if kind.native())
        })
    }

    fn pattern_product<'a>(
        &self,
        patterns: impl IntoIterator<Item = &'a super::ResolvedPattern>,
        budget: &mut Budget,
        span: Span,
    ) -> Result<ProductCoverage> {
        let mut product = ProductCoverage::default();
        for pattern in patterns {
            for test in &pattern.tests {
                budget.charge(test.projection.len() + 1, test.span)?;
                let ty = self.resolved(&test.ty);
                if matches!(test.kind, MatchTest::Variant(_)) {
                    let tags = self.values.program.variant_tags(&ty);
                    budget.charge(tags.len(), test.span)?;
                    product.tag_axis(test, &ty, tags.len());
                } else {
                    product.axis(test, &ty);
                }
            }
        }
        product.initialize();
        self.refresh_product(&mut product, budget, span)?;
        Ok(product)
    }

    fn portable_product_covered(
        &self,
        head: &Ty,
        patterns: &[&super::ResolvedPattern],
        budget: &mut Budget,
        span: Span,
    ) -> Result<bool> {
        if self.inhabited(head) == Some(false)
            || !patterns.iter().any(|pattern| self.native_test(pattern))
        {
            return Ok(true);
        }
        let mut product = self.pattern_product(patterns.iter().copied(), budget, span)?;
        for pattern in patterns {
            // Omitting only the predicate would turn a restricted candidate into
            // a wildcard. Omit the entire complete candidate instead.
            if !self.native_test(pattern) {
                product.take(&pattern.tests, &self.numbers, budget, span)?;
            }
        }
        Ok(product.empty())
    }

    fn portable_match_covered(
        &self,
        head: &Ty,
        arms: &[ast::Arm],
        budget: &mut Budget,
        span: Span,
    ) -> Result<bool> {
        if matches!(head, Ty::Integer(kind) if kind.native()) {
            // The caller handles unguarded final catchalls before this proof.
            return Ok(false);
        }
        let mut cases = std::collections::BTreeMap::<_, Vec<_>>::new();
        for arm in arms.iter().filter(|arm| arm.guard.is_none()) {
            for candidate in &self.facts.match_arms[&arm.pattern.span] {
                budget.charge(1, candidate.span)?;
                if matches!(candidate.test, MatchTest::Record | MatchTest::Variant(_)) {
                    cases
                        .entry(candidate.test)
                        .or_default()
                        .push(&candidate.pattern);
                }
            }
        }
        for (case, patterns) in cases {
            if self.case_readiness(head, case) != Some(false)
                && !self.portable_product_covered(head, &patterns, budget, span)?
            {
                return Ok(false);
            }
        }
        Ok(true)
    }

    fn refresh_products(
        &self,
        products: &mut std::collections::BTreeMap<MatchTest, ProductCoverage>,
        coverage: &mut Coverage,
        budget: &mut Budget,
        span: Span,
    ) -> Result<bool> {
        let mut uncertain = false;
        for (&case, product) in products {
            uncertain |= self.refresh_product(product, budget, span)?;
            if product.empty() {
                coverage.take(case);
            }
        }
        Ok(uncertain)
    }

    fn refresh_product(
        &self,
        product: &mut ProductCoverage,
        budget: &mut Budget,
        span: Span,
    ) -> Result<bool> {
        let mut uncertain = false;
        budget.charge(1, span)?;
        let mut exclusions = Vec::new();
        for (projection, ty) in product.axes() {
            budget.charge(projection.len() + 1, span)?;
            let ty = self.resolved(ty);
            if !matches!(ty, Ty::Result(..) | Ty::Enum(..) | Ty::BuiltinEnum(..)) {
                continue;
            }
            let guards = projection
                .iter()
                .enumerate()
                .filter_map(|(index, step)| {
                    if let crate::ir::PatternProjection::Variant(tag) = step {
                        Some((projection[..index].to_vec(), MatchTest::Variant(*tag)))
                    } else {
                        None
                    }
                })
                .collect::<Vec<_>>();
            let tags = self.values.program.variant_tags(&ty);
            budget.charge(tags.len().saturating_mul(guards.len() + 1), span)?;
            for tag in tags {
                let readiness = self.case_readiness(&ty, MatchTest::Variant(tag));
                if readiness == Some(true) {
                    continue;
                }
                uncertain |= readiness.is_none();
                let mut tests = guards.clone();
                tests.push((projection.clone(), MatchTest::Variant(tag)));
                exclusions.push(Exclusion {
                    tests,
                    unknown: readiness.is_none(),
                });
            }
        }
        product.refresh(&exclusions, budget, span)?;
        Ok(uncertain)
    }

    pub(super) fn declaration_coverage(
        &self,
        head: &Ty,
        candidates: &[super::DeclarationCandidate],
        span: Span,
        irrefutable: bool,
    ) -> Result<DeclarationCoverage> {
        let mut budget = Budget::new();
        let patterns = candidates
            .iter()
            .map(|candidate| &candidate.pattern)
            .collect::<Vec<_>>();
        let mut product = self.pattern_product(patterns.iter().copied(), &mut budget, span)?;
        let mut reachable = Vec::new();
        for candidate in candidates {
            let (selected, _) =
                product.take(&candidate.pattern.tests, &self.numbers, &mut budget, span)?;
            reachable.push(selected && self.inhabited(head) != Some(false));
        }
        let failure = !product.empty() && self.inhabited(head) != Some(false);
        let portable = self.portable_product_covered(head, &patterns, &mut budget, span)?;
        let covers_type = !failure && portable;
        if irrefutable && !covers_type {
            return Err(Diagnostic::new(
                span,
                "T004",
                "declaration pattern must cover every case",
            ));
        }
        let definite_failure =
            failure && product.definitely_remaining(&self.numbers, &mut budget, span)?;
        Ok(DeclarationCoverage {
            successes: reachable,
            failure,
            definite_failure,
            irrefutable: covers_type,
        })
    }

    fn prepare_match_arm(
        &mut self,
        syntax: &ast::Pattern,
        value_ty: &Ty,
        scrutinee_ty: &Ty,
        context: super::patterns::PatternContext<'_>,
    ) -> Result<Option<PreparedArm>> {
        let unresolved = context.uncertain;
        let reference = matches!(scrutinee_ty, Ty::Reference { .. });
        let mut pattern = super::ResolvedPattern::default();
        let (test, readiness) = match &syntax.kind {
            ast::PatternKind::Tuple(items) => {
                pattern = self.resolve_tuple_pattern(items, syntax.span, value_ty, context)?;
                (
                    MatchTest::Record,
                    if unresolved {
                        None
                    } else {
                        self.inhabited(value_ty)
                    },
                )
            }
            ast::PatternKind::Record(record) => {
                if matches!(record.path.kind, ast::ExprKind::ContextualCase(_))
                    && matches!(value_ty, Ty::TypeVariable(_))
                {
                    self.pending_braced_payload(
                        record,
                        syntax.span,
                        context,
                        &mut Vec::new(),
                        &mut pattern,
                    )?;
                    return Ok(None);
                }
                if let Some(constructor) =
                    self.braced_constructor(&record.path, syntax.span, Some(value_ty))?
                {
                    self.prepare_use(&constructor.owner)?;
                    self.constrain_shape(value_ty, &constructor.owner.application.ty, syntax.span)?;
                    pattern =
                        self.resolve_named_pattern(record, &constructor, syntax.span, context)?;
                    let readiness = if unresolved {
                        None
                    } else {
                        self.inhabited(constructor.payload.as_ref().expect("checked named product"))
                    };
                    let test = MatchTest::Variant(constructor.tag);
                    self.facts.constructors.insert(syntax.span, constructor);
                    (test, readiness)
                } else {
                    pattern =
                        self.resolve_record_pattern(record, syntax.span, value_ty, context)?;
                    (
                        MatchTest::Record,
                        if unresolved {
                            None
                        } else {
                            self.inhabited(value_ty)
                        },
                    )
                }
            }
            ast::PatternKind::Constructor { path, payload } => {
                if matches!(path, ast::ConstructorPath::Contextual(_))
                    && matches!(value_ty, Ty::TypeVariable(_))
                {
                    self.pending_constructor_payload(
                        payload.as_ref(),
                        syntax.span,
                        context,
                        &mut Vec::new(),
                        &mut pattern,
                    )?;
                    return Ok(None);
                }
                let constructor = self.pattern_constructor(path, value_ty, syntax.span)?;
                self.require_positional_pattern(&constructor, syntax.span)?;
                self.resolve_pending_payload(syntax.span, constructor.payload.as_ref())?;
                self.prepare_use(&constructor.owner)?;
                self.constrain_shape(value_ty, &constructor.owner.application.ty, syntax.span)?;
                pattern = match (&constructor.payload, payload) {
                    (Some(ty), Some(payload)) => self.resolve_pattern(payload, ty, context)?,
                    (None, None) => super::ResolvedPattern::default(),
                    _ => {
                        return Err(Diagnostic::new(
                            syntax.span,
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
                self.facts.constructors.insert(syntax.span, constructor);
                (test, readiness)
            }
            ast::PatternKind::Integer(ast::IntegerPattern { low, high }) => {
                let (literal_ty, low) = self.numbers.integer_pattern(low)?;
                self.constrain(&literal_ty, value_ty, syntax.span)?;
                let high = if let Some(high) = high {
                    let (literal_ty, high) = self.numbers.integer_pattern(high)?;
                    self.constrain(&literal_ty, value_ty, syntax.span)?;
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
                self.constrain(&Ty::Bool, value_ty, syntax.span)?;
                (MatchTest::Bool(*value), (!unresolved).then_some(true))
            }
            ast::PatternKind::Binding { .. } | ast::PatternKind::Wildcard => {
                let local = self.flow.bindings[&syntax.span];
                if reference && matches!(syntax.kind, ast::PatternKind::Wildcard) {
                    self.facts.locals.insert(local, scrutinee_ty.clone());
                } else {
                    self.pattern_leaf(
                        local,
                        syntax.span,
                        scrutinee_ty,
                        super::patterns::PatternContext::default(),
                        &[],
                        &mut pattern,
                    )?;
                }
                (MatchTest::Catchall, Some(true))
            }
            ast::PatternKind::Alternatives(_) => unreachable!("selected root alternative"),
        };
        Ok((!pattern.pending).then_some(PreparedArm {
            span: syntax.span,
            test,
            readiness,
            pattern,
        }))
    }
}
