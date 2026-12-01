use std::collections::{BTreeMap, BTreeSet};

use super::layout::Tokens;
use crate::{ast::*, source::Span};

#[derive(Default)]
pub(super) struct Plan {
    pub before: BTreeSet<usize>,
    pub after: BTreeSet<usize>,
    pub prefix: BTreeSet<usize>,
    pub keyword: BTreeSet<usize>,
    pub open: BTreeMap<usize, usize>,
    pub close: BTreeMap<usize, usize>,
}

impl Plan {
    pub fn new(module: &Module, tokens: &Tokens) -> Self {
        let mut plan = Self::default();
        for import in &module.imports {
            if import.alias.as_deref() != Some(ITERATION_MODULE) {
                plan.before.insert(import.statement_start);
            }
        }
        for declaration in &module.declarations {
            plan.declaration(declaration, tokens);
        }
        plan
    }

    fn declaration(&mut self, declaration: &Decl, tokens: &Tokens) {
        match declaration {
            Decl::Alias { ty, span, .. } => {
                self.before.insert(span.start);
                self.ty(ty, tokens);
            }
            Decl::Record { fields, span, .. } => {
                self.data(*span, tokens);
                for field in fields {
                    self.before.insert(field.span.start);
                    self.ty(&field.ty, tokens);
                }
            }
            Decl::Enum { variants, span, .. } => {
                self.data(*span, tokens);
                for variant in variants {
                    self.before.insert(variant.span.start);
                    match &variant.payload {
                        crate::ast::VariantPayload::Unit => {}
                        crate::ast::VariantPayload::Positional(payload) => self.ty(payload, tokens),
                        crate::ast::VariantPayload::Named(fields) => {
                            for field in fields {
                                self.ty(&field.ty, tokens);
                            }
                        }
                    }
                }
            }
            Decl::Function(function) => self.function(function, tokens),
            Decl::Trait {
                associated,
                methods,
                span,
                ..
            } => {
                self.data(*span, tokens);
                self.associated_types(associated, tokens);
                for method in methods {
                    self.function_header(method, tokens);
                }
            }
            Decl::Implementation {
                kind,
                ty,
                functions,
                span,
                ..
            } => {
                self.data(*span, tokens);
                self.ty(ty, tokens);
                if let crate::ast::ImplementationKind::Trait {
                    contract,
                    associated,
                } = kind
                {
                    self.ty(contract, tokens);
                    self.associated_types(associated, tokens);
                }
                for function in functions {
                    self.function(function, tokens);
                }
            }
        }
    }

    fn associated_types(&mut self, types: &[crate::ast::AssociatedType], tokens: &Tokens) {
        for ty in types {
            self.before.insert(ty.span.start);
            if let Some(value) = &ty.value {
                self.ty(value, tokens);
            }
            if let Some(bound) = &ty.bound {
                for (_, value, _) in &bound.equalities {
                    self.ty(value, tokens);
                }
            }
        }
    }

    fn data(&mut self, span: Span, tokens: &Tokens) {
        self.before.insert(span.start);
        let open = tokens.first_brace(span);
        self.after.insert(open.end);
        self.before.insert(tokens.closing_brace(open).start);
    }

    fn function(&mut self, function: &Function, tokens: &Tokens) {
        self.function_header(&function.header, tokens);
        self.block(&function.body, tokens);
    }

    fn function_header(&mut self, function: &crate::ast::FunctionHeader, tokens: &Tokens) {
        self.before.insert(function.span.start);
        self.callable_header(function, tokens);
    }

    fn callable_header(&mut self, function: &crate::ast::FunctionHeader, tokens: &Tokens) {
        for param in &function.params {
            if let Some(ty) = &param.ty {
                self.ty(ty, tokens);
            }
            if let Some(default) = &param.default {
                self.expr(default, tokens);
            }
        }
        if let Some(result) = &function.result {
            self.ty(result, tokens);
        }
    }

    fn ty(&mut self, ty: &TypeExpr, tokens: &Tokens) {
        match &ty.kind {
            TypeExprKind::FunctionPointer {
                invocation,
                params,
                result,
            } => {
                for bound in invocation.iter().flat_map(|invocation| &invocation.bounds) {
                    self.arguments(std::slice::from_ref(&bound.subject), tokens);
                    self.arguments(std::slice::from_ref(&bound.requirement), tokens);
                }
                for param in params {
                    self.ty(param, tokens);
                }
                self.ty(result, tokens);
            }
            TypeExprKind::Tuple(items) => {
                for item in items {
                    self.ty(item, tokens);
                }
            }
            TypeExprKind::Named { args, .. } => {
                self.arguments(args.as_deref().unwrap_or(&[]), tokens)
            }
            TypeExprKind::Reference { referent, .. } => self.ty(referent, tokens),
            TypeExprKind::Projection {
                subject, contract, ..
            } => {
                self.ty(subject, tokens);
                self.ty(contract, tokens);
            }
        }
    }

