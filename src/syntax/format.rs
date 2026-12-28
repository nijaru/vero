//! Layout over the original token stream. The AST identifies constructs that
//! can be laid out vertically; token gaps retain significant newlines and
//! comment attachment. In particular, semicolons are never synthesized or removed.

use super::ast::*;
use super::lexer::{self, Fragment, Kind, Literal, Token};
use crate::diag::{FileId, Result, Span};
use std::collections::HashMap;

pub fn format(text: &str, file: FileId) -> Result<String> {
    let mut interpolations = HashMap::new();
    let tokens = lexer::lex_with_interpolations(text, file, &mut interpolations)?;
    let ast = super::parser::parse_tokens(&tokens)?;
    let mut layout = Layout::default();
    layout.index(&tokens, text);
    layout.declarations(&ast.declarations, true);
    let mut printer = Printer {
        text,
        interpolations,
        layout,
        output: String::new(),
        indent: 0,
    };
    printer.stream(&tokens, 0, false);
    printer.line(1);
    Ok(printer.output)
}

#[derive(Clone, Copy, Default)]
struct Hint {
    lines: usize,
    join: bool,
    tight_before: bool,
    tight_after: bool,
    separate_before: bool,
    separate_after: bool,
    group: Option<Group>,
}

#[derive(Clone, Copy)]
enum Group {
    Items,
    Statements,
    WrappedList,
}

struct Node<'a> {
    token: &'a Token,
    next: Option<u32>,
    previous: Option<u32>,
    pair: Option<u32>,
}

#[derive(Default)]
struct Layout<'a> {
    tokens: HashMap<u32, Node<'a>>,
    ends: HashMap<u32, u32>,
    hints: HashMap<u32, Hint>,
}

fn word(token: &Token) -> &str {
    match &token.kind {
        Kind::Keyword(s) | Kind::Symbol(s) => s,
        Kind::Ident(s) => s,
        _ => "",
    }
}

fn open(s: &str) -> bool {
    matches!(s, "(" | "[" | "{")
}

fn close(s: &str) -> bool {
    matches!(s, ")" | "]" | "}")
}

impl<'a> Layout<'a> {
    fn index(&mut self, tokens: &'a [Token], text: &str) {
        let mut stack = Vec::new();
        let mut previous = None;
        for token in tokens.iter().filter(|t| t.kind != Kind::Eof) {
            if token.kind == Kind::Newline {
                // A delimited expression's span can include consumed trivia.
                if let Some(previous) = previous {
                    self.ends.insert(token.span.end, previous);
                }
                continue;
            }
            let start = token.span.start;
            let s = word(token);
            let pair = if open(s) {
                stack.push(start);
                None
            } else if close(s) {
                let opener = stack.pop().expect("parsed delimiters are paired");
                self.tokens.get_mut(&opener).unwrap().pair = Some(start);
                Some(opener)
            } else {
                None
            };
            if let Some(previous) = previous {
                self.tokens.get_mut(&previous).unwrap().next = Some(start);
            }
            self.tokens.insert(
                start,
                Node {
                    token,
                    next: None,
                    previous,
                    pair,
                },
            );
            self.ends.insert(token.span.end, start);
            previous = Some(start);
            if matches!(s, ")" | "]") {
                self.wrap_list(text, pair.unwrap(), start);
            }
            if let Kind::Interpolated(fragments) = &token.kind {
                for fragment in fragments {
                    if let Fragment::Expression(tokens) = fragment {
                        self.index(tokens, text);
                    }
                }
            }
        }
    }

    // Only inspect gaps at this delimiter depth: an argument containing a
    // block must not make its enclosing list become multiline on the next pass.
    fn wrap_list(&mut self, text: &str, open: u32, close: u32) {
        let first = self.tokens[&open].next.unwrap();
        if first == close {
            self.hint(close).join = true;
            return;
        }
        let mut wrapped = false;
        let mut previous = open;
        let mut starts = vec![first, close];
        loop {
            let node = &self.tokens[&previous];
            let next = node.next.unwrap();
            wrapped |= text[node.token.span.end as usize..next as usize].contains(['\r', '\n']);
            if self.word(previous) == "," {
                starts.push(next);
            }
            if next == close {
                break;
            }
            previous = self.tokens[&next].pair.unwrap_or(next);
        }
        if wrapped {
            self.hint(open).group = Some(Group::WrappedList);
            for start in starts {
                self.hint(start).lines = 1;
            }
        }
    }

