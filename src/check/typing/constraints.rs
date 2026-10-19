//! Lexical type equations precede operational acquisition and loan checking.
use super::Elaborator;
use crate::{
    ir::{Ty, TypeVariable},
    source::{Diagnostic, Result, Span},
};
use std::collections::{BTreeMap, BTreeSet};

enum Context {
    Value,
    Receiver,
    Join,
    Match,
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
        Ty::Reference { referent, .. } | Ty::List(referent) => numeric_sites(referent, sites),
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
        self.numbers.ty(&self.components.ty(ty))
    }

    pub(super) fn deferred(&mut self, span: Span) -> Ty {
        self.pending = true;
        self.components.variable(TypeVariable::Expression(span))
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
            return Ok(());
        }
        if actual == expected {
            return Ok(());
        }
        if matches!(actual, Ty::TypeVariable(_)) || matches!(expected, Ty::TypeVariable(_)) {
            self.defer_constraint(actual, expected, span, Context::Value);
            return Ok(());
        }
        self.constrain_shape(&actual, &expected, span)
    }

    pub(super) fn constrain_shape(&mut self, actual: &Ty, expected: &Ty, span: Span) -> Result<()> {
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
            (Ty::List(t), Ty::List(u)) => {
                self.constrain_shape(t, u, span)?;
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
                Ok(self.deferred(span))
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

    pub(super) fn defer_match(&mut self, actual: Ty, expected: Ty, span: Span) {
        self.defer_constraint(actual, expected, span, Context::Match);
    }

    pub(super) fn inhabited(&self, ty: &Ty) -> Option<bool> {
        match self.resolved(ty) {
            Ty::TypeVariable(_) => None,
            Ty::Reference { referent, .. } => self.inhabited(&referent),
            Ty::Result(ok, error) => match (self.inhabited(&ok), self.inhabited(&error)) {
                (Some(true), _) | (_, Some(true)) => Some(true),
                (Some(false), Some(false)) => Some(false),
                _ => None,
            },
            ty if ty.has_variables() => None,
            ty => Some(self.values.program.inhabited(&ty)),
        }
    }

    // Concrete aggregate/annotation equations get the complete lexical walk
    // before an unresolved value is selected from a contextual scalar demand.
    // This also keeps call adjustment from prematurely choosing descriptor
    // shells or fixing an empty collection to its first prepared argument.
    pub(super) fn solve_contexts(&mut self) -> Result<bool> {
        let revision = (self.components.revision, self.numbers.revision);
        for constraint in std::mem::take(&mut self.constraints) {
            let actual = self.resolved(&constraint.actual);
            let expected = self.resolved(&constraint.expected);
            if matches!(constraint.context, Context::Join)
                && (self.inhabited(&actual) == Some(false)
                    || self.inhabited(&expected) == Some(false))
            {
                continue;
            }
            if let Ty::TypeVariable(variable @ TypeVariable::Pattern(..)) = actual {
                if !matches!(expected, Ty::TypeVariable(_)) {
                    let payload = self.components.pattern_payload(variable).clone();
                    self.constrain_shape(&payload, &expected, constraint.span)?;
                }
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
                self.constrain_shape(actual, expected, constraint.span)?;
            } else {
                self.constrain_shape(&actual, &expected, constraint.span)?;
            }
        }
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