    fn arguments(&mut self, arguments: &[TypeArg], tokens: &Tokens) {
        for argument in arguments {
            if let TypeArg::Type(ty) = argument {
                self.ty(ty, tokens);
            }
        }
    }

    fn block(&mut self, block: &Block, tokens: &Tokens) {
        if !tokens.braced(block.span) {
            // Implicit scopes (else-if, expression arms and while-let iterations) have only a tail.
            self.expr(block.tail.as_ref().expect("implicit block tail"), tokens);
            return;
        }
        self.after.insert(block.span.start + 1);
        self.before.insert(block.span.end - 1);
        for statement in &block.statements {
            self.before.insert(statement.span.start);
            match &statement.kind {
                StmtKind::Let {
                    annotation, value, ..
                } => {
                    if let Some(ty) = annotation {
                        self.ty(ty, tokens);
                    }
                    self.expr(value, tokens);
                }
                StmtKind::Destructure {
                    pattern,
                    annotation,
                    value,
                    otherwise,
                    ..
                } => {
                    self.pattern(pattern, tokens);
                    if let Some(annotation) = annotation {
                        self.ty(annotation, tokens);
                    }
                    self.expr(value, tokens);
                    if let Some(otherwise) = otherwise {
                        self.block(otherwise, tokens);
                    }
                }
                StmtKind::Assign { target, value, .. } => {
                    self.expr(target, tokens);
                    self.expr(value, tokens);
                }
                StmtKind::Return(value) | StmtKind::Expr(value) => self.expr(value, tokens),
                StmtKind::Break { value, .. } => {
                    if let Some(value) = value {
                        self.expr(value, tokens);
                    }
                }
                StmtKind::Continue { .. } => {}
                StmtKind::While {
                    condition, body, ..
                } => {
                    self.expr(condition, tokens);
                    self.block(body, tokens);
                }
            }
        }
        if let Some(tail) = &block.tail {
            self.before.insert(tail.span.start);
            self.expr(tail, tokens);
        }
    }

    fn integer_pattern(&mut self, integer: &crate::ast::IntegerPattern) {
        for bound in std::iter::once(&integer.low).chain(&integer.high) {
            if bound.negative {
                self.prefix.insert(bound.span.start);
            }
        }
    }

    fn match_pattern(&mut self, pattern: &crate::ast::Pattern, tokens: &Tokens) {
        match &pattern.kind {
            PatternKind::Alternatives(alternatives) => {
                for pattern in alternatives {
                    self.match_pattern(pattern, tokens);
                }
            }
            PatternKind::Constructor { path, payload } => {
                match path {
                    ConstructorPath::Qualified(path) => self.expr(path, tokens),
                    ConstructorPath::Contextual(_) => {
                        self.prefix.insert(tokens.first_dot(pattern.span));
                    }
                }
                if let Some(pattern) = payload {
                    self.pattern(pattern, tokens);
                }
            }
            PatternKind::Tuple(items) => {
                for item in items {
                    self.pattern(item, tokens);
                }
            }
            PatternKind::Record(record) => self.record_pattern(record, tokens),
            PatternKind::Integer(integer) => self.integer_pattern(integer),
            _ => {}
        }
    }

    fn pattern(&mut self, pattern: &crate::ast::BindingPattern, tokens: &Tokens) {
        if let crate::ast::BindingPatternKind::Tuple(alternatives)
        | crate::ast::BindingPatternKind::Alternatives(alternatives) = &pattern.kind
        {
            for pattern in alternatives {
                self.pattern(pattern, tokens);
            }
        }
        if let crate::ast::BindingPatternKind::Integer(integer) = &pattern.kind {
            self.integer_pattern(integer);
        }
        if let crate::ast::BindingPatternKind::Record(record) = &pattern.kind {
            self.record_pattern(record, tokens);
        }
        if let crate::ast::BindingPatternKind::Constructor { path, payload } = &pattern.kind {
            match path {
                ConstructorPath::Qualified(path) => self.expr(path, tokens),
                ConstructorPath::Contextual(_) => {
                    self.prefix.insert(tokens.first_dot(pattern.span));
                }
            }
            if let Some(payload) = payload {
                self.pattern(payload, tokens);
            }
        }
    }

    fn record_pattern(&mut self, record: &crate::ast::RecordPattern, tokens: &Tokens) {
        self.expr(&record.path, tokens);
        for field in &record.fields {
            if let crate::ast::RecordPatternField::Field { pattern, .. } = field {
                self.pattern(pattern, tokens);
            }
        }
    }

    fn prefixes(&mut self, start: usize, end: usize, tokens: &Tokens) {
        self.prefix.extend(tokens.prefixes(start, end));
    }

    fn group(&mut self, expression: &Expr, tokens: &Tokens) {
        if !tokens.parenthesized(expression.span) {
            *self.open.entry(expression.span.start).or_default() += 1;
            *self.close.entry(expression.span.end).or_default() += 1;
        }
    }