    fn hint(&mut self, start: u32) -> &mut Hint {
        self.hints.entry(start).or_default()
    }

    fn get(&self, start: u32) -> Hint {
        self.hints.get(&start).copied().unwrap_or_default()
    }

    fn word(&self, start: u32) -> &str {
        word(self.tokens[&start].token)
    }

    fn vertical(&mut self, span: Span, group: Group, join: bool) {
        let end = self.ends[&span.end];
        let start = self.tokens[&end].pair.expect("parsed brace group");
        let head = self.hint(start);
        head.group = Some(group);
        head.join |= join;
        if self.tokens[&start].next == Some(end) {
            self.hint(end).join = true;
        } else {
            self.hint(self.tokens[&start].next.unwrap()).lines = 1;
            self.hint(end).lines = 1;
        }
    }

    fn declarations(&mut self, declarations: &[Decl], top: bool) {
        let mut previous_import = false;
        for (index, decl) in declarations.iter().enumerate() {
            let import = matches!(decl.kind, DeclKind::Import(_));
            self.hint(decl.span.start).lines = if index != 0 && top && !(import && previous_import)
            {
                2
            } else {
                1
            };
            previous_import = import;
            let mut start = decl.span.start;
            for _ in &decl.attributes {
                let name = self.tokens[&start].next.unwrap();
                let last = if self.word(name) == "must_use" {
                    name
                } else {
                    let paren = self.tokens[&name].next.unwrap();
                    self.tokens[&paren].pair.unwrap()
                };
                start = self.tokens[&last].next.unwrap();
                self.hint(start).lines = 1;
            }
            match &decl.kind {
                DeclKind::Import(import) => self.import(start, import),
                DeclKind::Const { ty, value, .. } => {
                    self.maybe_type(ty);
                    self.expr(value);
                }
                DeclKind::Struct {
                    generics,
                    fields,
                    regions,
                    ..
                } => {
                    self.generics(generics);
                    self.vertical(decl.span, Group::Items, true);
                    self.fields(fields, true);
                    for region in regions {
                        self.hint(region.span.start).lines = 1;
                    }
                }
                DeclKind::Enum {
                    generics, variants, ..
                } => {
                    self.generics(generics);
                    self.vertical(decl.span, Group::Items, true);
                    for variant in variants {
                        self.hint(variant.span.start).lines = 1;
                        if variant.from.is_some() {
                            let attr = self.tokens[&variant.span.start].next.unwrap();
                            let name = self.tokens[&attr].next.unwrap();
                            self.hint(name).join = true;
                        }
                        match &variant.payload {
                            VariantPayload::Tuple(types) => types.iter().for_each(|ty| self.ty(ty)),
                            VariantPayload::Record(fields) => self.fields(fields, false),
                            VariantPayload::Unit => {}
                        }
                    }
                }
                DeclKind::Trait {
                    generics,
                    bounds,
                    members,
                    ..
                } => {
                    self.generics(generics);
                    bounds.iter().for_each(|ty| self.ty(ty));
                    self.vertical(decl.span, Group::Statements, true);
                    self.declarations(members, false);
                }
                DeclKind::Impl {
                    generics,
                    target,
                    trait_,
                    predicates,
                    members,
                } => {
                    self.generics(generics);
                    self.ty(target);
                    self.maybe_type(trait_);
                    self.predicates(predicates);
                    self.vertical(decl.span, Group::Statements, true);
                    self.declarations(members, false);
                }
                DeclKind::Type {
                    generics,
                    bounds,
                    value,
                    ..
                } => {
                    self.generics(generics);
                    bounds.iter().for_each(|ty| self.ty(ty));
                    self.maybe_type(value);
                }
                DeclKind::Function(f) => {
                    self.generics(&f.generics);
                    if !f.generics.is_empty() {
                        // Skip whole kernel profiles and generic lists, including
                        // any nested parentheses in bounds or defaults.
                        while self.word(start) != "(" {
                            let end = self.tokens[&start].pair.unwrap_or(start);
                            start = self.tokens[&end].next.unwrap();
                        }
                        self.hint(start).tight_before = true;
                    }
                    for p in &f.parameters {
                        // Parameter intents can use regional qualifiers; callable
                        // and expression prefixes use a space before a group.
                        let mut start = p.span.start;
                        for access in &p.accesses {
                            let next = self.tokens[&start].next.unwrap();
                            start = if access.regions.is_empty() {
                                next
                            } else {
                                self.hint(next).tight_before = true;
                                let end = self.tokens[&next].pair.unwrap();
                                self.tokens[&end].next.unwrap()
                            };
                        }
                        self.maybe_type(&p.ty);
                        self.lending(&p.lends);
                        if let Some(value) = &p.default {
                            self.expr(value);
                        }
                    }
                    self.result_type(&f.result);
                    self.lending(&f.lends);
                    self.predicates(&f.predicates);
                    if let Some(requires) = &f.requires {
                        let keyword = self.tokens[&requires.span.start].previous.unwrap();
                        self.hint(keyword).separate_after = true;
                        self.expr(requires);
                    }
                    if let Some(body) = &f.body {
                        self.block(body, true);
                    }
                }
                DeclKind::Test { result, body, .. } => {
                    let title = self.tokens[&decl.span.start].next.unwrap();
                    self.hint(title).join = true;
                    self.result_type(result);
                    self.block(body, true);
                }
            }
        }
    }

