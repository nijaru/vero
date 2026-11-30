//! Lexical type equations precede operational acquisition and loan checking.
use super::Elaborator;
use crate::{
    ir::{Ty, TypeVariable},
    source::{Diagnostic, Result, Span},
};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy)]
enum Relation {
    Shape,
    Forward,
}

enum Context {
    Value,
    Receiver,
    Join,
    Match,
    Hint,
}

pub(super) struct Constraint {
    actual: Ty,
    expected: Ty,
    span: Span,
    context: Context,
}

fn numeric_sites(ty: &Ty, sites: &mut BTreeSet<Span>) {
    match ty {
        Ty::NumericVariable(site) => {
            sites.insert(*site);
        }
        Ty::Reference { referent, .. }
        | Ty::List(referent)
        | Ty::Slice(referent)
        | Ty::Array(referent, _) => numeric_sites(referent, sites),
        Ty::Tuple(items) => {
            for item in items {
                numeric_sites(item, sites);
            }
        }
        Ty::Result(ok, error) => {
            numeric_sites(ok, sites);
            numeric_sites(error, sites);
        }
        Ty::Record(_, arguments) | Ty::Enum(_, arguments) => {
            for argument in arguments {
                if let crate::ir::parameters::Argument::Type(ty) = argument {
                    numeric_sites(ty, sites);
                }
            }
        }
        _ => {}
    }
}