    fn expr(&mut self, expression: &Expr, tokens: &Tokens) {
        match &expression.kind {
            ExprKind::Tuple(items) | ExprKind::Array(items) => {
                for item in items {
                    self.expr(item, tokens);
                }
            }
            ExprKind::RepeatArray { value, length } => {
                self.expr(value, tokens);
                self.prefixes(length.span.start, length.span.end, tokens);
            }
            ExprKind::Number(_) => {
                self.prefixes(expression.span.start, expression.span.end, tokens)
            }
            ExprKind::Bool(_)
            | ExprKind::Bytes(_)
            | ExprKind::Text(_)
            | ExprKind::Unit
            | ExprKind::Name(_) => {}
            ExprKind::ContextualCase(_) => {
                self.prefix.insert(tokens.first_dot(expression.span));
            }
            ExprKind::Borrow { place, .. } => {
                self.prefixes(expression.span.start, place.span.start, tokens);
                self.expr(place, tokens);
            }
            ExprKind::Deref(value) | ExprKind::Unary(_, value) | ExprKind::Move(value) => {
                self.prefixes(expression.span.start, value.span.start, tokens);
                self.expr(value, tokens);
            }
            ExprKind::Field(value, _) | ExprKind::Try(value) => self.expr(value, tokens),
            ExprKind::Bracket { base, arguments } => {
                self.expr(base, tokens);
                for arg in &arguments.terms {
                    if let crate::ast::BracketArg::Term(term) = arg {
                        self.expr(term, tokens);
                    }
                }
            }
            ExprKind::Closure(closure) => {
                for capture in &closure.captures {
                    self.expr(&capture.initializer, tokens);
                }
                self.callable_header(&closure.function.header, tokens);
                self.block(&closure.function.body, tokens);
            }
            ExprKind::TypeForm(ty) => self.ty(ty, tokens),
            ExprKind::Binary(op, left, right) => {
                for child in [left.as_ref(), right.as_ref()] {
                    if let ExprKind::Binary(child_op, ..) = child.kind
                        && ((op.is_comparison() && bitwise(child_op))
                            || (bitwise(*op) && child_op.is_comparison()))
                    {
                        self.group(child, tokens);
                    }
                    self.expr(child, tokens);
                }
            }
            ExprKind::Pipe { input, stage, .. } => {
                self.expr(input, tokens);
                self.expr(stage, tokens);
            }
            ExprKind::Call { callee, args, .. } => {
                self.expr(callee, tokens);
                for argument in args {
                    self.expr(argument, tokens);
                }
            }
            ExprKind::Record { path, fields } => {
                self.expr(path, tokens);
                for (_, value) in fields {
                    self.expr(value, tokens);
                }
            }
            ExprKind::If {
                condition,
                then_block,
                else_block,
            } => {
                self.expr(condition, tokens);
                self.block(then_block, tokens);
                if let Some(block) = else_block {
                    self.block(block, tokens);
                }
            }
            ExprKind::Match { value, arms, style } => {
                self.expr(value, tokens);
                if let MatchStyle::IfLet { has_else } = style {
                    self.match_pattern(&arms[0].pattern, tokens);
                    self.block(&arms[0].body, tokens);
                    if *has_else {
                        self.block(&arms[1].body, tokens);
                    }
                    return;
                }
                if *style == MatchStyle::WhileLet {
                    self.match_pattern(&arms[0].pattern, tokens);
                    self.block(&arms[0].body, tokens);
                    return;
                }
                if *style == MatchStyle::Catch {
                    let PatternKind::Constructor {
                        payload: Some(pattern),
                        ..
                    } = &arms[1].pattern.kind
                    else {
                        unreachable!("catch error pattern")
                    };
                    self.pattern(pattern, tokens);
                    self.block(&arms[1].body, tokens);
                    return;
                }
                let open = tokens.first_brace(Span {
                    start: value.span.end,
                    ..expression.span
                });
                self.after.insert(open.end);
                self.before.insert(tokens.closing_brace(open).start);
                for arm in arms {
                    self.before.insert(arm.pattern.span.start);
                    self.match_pattern(&arm.pattern, tokens);
                    if let Some(guard) = &arm.guard {
                        self.expr(guard, tokens);
                    }
                    self.block(&arm.body, tokens);
                }
            }
            ExprKind::For(scope) => {
                let (pattern, connector, iterable, body) = crate::parser::iteration::source(scope);
                self.keyword.insert(connector);
                self.pattern(pattern, tokens);
                self.expr(iterable, tokens);
                self.block(body, tokens);
            }
            ExprKind::Loop { body, .. } | ExprKind::Block(body) => self.block(body, tokens),
        }
    }
}

fn bitwise(op: Binary) -> bool {
    matches!(
        op,
        Binary::BitAnd | Binary::BitOr | Binary::BitXor | Binary::Shl | Binary::Shr
    )
}