    fn import(&mut self, start: u32, import: &Import) {
        if matches!(import.origin, ImportOrigin::Quoted(_)) {
            return;
        }
        let keyword = if self.word(start) == "pub" {
            self.tokens[&start].next.unwrap()
        } else {
            start
        };
        let mut next = self.tokens[&keyword].next.unwrap();
        if matches!(import.origin, ImportOrigin::Relative(_)) {
            self.hint(next).separate_before = true;
            while matches!(self.word(next), "." | ".." | "...") {
                self.hint(next).tight_after = true;
                next = self.tokens[&next].next.unwrap();
            }
            if self.word(next) == "as" {
                self.hint(next).separate_before = true;
            }
        }
        if !import.items.is_empty() {
            for _ in &import.path {
                let dot = self.tokens[&next].next.unwrap();
                next = self.tokens[&dot].next.unwrap();
            }
            if self.word(next) == "{" {
                self.hint(next).tight_after = true;
                let close = self.tokens[&next].pair.unwrap();
                self.hint(close).tight_before = true;
            }
        }
    }

    fn fields(&mut self, fields: &[Field], vertical: bool) {
        for field in fields {
            if vertical {
                let start = if field.public {
                    self.tokens[&field.span.start].previous.unwrap()
                } else {
                    field.span.start
                };
                self.hint(start).lines = 1;
            }
            self.ty(&field.ty);
        }
    }

    fn generics(&mut self, generics: &[Generic]) {
        for generic in generics {
            generic.bounds.iter().for_each(|ty| self.ty(ty));
            if let Some(default) = &generic.default {
                self.type_arg(default);
            }
        }
    }

    fn predicates(&mut self, predicates: &[(Type, Vec<Type>)]) {
        for (ty, bounds) in predicates {
            self.ty(ty);
            bounds.iter().for_each(|ty| self.ty(ty));
        }
    }

    fn type_arg(&mut self, arg: &TypeArgument) {
        match arg {
            TypeArgument::Type(ty) | TypeArgument::PathArg(ty) => self.ty(ty),
            TypeArgument::Constant(expr) => self.expr(expr),
            TypeArgument::Named(_, arg) => self.type_arg(arg),
        }
    }

    fn maybe_type(&mut self, ty: &Option<Type>) {
        if let Some(ty) = ty {
            self.ty(ty);
        }
    }

    fn lending(&mut self, bounds: &[LendingClause]) {
        if let Some(first) = bounds.first()
            && let Some(open) = self.tokens[&first.span.start].previous
        {
            self.hint(open).tight_before = true;
            if let Some(keyword) = self.tokens[&open].previous {
                self.hint(keyword).separate_before = true;
            }
        }
    }

    fn result_type(&mut self, result: &Option<Type>) {
        self.maybe_type(result);
        if let Some(ty) = result
            && let Some(from) = self.tokens[&self.ends[&ty.span.end]].next
            && self.word(from) == "from"
        {
            self.hint(from).separate_after = true;
        }
    }

