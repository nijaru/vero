//! Lexical type equations precede operational acquisition and loan checking.
use super::Elaborator;
use crate::{
    ast::MatchMode,
    ir::{Ty, TypeVariable},
    source::{Diagnostic, Result, Span},
};

enum Context {
    Value,
    Argument,
    WholeArgument,
    Join,
    Match(MatchMode),
}

pub(super) struct Constraint {
    actual: Ty,
    expected: Ty,
    span: Span,
    context: Context,
}

impl Elaborator<'_> {
    pub(super) fn resolved(&self, ty: &Ty) -> Ty {
        self.numbers.ty(&self.components.ty(ty))
    }

    pub(super) fn deferred(&mut self, span: Span) -> Ty {
        self.pending = true;
        self.components.variable(TypeVariable::Expression(span))
    }

    pub(super) fn copyable(&self, ty: &Ty) -> Option<bool> {
        match self.resolved(ty) {
            Ty::TypeVariable(_) => None,
            Ty::Result(ok, error) => match (self.copyable(&ok), self.copyable(&error)) {
                (Some(false), _) | (_, Some(false)) => Some(false),
                (Some(true), Some(true)) => Some(true),
                _ => None,
            },
            ty if ty.has_variables() => None,
            ty => Some(self.values.program.copyable(&ty)),
        }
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

    pub(super) fn value_argument_type(
        &mut self,
        actual: &Ty,
        expected: &Ty,
        span: Span,
    ) -> Result<Ty> {
        let actual = self.resolved(actual);
        let expected = self.resolved(expected);
        if self.inhabited(&actual) == Some(false) {
            return Ok(actual);
        }
        if matches!(actual, Ty::TypeVariable(_)) {
            self.defer_constraint(actual, expected.clone(), span, Context::WholeArgument);
            return Ok(expected);
        }
        // An inferred whole type includes descriptor shells. Only a written
        // reference contract may manufacture a descriptor during adjustment.
        let mut contents = &actual;
        if !matches!(expected, Ty::TypeVariable(_)) {
            while contents.reference_depth() > expected.reference_depth() {
                let Ty::Reference { referent, .. } = contents else {
                    break;
                };
                contents = referent;
            }
        }
        self.constrain_shape(contents, &expected, span)?;
        Ok(expected)
    }

    pub(super) fn argument_type(&mut self, actual: &Ty, expected: &Ty, span: Span) -> Result<Ty> {
        let actual = self.resolved(actual);
        if self.inhabited(&actual) == Some(false) {
            return Ok(actual);
        }
        let expected = self.resolved(expected);
        if matches!(actual, Ty::TypeVariable(_)) || matches!(expected, Ty::TypeVariable(_)) {
            self.defer_constraint(actual, expected.clone(), span, Context::Argument);
            return Ok(expected);
        }
        let (actual, expected_contents) = argument_contents(&actual, &expected);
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

    pub(super) fn defer_match(&mut self, actual: Ty, expected: Ty, mode: MatchMode, span: Span) {
        self.defer_constraint(actual, expected, span, Context::Match(mode));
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
            } else if let Context::Match(mode) = constraint.context {
                let mut value = &actual;
                if mode == MatchMode::Read {
                    while let Ty::Reference { referent, .. } = value {
                        value = referent;
                    }
                }
                self.constrain_shape(value, &expected, constraint.span)?;
            } else if matches!(constraint.context, Context::WholeArgument) {
                if self.inhabited(&actual) != Some(false) {
                    let mut contents = &actual;
                    if !matches!(expected, Ty::TypeVariable(_)) {
                        while let Ty::Reference { referent, .. } = contents {
                            if contents.reference_depth() <= expected.reference_depth() {
                                break;
                            }
                            contents = referent;
                        }
                    }
                    self.constrain_shape(contents, &expected, constraint.span)?;
                }
            } else if matches!(constraint.context, Context::Argument)
                && !matches!(actual, Ty::TypeVariable(_))
                && !matches!(expected, Ty::TypeVariable(_))
            {
                let (actual, expected) = argument_contents(&actual, &expected);
                self.constrain_shape(actual, expected, constraint.span)?;
            } else {
                self.constrain_shape(&actual, &expected, constraint.span)?;
            }
        }
        Ok(revision != (self.components.revision, self.numbers.revision))
    }
}

fn argument_contents<'a>(mut actual: &'a Ty, expected: &'a Ty) -> (&'a Ty, &'a Ty) {
    let mut tail = expected;
    while let Ty::Reference { referent, .. } = tail {
        tail = referent;
    }
    // Match the written descriptor shell before inferring its referent. An
    // unresolved T can itself be a reference: stripping "excess" shells here
    // would silently choose I64 instead of &mut I64 for reference(&parent).
    let infer_referent = matches!(tail, Ty::TypeVariable(_));
    if !infer_referent {
        while actual.reference_depth() > expected.reference_depth() {
            let Ty::Reference { referent, .. } = actual else {
                unreachable!("reference depth");
            };
            actual = referent;
        }
    }
    if let Ty::Reference { referent, .. } = expected {
        if matches!(actual, Ty::Reference { .. })
            && (infer_referent || actual.reference_depth() == expected.reference_depth())
        {
            let Ty::Reference {
                referent: inner, ..
            } = actual
            else {
                unreachable!("reference argument shell");
            };
            actual = inner;
        }
        (actual, referent)
    } else {
        (actual, expected)
    }
}
