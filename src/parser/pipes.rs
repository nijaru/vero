//! Locate an explicit whole argument in an eagerly evaluated part of a stage.
use crate::{
    ast::{Binary, BracketArg, Expr, ExprKind},
    source::{Diagnostic, Result, Span},
};

pub(super) fn slot(stage: &Expr, operator: Span) -> Result<Span> {
    let mut chosen = None;
    let mut pending = vec![stage];
    while let Some(value) = pending.pop() {
        match &value.kind {
            ExprKind::Call { callee, args, .. } => {
                pending.push(callee);
                for argument in args {
                    if matches!(&argument.kind, ExprKind::Name(name) if name == "_") {
                        if chosen.replace(argument.span).is_some() {
                            return Err(Diagnostic::new(
                                operator,
                                "parse",
                                "a pipe stage requires exactly one `_` argument slot",
                            ));
                        }
                    } else {
                        pending.push(argument);
                    }
                }
            }
            ExprKind::Binary(operator, left, right) => {
                pending.push(left);
                if !matches!(operator, Binary::And | Binary::Or) {
                    pending.push(right);
                }
            }
            ExprKind::Pipe { input, .. } => pending.push(input),
            ExprKind::If {
                condition: input, ..
            }
            | ExprKind::Match { value: input, .. }
            | ExprKind::Borrow { place: input, .. }
            | ExprKind::Move(input)
            | ExprKind::Deref(input)
            | ExprKind::Unary(_, input)
            | ExprKind::Field(input, _)
            | ExprKind::Try(input) => pending.push(input),
            ExprKind::Tuple(parts) | ExprKind::Array(parts) => pending.extend(parts),
            ExprKind::RepeatArray { value, .. } => pending.push(value),
            ExprKind::Closure(closure) => {
                pending.extend(closure.captures.iter().map(|capture| &capture.initializer))
            }
            ExprKind::Record { fields, .. } => {
                pending.extend(fields.iter().map(|(_, field)| field))
            }
            ExprKind::Bracket { base, arguments } => {
                pending.push(base);
                pending.extend(
                    arguments
                        .terms
                        .iter()
                        .filter_map(|argument| match argument {
                            BracketArg::Term(term) => Some(term),
                            BracketArg::Origin(_) => None,
                        }),
                );
            }
            ExprKind::Number(_)
            | ExprKind::Bool(_)
            | ExprKind::Bytes(_)
            | ExprKind::Text(_)
            | ExprKind::Unit
            | ExprKind::Name(_)
            | ExprKind::ContextualCase(_)
            | ExprKind::TypeForm(_)
            | ExprKind::Loop { .. }
            | ExprKind::For(_)
            | ExprKind::Block(_) => {}
        }
    }
    chosen.ok_or_else(|| {
        Diagnostic::new(
            operator,
            "parse",
            "a pipe stage requires one `_` argument in an eagerly evaluated call",
        )
    })
}