    fn ty(&mut self, ty: &Type) {
        match &ty.kind {
            TypeKind::Path(segments) => segments
                .iter()
                .flat_map(|s| &s.arguments)
                .for_each(|arg| self.type_arg(arg)),
            TypeKind::Tuple(types) | TypeKind::Bound { bounds: types, .. } => {
                types.iter().for_each(|ty| self.ty(ty))
            }
            TypeKind::Sourced(inner, _) => {
                self.ty(inner);
                if let Some(from) = self.tokens[&self.ends[&inner.span.end]].next {
                    self.hint(from).separate_after = true;
                }
            }
            TypeKind::FieldSourced(inner, fields) => {
                self.ty(inner);
                self.hint(fields.span.start).tight_before = true;
                for field in &fields.fields {
                    self.hint(field.sources.span.start).separate_after = true;
                }
            }
            TypeKind::Pack(ty) | TypeKind::Option(ty) => self.ty(ty),
            TypeKind::Projection {
                receiver, trait_, ..
            }
            | TypeKind::Fallible(receiver, trait_) => {
                self.ty(receiver);
                self.ty(trait_);
            }
            TypeKind::CallableResult(signature, markers) => {
                self.ty(signature);
                markers.iter().for_each(|marker| self.ty(marker));
            }
            TypeKind::Callable {
                parameters,
                result,
                from,
                ..
            } => {
                parameters.iter().for_each(|p| self.maybe_type(&p.ty));
                self.ty(result);
                if let Some(clause) = from {
                    self.hint(clause.span.start).separate_after = true;
                }
            }
            TypeKind::Void | TypeKind::Never => {}
        }
    }

    fn block(&mut self, block: &Block, join: bool) {
        self.vertical(block.span, Group::Statements, join);
        for stmt in &block.statements {
            self.hint(stmt.span.start).lines = 1;
            match &stmt.kind {
                StmtKind::Import(import) => self.import(stmt.span.start, import),
                StmtKind::Binding {
                    pattern,
                    ty,
                    value,
                    otherwise,
                    ..
                } => {
                    self.pattern(pattern);
                    self.maybe_type(ty);
                    self.expr(value);
                    if let Some(body) = otherwise {
                        self.otherwise(body.span.start);
                        self.block(body, true);
                    }
                }
                StmtKind::Assign { place, value, .. } => {
                    self.expr(place);
                    self.expr(value);
                }
                StmtKind::Yield(expr) => {
                    self.hint(stmt.span.start).separate_after = true;
                    self.expr(expr);
                }
                StmtKind::Defer(expr) | StmtKind::Expression(expr) => self.expr(expr),
            }
        }
        if let Some(tail) = &block.tail {
            self.hint(tail.span.start).lines = 1;
            self.expr(tail);
        }
    }

    fn otherwise(&mut self, start: u32) {
        let keyword = self.tokens[&start].previous.unwrap();
        debug_assert_eq!(self.word(keyword), "else");
        self.hint(keyword).join = true;
        self.hint(start).join = true;
    }

    fn range(&mut self, span: Span, start: Option<Span>, end: bool) {
        let op = start.map_or(span.start, |s| {
            self.tokens[&self.ends[&s.end]].next.unwrap()
        });
        let hint = self.hint(op);
        hint.tight_before = start.is_some();
        hint.tight_after = end;
    }

    fn pattern(&mut self, pat: &Pattern) {
        match &pat.kind {
            PatternKind::Negative(_) => self.hint(pat.span.start).tight_after = true,
            PatternKind::Path {
                contextual: true, ..
            } => self.hint(pat.span.start).separate_before = true,
            PatternKind::Range { start, end, .. } => {
                self.range(pat.span, Some(start.span), true);
                self.pattern(start);
                self.pattern(end);
            }
            PatternKind::Tuple(patterns) | PatternKind::Or(patterns) => {
                patterns.iter().for_each(|p| self.pattern(p))
            }
            PatternKind::Constructor(base, args) => {
                self.pattern(base);
                args.iter().for_each(|p| self.pattern(p));
            }
            PatternKind::Record(base, args) => {
                self.pattern(base);
                args.iter().for_each(|(_, p)| self.pattern(p));
            }
            PatternKind::Access(_, pat) => self.pattern(pat),
            _ => {}
        }
    }

    fn args(&mut self, args: &[Argument]) {
        args.iter().for_each(|arg| self.expr(&arg.value));
    }