impl Elaborator<'_> {
    pub(super) fn default_match_numbers(&mut self) -> bool {
        let mut contexts = BTreeMap::<_, BTreeSet<_>>::new();
        for (&site, types) in &self.numeric_matches {
            if let Ty::NumericVariable(root) = self.numbers.ty(&Ty::NumericVariable(site)) {
                let roots = contexts.entry(root).or_default();
                for ty in types {
                    numeric_sites(&self.resolved(ty), roots);
                }
            }
        }
        let mut dependencies: BTreeMap<_, BTreeSet<_>> = contexts
            .keys()
            .map(|&root| (root, BTreeSet::new()))
            .collect();
        for (&controller, roots) in &contexts {
            for root in roots {
                if let Some(required) = dependencies.get_mut(root) {
                    required.insert(controller);
                }
            }
        }
        // A catchall can supply a numeric head's contextual type only after its
        // controller is selected. Do not freeze that head (or an arm result)
        // while those equations are withheld.
        let mut ready: BTreeSet<_> = dependencies
            .iter()
            .filter(|(root, required)| required.iter().all(|dependency| dependency == *root))
            .map(|(&root, _)| root)
            .collect();
        if ready.is_empty() {
            // A smallest dependency closure is a terminal strongly connected
            // component: default mutually dependent open heads together, but
            // leave downstream heads available for the resulting contexts.
            ready = dependencies
                .keys()
                .map(|&root| {
                    let mut closure = BTreeSet::new();
                    let mut pending = vec![root];
                    while let Some(root) = pending.pop() {
                        if closure.insert(root) {
                            pending.extend(&dependencies[&root]);
                        }
                    }
                    closure
                })
                .min_by_key(|closure| closure.len())
                .unwrap_or_default();
        }
        self.numbers.select_defaults(&ready)
    }

    pub(super) fn resolved(&self, ty: &Ty) -> Ty {
        crate::check::invocation::replace(
            &self.numbers.ty(&self.components.ty(ty)),
            &self.facts.closed_pointers,
        )
    }

    pub(super) fn deferred(&mut self, span: Span) -> Ty {
        self.pending = true;
        self.components.variable(TypeVariable::Expression(span))
    }

    pub(super) fn deferred_result(&mut self, producer: Ty, span: Span) -> Ty {
        let result = self.deferred(span);
        self.result_producer(&result, producer, span);
        result
    }

    fn mismatch(&self, span: Span, actual: &Ty, expected: &Ty) -> Diagnostic {
        Diagnostic::new(
            span,
            "T001",
            format!(
                "expected {}, found {}",
                self.values.program.type_name(&self.resolved(expected)),
                self.values.program.type_name(&self.resolved(actual))
            ),
        )
    }

    // Origins have no unconditional equality here. Only shape and numeric
    // equations constrain the lexical owner; lifetime evidence is path-local.
    pub(super) fn constrain(&mut self, actual: &Ty, expected: &Ty, span: Span) -> Result<()> {
        let actual = self.resolved(actual);
        let expected = self.resolved(expected);
        if self.inhabited(&actual) == Some(false) {
            if actual.has_variables() {
                self.defer_constraint(actual, expected, span, Context::Hint);
            }
            return Ok(());
        }
        if actual == expected {
            return Ok(());
        }
        if matches!(actual, Ty::TypeVariable(_)) || matches!(expected, Ty::TypeVariable(_)) {
            self.defer_constraint(actual, expected, span, Context::Value);
            return Ok(());
        }
        self.constrain_components(&actual, &expected, span, Relation::Forward)
    }

    pub(super) fn constrain_shape(&mut self, actual: &Ty, expected: &Ty, span: Span) -> Result<()> {
        self.constrain_components(actual, expected, span, Relation::Shape)
    }

    fn constrain_components(
        &mut self,
        actual: &Ty,
        expected: &Ty,
        span: Span,
        relation: Relation,
    ) -> Result<()> {
        let actual = self.resolved(actual);
        let expected = self.resolved(expected);
        let (actual, expected) = (&actual, &expected);
        let compatible = match (actual, expected) {
            (Ty::TypeVariable(variable), ty) | (ty, Ty::TypeVariable(variable)) => {
                self.components.bind(*variable, ty, self.values.function)?;
                true
            }
            (
                Ty::Integer(_) | Ty::Float(_) | Ty::NumericVariable(_),
                Ty::Integer(_) | Ty::Float(_) | Ty::NumericVariable(_),
            ) => self.numbers.equate(actual, expected),
            (Ty::ByteView(_), Ty::ByteView(_)) | (Ty::TextView(_), Ty::TextView(_)) => true,
            (
                Ty::Reference {
                    access: a,
                    referent: t,
                    ..
                },
                Ty::Reference {
                    access: b,
                    referent: u,
                    ..
                },
            ) if a == b => {
                self.constrain_shape(t, u, span)?;
                true
            }
            // Domain entailment belongs to operational callable adaptation,
            // after pending interfaces close. Lexical equations constrain only
            // component/numeric shape, not binder counts or origin premises.
            (Ty::FunctionPointer(a), Ty::FunctionPointer(c))
                if a.params.len() == c.params.len() =>
            {
                for (param, other) in a.params.iter().zip(&c.params) {
                    // A whole type slot can take the complete type from a
                    // fixed pointer input, not just its shape. A quantified
                    // input cannot lend its binder to an outer type slot.
                    if c.origin_count == 0 {
                        self.bind_fixed_pointer_input(param, other)?;
                    }
                    if a.origin_count == 0 {
                        self.bind_fixed_pointer_input(other, param)?;
                    }
                    match relation {
                        Relation::Shape => self.constrain_shape(param, other, span)?,
                        Relation::Forward => {
                            self.constrain_components(other, param, span, Relation::Forward)?;
                        }
                    }
                }
                if matches!(relation, Relation::Forward) && self.inhabited(&a.result) == Some(false)
                {
                    // No result crosses this edge. Context may still fill the
                    // source's generic holes, but cannot equate unlike results.
                    self.defer_hint(a.result.clone(), c.result.clone(), span);
                } else {
                    self.constrain_components(&a.result, &c.result, span, relation)?;
                }
                true
            }
            (Ty::Array(a, al), Ty::Array(b, bl)) if al == bl => {
                self.constrain_shape(a, b, span)?;
                true
            }
            (Ty::List(t), Ty::List(u)) | (Ty::Slice(t), Ty::Slice(u)) => {
                self.constrain_shape(t, u, span)?;
                true
            }
            (Ty::Tuple(a), Ty::Tuple(b)) if a.len() == b.len() => {
                for (a, b) in a.iter().zip(b) {
                    self.constrain_components(a, b, span, relation)?;
                }
                true
            }
            (Ty::Result(a, b), Ty::Result(c, d)) => {
                self.constrain_shape(a, c, span)?;
                self.constrain_shape(b, d, span)?;
                true
            }
            (Ty::Record(a, x), Ty::Record(b, y)) | (Ty::Enum(a, x), Ty::Enum(b, y)) => {
                if a != b || x.len() != y.len() {
                    false
                } else {
                    for (x, y) in x.iter().zip(y) {
                        if let (
                            crate::ir::parameters::Argument::Type(x),
                            crate::ir::parameters::Argument::Type(y),
                        ) = (x, y)
                        {
                            self.constrain_shape(x, y, span)?;
                        }
                    }
                    true
                }
            }
            _ => actual == expected,
        };
        if compatible {
            Ok(())
        } else {
            Err(self.mismatch(span, actual, expected))
        }
    }

    fn bind_fixed_pointer_input(&mut self, slot: &Ty, input: &Ty) -> Result<()> {
        if let Ty::TypeVariable(variable) = self.resolved(slot) {
            let input = self.resolved(input);
            if !input.has_variables() && !crate::check::callable::free_invocation_origins(&input) {
                self.components.bind_fixed(variable, &input)?;
            }
        }
        Ok(())
    }

    pub(super) fn joined(&mut self, left: &Ty, right: &Ty, span: Span) -> Result<Ty> {
        match (self.inhabited(left), self.inhabited(right)) {
            (Some(false), _) => Ok(right.clone()),
            (_, Some(false)) => Ok(left.clone()),
            (Some(true), Some(true)) => {
                self.constrain(right, left, span)?;
                Ok(left.clone())
            }
            _ => {
                self.defer_constraint(right.clone(), left.clone(), span, Context::Join);
                let result = self.deferred(span);
                self.result_producer(&result, left.clone(), span);
                self.result_producer(&result, right.clone(), span);
                Ok(result)
            }
        }
    }

    pub(super) fn receiver_type(&mut self, actual: &Ty, expected: &Ty, span: Span) -> Result<Ty> {
        let actual = self.resolved(actual);
        if self.inhabited(&actual) == Some(false) {
            return Ok(actual);
        }
        let expected = self.resolved(expected);
        if matches!(actual, Ty::TypeVariable(_)) || matches!(expected, Ty::TypeVariable(_)) {
            self.defer_constraint(actual, expected.clone(), span, Context::Receiver);
            return Ok(expected);
        }
        let (actual, expected_contents) = receiver_contents(&actual, &expected);
        self.constrain(actual, expected_contents, span)?;
        Ok(expected.clone())
    }

    fn defer_constraint(&mut self, actual: Ty, expected: Ty, span: Span, context: Context) {
        self.pending = true;
        self.constraints.push(Constraint {
            actual,
            expected,
            span,
            context,
        });
    }

    pub(super) fn defer_hint(&mut self, actual: Ty, expected: Ty, span: Span) {
        let actual = self.resolved(&actual);
        // Hints fill source holes only. A solved source cannot change, and
        // scheduling it would falsely mark the lexical pass as pending.
        if actual.has_variables() {
            self.defer_constraint(actual, expected, span, Context::Hint);
        }
    }

    pub(super) fn defer_match(&mut self, actual: Ty, expected: Ty, span: Span) {
        self.defer_constraint(actual, expected, span, Context::Match);
    }

    pub(super) fn inhabited(&self, ty: &Ty) -> Option<bool> {
        self.values.program.partial_inhabitation(&self.resolved(ty))
    }

    pub(super) fn result_producer(&mut self, result: &Ty, source: Ty, span: Span) {
        let source = self.resolved(&source);
        match self.resolved(result) {
            Ty::TypeVariable(variable) => self.components.producer(variable, source),
            expected if source.has_variables() => {
                // A peer may already have fixed this result. Its pending
                // producer still needs that argument context on the next walk.
                self.defer_constraint(source, expected, span, Context::Hint);
            }
            _ => {}
        }
    }

    // Matching context may fill source holes without claiming that an
    // impossible producer returns or constraining its continuing destination.
    pub(super) fn infer_producer_arguments(
        &mut self,
        actual: Ty,
        expected: &Ty,
        span: Span,
        inspection: bool,
    ) -> Result<()> {
        let mut pending = vec![(actual, expected.clone(), inspection)];
        let mut seen = BTreeSet::new();
        while let Some((actual, expected, inspection)) = pending.pop() {
            let mut actual = self.resolved(&actual);
            let expected = self.resolved(&expected);
            if inspection {
                while let Ty::Reference { referent, .. } = actual {
                    actual = *referent;
                }
            }
            match (actual, expected) {
                (Ty::TypeVariable(variable), _) if self.components.pending_projection(variable) => {
                }
                (Ty::TypeVariable(variable), expected)
                    if self.components.provisional_result(variable) =>
                {
                    // Producers can occur inside descriptors or aggregates too.
                    // Context may fill their source holes, never force a return.
                    if seen.insert((variable, inspection)) {
                        for producer in self.components.producer_shapes(variable) {
                            pending.push((producer, expected.clone(), inspection));
                        }
                    }
                }
                (actual @ Ty::TypeVariable(variable), expected)
                    if !expected.has_variables()
                        || (matches!(variable, TypeVariable::Case(_))
                            && !matches!(expected, Ty::TypeVariable(_))) =>
                {
                    // Cases receive the applied type with its unresolved arguments;
                    // they do not choose a new application or fresh origins.
                    let mut expected = &expected;
                    if matches!(variable, TypeVariable::Case(_)) {
                        while let Ty::Reference { referent, .. } = expected {
                            expected = referent;
                        }
                    }
                    self.constrain_shape(&actual, expected, span)?;
                }
                (Ty::FunctionPointer(a), Ty::FunctionPointer(c))
                    if a.params.len() == c.params.len() =>
                {
                    pending.extend(
                        a.params
                            .into_iter()
                            .zip(c.params)
                            .map(|(a, c)| (a, c, false)),
                    );
                    pending.push((a.result, c.result, false));
                }
                (Ty::Array(actual, al), Ty::Array(expected, bl)) if al == bl => {
                    pending.push((*actual, *expected, false));
                }
                (Ty::List(actual), Ty::List(expected))
                | (Ty::Slice(actual), Ty::Slice(expected)) => {
                    pending.push((*actual, *expected, false));
                }
                (
                    Ty::Reference {
                        access: a,
                        referent: actual,
                        ..
                    },
                    Ty::Reference {
                        access: b,
                        referent: expected,
                        ..
                    },
                ) if a == b => pending.push((*actual, *expected, false)),
                (Ty::Tuple(a), Ty::Tuple(b)) if a.len() == b.len() => {
                    pending.extend(a.into_iter().zip(b).map(|(a, b)| (a, b, false)));
                }
                (Ty::Result(a, b), Ty::Result(c, d)) => {
                    pending.extend([(*a, *c, false), (*b, *d, false)]);
                }
                (Ty::Record(a, x), Ty::Record(b, y)) | (Ty::Enum(a, x), Ty::Enum(b, y))
                    if a == b =>
                {
                    for (actual, expected) in x.into_iter().zip(y) {
                        if let (
                            crate::ir::parameters::Argument::Type(actual),
                            crate::ir::parameters::Argument::Type(expected),
                        ) = (actual, expected)
                        {
                            pending.push((actual, expected, false));
                        }
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }

    pub(super) fn solve_hints(&mut self) -> Result<bool> {
        let revision = (self.components.revision, self.numbers.revision);
        let constraints = std::mem::take(&mut self.constraints);
        for constraint in &constraints {
            if !matches!(constraint.context, Context::Match) {
                continue;
            }
            let actual = self.resolved(&constraint.actual);
            let expected = self.resolved(&constraint.expected);
            if let Ty::TypeVariable(variable) = actual
                && !self.components.provisional_result(variable)
            {
                self.constrain_shape(&actual, &expected, constraint.span)?;
                continue;
            }
            self.infer_producer_arguments(actual, &expected, constraint.span, true)?;
        }
        if revision != (self.components.revision, self.numbers.revision) {
            return Ok(true);
        }
        for constraint in constraints {
            match constraint.context {
                Context::Hint => self.infer_producer_arguments(
                    self.resolved(&constraint.actual),
                    &self.resolved(&constraint.expected),
                    constraint.span,
                    false,
                )?,
                Context::Match => {}
                _ => unreachable!("only deferred shape hints remain"),
            }
        }
        Ok(revision != (self.components.revision, self.numbers.revision))
    }

    // Concrete aggregate/annotation equations get the complete lexical walk
    // before an unresolved value is selected from a contextual scalar demand.
    // This also keeps call adjustment from prematurely choosing descriptor
    // shells or fixing an empty collection to its first prepared argument.
    pub(super) fn solve_contexts(&mut self) -> Result<bool> {
        let revision = (self.components.revision, self.numbers.revision);
        let mut hints = Vec::new();
        for constraint in std::mem::take(&mut self.constraints) {
            if matches!(constraint.context, Context::Hint) {
                hints.push(constraint);
                continue;
            }
            let actual = self.resolved(&constraint.actual);
            let expected = self.resolved(&constraint.expected);
            if matches!(constraint.context, Context::Join)
                && (self.inhabited(&actual) == Some(false)
                    || self.inhabited(&expected) == Some(false))
            {
                continue;
            }
            // An unresolved pattern local has no acquisition kind yet. Wait for
            // its source shape instead of choosing an owned or borrowed leaf
            // from a use in the following body.
            if matches!(actual, Ty::TypeVariable(TypeVariable::Pattern(..)))
                || matches!(expected, Ty::TypeVariable(TypeVariable::Pattern(..)))
            {
                continue;
            }
            // Structural context constrains the inspected shape, not reference
            // shells of a provisional control-flow result. Component holes can
            // select a nominal type; computed results must await their producer.
            if matches!(constraint.context, Context::Match) && matches!(actual, Ty::TypeVariable(_))
            {
                hints.push(constraint);
                continue;
            }
            if matches!(constraint.context, Context::Value)
                && let Ty::TypeVariable(variable) = actual
                && self.components.provisional_result(variable)
            {
                // Context can guide possible types, not prove that a pending
                // operand finishes. Only its producer can resolve that result.
                hints.push(Constraint {
                    context: Context::Hint,
                    ..constraint
                });
                continue;
            }
            if matches!(
                (&actual, &expected),
                (Ty::TypeVariable(_), Ty::TypeVariable(_))
            ) {
                if actual != expected {
                    self.constrain_shape(&actual, &expected, constraint.span)?;
                }
            } else if matches!(constraint.context, Context::Match) {
                let mut value = &actual;
                while let Ty::Reference { referent, .. } = value {
                    value = referent;
                }
                self.constrain_shape(value, &expected, constraint.span)?;
            } else if matches!(constraint.context, Context::Receiver)
                && !matches!(actual, Ty::TypeVariable(_))
                && !matches!(expected, Ty::TypeVariable(_))
            {
                let (actual, expected) = receiver_contents(&actual, &expected);
                self.constrain_components(actual, expected, constraint.span, Relation::Forward)?;
            } else {
                self.constrain_components(&actual, &expected, constraint.span, Relation::Forward)?;
            }
        }
        hints.append(&mut self.constraints);
        // A pending producer can have a public numeric result context and an
        // independent numeric match head. Agree on that head's width without
        // binding the producer itself: it may still never return.
        let numeric_contexts: BTreeMap<_, Vec<_>> =
            hints.iter().fold(BTreeMap::new(), |mut contexts, hint| {
                if matches!(hint.context, Context::Hint)
                    && let Ty::TypeVariable(variable) = self.resolved(&hint.actual)
                    && self.components.provisional_result(variable)
                    && matches!(
                        self.resolved(&hint.expected),
                        Ty::Integer(_) | Ty::Float(_) | Ty::NumericVariable(_)
                    )
                {
                    contexts
                        .entry(variable)
                        .or_default()
                        .push((hint.expected.clone(), hint.span));
                }
                contexts
            });
        for hint in &hints {
            if matches!(hint.context, Context::Match)
                && let Ty::TypeVariable(variable) = self.resolved(&hint.actual)
                && matches!(self.resolved(&hint.expected), Ty::NumericVariable(_))
                && let Some(contexts) = numeric_contexts.get(&variable)
            {
                for (expected, span) in contexts {
                    self.constrain_shape(&hint.expected, expected, *span)?;
                }
            }
        }
        self.constraints = hints;
        Ok(revision != (self.components.revision, self.numbers.revision))
    }
}

fn receiver_contents<'a>(mut actual: &'a Ty, expected: &'a Ty) -> (&'a Ty, &'a Ty) {
    while actual.reference_depth() > expected.reference_depth() {
        let Ty::Reference { referent, .. } = actual else {
            unreachable!("reference depth");
        };
        actual = referent;
    }
    if let Ty::Reference { referent, .. } = expected {
        if matches!(actual, Ty::Reference { .. })
            && actual.reference_depth() == expected.reference_depth()
        {
            let Ty::Reference {
                referent: inner, ..
            } = actual
            else {
                unreachable!("reference receiver shell");
            };
            actual = inner;
        }
        (actual, referent)
    } else {
        (actual, expected)
    }
}
