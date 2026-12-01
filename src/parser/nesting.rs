//! Bound parser recursion and constructed syntax separately: Pratt suffixes and
//! left-associative operators can build deep trees without recursive parsing.
use crate::{
    ast::*,
    source::{Diagnostic, Result, Span},
};

// This is an implementation budget, not a source-language finiteness rule.
// Keep recursive consumers and error-path destruction bounded on embedding stacks.
pub(super) const LIMIT: usize = 32;

pub(super) fn exceeded(span: Span) -> Diagnostic {
    Diagnostic::new(
        span,
        "T010",
        "source syntax nesting exceeds the compiler implementation budget",
    )
}

#[derive(Clone, Copy)]
pub(super) enum Node<'a> {
    Expr(&'a Expr),
    Type(&'a TypeExpr),
    Block(&'a Block),
    Binding(&'a BindingPattern),
    Pattern(&'a Pattern),
}

impl Node<'_> {
    fn span(self) -> Span {
        match self {
            Self::Expr(node) => node.span,
            Self::Type(node) => node.span,
            Self::Block(node) => node.span,
            Self::Binding(node) => node.span,
            Self::Pattern(node) => node.span,
        }
    }
}

pub(super) fn check<'a>(root: Node<'a>) -> Result<()> {
    // Leaves need no work-list allocation; wider subtrees use an explicit stack.
    let mut pending = Vec::new();
    let mut next = Some((root, 1));
    while let Some((node, depth)) = next {
        if depth > LIMIT {
            return Err(exceeded(node.span()));
        }
        let mut push = |node: Node<'a>| pending.push((node, depth + 1));
        let mut argument = |argument: &'a TypeArg| {
            if let TypeArg::Type(ty) = argument {
                push(Node::Type(ty));
            }
        };
        match node {
            Node::Type(ty) => match &ty.kind {
                TypeExprKind::Tuple(items) => {
                    for item in items {
                        push(Node::Type(item));
                    }
                }
                TypeExprKind::Named { args, .. } => {
                    for arg in args.iter().flatten() {
                        argument(arg);
                    }
                }
                TypeExprKind::Reference { referent, .. } => push(Node::Type(referent)),
                TypeExprKind::Projection {
                    subject, contract, ..
                } => {
                    push(Node::Type(subject));
                    push(Node::Type(contract));
                }
                TypeExprKind::FunctionPointer {
                    invocation,
                    params,
                    result,
                } => {
                    for bound in invocation.iter().flat_map(|invocation| &invocation.bounds) {
                        argument(&bound.subject);
                        argument(&bound.requirement);
                    }
                    for param in params {
                        push(Node::Type(param));
                    }
                    push(Node::Type(result));
                }
            },
            Node::Expr(expr) => match &expr.kind {
                ExprKind::Tuple(items) | ExprKind::Array(items) => {
                    for item in items {
                        push(Node::Expr(item));
                    }
                }
                ExprKind::Number(_)
                | ExprKind::Bool(_)
                | ExprKind::Bytes(_)
                | ExprKind::Text(_)
                | ExprKind::Unit
                | ExprKind::Name(_)
                | ExprKind::ContextualCase(_) => {}
                ExprKind::Move(inner)
                | ExprKind::Deref(inner)
                | ExprKind::Unary(_, inner)
                | ExprKind::Try(inner)
                | ExprKind::Field(inner, _) => push(Node::Expr(inner)),
                ExprKind::Borrow { place, .. } => push(Node::Expr(place)),
                ExprKind::RepeatArray { value, .. } => push(Node::Expr(value)),
                ExprKind::Pipe { input, stage, .. } => {
                    push(Node::Expr(input));
                    push(Node::Expr(stage));
                }
                ExprKind::Binary(_, left, right) => {
                    push(Node::Expr(left));
                    push(Node::Expr(right));
                }
                ExprKind::Bracket { base, arguments } => {
                    for arg in &arguments.terms {
                        if let crate::ast::BracketArg::Term(term) = arg {
                            push(Node::Expr(term));
                        }
                    }
                    push(Node::Expr(base));
                }
                ExprKind::Closure(closure) => {
                    let function = &closure.function;
                    for bound in &function.bounds {
                        argument(&bound.subject);
                        argument(&bound.requirement);
                    }
                    for capture in &closure.captures {
                        push(Node::Expr(&capture.initializer));
                    }
                    for param in &function.params {
                        if let Some(ty) = &param.ty {
                            push(Node::Type(ty));
                        }
                        if let Some(default) = &param.default {
                            push(Node::Expr(default));
                        }
                    }
                    if let Some(result) = &function.result {
                        push(Node::Type(result));
                    }
                    push(Node::Block(&function.body));
                }
                ExprKind::TypeForm(ty) => push(Node::Type(ty)),
                ExprKind::Call { callee, args, .. } => {
                    push(Node::Expr(callee));
                    for arg in args {
                        push(Node::Expr(arg));
                    }
                }
                ExprKind::Record { path, fields } => {
                    push(Node::Expr(path));
                    for (_, value) in fields {
                        push(Node::Expr(value));
                    }
                }
                ExprKind::If {
                    condition,
                    then_block,
                    else_block,
                } => {
                    push(Node::Expr(condition));
                    push(Node::Block(then_block));
                    if let Some(block) = else_block {
                        push(Node::Block(block));
                    }
                }
                ExprKind::Match { value, arms, .. } => {
                    push(Node::Expr(value));
                    for arm in arms {
                        push(Node::Pattern(&arm.pattern));
                        push(Node::Block(&arm.body));
                        if let Some(guard) = &arm.guard {
                            push(Node::Expr(guard));
                        }
                    }
                }
                ExprKind::Loop { body, .. } | ExprKind::For(body) | ExprKind::Block(body) => {
                    push(Node::Block(body))
                }
            },
            Node::Block(block) => {
                if let Some(tail) = &block.tail {
                    push(Node::Expr(tail));
                }
                for statement in &block.statements {
                    match &statement.kind {
                        StmtKind::Let {
                            annotation, value, ..
                        } => {
                            push(Node::Expr(value));
                            if let Some(ty) = annotation {
                                push(Node::Type(ty));
                            }
                        }
                        StmtKind::Destructure {
                            pattern,
                            annotation,
                            value,
                            otherwise,
                            ..
                        } => {
                            push(Node::Binding(pattern));
                            push(Node::Expr(value));
                            if let Some(ty) = annotation {
                                push(Node::Type(ty));
                            }
                            if let Some(block) = otherwise {
                                push(Node::Block(block));
                            }
                        }
                        StmtKind::Assign { target, value, .. } => {
                            push(Node::Expr(target));
                            push(Node::Expr(value));
                        }
                        StmtKind::Return(value) | StmtKind::Expr(value) => push(Node::Expr(value)),
                        StmtKind::Break { value, .. } => {
                            if let Some(value) = value {
                                push(Node::Expr(value));
                            }
                        }
                        StmtKind::Continue { .. } => {}
                        StmtKind::While {
                            condition, body, ..
                        } => {
                            push(Node::Expr(condition));
                            push(Node::Block(body));
                        }
                    }
                }
            }
            Node::Binding(pattern) => match &pattern.kind {
                BindingPatternKind::Name { .. }
                | BindingPatternKind::Bool(_)
                | BindingPatternKind::Integer(_) => {}
                BindingPatternKind::Tuple(patterns)
                | BindingPatternKind::Alternatives(patterns) => {
                    for pattern in patterns {
                        push(Node::Binding(pattern));
                    }
                }
                BindingPatternKind::Record(record) => {
                    push(Node::Expr(&record.path));
                    for field in &record.fields {
                        if let RecordPatternField::Field { pattern, .. } = field {
                            push(Node::Binding(pattern));
                        }
                    }
                }
                BindingPatternKind::Constructor { path, payload } => {
                    if let ConstructorPath::Qualified(path) = path {
                        push(Node::Expr(path));
                    }
                    if let Some(payload) = payload {
                        push(Node::Binding(payload));
                    }
                }
            },
            Node::Pattern(pattern) => match &pattern.kind {
                PatternKind::Wildcard
                | PatternKind::Binding { .. }
                | PatternKind::Bool(_)
                | PatternKind::Integer(_) => {}
                PatternKind::Alternatives(patterns) => {
                    for pattern in patterns {
                        push(Node::Pattern(pattern));
                    }
                }
                PatternKind::Tuple(items) => {
                    for item in items {
                        push(Node::Binding(item));
                    }
                }
                PatternKind::Record(record) => {
                    push(Node::Expr(&record.path));
                    for field in &record.fields {
                        if let RecordPatternField::Field { pattern, .. } = field {
                            push(Node::Binding(pattern));
                        }
                    }
                }
                PatternKind::Constructor { path, payload } => {
                    if let ConstructorPath::Qualified(path) = path {
                        push(Node::Expr(path));
                    }
                    if let Some(payload) = payload {
                        push(Node::Binding(payload));
                    }
                }
            },
        }
        next = pending.pop();
    }
    Ok(())
}