    fn arm(&mut self, arm: &Arm) {
        self.pattern(&arm.pattern);
        if let Some(guard) = &arm.guard {
            self.expr(guard);
        }
        self.expr(&arm.body);
    }

    fn condition(&mut self, condition: &Condition) {
        match condition {
            Condition::Value(v) => self.expr(v),
            Condition::Let(p, v) => {
                self.pattern(p);
                self.expr(v);
            }
        }
    }

    fn expr(&mut self, expr: &Expr) {
        match &expr.kind {
            ExprKind::Interpolated(parts) => parts.iter().for_each(|part| {
                if let Interpolation::Expression(expr) = part {
                    self.expr(expr);
                }
            }),
            ExprKind::Tuple(values) | ExprKind::Array(values) => {
                values.iter().for_each(|v| self.expr(v))
            }
            ExprKind::Repeat(a, b) | ExprKind::Binary(_, a, b) => {
                self.expr(a);
                self.expr(b);
            }
            ExprKind::Block(body) => self.block(body, false),
            ExprKind::Unsafe(body) => self.block(body, true),
            ExprKind::Record {
                constructor,
                fields,
            } => {
                self.expr(constructor);
                self.args(fields);
            }
            ExprKind::Case(_) => self.hint(expr.span.start).separate_before = true,
            ExprKind::Index(base, args) => {
                self.postfix(base);
                args.iter().for_each(|v| self.expr(v));
            }
            ExprKind::Specialize(base, args) => {
                self.postfix(base);
                args.iter().for_each(|arg| self.type_arg(arg));
            }
            ExprKind::Call(base, args) => {
                self.postfix(base);
                self.args(args);
            }
            ExprKind::Unary("-" | "~", value) | ExprKind::Spread(value) => {
                self.hint(expr.span.start).tight_after = true;
                self.expr(value);
            }
            ExprKind::Group(value) => {
                // Grouping isn't a list. Keep the close on the operand's line
                // so trailing comments remain attached to the expression.
                let close = self.ends[&expr.span.end];
                self.hint(close).lines = 0;
                self.hint(close).join = true;
                self.expr(value);
            }
            ExprKind::Field(value, _)
            | ExprKind::Propagate(value)
            | ExprKind::Unary(_, value)
            | ExprKind::Comptime(value) => self.expr(value),
            ExprKind::Range { start, end, .. } => {
                self.range(expr.span, start.as_ref().map(|e| e.span), end.is_some());
                start.iter().chain(end).for_each(|v| self.expr(v));
            }
            ExprKind::Catch { value, handler } => {
                self.expr(value);
                self.arm(handler);
            }
            ExprKind::With {
                pattern,
                source,
                body,
            } => {
                self.pattern(pattern);
                self.expr(source);
                self.block(body, true);
            }
            ExprKind::If {
                condition,
                body,
                otherwise,
            } => {
                self.condition(condition);
                self.block(body, true);
                if let Some(other) = otherwise {
                    self.otherwise(other.span.start);
                    self.expr(other);
                }
            }
            ExprKind::Match { scrutinee, arms } => {
                self.expr(scrutinee);
                self.vertical(expr.span, Group::Items, true);
                for arm in arms {
                    self.hint(arm.pattern.span.start).lines = 1;
                    self.arm(arm);
                }
            }
            ExprKind::Loop { head, body, .. } => {
                match head.as_ref() {
                    LoopHead::Loop => {}
                    LoopHead::While(cond) => self.condition(cond),
                    LoopHead::For(pat, value) | LoopHead::Pull(pat, _, value) => {
                        self.pattern(pat);
                        self.expr(value);
                    }
                }
                self.block(body, true);
            }
            ExprKind::Transfer { value, .. } => value.iter().for_each(|v| self.expr(v)),
            ExprKind::Closure {
                parameters,
                result,
                body,
                ..
            } => {
                let mut pipe = expr.span.start;
                while !matches!(self.word(pipe), "|" | "||") {
                    pipe = self.tokens[&pipe].next.unwrap();
                }
                if self.word(pipe) == "|" {
                    self.hint(pipe).tight_after = true;
                    loop {
                        pipe = self.tokens[&pipe].next.unwrap();
                        if self.word(pipe) == "|" {
                            break;
                        }
                        pipe = self.tokens[&pipe].pair.unwrap_or(pipe);
                    }
                    self.hint(pipe).tight_before = true;
                }
                parameters.iter().for_each(|p| self.maybe_type(&p.ty));
                self.result_type(result);
                self.expr(body);
            }
            ExprKind::Scope { options, body, .. } => {
                self.args(options);
                self.block(body, true);
            }
            ExprKind::Missing => unreachable!("formatting requires a complete parse"),
            ExprKind::Literal(_) | ExprKind::Name(_) => {}
        }
    }

    fn postfix(&mut self, base: &Expr) {
        let last = self.ends[&base.span.end];
        self.hint(self.tokens[&last].next.unwrap()).tight_before = true;
        self.expr(base);
    }
}

struct Printer<'a> {
    text: &'a str,
    interpolations: HashMap<u32, u32>,
    layout: Layout<'a>,
    output: String,
    indent: usize,
}

struct Frame {
    indent: usize,
    group: Option<Group>,
}

impl Printer<'_> {
    fn line(&mut self, count: usize) {
        let trailing = self
            .output
            .as_bytes()
            .iter()
            .rev()
            .take_while(|&&b| b == b'\n')
            .count();
        for _ in trailing..count {
            self.output.push('\n');
        }
    }

    fn indentation(&mut self, indent: usize) {
        if self.output.is_empty() || self.output.ends_with('\n') {
            self.output.extend(std::iter::repeat_n(' ', indent * 4));
            self.indent = indent;
        }
    }

    fn space(&self, left: &Token, right: &Token) -> bool {
        let a = word(left);
        let b = word(right);
        if matches!(left.kind, Kind::Symbol(_))
            && matches!(right.kind, Kind::Symbol(_))
            && lexer::symbols_need_space(a, b)
        {
            return true;
        }
        // `1 .0` must not become the float `1.0`. A tuple slot already
        // preceded by a dot is lexed as an integer (as in `tuple.0.1`).
        if b == "."
            && matches!(
                left.kind,
                Kind::Literal(Literal::Integer {
                    radix: 10,
                    suffix: None,
                    ..
                })
            )
            && !self.layout.tokens[&left.span.start]
                .previous
                .is_some_and(|start| {
                    self.layout.word(start) == "."
                        && !self.text[self.layout.tokens[&start].token.span.end as usize
                            ..left.span.start as usize]
                            .contains(['\r', '\n'])
                })
            && self.layout.tokens[&right.span.start]
                .next
                .is_some_and(|start| self.text.as_bytes()[start as usize].is_ascii_digit())
        {
            return true;
        }
        let l = self.layout.get(left.span.start);
        let r = self.layout.get(right.span.start);
        if matches!(a, "(" | "[")
            || matches!(b, ")" | "]" | "," | ";" | ":" | "?")
            || (a == "{" && b == "}")
        {
            false
        } else if l.separate_after || r.separate_before {
            true
        } else if l.tight_after || r.tight_before || matches!(a, "." | "@" | "...") || b == "." {
            false
        } else if b == "(" || b == "[" {
            !(matches!(left.kind, Kind::Ident(_))
                || (a == "take" && b == "(")
                || (b == "[" && matches!(a, "kernel" | "impl" | "type")))
        } else {
            true
        }
    }

    fn stream(&mut self, tokens: &[Token], start: usize, interpolation: bool) {
        let base = self.indent;
        let mut frames: Vec<Frame> = Vec::new();
        let mut cursor = start;
        let mut prev: Option<&Token> = None;
        for token in tokens.iter().filter(|t| t.kind != Kind::Newline) {
            let s = word(token);
            let end = token.span.start as usize;
            let eof = token.kind == Kind::Eof;
            let hint = self.layout.get(token.span.start);
            let frame = frames.last();
            let group = frame.and_then(|f| f.group);
            let body_indent = frame.map_or(base + usize::from(interpolation), |f| f.indent + 1);
            let mut lines = hint.lines;
            if let Some(prev) = prev {
                if word(prev) == ";"
                    && s != ";"
                    && !eof
                    && (frames.is_empty() && !interpolation
                        || matches!(group, Some(Group::Statements)))
                {
                    lines = lines.max(1);
                }
                if self.layout.get(prev.span.start).group.is_some() && s != "}" {
                    lines = lines.max(1);
                }
            }
            let indent = if close(s) {
                frame.unwrap().indent
            } else if eof && interpolation {
                base
            } else if (frame.is_none() && !interpolation
                || matches!(group, Some(Group::Items | Group::Statements)))
                && lines == 0
                && !eof
                && !matches!(s, "else" | "{")
            {
                body_indent + 1
            } else {
                body_indent
            };
            let gap = &self.text[cursor..end];
            // These tokens require their continuation. In contrast, a break
            // after a transfer or open-ended range may terminate a statement.
            let required_continuation = prev.is_some_and(|t| {
                matches!(
                    word(t),
                    "@" | ":"
                        | "="
                        | "=>"
                        | "fn"
                        | "pub"
                        | "extern"
                        | "pure"
                        | "portable"
                        | "const"
                        | "struct"
                        | "view"
                        | "enum"
                        | "trait"
                )
            });
            self.gap(
                gap,
                prev,
                token,
                lines,
                indent,
                body_indent,
                (hint.join || required_continuation) && !(s == "{" && self.indent > body_indent),
                interpolation,
            );
            if eof {
                break;
            }
            if open(s) {
                frames.push(Frame {
                    indent: self.indent,
                    group: hint.group,
                });
            } else if close(s) {
                frames.pop();
            }
            self.token(token);
            cursor = token.span.end as usize;
            prev = Some(token);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn gap(
        &mut self,
        gap: &str,
        prev: Option<&Token>,
        token: &Token,
        lines: usize,
        indent: usize,
        body_indent: usize,
        join: bool,
        interpolation: bool,
    ) {
        let normalized;
        let gap = if gap.contains('\r') {
            normalized = gap.replace("\r\n", "\n").replace('\r', "\n");
            &normalized
        } else {
            gap
        };
        let eof = token.kind == Kind::Eof;
        let newlines = gap.bytes().filter(|&b| b == b'\n').count();
        let mut emitted_comment = false;
        if gap.contains('#') {
            let comments = gap.split('\n').enumerate().filter_map(|(i, line)| {
                line.trim_start_matches([' ', '\t'])
                    .strip_prefix('#')
                    .map(|c| (i, c))
            });
            let mut last = 0;
            for (i, comment) in comments {
                if i == 0 && (prev.is_some() || interpolation) {
                    self.output.push(' ');
                } else if !self.output.is_empty()
                    && (interpolation || prev.is_some() || emitted_comment)
                {
                    let before = if lines == 2 && !emitted_comment && prev.is_some() {
                        2
                    } else {
                        (i - last).clamp(1, 2)
                    };
                    self.line(before);
                }
                self.indentation(body_indent);
                self.output.push('#');
                self.output.push_str(comment);
                emitted_comment = true;
                last = i;
            }
            if !eof || interpolation {
                let separation = if lines == 2 && last == 0 && prev.is_some() {
                    2
                } else {
                    1
                };
                self.line((newlines - last).clamp(separation, 2));
            }
        } else {
            let breaks = if prev.is_none() && !interpolation {
                0
            } else if !join && lines == 0 && (!eof || interpolation) {
                newlines.min(2)
            } else {
                lines
            };
            if breaks > 0 {
                self.line(breaks);
            } else if prev
                .zip((!eof).then_some(token))
                .is_some_and(|(left, right)| self.space(left, right))
                || interpolation && prev.is_none() && word(token) == "{"
            {
                // The interpolation opener followed by a block would look
                // like the escaped literal sequence `{{` without this space.
                self.output.push(' ');
            }
        }
        if !eof || interpolation && self.output.ends_with('\n') {
            self.indentation(if prev.is_none() && !emitted_comment && !interpolation {
                body_indent
            } else {
                indent
            });
        }
    }

    fn token(&mut self, token: &Token) {
        let mut start = token.span.start as usize;
        if let Kind::Interpolated(fragments) = &token.kind {
            for fragment in fragments {
                if let Fragment::Expression(tokens) = fragment {
                    let end = tokens.last().unwrap().span.start;
                    let inner = self.interpolations[&end] as usize + 1;
                    self.output.push_str(&self.text[start..inner]);
                    self.stream(tokens, inner, true);
                    start = end as usize;
                }
            }
        }
        self.output
            .push_str(&self.text[start..token.span.end as usize]);
    }
}
