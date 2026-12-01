pub(crate) mod iteration;
mod nesting;
mod pipes;

use crate::ast::*;
use crate::ir::NumericType;
use crate::lexer::{Kind, Token, lex};
use crate::source::{Diagnostic, Result, Span};

pub fn parse(text: &str, source: usize) -> Result<Module> {
    parse_tokens(lex(text, source)?)
}

pub(crate) fn parse_tokens(tokens: Vec<Token<'_>>) -> Result<Module> {
    Parser {
        tokens: tokens.into_iter(),
        nesting: 0,
        iteration: None,
    }
    .module()
}

fn reject_catch_alternatives(pattern: &BindingPattern) -> Result<()> {
    match &pattern.kind {
        BindingPatternKind::Alternatives(_) => {
            return Err(Diagnostic::new(
                pattern.span,
                "parse",
                "or-patterns are not allowed in catch handlers",
            ));
        }
        BindingPatternKind::Tuple(items) => {
            for item in items {
                reject_catch_alternatives(item)?;
            }
        }
        BindingPatternKind::Record(record) => {
            for field in &record.fields {
                if let RecordPatternField::Field { pattern, .. } = field {
                    reject_catch_alternatives(pattern)?;
                }
            }
        }
        BindingPatternKind::Constructor {
            payload: Some(payload),
            ..
        } => reject_catch_alternatives(payload)?,
        _ => {}
    }
    Ok(())
}

struct Parser<'a> {
    tokens: std::vec::IntoIter<Token<'a>>,
    nesting: usize,
    iteration: Option<Span>,
}

impl<'a> Parser<'a> {
    fn nested<T>(&mut self, parse: impl FnOnce(&mut Self) -> Result<T>) -> Result<T> {
        if self.nesting == nesting::LIMIT {
            return Err(nesting::exceeded(self.peek().span));
        }
        self.nesting += 1;
        let result = parse(self);
        self.nesting -= 1;
        result
    }

    fn peek(&self) -> &Token<'a> {
        // The lexer appends EOF; no successful parsing path consumes it.
        self.tokens.as_slice().first().expect("EOF sentinel")
    }

    fn at(&self, kind: &Kind<'_>) -> bool {
        self.peek().kind == *kind
    }

    fn bump(&mut self) -> Token<'a> {
        self.tokens
            .next()
            .expect("token checked before consumption")
    }

    fn eat(&mut self, kind: &Kind<'_>) -> Option<Span> {
        self.at(kind).then(|| self.bump().span)
    }

    fn attribute_name(&self) -> Option<&'static str> {
        match self.peek().kind {
            Kind::MustUse => Some("@must_use"),
            Kind::Derive => Some("@derive"),
            _ => None,
        }
    }

    fn error(&self, message: impl Into<String>) -> Diagnostic {
        let message = if let Some(name) = self.attribute_name() {
            format!("{name} requires a struct or enum declaration, before pub when present")
        } else {
            message.into()
        };
        Diagnostic::new(self.peek().span, "parse", message)
    }

    fn expect(&mut self, kind: &Kind<'_>, description: &str) -> Result<Span> {
        self.eat(kind)
            .ok_or_else(|| self.error(format!("expected {description}")))
    }

    fn name(&mut self) -> Result<(String, Span)> {
        if !matches!(self.peek().kind, Kind::Ident(_)) {
            return Err(self.error("expected an ASCII identifier"));
        }
        let token = self.bump();
        let Kind::Ident(name) = token.kind else {
            unreachable!()
        };
        Ok((name.into(), token.span))
    }

    fn loop_label_name(&mut self) -> OriginExpr {
        let token = self.bump();
        let Kind::Label(name) = token.kind else {
            unreachable!("checked loop label")
        };
        OriginExpr {
            name: name.into(),
            span: token.span,
        }
    }

    fn at_origin_marker(&self) -> bool {
        self.at(&Kind::Ident("origin"))
            && self.tokens.as_slice()[1..]
                .iter()
                .find(|token| token.kind != Kind::Newline)
                .is_some_and(|token| matches!(token.kind, Kind::Ident(_)))
    }

    fn named_origin(&mut self) -> Result<OriginExpr> {
        let (name, span) = self.name()?;
        Ok(OriginExpr { name, span })
    }

    fn marked_origin(&mut self) -> Result<OriginExpr> {
        let start = self.expect(&Kind::Ident("origin"), "origin name, written origin name")?;
        self.newlines();
        let mut origin = self.named_origin()?;
        origin.span = start.join(origin.span);
        Ok(origin)
    }

    fn retired_origin(&self) -> Diagnostic {
        self.error(
            "apostrophes now mark loop labels; write origin name in a type argument or binder",
        )
    }

    fn application_arguments(&mut self) -> Result<(Vec<TypeArg>, Span)> {
        self.expect(&Kind::LBracket, "'[' before application arguments")?;
        self.newlines();
        if let Some(end) = self.eat(&Kind::RBracket) {
            return Ok((Vec::new(), end));
        }
        let mut arguments = vec![self.type_arg()?];
        self.newlines();
        while self.eat(&Kind::Comma).is_some() {
            self.newlines();
            if self.at(&Kind::RBracket) {
                break;
            }
            arguments.push(self.type_arg()?);
            self.newlines();
        }
        let end = self.expect(&Kind::RBracket, "']' after application arguments")?;
        Ok((arguments, end))
    }

    fn bracket_arguments(&mut self) -> Result<(BracketArgs, Span)> {
        self.expect(&Kind::LBracket, "'['")?;
        self.newlines();
        let mut terms = Vec::new();
        while !self.at(&Kind::RBracket) {
            if matches!(self.peek().kind, Kind::Label(_))
                && !self
                    .tokens
                    .as_slice()
                    .get(1)
                    .is_some_and(|t| t.kind == Kind::Colon)
            {
                return Err(self.retired_origin());
            }
            terms.push(if self.at_origin_marker() {
                BracketArg::Origin(self.marked_origin()?)
            } else {
                BracketArg::Term(self.expr(0, true, true)?)
            });
            self.newlines();
            if self.eat(&Kind::Comma).is_none() {
                break;
            }
            self.newlines();
        }
        let end = self.expect(&Kind::RBracket, "']' after bracket arguments")?;
        Ok((BracketArgs::new(terms), end))
    }

    fn where_bounds(&mut self) -> Result<Vec<GenericBound>> {
        if !self
            .tokens
            .as_slice()
            .iter()
            .find(|token| token.kind != Kind::Newline)
            .is_some_and(|token| token.kind == Kind::Where)
        {
            return Ok(Vec::new());
        }
        self.newlines();
        self.bump(); // where
        let mut bounds = Vec::new();
        loop {
            self.newlines();
            let longer = self.type_arg()?;
            self.newlines();
            self.expect(&Kind::Colon, "':' between outlives bounds")?;
            self.newlines();
            let (requirement, callable_access) = self.requirement(&longer, false)?;
            bounds.push(GenericBound {
                subject: longer,
                requirement,
                callable_access,
            });
            if !self
                .tokens
                .as_slice()
                .iter()
                .find(|token| token.kind != Kind::Newline)
                .is_some_and(|token| token.kind == Kind::Comma)
            {
                break;
            }
            self.newlines();
            self.bump(); // comma
            self.newlines();
            if self.at(&Kind::LBrace) {
                break;
            }
        }
        Ok(bounds)
    }

    fn newlines(&mut self) {
        while self.eat(&Kind::Newline).is_some() {}
    }

    fn at_after_newlines(&self, kind: &Kind<'_>) -> bool {
        self.tokens
            .as_slice()
            .iter()
            .find(|token| token.kind != Kind::Newline)
            .is_some_and(|token| &token.kind == kind)
    }

    fn separators(&mut self) {
        while self.at(&Kind::Newline) || self.at(&Kind::Semi) {
            self.bump();
        }
    }

    fn statement_end(&mut self, closing: &Kind<'_>) -> Result<()> {
        if self.at(closing) {
            return Ok(());
        }
        if !self.at(&Kind::Newline) && !self.at(&Kind::Semi) {
            return Err(self.error("expected a newline or ';' between statements"));
        }
        self.separators();
        Ok(())
    }

    // Braced data lists use commas or newlines; parenthesized lists require commas.
    fn member_end(&mut self) -> Result<()> {
        if self.at(&Kind::RBrace) {
            return Ok(());
        }
        if self.eat(&Kind::Comma).is_none() && !self.at(&Kind::Newline) {
            return Err(self.error("expected ',' or a newline between members"));
        }
        self.newlines();
        Ok(())
    }

    fn member_imports(
        &mut self,
        start: Span,
        module: String,
        public: bool,
        imports: &mut Vec<Import>,
    ) -> Result<()> {
        let group = self.eat(&Kind::LBrace).is_some();
        if group {
            self.newlines();
        }
        loop {
            let (member, span) = self.name()?;
            let (alias, end) = if self.eat(&Kind::Ident("as")).is_some() {
                let (alias, end) = self.name()?;
                (Some(alias), end)
            } else {
                (None, span)
            };
            imports.push(Import {
                path: ImportPath::Member {
                    module: module.clone(),
                    member,
                    public,
                },
                alias,
                span: if group { span } else { start }.join(end),
                statement_start: start.start,
            });
            if !group {
                return Ok(());
            }
            self.newlines();
            let comma = self.eat(&Kind::Comma).is_some();
            self.newlines();
            if self.eat(&Kind::RBrace).is_some() {
                return Ok(());
            }
            if !comma {
                return Err(self.error("expected ',' or '}' after imported member"));
            }
        }
    }

    // The braces delimit a relative module path unambiguously. Ungrouped
    // relative paths need module/member disambiguation and are not lowered here.
    fn relative_member_group(
        &mut self,
        start: Span,
        public: bool,
        imports: &mut Vec<Import>,
    ) -> Result<()> {
        let mut prefix = String::new();
        while self.at(&Kind::Dot) || self.at(&Kind::DotDot) {
            let token = self.bump();
            prefix.push_str(if token.kind == Kind::DotDot {
                ".."
            } else {
                "."
            });
        }
        while !self.at(&Kind::LBrace) {
            let (name, _) = self.name()?;
            prefix.push_str(&name);
            self.expect(
                &Kind::Dot,
                "expected '.{' before the relative import's member list",
            )?;
            if !self.at(&Kind::LBrace) {
                prefix.push('.');
            }
        }
        self.member_imports(start, prefix, public, imports)
    }

    fn standard_import_group(&mut self, start: Span, imports: &mut Vec<Import>) -> Result<()> {
        self.expect(&Kind::LBrace, "expected '{' after std.")?;
        self.newlines();
        loop {
            let (module, span) = self.name()?;
            if self.eat(&Kind::Dot).is_some() {
                let location = Span {
                    start: span.start,
                    ..start
                };
                let first = imports.len();
                self.member_imports(location, format!("std.{module}"), false, imports)?;
                for import in &mut imports[first..] {
                    import.statement_start = start.start;
                }
            } else {
                let (alias, end) = if self.eat(&Kind::Ident("as")).is_some() {
                    let (alias, end) = self.name()?;
                    (Some(alias), end)
                } else {
                    (None, span)
                };
                imports.push(Import {
                    path: ImportPath::Standard(vec![module]),
                    alias,
                    span: span.join(end),
                    statement_start: start.start,
                });
            }
            self.newlines();
            let comma = self.eat(&Kind::Comma).is_some();
            self.newlines();
            if self.eat(&Kind::RBrace).is_some() {
                return Ok(());
            }
            if !comma {
                return Err(self.error("expected ',' or '}' after standard import"));
            }
        }
    }

    fn import_prefix(&mut self) -> Result<(String, Span)> {
        let (first, end) = self.name()?;
        if first == "std" {
            self.expect(&Kind::Dot, "expected a standard module after std.")?;
            let (module, end) = self.name()?;
            Ok((format!("std.{module}"), end))
        } else {
            Ok((first, end))
        }
    }

    fn module(&mut self) -> Result<Module> {
        let mut module = Module {
            imports: Vec::new(),
            declarations: Vec::new(),
        };
        self.separators();
        while !self.at(&Kind::Eof) {
            let reexport = self.at(&Kind::Pub)
                && self
                    .tokens
                    .as_slice()
                    .get(1)
                    .is_some_and(|token| token.kind == Kind::Import);
            if self.at(&Kind::Import) || reexport {
                let start = self.bump().span;
                if reexport {
                    self.bump();
                }
                if self.at(&Kind::Dot) || self.at(&Kind::DotDot) {
                    self.relative_member_group(start, reexport, &mut module.imports)?;
                    self.statement_end(&Kind::Eof)?;
                    continue;
                }
                if !reexport
                    && matches!(
                        self.tokens.as_slice(),
                        [
                            Token {
                                kind: Kind::Ident("std"),
                                ..
                            },
                            Token {
                                kind: Kind::Dot,
                                ..
                            },
                            Token {
                                kind: Kind::LBrace,
                                ..
                            },
                            ..
                        ]
                    )
                {
                    self.bump();
                    self.bump();
                    self.standard_import_group(start, &mut module.imports)?;
                    self.statement_end(&Kind::Eof)?;
                    continue;
                }
                if reexport {
                    let (alias, _) = self.import_prefix()?;
                    self.expect(&Kind::Dot, "expected a member of an imported module")?;
                    self.member_imports(start, alias, true, &mut module.imports)?;
                    self.statement_end(&Kind::Eof)?;
                    continue;
                }
                let (path, path_end) = if matches!(self.peek().kind, Kind::Text(_)) {
                    let token = self.bump();
                    let Kind::Text(bytes) = token.kind else {
                        unreachable!()
                    };
                    let path = String::from_utf8(bytes).map_err(|_| {
                        Diagnostic::new(token.span, "parse", "import path must be UTF-8")
                    })?;
                    (ImportPath::File(path), token.span)
                } else {
                    let (name, end) = self.import_prefix()?;
                    if self.eat(&Kind::Dot).is_some() {
                        self.member_imports(start, name, false, &mut module.imports)?;
                        self.statement_end(&Kind::Eof)?;
                        continue;
                    }
                    let path = match name.strip_prefix("std.") {
                        Some(module) => ImportPath::Standard(vec![module.into()]),
                        None => ImportPath::Dependency(name),
                    };
                    (path, end)
                };
                let (alias, end) = if self.at(&Kind::Ident("as")) {
                    self.bump();
                    let (name, end) = self.name()?;
                    (Some(name), end)
                } else {
                    (None, path_end)
                };
                module.imports.push(Import {
                    path,
                    alias,
                    span: start.join(end),
                    statement_start: start.start,
                });
            } else {
                let start = self.peek().span;
                let attribute = self.attribute_name();
                let (must_use, copy, debug) = self.nominal_attributes()?;
                let public = self.eat(&Kind::Pub).is_some();
                self.newlines();
                if let Some(name) = attribute
                    && !matches!(self.peek().kind, Kind::Struct | Kind::Enum)
                {
                    return Err(Diagnostic::new(
                        start,
                        "parse",
                        format!("{name} requires a struct or enum declaration"),
                    ));
                }
                let declaration = match self.peek().kind {
                    Kind::Fn => Decl::Function(self.function(start, public, false)?),
                    Kind::Struct => self.record_decl(start, public, must_use, copy, debug)?,
                    Kind::Enum => self.enum_decl(start, public, must_use, copy, debug)?,
                    Kind::Type => self.alias_decl(start, public)?,
                    Kind::Trait => self.trait_decl(start, public)?,
                    Kind::Impl if !public => self.implementation(start)?,
                    _ => {
                        return Err(self.error(
                            "expected fn, struct, enum, type, trait, impl, or import declaration",
                        ));
                    }
                };
                module.declarations.push(declaration);
            }
            self.statement_end(&Kind::Eof)?;
        }
        if let Some(span) = self.iteration {
            module.imports.push(Import {
                path: ImportPath::Standard(vec!["iter".into()]),
                alias: Some(ITERATION_MODULE.into()),
                statement_start: span.start,
                span,
            });
        }
        Ok(module)
    }

    fn nominal_attributes(&mut self) -> Result<(bool, bool, Option<Span>)> {
        let mut must_use = false;
        let mut derive_seen = false;
        let mut derivations = (false, None);
        while let Some(name) = self.attribute_name() {
            let derive = self.at(&Kind::Derive);
            let flag = if derive {
                &mut derive_seen
            } else {
                &mut must_use
            };
            let marker = self.bump().span;
            if *flag {
                return Err(Diagnostic::new(
                    marker,
                    "parse",
                    format!("duplicate {name} attribute"),
                ));
            }
            *flag = true;
            self.newlines();
            if derive {
                derivations = self.derives()?;
            } else if self.at(&Kind::LParen) {
                return Err(self.error("@must_use does not take arguments"));
            }
            self.newlines();
        }
        Ok((must_use, derivations.0, derivations.1))
    }

    fn derives(&mut self) -> Result<(bool, Option<Span>)> {
        self.expect(&Kind::LParen, "'(' after @derive")?;
        self.newlines();
        let mut copy = false;
        let mut debug = None;
        loop {
            let Kind::Ident(name) = self.peek().kind else {
                return Err(self.error("expected a derive entry (Copy, Equal, or Debug)"));
            };
            let span = self.bump().span;
            let message = match name {
                "Copy" if !copy => {
                    copy = true;
                    None
                }
                "Copy" => Some("duplicate derive entry Copy".into()),
                "Debug" if debug.is_none() => {
                    debug = Some(span);
                    None
                }
                "Debug" => Some("duplicate derive entry Debug".into()),
                "Equal" => Some(format!("derive {name} is not implemented yet")),
                _ => Some(format!("unknown derive entry {name}")),
            };
            if let Some(message) = message {
                return Err(Diagnostic::new(span, "parse", message));
            }
            self.newlines();
            if self.eat(&Kind::Comma).is_none() {
                break;
            }
            self.newlines();
            if self.at(&Kind::RParen) {
                break;
            }
        }
        self.expect(&Kind::RParen, "',' or ')' after derive entry")?;
        Ok((copy, debug))
    }

    fn trait_decl(&mut self, start: Span, public: bool) -> Result<Decl> {
        self.bump(); // trait
        self.newlines();
        let (name, _) = self.name()?;
        let (parameters, mut bounds) = self.generic_binders()?;
        bounds.extend(self.where_bounds()?);
        self.newlines();
        self.expect(&Kind::LBrace, "'{' before trait requirements")?;
        self.separators();
        let mut associated = Vec::new();
        let mut methods = Vec::new();
        while !self.at(&Kind::RBrace) {
            match self.peek().kind {
                Kind::Type => associated.push(self.associated_type(false)?),
                Kind::Fn => methods.push(self.function_header(self.peek().span, public, false)?),
                _ => return Err(self.error("expected a type or method requirement")),
            }
            self.statement_end(&Kind::RBrace)?;
        }
        let end = self.expect(&Kind::RBrace, "'}' after trait requirements")?;
        Ok(Decl::Trait {
            name,
            public,
            parameters,
            bounds,
            associated,
            methods,
            span: start.join(end),
        })
    }

    fn associated_type(&mut self, equation: bool) -> Result<AssociatedType> {
        let start = self.bump().span; // type
        self.newlines();
        let (name, end) = self.name()?;
        let value = if equation {
            self.newlines();
            self.expect(&Kind::Assign, "'=' in associated type equation")?;
            Some(self.ty(true)?)
        } else {
            None
        };
        let bound = if !equation && self.eat(&Kind::Colon).is_some() {
            self.newlines();
            Some(self.associated_bound()?)
        } else {
            None
        };
        let end = value
            .as_ref()
            .map(|ty| ty.span)
            .or_else(|| bound.as_ref().map(|bound| bound.span))
            .unwrap_or(end);
        Ok(AssociatedType {
            name,
            span: start.join(end),
            value,
            bound,
        })
    }

    fn associated_bound(&mut self) -> Result<AssociatedBound> {
        let (trait_path, mut span) = self.path(true)?;
        let mut equalities = Vec::new();
        if self.eat(&Kind::LBracket).is_some() {
            self.newlines();
            loop {
                let (member, site) = self.name()?;
                self.newlines();
                self.expect(&Kind::Assign, "'=' after associated member in trait bound")?;
                let ty = self.ty(true)?;
                equalities.push((member, ty, site));
                self.newlines();
                if self.eat(&Kind::Comma).is_none() {
                    break;
                }
                self.newlines();
                if self.at(&Kind::RBracket) {
                    break;
                }
            }
            span = span.join(self.expect(&Kind::RBracket, "']' after associated equalities")?);
        }
        Ok(AssociatedBound {
            trait_path,
            equalities,
            span,
        })
    }

    fn implementation(&mut self, start: Span) -> Result<Decl> {
        self.bump(); // impl
        let (parameters, mut bounds) = self.generic_binders()?;
        let head = self.ty(true)?;
        self.newlines();
        let destructor =
            matches!(&head.kind, TypeExprKind::Named { path, args: None } if path == &["Drop"]);
        let (mut kind, ty) = if destructor {
            self.expect(&Kind::For, "'for' after Drop")?;
            (ImplementationKind::Drop, self.ty(true)?)
        } else if self.eat(&Kind::For).is_some() {
            (
                ImplementationKind::Trait {
                    contract: head,
                    associated: vec![],
                },
                self.ty(true)?,
            )
        } else {
            (ImplementationKind::Inherent, head)
        };
        bounds.extend(self.where_bounds()?);
        self.newlines();
        self.expect(&Kind::LBrace, "'{' before implementation functions")?;
        self.separators();
        let mut functions = Vec::new();
        while !self.at(&Kind::RBrace) {
            let start = self.peek().span;
            if let ImplementationKind::Trait { associated, .. } = &mut kind
                && self.at(&Kind::Type)
            {
                associated.push(self.associated_type(true)?);
            } else {
                let public = self.eat(&Kind::Pub).is_some();
                self.newlines();
                if !self.at(&Kind::Fn) {
                    return Err(self.error("expected fn in implementation"));
                }
                let override_header = matches!(
                    kind,
                    ImplementationKind::Trait { .. } | ImplementationKind::Drop
                );
                functions.push(self.function(start, public, override_header)?);
            }
            self.statement_end(&Kind::RBrace)?;
        }
        let end = self.expect(&Kind::RBrace, "'}' after implementation")?;
        Ok(Decl::Implementation {
            kind,
            parameters,
            bounds,
            ty,
            functions,
            span: start.join(end),
        })
    }

    fn generic_binders(&mut self) -> Result<(Vec<TypeArg>, Vec<GenericBound>)> {
        self.newlines();
        let mut parameters = Vec::new();
        let mut bounds = Vec::new();
        if self.eat(&Kind::LBracket).is_some() {
            loop {
                self.newlines();
                let parameter = self.type_arg()?;
                self.newlines();
                if self.eat(&Kind::Colon).is_some() {
                    self.newlines();
                    let (requirement, callable_access) = self.requirement(&parameter, true)?;
                    bounds.push(GenericBound {
                        subject: parameter.clone(),
                        requirement,
                        callable_access,
                    });
                    self.newlines();
                }
                parameters.push(parameter);
                if self.eat(&Kind::Comma).is_none() {
                    break;
                }
                self.newlines();
                if self.at(&Kind::RBracket) {
                    break;
                }
            }
            self.expect(&Kind::RBracket, "']' after declaration parameters")?;
        }
        Ok((parameters, bounds))
    }

    fn alias_decl(&mut self, start: Span, public: bool) -> Result<Decl> {
        self.bump(); // type
        self.newlines();
        let (name, _) = self.name()?;
        let (parameters, mut bounds) = self.generic_binders()?;
        self.newlines();
        self.expect(&Kind::Assign, "'=' after type alias name or parameters")?;
        let ty = self.ty(true)?;
        bounds.extend(self.where_bounds()?);
        let end = bounds
            .last()
            .map_or(ty.span, |bound| ty.span.join(bound.requirement.span()));
        Ok(Decl::Alias {
            name,
            public,
            parameters,
            bounds,
            span: start.join(end),
            ty,
        })
    }

    fn function(&mut self, start: Span, public: bool, override_header: bool) -> Result<Function> {
        let mut header = self.function_header(start, public, override_header)?;
        self.newlines();
        let body = self.block()?;
        header.span = start.join(body.span);
        Ok(Function { header, body })
    }

    fn function_header(
        &mut self,
        start: Span,
        public: bool,
        override_header: bool,
    ) -> Result<FunctionHeader> {
        self.bump(); // fn
        self.newlines();
        let (name, _) = self.name()?;
        let (parameters, bounds) = self.generic_binders()?;
        self.callable_header(start, name, public, parameters, bounds, override_header)
    }

    fn callable_header(
        &mut self,
        start: Span,
        name: String,
        public: bool,
        parameters: Vec<TypeArg>,
        mut bounds: Vec<GenericBound>,
        override_header: bool,
    ) -> Result<FunctionHeader> {
        self.newlines();
        self.expect(&Kind::LParen, "'(' before parameters")?;
        self.newlines();
        let mut params = Vec::new();
        while !self.at(&Kind::RParen) {
            let param_start = self.peek().span;
            if self.at(&Kind::Move) {
                return Err(self.error("parameters acquire their inputs; omit the move prefix"));
            }
            let mutable = self.eat(&Kind::Var).is_some();
            self.newlines();
            if matches!(self.peek().kind, Kind::Ref | Kind::Mut) {
                return Err(self.error(
                    "borrowed parameter prefixes are retired; write name: ref T or name: mut T",
                ));
            }
            let (name, name_span) = self.name()?;
            self.newlines();
            let ty = if self.eat(&Kind::Colon).is_some() {
                self.newlines();
                Some(self.ty(true)?)
            } else if override_header {
                None
            } else {
                return Err(self.error("expected ':' after parameter name"));
            };
            let default = if self.at_after_newlines(&Kind::Assign) {
                self.newlines();
                self.bump();
                Some(self.expr(0, true, true)?)
            } else {
                None
            };
            let type_end = ty.as_ref().map_or(name_span, |ty| ty.span);
            let span = param_start.join(default.as_ref().map_or(type_end, |expr| expr.span));
            params.push(Param {
                name,
                mutable,
                ty,
                default,
                span,
            });
            self.newlines();
            if self.at(&Kind::RParen) {
                break;
            }
            self.expect(&Kind::Comma, "',' between parameters")?;
            self.newlines();
        }
        let close = self.expect(&Kind::RParen, "')'")?;
        let result = if self.at_after_newlines(&Kind::Arrow) {
            self.newlines();
            self.bump();
            Some(self.ty(true)?)
        } else {
            None
        };
        let where_bounds = self.where_bounds()?;
        let end = where_bounds.last().map_or_else(
            || result.as_ref().map_or(close, |ty| ty.span),
            |bound| bound.requirement.span(),
        );
        bounds.extend(where_bounds);
        Ok(FunctionHeader {
            name,
            public,
            parameters,
            bounds,
            params,
            result,
            span: start.join(end),
        })
    }

    fn record_decl(
        &mut self,
        start: Span,
        public: bool,
        must_use: bool,
        copy: bool,
        debug: Option<Span>,
    ) -> Result<Decl> {
        self.bump(); // struct
        self.newlines();
        let (name, _) = self.name()?;
        let (parameters, mut bounds) = self.generic_binders()?;
        bounds.extend(self.where_bounds()?);
        self.newlines();
        self.expect(&Kind::LBrace, "'{' before fields")?;
        self.newlines();
        let (fields, end) = self.fields(true)?;
        Ok(Decl::Record {
            name,
            public,
            must_use,
            copy,
            debug,
            parameters,
            bounds,
            fields,
            span: start.join(end),
        })
    }

    fn fields(&mut self, visibility: bool) -> Result<(Vec<Field>, Span)> {
        let mut fields = Vec::new();
        while !self.at(&Kind::RBrace) {
            let start = self.peek().span;
            let public = visibility && self.eat(&Kind::Pub).is_some();
            if public {
                self.newlines();
            }
            let (name, _) = self.name()?;
            self.expect(&Kind::Colon, "':' after field name")?;
            self.newlines();
            let ty = self.ty(false)?;
            let span = start.join(ty.span);
            fields.push(Field {
                name,
                public,
                ty,
                span,
            });
            self.member_end()?;
        }
        let end = self.expect(&Kind::RBrace, "'}'")?;
        Ok((fields, end))
    }

    fn enum_decl(
        &mut self,
        start: Span,
        public: bool,
        must_use: bool,
        copy: bool,
        debug: Option<Span>,
    ) -> Result<Decl> {
        self.bump(); // enum
        self.newlines();
        let (name, _) = self.name()?;
        let (parameters, mut bounds) = self.generic_binders()?;
        bounds.extend(self.where_bounds()?);
        self.newlines();
        self.expect(&Kind::LBrace, "'{' before variants")?;
        self.newlines();
        let mut variants = Vec::new();
        while !self.at(&Kind::RBrace) {
            let (name, start) = self.name()?;
            let (payload, end) = if self.eat(&Kind::LParen).is_some() {
                self.newlines();
                let ty = self.ty(true)?;
                self.newlines();
                let end =
                    self.expect(&Kind::RParen, "')' after the single variant payload type")?;
                (VariantPayload::Positional(ty), end)
            } else if self.eat(&Kind::LBrace).is_some() {
                self.newlines();
                let (fields, end) = self.fields(false)?;
                (VariantPayload::Named(fields), end)
            } else {
                (VariantPayload::Unit, start)
            };
            variants.push(Variant {
                name,
                payload,
                span: start.join(end),
            });
            self.member_end()?;
        }
        let end = self.expect(&Kind::RBrace, "'}'")?;
        Ok(Decl::Enum {
            name,
            public,
            must_use,
            copy,
            debug,
            parameters,
            bounds,
            variants,
            span: start.join(end),
        })
    }

    fn path(&mut self, multiline: bool) -> Result<(Vec<String>, Span)> {
        let (name, mut span) = self.name()?;
        let mut path = vec![name];
        loop {
            if multiline && self.at_after_newlines(&Kind::Dot) {
                self.newlines();
            }
            if self.eat(&Kind::Dot).is_none() {
                break;
            }
            if multiline {
                self.newlines();
            }
            let (name, end) = self.name()?;
            path.push(name);
            span = span.join(end);
        }
        Ok((path, span))
    }

    fn value_path(&mut self) -> Result<Expr> {
        let (name, span) = self.name()?;
        let mut path = Expr {
            kind: ExprKind::Name(name),
            span,
        };
        loop {
            nesting::check(nesting::Node::Expr(&path))?;
            if self.eat(&Kind::Dot).is_some() {
                let (name, end) = self.name()?;
                path = Expr {
                    span: path.span.join(end),
                    kind: ExprKind::Field(Box::new(path), name),
                };
            } else if self.at(&Kind::LBracket) {
                let (arguments, end) = self.bracket_arguments()?;
                path = Expr {
                    span: path.span.join(end),
                    kind: ExprKind::Bracket {
                        base: Box::new(path),
                        arguments,
                    },
                };
            } else {
                break;
            }
        }
        Ok(path)
    }

    fn ty(&mut self, multiline: bool) -> Result<TypeExpr> {
        let ty = self.nested(|parser| parser.type_inner(multiline))?;
        nesting::check(nesting::Node::Type(&ty))?;
        Ok(ty)
    }

    fn access_prefix(&mut self, multiline: bool) -> Result<(Span, bool, Option<OriginExpr>)> {
        let token = self.bump();
        let origin = if self.eat(&Kind::LBracket).is_some() {
            self.newlines();
            if matches!(self.peek().kind, Kind::Label(_)) {
                return Err(self.error("write the bare origin name in a ref or mut bracket"));
            }
            let origin = self.named_origin()?;
            self.newlines();
            self.expect(&Kind::RBracket, "']' after reference origin")?;
            Some(origin)
        } else {
            None
        };
        if multiline {
            self.newlines();
        }
        Ok((token.span, token.kind == Kind::Mut, origin))
    }

    fn type_inner(&mut self, multiline: bool) -> Result<TypeExpr> {
        if multiline {
            self.newlines();
        }
        if matches!(self.peek().kind, Kind::Ref | Kind::Mut) {
            let (start, exclusive, origin) = self.access_prefix(multiline)?;
            let referent = self.ty(multiline)?;
            return Ok(TypeExpr {
                span: start.join(referent.span),
                kind: TypeExprKind::Reference {
                    origin,
                    exclusive,
                    referent: Box::new(referent),
                },
            });
        }
        if let Some(start) = self.eat(&Kind::LParen) {
            self.newlines();
            let mut items = Vec::new();
            let mut tuple = true;
            if !self.at(&Kind::RParen) {
                items.push(self.ty(true)?);
                self.newlines();
                tuple = self.eat(&Kind::Comma).is_some();
                if tuple {
                    self.newlines();
                    while !self.at(&Kind::RParen) {
                        items.push(self.ty(true)?);
                        self.newlines();
                        if self.eat(&Kind::Comma).is_none() {
                            break;
                        }
                        self.newlines();
                    }
                }
            }
            let span = start.join(self.expect(&Kind::RParen, "')' after type")?);
            return Ok(if tuple {
                TypeExpr {
                    kind: TypeExprKind::Tuple(items),
                    span,
                }
            } else {
                let mut ty = items.pop().expect("grouped type");
                ty.span = span;
                ty
            });
        }
        if let Some(start) = self.eat(&Kind::Type) {
            self.expect(&Kind::LBracket, "'[' after type")?;
            let subject = self.ty(true)?;
            self.newlines();
            self.expect(&Kind::Ident("as"), "'as' in qualified associated type")?;
            let contract = self.ty(true)?;
            self.newlines();
            self.expect(&Kind::RBracket, "']' after trait")?;
            self.expect(&Kind::Dot, "'.' before associated type name")?;
            let (member, end) = self.name()?;
            return Ok(TypeExpr {
                kind: TypeExprKind::Projection {
                    subject: Box::new(subject),
                    contract: Box::new(contract),
                    member,
                },
                span: start.join(end),
            });
        }
        let invocation = if self.at(&Kind::For) {
            Some(self.invocation()?)
        } else {
            None
        };
        if invocation.is_some() || matches!(self.peek().kind, Kind::Ident("fnptr")) {
            let start = invocation
                .as_ref()
                .map_or(self.peek().span, |(start, _)| *start);
            self.expect(&Kind::Ident("fnptr"), "fnptr after an invocation for-list")?;
            return self.invocation_type(start, invocation.map(|(_, invocation)| invocation));
        }
        let (path, mut span) = self.path(multiline)?;
        if multiline && self.at_after_newlines(&Kind::LBracket) {
            self.newlines();
        }
        let args = if self.at(&Kind::LBracket) {
            let (arguments, end) = self.application_arguments()?;
            span = span.join(end);
            Some(arguments)
        } else {
            None
        };
        Ok(TypeExpr {
            kind: TypeExprKind::Named { path, args },
            span,
        })
    }

    fn invocation_type(&mut self, start: Span, invocation: Option<Invocation>) -> Result<TypeExpr> {
        self.newlines();
        self.expect(&Kind::LParen, "'(' before callable parameter types")?;
        self.newlines();
        let mut params = Vec::new();
        while !self.at(&Kind::RParen) {
            params.push(self.ty(true)?);
            self.newlines();
            if self.at(&Kind::RParen) {
                break;
            }
            self.expect(&Kind::Comma, "',' between callable parameter types")?;
            self.newlines();
        }
        self.expect(&Kind::RParen, "')' after callable parameter types")?;
        self.newlines();
        self.expect(&Kind::Arrow, "'->' and a callable result type")?;
        let result = self.ty(true)?;
        Ok(TypeExpr {
            span: start.join(result.span),
            kind: TypeExprKind::FunctionPointer {
                invocation,
                params,
                result: Box::new(result),
            },
        })
    }

    fn invocation(&mut self) -> Result<(Span, Invocation)> {
        let start = self.expect(&Kind::For, "for before invocation binders")?;
        self.newlines();
        self.expect(&Kind::LBracket, "'[' after for")?;
        self.newlines();
        let mut origins = Vec::new();
        while !self.at(&Kind::Where) && !self.at(&Kind::RBracket) {
            origins.push(self.marked_origin()?);
            self.newlines();
            if self.eat(&Kind::Comma).is_none() {
                break;
            }
            self.newlines();
        }
        let mut bounds = Vec::new();
        if self.eat(&Kind::Where).is_some() {
            loop {
                self.newlines();
                let subject = self.type_arg()?;
                self.newlines();
                self.expect(&Kind::Colon, "':' in an invocation requirement")?;
                self.newlines();
                let (requirement, callable_access) = self.requirement(&subject, true)?;
                bounds.push(GenericBound {
                    subject,
                    requirement,
                    callable_access,
                });
                self.newlines();
                if self.eat(&Kind::Comma).is_none() {
                    break;
                }
                self.newlines();
                if self.at(&Kind::RBracket) {
                    break;
                }
            }
        }
        if origins.is_empty() && bounds.is_empty() {
            return Err(
                self.error("an invocation for-list needs an origin binder or a domain requirement")
            );
        }
        self.expect(
            &Kind::RBracket,
            "']' after invocation binders and requirements",
        )?;
        self.newlines();
        Ok((start, Invocation { origins, bounds }))
    }

    fn requirement(
        &mut self,
        subject: &TypeArg,
        multiline: bool,
    ) -> Result<(TypeArg, Option<CallableAccess>)> {
        if matches!(self.peek().kind, Kind::Label(_)) {
            return Err(self.retired_origin());
        }
        if matches!(subject, TypeArg::Origin(_)) {
            if self.at_origin_marker() {
                return Err(self.error("an origin outlives bound writes origin longer: shorter"));
            }
            Ok((TypeArg::Origin(self.named_origin()?), None))
        } else if self.at_origin_marker() {
            Ok((TypeArg::Origin(self.marked_origin()?), None))
        } else if let Some((start, access)) = self.callable_bound_head(multiline)? {
            Ok((
                TypeArg::Type(self.invocation_type(start, None)?),
                Some(access),
            ))
        } else if self.at(&Kind::For) {
            let (start, invocation) = self.invocation()?;
            let access = self
                .callable_bound_head(multiline)?
                .map(|(_, access)| access);
            if access.is_none() {
                self.expect(
                    &Kind::Ident("fnptr"),
                    "fn, mut fn, or fnptr after invocation binders",
                )?;
            }
            Ok((
                TypeArg::Type(self.invocation_type(start, Some(invocation))?),
                access,
            ))
        } else {
            Ok((TypeArg::Type(self.ty(multiline)?), None))
        }
    }

    fn callable_bound_head(&mut self, multiline: bool) -> Result<Option<(Span, CallableAccess)>> {
        if let Some(start) = self.eat(&Kind::Fn) {
            Ok(Some((start, CallableAccess::Shared)))
        } else if self.at(&Kind::Mut)
            && self.tokens.as_slice()[1..]
                .iter()
                .find(|token| !multiline || token.kind != Kind::Newline)
                .is_some_and(|token| token.kind == Kind::Fn)
        {
            let start = self.bump().span;
            if multiline {
                self.newlines();
            }
            self.expect(&Kind::Fn, "fn after mut in callable bound")?;
            Ok(Some((start, CallableAccess::Exclusive)))
        } else {
            Ok(None)
        }
    }

    fn type_arg(&mut self) -> Result<TypeArg> {
        if matches!(self.peek().kind, Kind::Label(_)) {
            return Err(self.retired_origin());
        }
        if self.at_origin_marker() {
            Ok(TypeArg::Origin(self.marked_origin()?))
        } else if matches!(
            self.peek().kind,
            Kind::Int(_) | Kind::Minus | Kind::Suffixed(_, NumericType::Integer(_))
        ) {
            Ok(TypeArg::ConstInteger(self.integer_bound()?))
        } else {
            Ok(TypeArg::Type(self.ty(true)?))
        }
    }

    fn binding(&mut self, start: Span) -> Result<Stmt> {
        let mutable = self.bump().kind == Kind::Var;
        let pattern = self.binding_alternatives()?;
        let annotation = if self.eat(&Kind::Colon).is_some() {
            Some(self.ty(false)?)
        } else {
            None
        };
        self.expect(&Kind::Assign, "'=' in binding")?;
        let value = self.expr(0, true, false)?;
        let has_else = self
            .tokens
            .as_slice()
            .iter()
            .find(|token| token.kind != Kind::Newline)
            .is_some_and(|token| token.kind == Kind::Else);
        let otherwise = if has_else {
            self.newlines();
            self.bump(); // else
            self.newlines();
            Some(self.block()?)
        } else {
            None
        };
        let span = start.join(otherwise.as_ref().map_or(value.span, |block| block.span));
        let kind = match pattern.kind {
            BindingPatternKind::Name {
                name,
                mutable: leaf_mutable,
            } if otherwise.is_none() => StmtKind::Let {
                name,
                mutable: mutable || leaf_mutable,
                annotation,
                value,
            },
            BindingPatternKind::Name { .. }
            | BindingPatternKind::Tuple(_)
            | BindingPatternKind::Alternatives(_)
            | BindingPatternKind::Record(_)
            | BindingPatternKind::Constructor { .. }
            | BindingPatternKind::Integer(_)
            | BindingPatternKind::Bool(_) => StmtKind::Destructure {
                pattern,
                mutable,
                annotation,
                value,
                otherwise,
            },
        };
        Ok(Stmt { span, kind })
    }

    fn binding_alternatives(&mut self) -> Result<BindingPattern> {
        let first = self.binding_pattern()?;
        if !self.at(&Kind::Pipe) {
            return Ok(first);
        }
        let start = first.span;
        let mut alternatives = vec![first];
        while self.eat(&Kind::Pipe).is_some() {
            self.newlines();
            alternatives.push(self.binding_pattern()?);
        }
        let span = start.join(alternatives.last().unwrap().span);
        Ok(BindingPattern {
            kind: BindingPatternKind::Alternatives(alternatives),
            span,
        })
    }

    fn binding_pattern(&mut self) -> Result<BindingPattern> {
        let pattern = self.nested(Self::binding_pattern_inner)?;
        nesting::check(nesting::Node::Binding(&pattern))?;
        Ok(pattern)
    }

    fn binding_pattern_inner(&mut self) -> Result<BindingPattern> {
        if self.at(&Kind::Dot) {
            return self.contextual_pattern();
        }
        if let Some(start) = self.eat(&Kind::LParen) {
            self.newlines();
            let mut items = Vec::new();
            let mut tuple = true;
            if !self.at(&Kind::RParen) {
                items.push(self.binding_alternatives()?);
                self.newlines();
                tuple = self.eat(&Kind::Comma).is_some();
                if tuple {
                    self.newlines();
                    while !self.at(&Kind::RParen) {
                        items.push(self.binding_alternatives()?);
                        self.newlines();
                        if self.eat(&Kind::Comma).is_none() {
                            break;
                        }
                        self.newlines();
                    }
                }
            }
            let span = start.join(self.expect(&Kind::RParen, "')' after pattern")?);
            return Ok(if tuple {
                BindingPattern {
                    kind: BindingPatternKind::Tuple(items),
                    span,
                }
            } else {
                let mut pattern = items.pop().expect("grouped pattern");
                pattern.span = span;
                pattern
            });
        }
        if matches!(self.peek().kind, Kind::True | Kind::False) {
            let token = self.bump();
            return Ok(BindingPattern {
                kind: BindingPatternKind::Bool(token.kind == Kind::True),
                span: token.span,
            });
        }
        if self.at_integer_pattern() {
            let integer = self.integer_pattern()?;
            return Ok(BindingPattern {
                span: integer.span(),
                kind: BindingPatternKind::Integer(integer),
            });
        }
        if matches!(self.peek().kind, Kind::Ref | Kind::Mut) {
            return Err(self.error(
                "borrowed binding prefixes are retired; borrow in the expression and bind the reference",
            ));
        }
        if let Some(prefix) = self.eat(&Kind::Var) {
            let (name, span) = self.name()?;
            if name == "_" {
                return Err(Diagnostic::new(
                    span,
                    "parse",
                    "'var' requires a named binding, not '_'",
                ));
            }
            return Ok(BindingPattern {
                kind: BindingPatternKind::Name {
                    name,
                    mutable: true,
                },
                span: prefix.join(span),
            });
        }
        let path = self.value_path()?;
        let start = path.span;
        if self.eat(&Kind::LBrace).is_some() {
            let (record, span) = self.record_pattern(path)?;
            return Ok(BindingPattern {
                kind: BindingPatternKind::Record(record),
                span,
            });
        }
        if self.eat(&Kind::LParen).is_some() {
            let (payload, end) = self.pattern_payload()?;
            return Ok(BindingPattern {
                kind: BindingPatternKind::Constructor {
                    path: ConstructorPath::Qualified(Box::new(path)),
                    payload: payload.map(Box::new),
                },
                span: start.join(end),
            });
        }
        let kind = if let ExprKind::Name(name) = path.kind {
            BindingPatternKind::Name {
                name,
                mutable: false,
            }
        } else {
            BindingPatternKind::Constructor {
                path: ConstructorPath::Qualified(Box::new(path)),
                payload: None,
            }
        };
        Ok(BindingPattern { kind, span: start })
    }

    fn pattern_payload(&mut self) -> Result<(Option<BindingPattern>, Span)> {
        self.newlines();
        let payload = if self.at(&Kind::RParen) {
            None
        } else {
            let pattern = self.binding_pattern()?;
            self.newlines();
            Some(pattern)
        };
        let end = self.expect(&Kind::RParen, "')' after the single payload pattern")?;
        Ok((payload, end))
    }

    // The opening brace has already been consumed, for both declaration/payload
    // decompositions and root record match arms.
    fn record_pattern(&mut self, path: Expr) -> Result<(RecordPattern, Span)> {
        let start = path.span;
        self.newlines();
        let mut fields = Vec::new();
        let mut remainder = false;
        while !self.at(&Kind::RBrace) {
            if let Some(span) = self.eat(&Kind::DotDot) {
                if remainder {
                    return Err(Diagnostic::new(
                        span,
                        "parse",
                        "one remainder is allowed per record pattern",
                    ));
                }
                remainder = true;
                fields.push(RecordPatternField::Remainder(span));
            } else {
                let (name, span) = self.name()?;
                let pattern = if self.eat(&Kind::Colon).is_some() {
                    self.binding_pattern()?
                } else {
                    BindingPattern {
                        kind: BindingPatternKind::Name {
                            name: name.clone(),
                            mutable: false,
                        },
                        span,
                    }
                };
                fields.push(RecordPatternField::Field {
                    name,
                    span: span.join(pattern.span),
                    pattern,
                });
            }
            self.member_end()?;
        }
        let end = self.expect(&Kind::RBrace, "'}' after record pattern")?;
        Ok((
            RecordPattern {
                path: Box::new(path),
                fields,
            },
            start.join(end),
        ))
    }

    fn block(&mut self) -> Result<Block> {
        let block = self.nested(Self::block_inner)?;
        nesting::check(nesting::Node::Block(&block))?;
        Ok(block)
    }

    fn block_inner(&mut self) -> Result<Block> {
        let start = self.expect(&Kind::LBrace, "'{' before block")?;
        let mut statements = Vec::new();
        let mut tail = None;
        self.separators();
        while !self.at(&Kind::RBrace) {
            let start = self.peek().span;
            let statement = match self.peek().kind {
                Kind::Let | Kind::Var => self.binding(start)?,
                Kind::Return => {
                    self.bump();
                    let value = if self.payload_end() {
                        Expr {
                            kind: ExprKind::Unit,
                            span: Span {
                                end: start.end,
                                start: start.end,
                                ..start
                            },
                        }
                    } else {
                        self.expr(0, true, false)?
                    };
                    Stmt {
                        span: start.join(value.span),
                        kind: StmtKind::Return(value),
                    }
                }
                Kind::Break | Kind::Continue => self.jump()?,
                Kind::While => self.while_stmt()?,
                Kind::For => self.for_stmt()?,
                Kind::Label(_) if self.labeled(&Kind::While) => self.while_stmt()?,
                Kind::Label(_) if self.labeled(&Kind::For) => self.for_stmt()?,
                _ => {
                    let value = self.expr(0, true, false)?;
                    let assignment = match self.peek().kind {
                        Kind::Assign => Some(None),
                        Kind::CompoundAssign(operator) => Some(Some(operator)),
                        _ => None,
                    };
                    if let Some(operator) = assignment {
                        self.bump();
                        let mut target = &value;
                        while let ExprKind::Pipe { stage, .. } = &target.kind {
                            target = stage;
                        }
                        if !matches!(
                            target.kind,
                            ExprKind::Name(_)
                                | ExprKind::Field(_, _)
                                | ExprKind::Deref(_)
                                | ExprKind::Bracket { .. }
                        ) {
                            return Err(Diagnostic::new(
                                value.span,
                                "parse",
                                "assignment target must be a name, field, dereference, or indexed place",
                            ));
                        }
                        let rhs = self.expr(0, true, false)?;
                        Stmt {
                            span: value.span.join(rhs.span),
                            kind: StmtKind::Assign {
                                operator,
                                target: value,
                                value: rhs,
                            },
                        }
                    } else {
                        // A newline before '}' does not discard the block's value;
                        // an explicit semicolon does.
                        let separated = self.at(&Kind::Newline);
                        self.newlines();
                        if self.at(&Kind::RBrace) {
                            tail = Some(Box::new(value));
                            break;
                        }
                        let statement = Stmt {
                            span: value.span,
                            kind: StmtKind::Expr(value),
                        };
                        if separated {
                            statements.push(statement);
                            self.separators();
                            continue;
                        }
                        statement
                    }
                }
            };
            statements.push(statement);
            self.statement_end(&Kind::RBrace)?;
        }
        let end = self.expect(&Kind::RBrace, "'}' after block")?;
        Ok(Block {
            statements,
            tail,
            span: start.join(end),
        })
    }

    fn payload_end(&self) -> bool {
        self.at(&Kind::Newline) || self.at(&Kind::Semi) || self.at(&Kind::RBrace)
    }

    fn jump(&mut self) -> Result<Stmt> {
        let token = self.bump();
        let label = if matches!(self.peek().kind, Kind::Label(_)) {
            Some(self.loop_label_name())
        } else {
            None
        };
        let mut span = label
            .as_ref()
            .map_or(token.span, |label| token.span.join(label.span));
        let kind = if token.kind == Kind::Break {
            // Like return, a written payload must start on the same line.
            let value = if self.payload_end() {
                None
            } else {
                Some(self.expr(0, true, false)?)
            };
            if let Some(value) = &value {
                span = span.join(value.span);
            }
            StmtKind::Break { label, value }
        } else {
            StmtKind::Continue { label }
        };
        Ok(Stmt { kind, span })
    }

    fn labeled(&self, keyword: &Kind<'_>) -> bool {
        let tokens = self.tokens.as_slice();
        tokens.get(1).is_some_and(|token| token.kind == Kind::Colon)
            && tokens.get(2).is_some_and(|token| token.kind == *keyword)
    }

    fn loop_label(&mut self) -> Result<Option<OriginExpr>> {
        if !matches!(self.peek().kind, Kind::Label(_)) {
            return Ok(None);
        }
        let label = self.loop_label_name();
        self.expect(&Kind::Colon, "':' after loop label")?;
        Ok(Some(label))
    }

    fn for_stmt(&mut self) -> Result<Stmt> {
        let start = self.peek().span;
        let label = self.loop_label()?;
        let keyword = self.expect(&Kind::For, "for after loop label")?;
        let pattern = self.binding_alternatives()?;
        let connector = self.expect(&Kind::Ident("in"), "'in' after for pattern")?;
        self.newlines();
        let value = self.expr(0, false, false)?;
        self.newlines();
        let body = self.block()?;
        self.iteration.get_or_insert(keyword);
        Ok(iteration::elaborate(
            start, keyword, connector, label, pattern, value, body,
        ))
    }

    fn while_stmt(&mut self) -> Result<Stmt> {
        let start = self.peek().span;
        let label = self.loop_label()?;
        self.expect(&Kind::While, "while after loop label")?;
        if let Some(keyword) = self.eat(&Kind::Let) {
            let pattern = self.conditional_pattern("'=' after while let pattern")?;
            let value = self.expr(0, false, false)?;
            self.newlines();
            let body = self.block()?;
            let span = start.join(body.span);
            // Use distinct reserved-token spans for the implicit control nodes.
            let exit = |offset| Span {
                start: keyword.start + offset,
                end: keyword.end,
                ..keyword
            };
            let selection = Expr {
                span: keyword.join(body.span),
                kind: ExprKind::Match {
                    value: Box::new(value),
                    style: MatchStyle::WhileLet,
                    arms: vec![
                        Arm {
                            pattern,
                            guard: None,
                            body,
                        },
                        Arm {
                            pattern: Pattern {
                                kind: PatternKind::Wildcard,
                                span: exit(0),
                            },
                            guard: None,
                            body: Block {
                                span: exit(1),
                                statements: vec![Stmt {
                                    span: exit(2),
                                    kind: StmtKind::Break {
                                        label: None,
                                        value: None,
                                    },
                                }],
                                tail: None,
                            },
                        },
                    ],
                },
            };
            return Ok(Stmt {
                span,
                kind: StmtKind::Expr(Expr {
                    span,
                    kind: ExprKind::Loop {
                        label,
                        statement: Some(LoopStatement::While),
                        body: Block {
                            span: Span {
                                end: keyword.start,
                                ..start
                            },
                            statements: vec![],
                            tail: Some(Box::new(selection)),
                        },
                    },
                }),
            });
        }
        let condition = self.expr(0, false, false)?;
        self.newlines();
        let body = self.block()?;
        Ok(Stmt {
            span: start.join(body.span),
            kind: StmtKind::While {
                label,
                condition,
                body,
            },
        })
    }

    fn loop_expr(&mut self) -> Result<Expr> {
        let start = self.peek().span;
        let label = self.loop_label()?;
        self.expect(&Kind::Loop, "loop after loop label")?;
        self.newlines();
        let body = self.block()?;
        Ok(Expr {
            span: start.join(body.span),
            kind: ExprKind::Loop {
                label,
                body,
                statement: None,
            },
        })
    }

    fn expr(&mut self, min_bp: u8, records: bool, multiline: bool) -> Result<Expr> {
        self.nested(|parser| parser.expression_inner(min_bp, records, multiline))
    }

    fn expression_inner(&mut self, min_bp: u8, records: bool, multiline: bool) -> Result<Expr> {
        if multiline {
            self.newlines();
        }
        if min_bp > BOOLEAN_NOT_BP && self.at(&Kind::Not) {
            return Err(
                self.error("parenthesize 'not' when used as an operand of a tighter operator")
            );
        }
        let mut left = self.prefix(records, multiline)?;
        let mut compared = false;
        let mut completed_catch = false;
        loop {
            nesting::check(nesting::Node::Expr(&left))?;
            if multiline {
                self.newlines();
            }
            // Suffixes bind more tightly than all prefix and binary operators.
            if min_bp <= 21 && !completed_catch {
                if self.at(&Kind::LBracket) {
                    let (arguments, end) = self.bracket_arguments()?;
                    left = Expr {
                        span: left.span.join(end),
                        kind: ExprKind::Bracket {
                            base: Box::new(left),
                            arguments,
                        },
                    };
                    continue;
                }
                if self.eat(&Kind::LParen).is_some() {
                    let mut args = Vec::new();
                    let mut labels = Vec::new();
                    self.newlines();
                    while !self.at(&Kind::RParen) {
                        if matches!(self.peek().kind, Kind::Ident(_))
                            && self
                                .tokens
                                .as_slice()
                                .get(1)
                                .is_some_and(|token| token.kind == Kind::Colon)
                        {
                            let (name, span) = self.name()?;
                            self.bump();
                            self.newlines();
                            labels.push((args.len(), name, span));
                        } else if !labels.is_empty() {
                            return Err(
                                self.error("positional arguments must precede named arguments")
                            );
                        }
                        args.push(self.expr(0, true, true)?);
                        if self.at(&Kind::RParen) {
                            break;
                        }
                        self.expect(&Kind::Comma, "',' between call arguments")?;
                        self.newlines();
                    }
                    let end = self.expect(&Kind::RParen, "')' after arguments")?;
                    if matches!(&left.kind, ExprKind::Name(name) if name == "fnptr")
                        && self.at_after_newlines(&Kind::Arrow)
                    {
                        self.newlines();
                        self.bump(); // arrow distinguishes a signature from a runtime call
                        if let Some((_, _, span)) = labels.first() {
                            return Err(Diagnostic::new(
                                *span,
                                "parse",
                                "function pointer types do not publish parameter labels yet",
                            ));
                        }
                        let params = args
                            .iter()
                            .map(|arg| {
                                arg.type_form().ok_or_else(|| {
                                    Diagnostic::new(
                                        arg.span,
                                        "parse",
                                        "expected a function-pointer parameter type",
                                    )
                                })
                            })
                            .collect::<Result<Vec<_>>>()?;
                        let result = self.ty(true)?;
                        let ty = TypeExpr {
                            span: left.span.join(result.span),
                            kind: TypeExprKind::FunctionPointer {
                                invocation: None,
                                params,
                                result: Box::new(result),
                            },
                        };
                        left = Expr {
                            span: ty.span,
                            kind: ExprKind::TypeForm(ty),
                        };
                        continue;
                    }
                    left = Expr {
                        span: left.span.join(end),
                        kind: ExprKind::Call {
                            callee: Box::new(left),
                            args,
                            labels,
                        },
                    };
                    continue;
                }
                if self.eat(&Kind::Dot).is_some() {
                    self.newlines();
                    let (name, end) = match self.peek().kind {
                        Kind::Int(digits) if digits.bytes().all(|byte| byte.is_ascii_digit()) => {
                            let end = self.bump().span;
                            (digits.to_owned(), end)
                        }
                        Kind::Int(_) | Kind::Float(_) | Kind::Suffixed(..) => {
                            return Err(
                                self.error("tuple selector must contain decimal digits only")
                            );
                        }
                        _ => self.name()?,
                    };
                    left = Expr {
                        span: left.span.join(end),
                        kind: ExprKind::Field(Box::new(left), name),
                    };
                    continue;
                }
                if let Some(end) = self.eat(&Kind::Question) {
                    left = Expr {
                        span: left.span.join(end),
                        kind: ExprKind::Try(Box::new(left)),
                    };
                    continue;
                }
                if records
                    && self.at(&Kind::LBrace)
                    && (is_path(&left) || matches!(left.kind, ExprKind::ContextualCase(_)))
                {
                    left = self.record_expr(left)?;
                    continue;
                }
            }
            // A catch can complete a stage, but a new pipe never binds
            // inside the preceding stage without grouping.
            if min_bp <= 1
                && let Some(keyword) = self.eat(&Kind::Catch)
            {
                left = self.catch_expr(left, keyword)?;
                completed_catch = true;
                continue;
            }
            if min_bp == 0 && self.at_after_newlines(&Kind::PipeForward) {
                self.newlines();
                let operator = self.bump().span;
                self.newlines();
                let stage = self.expr(1, records, multiline)?;
                let slot = pipes::slot(&stage, operator)?;
                left = Expr {
                    span: left.span.join(stage.span),
                    kind: ExprKind::Pipe {
                        input: std::rc::Rc::new(left),
                        stage: Box::new(stage),
                        slot,
                    },
                };
                compared = false;
                completed_catch = false;
                continue;
            }
            if completed_catch {
                break;
            }
            let Some((op, bp)) = binary(&self.peek().kind) else {
                break;
            };
            if bp < min_bp {
                break;
            }
            if op.is_comparison() {
                if compared {
                    return Err(Diagnostic::new(
                        self.peek().span,
                        "parse",
                        "comparisons do not chain; parenthesize each comparison",
                    ));
                }
                compared = true;
            }
            self.bump();
            // A consumed infix operator makes the expression incomplete;
            // only a newline after a completed operand can end a statement.
            self.newlines();
            let right = self.expr(bp + 1, records, multiline)?;
            left = Expr {
                span: left.span.join(right.span),
                kind: ExprKind::Binary(op, Box::new(left), Box::new(right)),
            };
        }
        Ok(left)
    }

    fn catch_expr(&mut self, value: Expr, keyword: Span) -> Result<Expr> {
        self.newlines();
        let pattern = self.binding_pattern()?;
        reject_catch_alternatives(&pattern)?;
        self.newlines();
        let arrow = self.expect(&Kind::FatArrow, "'=>' after catch pattern")?;
        self.newlines();
        let body = self.block()?;
        let span = value.span.join(body.span);
        // These reserved-token subspans give generated nodes distinct identities
        // in the span-keyed flow/type tables, without colliding with user syntax.
        let binding_span = Span {
            end: keyword.start + 1,
            ..keyword
        };
        let body_span = Span {
            start: keyword.start + 1,
            end: keyword.end - 1,
            ..keyword
        };
        let use_span = Span {
            start: keyword.start + 2,
            end: keyword.start + 3,
            ..keyword
        };
        let name = "$catch_success".to_owned();
        Ok(Expr {
            span,
            kind: ExprKind::Match {
                value: Box::new(value),
                style: MatchStyle::Catch,
                arms: vec![
                    Arm {
                        pattern: Pattern {
                            span: keyword,
                            kind: PatternKind::Constructor {
                                path: ConstructorPath::Contextual("Ok".into()),
                                payload: Some(BindingPattern {
                                    span: binding_span,
                                    kind: BindingPatternKind::Name {
                                        name: name.clone(),
                                        mutable: false,
                                    },
                                }),
                            },
                        },
                        guard: None,
                        body: Block {
                            span: body_span,
                            statements: vec![],
                            tail: Some(Box::new(Expr {
                                span: use_span,
                                kind: ExprKind::Name(name),
                            })),
                        },
                    },
                    Arm {
                        pattern: Pattern {
                            span: arrow,
                            kind: PatternKind::Constructor {
                                path: ConstructorPath::Contextual("Err".into()),
                                payload: Some(pattern),
                            },
                        },
                        guard: None,
                        body,
                    },
                ],
            },
        })
    }

    fn prefix(&mut self, records: bool, multiline: bool) -> Result<Expr> {
        let start = self.peek().span;
        let kind = match &self.peek().kind {
            Kind::LBracket => {
                self.bump();
                self.newlines();
                let mut elements = Vec::new();
                while !self.at(&Kind::RBracket) {
                    elements.push(self.expr(0, true, true)?);
                    self.newlines();
                    if elements.len() == 1 && self.eat(&Kind::Semi).is_some() {
                        self.newlines();
                        let length = self.integer_bound()?;
                        self.newlines();
                        let end =
                            self.expect(&Kind::RBracket, "']' after repeated array length")?;
                        return Ok(Expr {
                            kind: ExprKind::RepeatArray {
                                value: Box::new(elements.pop().expect("first array element")),
                                length,
                            },
                            span: start.join(end),
                        });
                    }
                    if self.eat(&Kind::Comma).is_none() {
                        break;
                    }
                    self.newlines();
                }
                let end = self.expect(&Kind::RBracket, "']' after array elements")?;
                return Ok(Expr {
                    kind: ExprKind::Array(elements),
                    span: start.join(end),
                });
            }
            Kind::Int(_) | Kind::Float(_) | Kind::Suffixed(..) => {
                let token = self.bump();
                let (digits, floating, suffix) = match token.kind {
                    Kind::Int(digits) => (digits, false, None),
                    Kind::Float(digits) => (digits, true, None),
                    Kind::Suffixed(digits, ty) => {
                        (digits, matches!(ty, NumericType::Float(_)), Some(ty))
                    }
                    _ => unreachable!(),
                };
                return Ok(number(digits, floating, suffix, token.span));
            }
            Kind::Byte(value) => {
                let value = *value;
                let token = self.bump();
                return Ok(byte_number(value, token.span));
            }
            Kind::Bytes(_) | Kind::Text(_) => {
                let token = self.bump();
                let kind = match token.kind {
                    Kind::Bytes(bytes) => ExprKind::Bytes(bytes),
                    Kind::Text(bytes) => ExprKind::Text(bytes),
                    _ => unreachable!(),
                };
                return Ok(Expr {
                    kind,
                    span: token.span,
                });
            }
            Kind::Ident(_) => {
                let (name, span) = self.name()?;
                return Ok(Expr {
                    kind: ExprKind::Name(name),
                    span,
                });
            }
            Kind::Dot => {
                self.bump();
                let (name, end) = self.name()?;
                if name == "_" {
                    return Err(Diagnostic::new(
                        start.join(end),
                        "parse",
                        "a contextual case needs a case name, not '_'",
                    ));
                }
                return Ok(Expr {
                    kind: ExprKind::ContextualCase(name),
                    span: start.join(end),
                });
            }
            Kind::Fn => {
                self.bump();
                self.newlines();
                self.expect(&Kind::LBracket, "'[' for explicit closure captures")?;
                self.newlines();
                let mut captures = vec![];
                while !self.at(&Kind::RBracket) {
                    let exclusive = self.eat(&Kind::Mut);
                    let borrow = exclusive.or_else(|| self.eat(&Kind::Ref));
                    let mode = if exclusive.is_some() {
                        CaptureMode::Exclusive
                    } else if borrow.is_some() {
                        CaptureMode::Shared
                    } else if self.eat(&Kind::Var).is_some() {
                        CaptureMode::State
                    } else {
                        CaptureMode::Snapshot
                    };
                    let (name, name_span) = self.name()?;
                    let initializer = if let Some(start) = borrow {
                        Expr {
                            kind: ExprKind::Borrow {
                                exclusive: exclusive.is_some(),
                                place: Box::new(Expr {
                                    kind: ExprKind::Name(name.clone()),
                                    span: name_span,
                                }),
                            },
                            span: start.join(name_span),
                        }
                    } else if self.eat(&Kind::Assign).is_some() {
                        self.newlines();
                        self.expr(0, true, true)?
                    } else {
                        Expr {
                            kind: ExprKind::Name(name.clone()),
                            span: name_span,
                        }
                    };
                    captures.push(Capture {
                        name,
                        name_span,
                        initializer,
                        mode,
                    });
                    self.newlines();
                    if self.eat(&Kind::Comma).is_none() {
                        break;
                    }
                    self.newlines();
                }
                self.expect(&Kind::RBracket, "']' after closure captures")?;
                let mut header =
                    self.callable_header(start, "<closure>".into(), false, vec![], vec![], false)?;
                self.newlines();
                let body = self.block()?;
                header.span = start.join(body.span);
                return Ok(Expr {
                    span: header.span,
                    kind: ExprKind::Closure(Box::new(Closure {
                        captures,
                        function: Function { header, body },
                    })),
                });
            }
            Kind::For => {
                let ty = self.ty(true)?;
                return Ok(Expr {
                    span: ty.span,
                    kind: ExprKind::TypeForm(ty),
                });
            }
            Kind::True | Kind::False => ExprKind::Bool(self.bump().kind == Kind::True),
            Kind::Ref | Kind::Mut => {
                let (start, exclusive, origin) = self.access_prefix(multiline)?;
                if origin.is_some() {
                    let referent = self.expr(19, records, multiline)?;
                    let end = referent.span;
                    let referent = referent
                        .type_form()
                        .ok_or_else(|| self.error("expected reference type"))?;
                    let ty = TypeExpr {
                        span: start.join(end),
                        kind: TypeExprKind::Reference {
                            origin,
                            exclusive,
                            referent: Box::new(referent),
                        },
                    };
                    return Ok(Expr {
                        span: ty.span,
                        kind: ExprKind::TypeForm(ty),
                    });
                }
                let place = self.expr(19, records, multiline)?;
                return Ok(Expr {
                    span: start.join(place.span),
                    kind: ExprKind::Borrow {
                        exclusive,
                        place: Box::new(place),
                    },
                });
            }
            Kind::Minus | Kind::Not | Kind::Tilde | Kind::Move | Kind::Deref => {
                let token = self.bump();
                if multiline {
                    self.newlines();
                }
                let operand_bp = if token.kind == Kind::Not {
                    BOOLEAN_NOT_BP
                } else {
                    19
                };
                let value = self.expr(operand_bp, records, multiline)?;
                let span = start.join(value.span);
                let kind = match token.kind {
                    Kind::Move => ExprKind::Move(Box::new(value)),
                    Kind::Deref => ExprKind::Deref(Box::new(value)),
                    Kind::Minus => ExprKind::Unary(Unary::Neg, Box::new(value)),
                    Kind::Not => ExprKind::Unary(Unary::Not, Box::new(value)),
                    Kind::Tilde => ExprKind::Unary(Unary::BitNot, Box::new(value)),
                    _ => unreachable!("prefix token was checked before consumption"),
                };
                return Ok(Expr { kind, span });
            }
            Kind::LParen => {
                self.bump();
                self.newlines();
                if let Some(end) = self.eat(&Kind::RParen) {
                    return Ok(Expr {
                        kind: ExprKind::Unit,
                        span: start.join(end),
                    });
                }
                let mut value = self.expr(0, true, true)?;
                if self.eat(&Kind::Comma).is_some() {
                    let mut items = vec![value];
                    self.newlines();
                    while !self.at(&Kind::RParen) {
                        items.push(self.expr(0, true, true)?);
                        if self.eat(&Kind::Comma).is_none() {
                            break;
                        }
                        self.newlines();
                    }
                    let end = self.expect(&Kind::RParen, "')' after tuple")?;
                    return Ok(Expr {
                        kind: ExprKind::Tuple(items),
                        span: start.join(end),
                    });
                }
                let end = self.expect(&Kind::RParen, "')' after expression")?;
                value.span = start.join(end);
                return Ok(value);
            }
            Kind::LBrace => {
                let block = self.block()?;
                return Ok(Expr {
                    span: block.span,
                    kind: ExprKind::Block(block),
                });
            }
            Kind::If => return self.if_expr(multiline),
            Kind::Match => return self.match_expr(multiline),
            Kind::Loop | Kind::Label(_) => return self.loop_expr(),
            _ => return Err(self.error("expected an expression")),
        };
        Ok(Expr { kind, span: start })
    }

    fn if_expr(&mut self, multiline: bool) -> Result<Expr> {
        let expr = self.nested(|parser| parser.if_expression_inner(multiline))?;
        nesting::check(nesting::Node::Expr(&expr))?;
        Ok(expr)
    }

    fn conditional_pattern(&mut self, expected: &str) -> Result<Pattern> {
        let pattern = self.match_pattern()?;
        self.expect(&Kind::Assign, expected)?;
        self.newlines();
        Ok(pattern)
    }

    fn if_expression_inner(&mut self, multiline: bool) -> Result<Expr> {
        let start = self.bump().span;
        let pattern = if let Some(keyword) = self.eat(&Kind::Let) {
            Some((
                keyword,
                self.conditional_pattern("'=' after if let pattern")?,
            ))
        } else {
            None
        };
        let condition = self.expr(0, false, multiline)?;
        self.newlines();
        let then_block = self.block()?;
        // Only consume inter-block newlines if they lead to else, otherwise
        // they remain the separator following this expression.
        let has_else = self
            .tokens
            .as_slice()
            .iter()
            .find(|token| token.kind != Kind::Newline)
            .is_some_and(|token| token.kind == Kind::Else);
        let else_block = if has_else {
            self.newlines();
            self.bump(); // else
            self.newlines();
            Some(if self.at(&Kind::If) {
                let nested = self.if_expr(multiline)?;
                // Source sugar for else { if ... }; keep the nested expression's
                // span rather than inventing brace positions.
                Block {
                    span: nested.span,
                    statements: Vec::new(),
                    tail: Some(Box::new(nested)),
                }
            } else {
                self.block()?
            })
        } else {
            None
        };
        let end = else_block
            .as_ref()
            .map_or(then_block.span, |block| block.span);
        if let Some((keyword, pattern)) = pattern {
            let has_else = else_block.is_some();
            return Ok(Expr {
                span: start.join(end),
                kind: ExprKind::Match {
                    value: Box::new(condition),
                    style: MatchStyle::IfLet { has_else },
                    arms: vec![
                        Arm {
                            pattern,
                            guard: None,
                            body: then_block,
                        },
                        Arm {
                            pattern: Pattern {
                                kind: PatternKind::Wildcard,
                                span: keyword,
                            },
                            guard: None,
                            body: else_block.unwrap_or_else(|| Block {
                                statements: vec![],
                                tail: None,
                                span: Span {
                                    start: keyword.end,
                                    ..keyword
                                },
                            }),
                        },
                    ],
                },
            });
        }
        Ok(Expr {
            span: start.join(end),
            kind: ExprKind::If {
                condition: Box::new(condition),
                then_block,
                else_block,
            },
        })
    }

    fn match_expr(&mut self, multiline: bool) -> Result<Expr> {
        let start = self.bump().span;
        let value = self.expr(0, false, multiline)?;
        self.newlines();
        self.expect(&Kind::LBrace, "'{' before match arms")?;
        self.newlines();
        let mut arms = Vec::new();
        while !self.at(&Kind::RBrace) {
            let pattern = self.match_pattern()?;
            let guard = if self.eat(&Kind::If).is_some() {
                Some(self.expr(0, true, multiline)?)
            } else {
                None
            };
            let arrow = self.expect(&Kind::FatArrow, "'=>' after pattern")?;
            self.newlines();
            let body = if self.at(&Kind::LBrace) {
                let body = self.block()?;
                self.member_end()?;
                body
            } else {
                let tail = self.expr(0, true, false)?;
                // Give the implicit arm scope its own identity for flow and
                // cleanup, distinct from the tail's expression boundary.
                let span = arrow.join(tail.span);
                self.newlines();
                if !self.at(&Kind::RBrace) {
                    self.expect(&Kind::Comma, "',' after match arm expression")?;
                    self.newlines();
                }
                Block {
                    statements: vec![],
                    tail: Some(Box::new(tail)),
                    span,
                }
            };
            arms.push(Arm {
                pattern,
                guard,
                body,
            });
        }
        let end = self.expect(&Kind::RBrace, "'}' after match arms")?;
        Ok(Expr {
            span: start.join(end),
            kind: ExprKind::Match {
                value: Box::new(value),
                arms,
                style: MatchStyle::Arms,
            },
        })
    }

    fn at_integer_pattern(&self) -> bool {
        matches!(
            self.peek().kind,
            Kind::Int(_) | Kind::Suffixed(_, NumericType::Integer(_)) | Kind::Minus | Kind::Byte(_)
        )
    }

    fn integer_bound(&mut self) -> Result<IntegerBound> {
        let minus = self.eat(&Kind::Minus);
        let token = self.bump();
        let expression = match token.kind {
            Kind::Int(text) => number(text, false, None, token.span),
            Kind::Suffixed(text, ty @ NumericType::Integer(_)) => {
                number(text, false, Some(ty), token.span)
            }
            Kind::Byte(value) if minus.is_none() => byte_number(value, token.span),
            _ => {
                return Err(Diagnostic::new(
                    token.span,
                    "parse",
                    "expected an integer literal or scalar byte pattern bound",
                ));
            }
        };
        let ExprKind::Number(literal) = expression.kind else {
            unreachable!("integer literal")
        };
        Ok(IntegerBound {
            literal,
            negative: minus.is_some(),
            span: minus.map_or(token.span, |minus| minus.join(token.span)),
        })
    }

    fn integer_pattern(&mut self) -> Result<IntegerPattern> {
        let low = self.integer_bound()?;
        let high = if self.eat(&Kind::DotDotEq).is_some() {
            Some(self.integer_bound()?)
        } else {
            None
        };
        Ok(IntegerPattern { low, high })
    }

    fn match_pattern(&mut self) -> Result<Pattern> {
        let pattern = self.nested(Self::match_pattern_inner)?;
        nesting::check(nesting::Node::Pattern(&pattern))?;
        Ok(pattern)
    }

    fn match_pattern_inner(&mut self) -> Result<Pattern> {
        let first = self.match_atom()?;
        if !self.at(&Kind::Pipe) {
            return Ok(first);
        }
        let start = first.span;
        let mut alternatives = vec![first];
        while self.eat(&Kind::Pipe).is_some() {
            self.newlines();
            alternatives.push(self.match_atom()?);
        }
        let span = start.join(alternatives.last().unwrap().span);
        Ok(Pattern {
            kind: PatternKind::Alternatives(alternatives),
            span,
        })
    }

    fn contextual_pattern(&mut self) -> Result<BindingPattern> {
        let start = self.bump().span; // dot
        let (name, end) = self.name()?;
        if name == "_" {
            return Err(Diagnostic::new(
                start.join(end),
                "parse",
                "a contextual case needs a case name, not '_'",
            ));
        }
        if self.eat(&Kind::LBrace).is_some() {
            let path = Expr {
                kind: ExprKind::ContextualCase(name),
                span: start.join(end),
            };
            let (record, span) = self.record_pattern(path)?;
            return Ok(BindingPattern {
                kind: BindingPatternKind::Record(record),
                span,
            });
        }
        let (payload, end) = if self.eat(&Kind::LParen).is_some() {
            self.pattern_payload()?
        } else {
            (None, end)
        };
        Ok(BindingPattern {
            kind: BindingPatternKind::Constructor {
                path: ConstructorPath::Contextual(name),
                payload: payload.map(Box::new),
            },
            span: start.join(end),
        })
    }

    fn match_atom(&mut self) -> Result<Pattern> {
        if self.at(&Kind::Dot) {
            return Ok(match_binding(self.contextual_pattern()?));
        }
        if self.at(&Kind::LParen) {
            let binding = self.binding_pattern()?;
            return Ok(match_binding(binding));
        }
        if self.at_integer_pattern() {
            let integer = self.integer_pattern()?;
            return Ok(Pattern {
                span: integer.span(),
                kind: PatternKind::Integer(integer),
            });
        }
        if matches!(self.peek().kind, Kind::Var | Kind::Ref | Kind::Mut) {
            return Ok(match_binding(self.binding_pattern()?));
        }
        if matches!(self.peek().kind, Kind::True | Kind::False) {
            let token = self.bump();
            return Ok(Pattern {
                kind: PatternKind::Bool(token.kind == Kind::True),
                span: token.span,
            });
        }
        let path = self.value_path()?;
        let mut span = path.span;
        let wildcard = matches!(&path.kind, ExprKind::Name(name) if name == "_");
        if !wildcard && wildcard_path(&path) {
            return Err(Diagnostic::new(
                span,
                "parse",
                "'_' is a whole catchall, not a constructor path",
            ));
        }
        if !wildcard && self.eat(&Kind::LBrace).is_some() {
            let (record, span) = self.record_pattern(path)?;
            return Ok(Pattern {
                kind: PatternKind::Record(record),
                span,
            });
        }
        let parenthesized = !wildcard && self.eat(&Kind::LParen).is_some();
        let payload = if parenthesized {
            let (payload, end) = self.pattern_payload()?;
            span = span.join(end);
            payload
        } else {
            None
        };
        let binding = !wildcard
            && !parenthesized
            && payload.is_none()
            && matches!(path.kind, ExprKind::Name(_))
            && path.path().is_some_and(|path| path.names.len() == 1);
        Ok(Pattern {
            kind: if wildcard {
                PatternKind::Wildcard
            } else if binding {
                PatternKind::Binding {
                    name: path.path().expect("binding path").names[0].clone(),
                    mutable: false,
                }
            } else {
                PatternKind::Constructor {
                    path: ConstructorPath::Qualified(Box::new(path)),
                    payload,
                }
            },
            span,
        })
    }

    fn record_expr(&mut self, path_expr: Expr) -> Result<Expr> {
        let start = path_expr.span;
        let path = Box::new(path_expr);
        self.bump(); // {
        self.newlines();
        let mut fields = Vec::new();
        while !self.at(&Kind::RBrace) {
            let (name, span) = self.name()?;
            let value = if self.eat(&Kind::Colon).is_some() {
                self.newlines();
                self.expr(0, true, false)?
            } else {
                Expr {
                    kind: ExprKind::Name(name.clone()),
                    span,
                }
            };
            fields.push((name, value));
            self.member_end()?;
        }
        let end = self.expect(&Kind::RBrace, "'}' after record fields")?;
        Ok(Expr {
            span: start.join(end),
            kind: ExprKind::Record { path, fields },
        })
    }
}

fn match_binding(binding: BindingPattern) -> Pattern {
    Pattern {
        span: binding.span,
        kind: match binding.kind {
            BindingPatternKind::Tuple(items) => PatternKind::Tuple(items),
            BindingPatternKind::Name { name, .. } if name == "_" => PatternKind::Wildcard,
            BindingPatternKind::Name { name, mutable } => PatternKind::Binding { name, mutable },
            BindingPatternKind::Record(record) => PatternKind::Record(record),
            BindingPatternKind::Constructor { path, payload } => PatternKind::Constructor {
                path,
                payload: payload.map(|p| *p),
            },
            BindingPatternKind::Bool(value) => PatternKind::Bool(value),
            BindingPatternKind::Integer(value) => PatternKind::Integer(value),
            BindingPatternKind::Alternatives(items) => {
                PatternKind::Alternatives(items.into_iter().map(match_binding).collect())
            }
        },
    }
}

fn byte_number(value: u8, span: Span) -> Expr {
    Expr {
        kind: ExprKind::Number(NumberLiteral {
            kind: NumberKind::Byte,
            suffix: None,
            digits: value.to_string(),
            radix: 10,
        }),
        span,
    }
}

fn wildcard_path(expression: &Expr) -> bool {
    match &expression.kind {
        ExprKind::Name(name) => name == "_",
        ExprKind::Field(base, name) => name == "_" || wildcard_path(base),
        ExprKind::Bracket { base, .. } => wildcard_path(base),
        _ => false,
    }
}

fn is_path(expr: &Expr) -> bool {
    match &expr.kind {
        ExprKind::Name(_) => true,
        ExprKind::Field(base, _) | ExprKind::Bracket { base, .. } => is_path(base),
        _ => false,
    }
}

fn number(text: &str, floating: bool, suffix: Option<NumericType>, span: Span) -> Expr {
    let (radix, digits) = if let Some(digits) = text.strip_prefix("0x") {
        (16, digits)
    } else if let Some(digits) = text.strip_prefix("0b") {
        (2, digits)
    } else {
        (10, text)
    };
    Expr {
        kind: ExprKind::Number(NumberLiteral {
            kind: if floating {
                NumberKind::Float
            } else {
                NumberKind::Integer
            },
            suffix,
            digits: digits.into(),
            radix,
        }),
        span,
    }
}

// Between conjunction (3) and comparisons (5).
const BOOLEAN_NOT_BP: u8 = 4;

fn binary(kind: &Kind<'_>) -> Option<(Binary, u8)> {
    Some(match kind {
        Kind::Or => (Binary::Or, 1),
        Kind::And => (Binary::And, 3),
        Kind::Eq => (Binary::Eq, 5),
        Kind::Ne => (Binary::Ne, 5),
        Kind::Lt => (Binary::Lt, 5),
        Kind::Le => (Binary::Le, 5),
        Kind::Gt => (Binary::Gt, 5),
        Kind::Ge => (Binary::Ge, 5),
        Kind::Pipe => (Binary::BitOr, 7),
        Kind::Caret => (Binary::BitXor, 9),
        Kind::Amp => (Binary::BitAnd, 11),
        Kind::Shl => (Binary::Shl, 13),
        Kind::Shr => (Binary::Shr, 13),
        Kind::Plus => (Binary::Add, 15),
        Kind::Minus => (Binary::Sub, 15),
        Kind::Star => (Binary::Mul, 17),
        Kind::Slash => (Binary::Div, 17),
        Kind::Percent => (Binary::Rem, 17),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn named_result_annotations_preserve_omission_and_written_types() {
        let module = parse(
            "fn omitted() {}\nfn named() -> void {}\nfn structural() -> () {}\nfn bounded[origin a,origin b](value:ref[a] i64) where origin a:b {}",
            0,
        ).unwrap();
        let functions = module
            .declarations
            .iter()
            .map(|declaration| {
                let Decl::Function(function) = declaration else {
                    panic!("function")
                };
                function
            })
            .collect::<Vec<_>>();
        assert!(functions[0].result.is_none());
        assert_eq!(named(functions[1].result.as_ref().unwrap()).0, ["void"]);
        assert!(
            matches!(&functions[2].result.as_ref().unwrap().kind, TypeExprKind::Tuple(items) if items.is_empty())
        );
        assert!(functions[3].result.is_none());
        assert_eq!(functions[3].bounds.len(), 1);
        assert!(parse("type Callback=fnptr()", 0).is_err());
    }

    fn body(text: &str) -> Block {
        let module = parse(&format!("fn test() -> Int {{ {text} }}"), 0).unwrap();
        let Decl::Function(function) = module.declarations.into_iter().next().unwrap() else {
            panic!("expected function");
        };
        function.body
    }

    fn named(ty: &TypeExpr) -> (&[String], &[TypeArg]) {
        let TypeExprKind::Named { path, args } = &ty.kind else {
            panic!("expected named type: {ty:?}");
        };
        (path, args.as_deref().unwrap_or(&[]))
    }

    fn type_arg(arg: &TypeArg) -> &TypeExpr {
        let TypeArg::Type(ty) = arg else {
            panic!("expected type argument: {arg:?}");
        };
        ty
    }

    fn bin(expr: &Expr, expected: Binary) -> (&Expr, &Expr) {
        let ExprKind::Binary(op, left, right) = &expr.kind else {
            panic!("expected binary expression: {expr:?}");
        };
        assert_eq!(*op, expected);
        (left, right)
    }

    #[test]
    fn tuples_have_structural_nodes_and_grouping_has_no_extra_semantic_identity() {
        let module = parse("type T=(int,);type U=();type G=(int);fn f()->void{let (a,(b,),())=(1,(2,),());let _=((a,b),).0.1;()}", 0).unwrap();
        let Decl::Alias { ty, .. } = &module.declarations[0] else {
            panic!()
        };
        assert!(matches!(&ty.kind, TypeExprKind::Tuple(items) if items.len() == 1));
        let Decl::Alias { ty, .. } = &module.declarations[1] else {
            panic!()
        };
        assert!(matches!(&ty.kind, TypeExprKind::Tuple(items) if items.is_empty()));
        let Decl::Alias { ty, .. } = &module.declarations[2] else {
            panic!()
        };
        assert!(matches!(&ty.kind, TypeExprKind::Named { path, .. } if path == &["int"]));
        let Decl::Function(function) = &module.declarations[3] else {
            panic!()
        };
        let StmtKind::Destructure { pattern, value, .. } = &function.body.statements[0].kind else {
            panic!()
        };
        assert!(matches!(&pattern.kind, BindingPatternKind::Tuple(items) if items.len() == 3));
        assert!(matches!(&value.kind, ExprKind::Tuple(items) if items.len() == 3));
        let StmtKind::Let { value, .. } = &function.body.statements[1].kind else {
            panic!()
        };
        assert!(
            matches!(&value.kind, ExprKind::Field(base, name) if name == "1" && matches!(&base.kind, ExprKind::Field(_, name) if name == "0"))
        );
        let neutral = parse(
            "fn f()->void{let _=id[(int,(bool,),())]((1,(true,),()));()}",
            0,
        )
        .unwrap();
        let Decl::Function(function) = &neutral.declarations[0] else {
            panic!()
        };
        let StmtKind::Let { value, .. } = &function.body.statements[0].kind else {
            panic!()
        };
        let ExprKind::Call { callee, .. } = &value.kind else {
            panic!()
        };
        let ExprKind::Bracket { arguments, .. } = &callee.kind else {
            panic!()
        };
        let first = arguments.types().unwrap();
        let second = arguments.types().unwrap();
        assert!(std::ptr::eq(first, second), "type reification is cached");
        assert!(
            matches!(&first[0], TypeArg::Type(TypeExpr { kind: TypeExprKind::Tuple(items), .. }) if items.len() == 3)
        );
    }

    #[test]
    fn implementations_preserve_member_visibility_receiver_bindings_and_spans() {
        let source = "impl Counter {\n pub fn peek[origin a](self:mut[a] Counter)->ref[a] i64 { ref self.value }\n fn new()->Counter { Counter{value:0} }\n}";
        let module = parse(source, 2).unwrap();
        let Decl::Implementation {
            ty,
            functions,
            span,
            ..
        } = &module.declarations[0]
        else {
            panic!()
        };
        assert_eq!((span.start, span.end), (0, source.len()));
        assert!(
            matches!(&ty.kind, TypeExprKind::Named { path, args } if path == &["Counter"] && args.is_none())
        );
        assert_eq!(functions.len(), 2);
        assert!(functions[0].public);
        assert_eq!(functions[0].params[0].name, "self");
        assert!(!functions[0].params[0].mutable);
        assert_eq!(functions[0].parameters[0].origin().unwrap().name, "a");
        assert!(source[functions[0].span.start..functions[0].span.end].starts_with("pub fn"));
        assert!(!functions[1].public);
        assert!(functions[1].params.is_empty());
        for source in [
            "pub impl Counter {}",
            "impl Counter {struct C{}}",
            "impl Counter {@must_use fn new()->Counter{loop{}}}",
        ] {
            assert!(parse(source, 0).is_err(), "{source}");
        }
    }

    #[test]
    fn implementation_origins_and_bounds_scope_over_member_headers() {
        let source = "impl[origin data,origin short] Row[origin data] where origin data:short { pub fn read[origin out](self:ref Row[origin data])->ByteView[origin data]{self.data} }";
        let module = parse(source, 0).unwrap();
        let Decl::Implementation {
            parameters,
            bounds,
            ty,
            functions,
            span,
            ..
        } = &module.declarations[0]
        else {
            panic!()
        };
        assert_eq!(
            parameters
                .iter()
                .map(|parameter| match parameter {
                    TypeArg::Origin(origin) => origin.name.as_str(),
                    TypeArg::Type(_) | TypeArg::ConstInteger(_) =>
                        panic!("expected only origin binders"),
                })
                .collect::<Vec<_>>(),
            ["data", "short"]
        );
        assert_eq!(
            (
                bounds[0].subject.origin().unwrap().name.as_str(),
                bounds[0].requirement.origin().unwrap().name.as_str(),
            ),
            ("data", "short")
        );
        assert!(
            matches!(&ty.kind, TypeExprKind::Named { args, .. } if matches!(&args.as_ref().unwrap()[0], TypeArg::Origin(origin) if origin.name == "data"))
        );
        assert_eq!(functions[0].parameters[0].origin().unwrap().name, "out");
        assert!(functions[0].public);
        assert_eq!((span.start, span.end), (0, source.len()));
        assert!(parse("impl[T] Row[T] {}", 0).is_ok());
        assert!(parse("impl[] Row {}", 0).is_err());
    }

    #[test]
    fn aliases_preserve_public_names_target_types_and_declaration_spans() {
        let text = "pub type Buffer=List[Bytes]\ntype StaticRef=ref[static] i64\ntype Ref[origin a,origin b]=ref[a] i64 where origin a:b\nfn main()->i64{0}";
        let module = parse(text, 3).unwrap();
        let Decl::Alias {
            name,
            public,
            ty,
            span,
            ..
        } = &module.declarations[0]
        else {
            panic!()
        };
        assert_eq!(name, "Buffer");
        assert!(*public);
        assert_eq!(
            *span,
            Span {
                source: 3,
                start: 0,
                end: "pub type Buffer=List[Bytes]".len()
            }
        );
        assert!(
            matches!(&ty.kind,TypeExprKind::Named{path,args} if path==&["List"] && args.as_ref().unwrap().len()==1)
        );
        let Decl::Alias { public, ty, .. } = &module.declarations[1] else {
            panic!()
        };
        assert!(!public);
        assert!(
            matches!(&ty.kind,TypeExprKind::Reference{origin:Some(origin),exclusive:false,..} if origin.name=="static")
        );
        let Decl::Alias {
            parameters,
            bounds,
            span,
            ..
        } = &module.declarations[2]
        else {
            panic!()
        };
        assert_eq!(
            parameters
                .iter()
                .map(|origin| origin.origin().unwrap().name.as_str())
                .collect::<Vec<_>>(),
            ["a", "b"]
        );
        assert_eq!(bounds.len(), 1);
        assert_eq!(
            (
                bounds[0].subject.origin().unwrap().name.as_str(),
                bounds[0].requirement.origin().unwrap().name.as_str()
            ),
            ("a", "b")
        );
        assert_eq!(
            &text[span.start..span.end],
            "type Ref[origin a,origin b]=ref[a] i64 where origin a:b"
        );
        for invalid in ["type", "type A", "type A=", "type A=i64 type B=bool"] {
            assert!(parse(invalid, 0).is_err(), "{invalid}");
        }
    }

    #[test]
    fn loops_are_operands_and_labeled_whiles_are_statements() {
        let text = "fn f()->void{let value = 1 + 'outer: loop\n{break 'outer (2\n+ 3)}; 'scan: while ready\n{continue 'scan}}";
        let module = parse(text, 8).unwrap();
        let Decl::Function(function) = &module.declarations[0] else {
            panic!()
        };
        let StmtKind::Let { value, .. } = &function.body.statements[0].kind else {
            panic!()
        };
        let (_, right) = bin(value, Binary::Add);
        let ExprKind::Loop {
            label: Some(label),
            body: loop_body,
            ..
        } = &right.kind
        else {
            panic!()
        };
        assert_eq!(label.name, "outer");
        assert_eq!(&text[label.span.start..label.span.end], "'outer");
        assert_eq!(label.span.source, 8);
        assert_eq!(
            &text[right.span.start..right.span.end],
            "'outer: loop\n{break 'outer (2\n+ 3)}"
        );
        assert!(loop_body.tail.is_none());
        let StmtKind::Break {
            label: Some(label),
            value: Some(value),
        } = &loop_body.statements[0].kind
        else {
            panic!()
        };
        assert_eq!(label.name, "outer");
        bin(value, Binary::Add);
        let statement = &function.body.statements[1];
        let StmtKind::While {
            label: Some(label),
            body: while_body,
            ..
        } = &statement.kind
        else {
            panic!()
        };
        assert_eq!(label.name, "scan");
        assert_eq!(
            &text[statement.span.start..statement.span.end],
            "'scan: while ready\n{continue 'scan}"
        );
        assert!(
            matches!(&while_body.statements[0].kind, StmtKind::Continue { label: Some(label) } if label.name == "scan")
        );
        assert!(function.body.tail.is_none());

        let block = body("f(loop {break 1}, 2 * loop {break 3}).field?");
        assert!(matches!(block.tail.unwrap().kind, ExprKind::Try(_)));
        let block = body("while ready {break 1}"); // prohibition belongs to type checking
        assert!(matches!(
            block.statements[0].kind,
            StmtKind::While { label: None, .. }
        ));
    }

    #[test]
    fn jumps_terminate_statements_and_do_not_continue_payloads_across_newlines() {
        for source in [
            "break",
            "break 'outer",
            "continue",
            "continue 'outer",
            "return",
        ] {
            for separator in ["", "\n", ";"] {
                let block = body(&format!("{source}{separator}"));
                assert_eq!(block.statements.len(), 1, "{source}{separator}");
                assert!(block.tail.is_none());
            }
        }
        for source in ["break\n42", "break 'outer\n42"] {
            let block = body(source);
            assert!(matches!(
                block.statements[0].kind,
                StmtKind::Break { value: None, .. }
            ));
            assert!(
                matches!(block.tail.unwrap().kind, ExprKind::Number(literal) if literal.digits=="42")
            );
        }
        let block = body("break 42\n7");
        assert!(matches!(
            block.statements[0].kind,
            StmtKind::Break {
                value: Some(Expr {
                    kind: ExprKind::Number(ref literal),
                    ..
                }),
                ..
            } if literal.digits=="42"
        ));
        assert!(
            matches!(block.tail.unwrap().kind, ExprKind::Number(literal) if literal.digits=="7")
        );
        // Even in a multiline call argument, the block's jump obeys statement rules.
        let block = body("f(loop { break\n42 })");
        let ExprKind::Call { args, .. } = &block.tail.unwrap().kind else {
            panic!()
        };
        let ExprKind::Loop { body, .. } = &args[0].kind else {
            panic!()
        };
        assert!(matches!(
            body.statements[0].kind,
            StmtKind::Break { value: None, .. }
        ));
    }

    #[test]
    fn malformed_labels_and_jumps_are_rejected_without_panicking() {
        for source in [
            "'outer loop {}",
            "'outer: {}",
            "'outer: if true {}",
            "'outer:\nloop {}",
            "'outer: while {}",
            "'outer: loop",
            "break 'outer:",
            "break 'outer 'other",
            "break 1 2",
            "continue 1",
            "continue 'outer 1",
            "continue 'outer 'other",
            "f(break 1)",
            "let x = continue",
            "let x = 'outer: while true {}",
        ] {
            let text = format!("fn f()->void{{{source}}}");
            let error = parse(&text, 0).unwrap_err();
            assert_eq!(error.code, "parse", "{source}");
            assert!(error.span.end <= text.len(), "{source}");
        }
        let text = "fn f()->void{'outer: loop {while true {break 'outer f(loop {continue})}}}";
        for (end, _) in text.char_indices() {
            if let Err(error) = parse(&text[..end], 0) {
                assert!(error.span.end <= end);
            }
        }
    }

    #[test]
    fn pipes_associate_left_below_binary_operators_and_include_catch_in_the_stage() {
        let source = "fn f() { x | 1 |> parse(input: _) catch e => { return e } |> next(_) }";
        let module = parse(source, 0).unwrap();
        let Decl::Function(function) = &module.declarations[0] else {
            panic!("expected function");
        };
        let ExprKind::Pipe { input, slot, .. } = &function.body.tail.as_ref().unwrap().kind else {
            panic!("expected outer pipe");
        };
        assert_eq!(&source[slot.start..slot.end], "_");
        let ExprKind::Pipe { input, stage, slot } = &input.kind else {
            panic!("expected a left-associated pipe");
        };
        assert_eq!(&source[slot.start..slot.end], "_");
        assert!(matches!(input.kind, ExprKind::Binary(Binary::BitOr, ..)));
        assert!(matches!(stage.kind, ExprKind::Match { .. }));
    }

    #[test]
    fn a_pipe_requires_one_whole_eager_argument() {
        for invalid in [
            "value |> f()",
            "value |> _.method()",
            "value |> f(_ + 1)",
            "value |> f(_, g(_))",
            "value |> f(ready and g(_))",
            "value |> f(ready or g(_))",
            "value |> f(if ready { g(_) } else { 0 })",
            "value |> f({ g(_) })",
            "value |> f(other |> g(_))",
        ] {
            let source = format!("fn main() {{ {invalid} }}");
            let error = parse(&source, 0).unwrap_err();
            assert_eq!(error.code, "parse", "{invalid}");
            assert!(error.message.contains("pipe stage requires"), "{invalid}");
        }
    }

    #[test]
    fn comparisons_require_grouping_and_unsupported_pipe_forms_still_diagnose() {
        for expression in [
            "a < b < c",
            "a == b != c",
            "a < b == c",
            "a == b > c",
            "a <= b & c >= d",
            "a |> f",
            "|x| x",
        ] {
            let source = format!("fn f()->bool{{{expression}}}");
            let error = parse(&source, 0).unwrap_err();
            assert_eq!(error.code, "parse", "{expression}");
            if !expression.contains('|') {
                assert!(
                    error.message.starts_with("comparisons do not chain"),
                    "{expression}: {error:?}"
                );
            }
        }
        for expression in [
            "(a < b) == c",
            "a == (b > c)",
            "a < b and c >= d",
            "a < b or c == d",
        ] {
            body(expression);
        }
    }

    #[test]
    fn precedence_associativity_and_suffixes() {
        let block = body("not a or b and c == d + e * f");
        let (not, and) = bin(block.tail.as_ref().unwrap(), Binary::Or);
        assert!(matches!(not.kind, ExprKind::Unary(Unary::Not, _)));
        let (_, eq) = bin(and, Binary::And);
        let (_, add) = bin(eq, Binary::Eq);
        let (_, mul) = bin(add, Binary::Add);
        bin(mul, Binary::Mul);

        let block = body("a or b and c < d | e ^ f & g << h + i * ~j");
        let (_, and) = bin(block.tail.as_ref().unwrap(), Binary::Or);
        let (_, comparison) = bin(and, Binary::And);
        let (_, or) = bin(comparison, Binary::Lt);
        let (_, xor) = bin(or, Binary::BitOr);
        let (_, and) = bin(xor, Binary::BitXor);
        let (_, shift) = bin(and, Binary::BitAnd);
        let (_, add) = bin(shift, Binary::Shl);
        let (_, mul) = bin(add, Binary::Add);
        let (_, complement) = bin(mul, Binary::Mul);
        assert!(matches!(complement.kind, ExprKind::Unary(Unary::BitNot, _)));

        let block = body("deref p & 7");
        assert!(matches!(
            bin(block.tail.as_ref().unwrap(), Binary::BitAnd).0.kind,
            ExprKind::Deref(_)
        ));
        let block = body("~f().field?");
        assert!(
            matches!(&block.tail.unwrap().kind, ExprKind::Unary(Unary::BitNot, inner) if matches!(inner.kind, ExprKind::Try(_)))
        );
        let block = body("a << b >> c");
        bin(
            bin(block.tail.as_ref().unwrap(), Binary::Shr).0,
            Binary::Shl,
        );

        let block = body("a - b - c");
        let (left, _) = bin(block.tail.as_ref().unwrap(), Binary::Sub);
        bin(left, Binary::Sub);

        let block = body("-f().field?");
        let ExprKind::Unary(Unary::Neg, inner) = &block.tail.unwrap().kind else {
            panic!()
        };
        let ExprKind::Try(field) = &inner.kind else {
            panic!()
        };
        let ExprKind::Field(call, name) = &field.kind else {
            panic!()
        };
        assert_eq!(name, "field");
        assert!(matches!(call.kind, ExprKind::Call { .. }));
    }

    #[test]
    fn infix_continuations_do_not_consume_the_next_statement() {
        let block = body("let x = 1 +\n# continuation\n2 *\n3\nx");
        let [statement] = block.statements.as_slice() else {
            panic!("expected one declaration");
        };
        let StmtKind::Let { value, .. } = &statement.kind else {
            panic!("expected a binding");
        };
        assert!(
            matches!(&value.kind, ExprKind::Binary(Binary::Add, _, right)
            if matches!(right.kind, ExprKind::Binary(Binary::Mul, ..)))
        );
        assert!(matches!(block.tail.unwrap().kind, ExprKind::Name(name) if name == "x"));
        assert!(parse("fn f()->i64 { 1\n+ 2 }", 0).is_err());
        assert!(parse("fn f()->i64 { 1 +;\n2 }", 0).is_err());
    }

    #[test]
    fn newlines_separate_statements_not_lists_and_semicolons_discard_tails() {
        let block = body(
            "\nlet limit: Int = 3\nvar x = 0\nwhile x < limit {\nx = x + 1\n}\nf(\nx,\n(1\n+ 2),\n)\n{ x }\n",
        );
        assert_eq!(block.statements.len(), 4);
        let StmtKind::While {
            body: loop_block, ..
        } = &block.statements[2].kind
        else {
            panic!()
        };
        assert!(matches!(
            loop_block.statements[0].kind,
            StmtKind::Assign { .. }
        ));
        assert!(matches!(
            block.statements[3].kind,
            StmtKind::Expr(Expr {
                kind: ExprKind::Call { .. },
                ..
            })
        ));
        assert!(matches!(block.tail.unwrap().kind, ExprKind::Block(_)));
        assert!(body("1;\n").tail.is_none());
        assert!(body("1\n").tail.is_some());
        let block = body("return\n");
        assert!(matches!(
            block.statements[0].kind,
            StmtKind::Return(Expr {
                kind: ExprKind::Unit,
                ..
            })
        ));
    }

    #[test]
    fn records_enums_bindings_imports_matches_and_typed_calls() {
        let text = r#"import "rows.vro"
pub struct Entry {
    pub
    index: rows.Index
    values: List[Result[Int, Error]],
}
pub enum Event {
    Empty,
    Data(Entry)
}
pub fn handle(var
    state: rows.Index, items: List[Int], event: Event, var
    delta: i64) -> Result[Int, Error] {
    let entry: Entry = rows.Entry{index: state, values: items}
    state.offset = 1
    match entry.read(move items)? {
        Ok(x) => { Event.Data(x) },
        Err(_) => { Event.Empty() }
        Event.Empty => { () }
    }
}
"#;
        let module = parse(text, 4).unwrap();
        assert_eq!(module.imports[0].path, ImportPath::File("rows.vro".into()));
        let Decl::Record {
            fields,
            public,
            parameters: origins,
            bounds,
            ..
        } = &module.declarations[0]
        else {
            panic!()
        };
        assert!(*public);
        assert!(origins.is_empty());
        assert!(bounds.is_empty());
        assert!(fields[0].public);
        assert!(!fields[1].public);
        assert!(text[fields[0].span.start..fields[0].span.end].starts_with("pub\n"));
        assert_eq!(named(&fields[0].ty).0, ["rows", "Index"]);
        assert_eq!(named(type_arg(&named(&fields[1].ty).1[0])).1.len(), 2);
        let Decl::Enum {
            variants,
            public,
            parameters: origins,
            bounds,
            ..
        } = &module.declarations[1]
        else {
            panic!()
        };
        assert!(*public);
        assert!(origins.is_empty());
        assert!(bounds.is_empty());
        assert!(matches!(variants[0].payload, VariantPayload::Unit));
        let VariantPayload::Positional(payload) = &variants[1].payload else {
            panic!("expected a positional variant");
        };
        assert_eq!(named(payload).0, ["Entry"]);
        let Decl::Function(function) = &module.declarations[2] else {
            panic!()
        };
        assert!(function.public);
        assert_eq!(
            function
                .params
                .iter()
                .map(|p| p.mutable)
                .collect::<Vec<_>>(),
            [true, false, false, true]
        );
        assert!(function.parameters.is_empty());
        assert!(function.bounds.is_empty());
        assert_eq!(named(function.result.as_ref().unwrap()).1.len(), 2);
        let StmtKind::Let {
            value, annotation, ..
        } = &function.body.statements[0].kind
        else {
            panic!()
        };
        assert!(annotation.is_some());
        let ExprKind::Record { path, fields } = &value.kind else {
            panic!()
        };
        assert_eq!(path.path().unwrap().names, ["rows", "Entry"]);
        assert_eq!(fields.len(), 2);
        assert!(matches!(
            function.body.statements[1].kind,
            StmtKind::Assign { .. }
        ));
        let ExprKind::Match { value, arms, .. } = &function.body.tail.as_ref().unwrap().kind else {
            panic!()
        };
        let ExprKind::Try(call) = &value.kind else {
            panic!()
        };
        let ExprKind::Call { args, .. } = &call.kind else {
            panic!()
        };
        assert!(matches!(args[0].kind, ExprKind::Move(_)));
        assert_eq!(arms.len(), 3);
        let PatternKind::Constructor {
            payload: Some(payload),
            ..
        } = &arms[1].pattern.kind
        else {
            panic!()
        };
        assert!(
            matches!(&payload.kind, BindingPatternKind::Name { name, mutable: false } if name == "_")
        );
        let PatternKind::Constructor { path, payload } = &arms[2].pattern.kind else {
            panic!()
        };
        let ConstructorPath::Qualified(path) = path else {
            panic!()
        };
        assert_eq!(path.path().unwrap().names, ["Event", "Empty"]);
        assert!(payload.is_none());
        assert_eq!(
            &text[function.span.start..function.span.end],
            text[text.find("pub fn").unwrap()..].trim_end()
        );
        assert_eq!(value.span.source, 4);
    }

    #[test]
    fn record_constructor_shorthand_uses_normal_names_and_identifier_spans() {
        for fields in [
            "value, other: 2",
            "value\nother: 2,",
            "value, # kept\nother: 2",
        ] {
            let source = format!("fn f()->void{{items.Holder[i64]{{{fields}}}}}");
            let module = parse(&source, 3).unwrap();
            let Decl::Function(function) = &module.declarations[0] else {
                panic!("function");
            };
            let ExprKind::Record { path, fields } = &function.body.tail.as_ref().unwrap().kind
            else {
                panic!("record constructor");
            };
            assert_eq!(path.path().unwrap().names, ["items", "Holder"]);
            assert_eq!(
                fields
                    .iter()
                    .map(|(name, _)| name.as_str())
                    .collect::<Vec<_>>(),
                ["value", "other"]
            );
            let value = &fields[0].1;
            assert!(matches!(&value.kind, ExprKind::Name(name) if name == "value"));
            assert_eq!(value.span.source, 3);
            assert_eq!(&source[value.span.start..value.span.end], "value");
            assert!(matches!(fields[1].1.kind, ExprKind::Number(_)));
        }
        for fields in ["value other", "value.other", "value = 2", "value:"] {
            assert!(parse(&format!("fn f()->void{{Holder{{{fields}}}}}"), 0).is_err());
        }
    }

    #[test]
    fn record_bindings_preserve_written_order_aliases_and_member_spans() {
        let text = "fn f()->i64{var mod.Pair[origin a,origin static]{\nright:_,\nleft:local,\n}=move owner;local}";
        let module = parse(text, 0).unwrap();
        let Decl::Function(function) = &module.declarations[0] else {
            panic!("function");
        };
        let parsed = &function.body;
        let StmtKind::Destructure {
            pattern,
            mutable,
            value,
            ..
        } = &parsed.statements[0].kind
        else {
            panic!("record binding")
        };
        let BindingPatternKind::Record(RecordPattern { path, fields }) = &pattern.kind else {
            panic!("record pattern");
        };
        let applied = path.path().unwrap();
        assert_eq!(applied.names, ["mod", "Pair"]);
        let application = &applied.applications[0];
        assert_eq!(application.prefix, 2);
        assert_eq!(
            application
                .arguments
                .iter()
                .map(|argument| argument.origin().unwrap().name.as_str())
                .collect::<Vec<_>>(),
            ["a", "static"]
        );
        assert_eq!(
            &text[path.span.start..path.span.end],
            "mod.Pair[origin a,origin static]"
        );
        assert!(*mutable);
        assert_eq!(
            fields
                .iter()
                .map(|field| {
                    let RecordPatternField::Field {
                        name,
                        pattern,
                        span,
                    } = field
                    else {
                        panic!("named field")
                    };
                    let BindingPatternKind::Name { name: binding, .. } = &pattern.kind else {
                        panic!("leaf")
                    };
                    (name.as_str(), binding.as_str(), &text[span.start..span.end])
                })
                .collect::<Vec<_>>(),
            [("right", "_", "right:_"), ("left", "local", "left:local")]
        );
        assert!(matches!(value.kind, ExprKind::Move(_)));
    }

    #[test]
    fn nested_references_and_heterogeneous_type_arguments_preserve_spans() {
        let text = "fn f[origin a](x: mut[a] ref mut rows.Item, y: Slice[origin a, List[Result[ref Item, E]]]) -> ByteView[origin _] {}";
        let module = parse(text, 5).unwrap();
        let Decl::Function(function) = &module.declarations[0] else {
            panic!()
        };
        let ty = function.params[0].ty.as_ref().unwrap();
        assert_eq!(
            &text[ty.span.start..ty.span.end],
            "mut[a] ref mut rows.Item"
        );
        let TypeExprKind::Reference {
            origin: Some(origin),
            exclusive: true,
            referent,
        } = &ty.kind
        else {
            panic!()
        };
        assert_eq!(origin.name, "a");
        assert_eq!(origin.span.source, 5);
        assert_eq!(&text[origin.span.start..origin.span.end], "a");
        let TypeExprKind::Reference {
            origin: None,
            exclusive: false,
            referent,
        } = &referent.kind
        else {
            panic!()
        };
        let TypeExprKind::Reference {
            origin: None,
            exclusive: true,
            referent,
        } = &referent.kind
        else {
            panic!()
        };
        assert_eq!(named(referent).0, ["rows", "Item"]);
        let (path, args) = named(function.params[1].ty.as_ref().unwrap());
        assert_eq!(path, ["Slice"]);
        assert!(matches!(&args[0], TypeArg::Origin(origin) if origin.name == "a"));
        let (path, args) = named(type_arg(&args[1]));
        assert_eq!(path, ["List"]);
        let (path, args) = named(type_arg(&args[0]));
        assert_eq!(path, ["Result"]);
        assert!(matches!(
            type_arg(&args[0]).kind,
            TypeExprKind::Reference { .. }
        ));
        assert_eq!(named(type_arg(&args[1])).0, ["E"]);
        assert!(
            matches!(&named(function.result.as_ref().unwrap()).1[0], TypeArg::Origin(origin) if origin.name == "_")
        );
    }

    #[test]
    fn function_origin_headers_treat_newlines_as_whitespace_until_body() {
        let text = "pub\nfn\nchoose\n[\norigin a,\norigin b,\norigin out,\n]\n(\nvar\nleft\n:\nmut[a]\n\n\nrows\n.\nItem,\nright: ByteView\n[\norigin b\n],\n)\n->\nByteView\n[\norigin out\n]\nwhere\norigin\na\n:\nout,\norigin b:\nout,\n{\nmut deref left\n}";
        let module = parse(text, 8).unwrap();
        let Decl::Function(function) = &module.declarations[0] else {
            panic!()
        };
        assert!(function.public);
        assert_eq!(function.name, "choose");
        assert_eq!(
            function
                .parameters
                .iter()
                .map(|o| o.origin().unwrap().name.as_str())
                .collect::<Vec<_>>(),
            ["a", "b", "out"]
        );
        assert_eq!(
            function
                .bounds
                .iter()
                .map(|b| (
                    b.subject.origin().unwrap().name.as_str(),
                    b.requirement.origin().unwrap().name.as_str()
                ))
                .collect::<Vec<_>>(),
            [("a", "out"), ("b", "out")]
        );
        assert!(function.params[0].mutable);
        assert_eq!(named(function.result.as_ref().unwrap()).0, ["ByteView"]);
        assert_eq!(&text[function.span.start..function.span.end], text);
        let ExprKind::Borrow {
            exclusive: true,
            place,
        } = &function.body.tail.as_ref().unwrap().kind
        else {
            panic!()
        };
        assert!(matches!(place.kind, ExprKind::Deref(_)));

        let compact = "fn choose[origin a,origin b,origin out](left: ByteView[origin a], right: ByteView[origin b]) -> ByteView[origin out] where origin a:out, origin b:out { left }";
        assert!(parse(compact, 0).is_ok());
    }

    #[test]
    fn must_use_attributes_preserve_nominal_visibility_and_spans() {
        let text = "@must_use\n# λ\npub struct Ticket{}\n@must_use enum Ack{Empty}\n# [other] not an attribute\nstruct Plain{}";
        let module = parse(text, 7).unwrap();
        assert_eq!(module.declarations.len(), 3);
        let Decl::Record {
            public,
            must_use,
            span,
            ..
        } = &module.declarations[0]
        else {
            panic!()
        };
        assert!(*public && *must_use);
        assert_eq!(span.source, 7);
        assert_eq!(
            &text[span.start..span.end],
            "@must_use\n# λ\npub struct Ticket{}"
        );
        let Decl::Enum {
            public,
            must_use,
            span,
            ..
        } = &module.declarations[1]
        else {
            panic!()
        };
        assert!(!*public && *must_use);
        assert_eq!(&text[span.start..span.end], "@must_use enum Ack{Empty}");
        let Decl::Record { must_use, .. } = &module.declarations[2] else {
            panic!()
        };
        assert!(!*must_use);
    }

    #[test]
    fn nominal_origin_headers_preserve_names_bounds_and_spans() {
        for text in [
            "pub struct Entry[origin a,origin b] where origin a:b { field:ByteView[origin a]\nother:ByteView[origin b] }\nenum Choice[origin a] where origin a:static { Good(ByteView[origin a]), Empty }",
            "pub\nstruct\nEntry\n[\norigin a,\norigin b,\n]\nwhere\norigin a\n:\nb,\n{ field:ByteView[origin a]\nother:ByteView[origin b] }\nenum\nChoice\n[\norigin a,\n]\nwhere\norigin a\n:\nstatic,\n{ Good(ByteView[origin a]), Empty }",
        ] {
            let module = parse(text, 6).unwrap();
            assert_eq!(module.declarations.len(), 2);
            let check_origin = |origin: &OriginExpr, expected: &str, marked| {
                assert_eq!(origin.name, expected);
                assert_eq!(origin.span.source, 6);
                let slice = &text[origin.span.start..origin.span.end];
                if marked {
                    assert_eq!(slice, format!("origin {expected}"));
                } else {
                    assert_eq!(slice, expected);
                }
            };
            let Decl::Record {
                name,
                public,
                parameters: origins,
                bounds,
                fields,
                span,
                ..
            } = &module.declarations[0]
            else {
                panic!()
            };
            assert_eq!(name, "Entry");
            assert!(*public);
            assert_eq!(origins.len(), 2);
            check_origin(origins[0].origin().unwrap(), "a", true);
            check_origin(origins[1].origin().unwrap(), "b", true);
            assert_eq!(bounds.len(), 1);
            check_origin(bounds[0].subject.origin().unwrap(), "a", true);
            check_origin(bounds[0].requirement.origin().unwrap(), "b", false);
            assert_eq!(fields.len(), 2);
            for (field, origin_name) in fields.iter().zip(["a", "b"]) {
                let (path, args) = named(&field.ty);
                assert_eq!(path, ["ByteView"]);
                assert_eq!(args.len(), 1);
                let TypeArg::Origin(origin) = &args[0] else {
                    panic!()
                };
                check_origin(origin, origin_name, true);
                assert_eq!(
                    &text[field.span.start..field.span.end],
                    format!("{}:ByteView[origin {origin_name}]", field.name)
                );
            }
            assert_eq!(fields[0].name, "field");
            assert_eq!(fields[1].name, "other");
            assert_eq!(span.source, 6);
            assert_eq!(span.start, 0);
            assert_eq!(&text[span.end..span.end + 1], "\n");

            let Decl::Enum {
                name,
                public,
                parameters: origins,
                bounds,
                variants,
                span,
                ..
            } = &module.declarations[1]
            else {
                panic!()
            };
            assert_eq!(name, "Choice");
            assert!(!public);
            assert_eq!(origins.len(), 1);
            check_origin(origins[0].origin().unwrap(), "a", true);
            assert_eq!(bounds.len(), 1);
            check_origin(bounds[0].subject.origin().unwrap(), "a", true);
            check_origin(bounds[0].requirement.origin().unwrap(), "static", false);
            assert_eq!(variants.len(), 2);
            assert_eq!(variants[0].name, "Good");
            let VariantPayload::Positional(payload) = &variants[0].payload else {
                panic!("expected a positional variant");
            };
            assert_eq!(
                &text[payload.span.start..payload.span.end],
                "ByteView[origin a]"
            );
            assert!(matches!(&named(payload).1[0], TypeArg::Origin(o) if o.name == "a"));
            assert_eq!(variants[1].name, "Empty");
            assert!(matches!(variants[1].payload, VariantPayload::Unit));
            assert_eq!(span.source, 6);
            assert!(text[span.start..].starts_with("enum"));
            assert_eq!(span.end, text.len());
        }
        for text in ["struct Item[origin a] {}", "enum Item[origin a] {}"] {
            assert!(parse(text, 0).is_ok(), "{text}");
        }
    }

    #[test]
    fn nominal_headers_reject_malformed_syntax() {
        for text in [
            "struct Entry[] {}",
            "struct Entry[origin a 'b] {}",
            "enum Choice[origin a {}",
            "struct Entry[origin a] where {}",
            "enum Choice[origin a] where origin a {}",
            "struct Entry[origin a] where origin a: {}",
            "enum Choice[origin a] where origin a:b origin b:static {}",
            "struct Entry[origin a]; {}",
            "enum Choice[origin a] where origin a:static",
            "struct Entry[origin a] { field\n:ByteView[origin a] }",
            "enum Choice[origin a] { Good\n(ByteView[origin a]) }",
        ] {
            let error = parse(text, 7).unwrap_err();
            assert_eq!(error.code, "parse", "{text}");
            assert_eq!(error.span.source, 7, "{text}");
            assert!(
                error.span.start <= error.span.end && error.span.end <= text.len(),
                "{text}"
            );
        }
    }

    #[test]
    fn retired_syntax_is_rejected() {
        for source in [
            "fn f() { a && b }",
            "fn f() { a || b }",
            "fn f() { &&value }",
            "type Nested = &&i64",
            "type Old = &i64",
            "type Old = &mut i64",
            "fn f() { &value }",
            "fn f() { &mut value }",
            "fn f() { !flag }",
            "fn f() { *pointer }",
        ] {
            assert!(parse(source, 0).is_err(), "{source}");
        }
    }

    #[test]
    fn negation_and_inequality_precedence() {
        let expr = body("not a != b and not c or d").tail.unwrap();
        let (conjunction, _) = bin(&expr, Binary::Or);
        let (expr, right) = bin(conjunction, Binary::And);
        assert!(matches!(right.kind, ExprKind::Unary(Unary::Not, _)));
        let error = parse("fn f(a: bool, b: bool) -> bool { a == not b }", 0).unwrap_err();
        assert!(error.message.contains("parenthesize 'not'"));
        let block = body("a == (not b)");
        let (_, grouped) = bin(block.tail.as_ref().unwrap(), Binary::Eq);
        assert!(matches!(grouped.kind, ExprKind::Unary(Unary::Not, _)));
        let ExprKind::Unary(Unary::Not, operand) = &expr.kind else {
            panic!("negation");
        };
        assert!(matches!(operand.kind, ExprKind::Binary(Binary::Ne, ..)));
    }

    #[test]
    fn deref_binds_more_tightly_than_multiplication() {
        let block = body("deref p * 2");
        let ExprKind::Binary(Binary::Mul, left, _) = block.tail.unwrap().kind else {
            panic!("multiplication");
        };
        assert!(matches!(left.kind, ExprKind::Deref(_)));
    }

    #[test]
    fn borrow_and_deref_prefixes_bind_below_suffixes_above_binary_operators() {
        let block = body("mut deref get().field + deref other * factor");
        let (borrow, product) = bin(block.tail.as_ref().unwrap(), Binary::Add);
        let ExprKind::Borrow {
            exclusive: true,
            place,
        } = &borrow.kind
        else {
            panic!()
        };
        let ExprKind::Deref(field) = &place.kind else {
            panic!()
        };
        let ExprKind::Field(call, name) = &field.kind else {
            panic!()
        };
        assert_eq!(name, "field");
        assert!(matches!(call.kind, ExprKind::Call { .. }));
        assert!(matches!(
            bin(product, Binary::Mul).0.kind,
            ExprKind::Deref(_)
        ));

        let block = body(
            "deref slot = ref ref value\n(deref slot).field = deref other\n(deref slot).method()",
        );
        let StmtKind::Assign { target, value, .. } = &block.statements[0].kind else {
            panic!()
        };
        assert!(matches!(target.kind, ExprKind::Deref(_)));
        let ExprKind::Borrow {
            exclusive: false,
            place,
        } = &value.kind
        else {
            panic!()
        };
        assert!(matches!(
            place.kind,
            ExprKind::Borrow {
                exclusive: false,
                ..
            }
        ));
        let StmtKind::Assign { target, .. } = &block.statements[1].kind else {
            panic!()
        };
        let ExprKind::Field(base, _) = &target.kind else {
            panic!()
        };
        assert!(matches!(base.kind, ExprKind::Deref(_)));
        assert!(matches!(
            block.tail.as_ref().unwrap().kind,
            ExprKind::Call { .. }
        ));
    }

    #[test]
    fn nested_reference_types_preserve_each_prefix_span() {
        for ty in [
            "ref ref Item",
            "ref ref ref Item",
            "ref ref ref ref Item",
            "ref mut[a] Item",
            "mut[a] ref ref Item",
        ] {
            let source = format!("type Nested[origin a] = {ty}");
            let module = parse(&source, 7).unwrap();
            let Decl::Alias {
                ty: mut referent, ..
            } = module.declarations.into_iter().next().unwrap()
            else {
                panic!("alias")
            };
            for (offset, word) in ty
                .split_whitespace()
                .take_while(|word| *word != "Item")
                .scan(0, |offset, word| {
                    let result = (*offset, word);
                    *offset += word.len() + 1;
                    Some(result)
                })
            {
                let start = source.len() - ty.len() + offset;
                assert_eq!(
                    referent.span,
                    Span {
                        source: 7,
                        start,
                        end: source.len()
                    }
                );
                let TypeExprKind::Reference {
                    origin,
                    exclusive,
                    referent: inner,
                } = referent.kind
                else {
                    panic!("reference")
                };
                assert_eq!(exclusive, word.starts_with("mut"));
                assert_eq!(
                    origin.map(|origin| origin.name),
                    word.ends_with("[a]").then(|| "a".into())
                );
                referent = *inner;
            }
            assert_eq!(&source[referent.span.start..referent.span.end], "Item");
        }
        // Constructor patterns use the same application/type grammar, not a
        // separate reference-pattern syntax.
        assert!(parse("fn f(x: ref ref Item)->ref ref Item{let Wrap[ref ref Item]{value: binding}=x;match x{Wrap[ref ref Item].Some(value)=>{value}}}", 0).is_ok());
    }

    #[test]
    fn nested_borrow_prefixes_preserve_spans_postfix_and_logical_precedence() {
        for expression in [
            "ref ref value",
            "ref ref ref value",
            "ref ref ref ref value",
            "ref mut deref slot",
            "ref ref get().field",
            "mut ref ref value",
        ] {
            let source = format!("fn f()->void{{{expression}}}");
            let module = parse(&source, 7).unwrap();
            let Decl::Function(function) = &module.declarations[0] else {
                panic!("function")
            };
            let mut value = function.body.tail.as_ref().unwrap().as_ref();
            for (index, word) in expression
                .split_whitespace()
                .take_while(|word| matches!(*word, "ref" | "mut"))
                .enumerate()
            {
                let start = source.len() - 1 - expression.len() + index * 4;
                assert_eq!(
                    value.span,
                    Span {
                        source: 7,
                        start,
                        end: source.len() - 1
                    }
                );
                let ExprKind::Borrow { exclusive, place } = &value.kind else {
                    panic!("borrow")
                };
                assert_eq!(*exclusive, word == "mut");
                value = place;
            }
            if expression.ends_with(".field") {
                assert!(matches!(value.kind, ExprKind::Field(_, _)));
            }
        }
        let block = body("a and ref ref value or b");
        let (left, _) = bin(block.tail.as_ref().unwrap(), Binary::Or);
        let (_, right) = bin(left, Binary::And);
        let ExprKind::Borrow { place, .. } = &right.kind else {
            panic!("borrow")
        };
        assert!(matches!(
            place.kind,
            ExprKind::Borrow {
                exclusive: false,
                ..
            }
        ));
        assert!(matches!(
            bin(body("a and ref value").tail.as_ref().unwrap(), Binary::And)
                .1
                .kind,
            ExprKind::Borrow { .. }
        ));
        for expression in [
            "ref ref ",
            "ref mut ",
            "a and ",
            "a and || b",
            "ref ref\nvalue",
        ] {
            assert!(
                parse(&format!("fn f()->void{{{expression}}}"), 0).is_err(),
                "{expression}"
            );
        }
        for ty in ["ref &", "ref mut", "ref &'a", "ref mut 'a Item"] {
            assert!(parse(&format!("type Bad = {ty}"), 0).is_err(), "{ty}");
        }
    }

    #[test]
    fn reference_prefixes_do_not_change_expression_newline_or_semicolon_rules() {
        let block = body("ref value\nderef reference\n");
        assert_eq!(block.statements.len(), 1);
        assert!(matches!(
            block.statements[0].kind,
            StmtKind::Expr(Expr {
                kind: ExprKind::Borrow { .. },
                ..
            })
        ));
        assert!(matches!(block.tail.unwrap().kind, ExprKind::Deref(_)));
        assert!(body("ref value;\n").tail.is_none());
        assert!(body("deref reference;\n").tail.is_none());
        assert!(matches!(
            body("(mut\n\nderef reference)").tail.unwrap().kind,
            ExprKind::Borrow {
                exclusive: true,
                ..
            }
        ));
        let block = body("a and ref value");
        assert!(matches!(
            bin(block.tail.as_ref().unwrap(), Binary::And).1.kind,
            ExprKind::Borrow { .. }
        ));
        let block = body("a\nref ref b");
        assert_eq!(block.statements.len(), 1);
        assert!(matches!(
            block.statements[0].kind,
            StmtKind::Expr(Expr {
                kind: ExprKind::Name(_),
                ..
            })
        ));
        assert!(matches!(block.tail.unwrap().kind, ExprKind::Borrow { .. }));
        assert!(body("ref ref value;\n").tail.is_none());
        assert!(matches!(
            body("(ref ref\nvalue)").tail.unwrap().kind,
            ExprKind::Borrow { .. }
        ));
        for expression in ["ref\nvalue", "mut \nvalue", "*\nreference"] {
            assert!(
                parse(&format!("fn f() -> void {{ {expression} }}"), 0).is_err(),
                "{expression}"
            );
        }
    }

    #[test]
    fn call_origin_arguments_preserve_order_spans_and_list_continuations() {
        let source = "fn f()->void{module.forward[\norigin a,\norigin _,\norigin static,\n](1)}";
        let program = parse(source, 0).unwrap();
        let Decl::Function(function) = &program.declarations[0] else {
            panic!("function")
        };
        let expression = function.body.tail.as_ref().unwrap();
        let ExprKind::Call { callee, args, .. } = &expression.kind else {
            panic!("specialized call")
        };
        let ExprKind::Bracket { base, arguments } = &callee.kind else {
            panic!("applied function")
        };
        let origins = arguments
            .types()
            .unwrap()
            .iter()
            .map(|argument| argument.origin().unwrap())
            .collect::<Vec<_>>();
        assert!(matches!(base.kind,ExprKind::Field(_,ref name) if name=="forward"));
        assert_eq!(
            origins
                .iter()
                .map(|origin| origin.name.as_str())
                .collect::<Vec<_>>(),
            ["a", "_", "static"]
        );
        for origin in origins {
            assert_eq!(
                &source[origin.span.start..origin.span.end],
                format!("origin {}", origin.name)
            );
        }
        assert_eq!(args.len(), 1);
        assert_eq!(
            &source[expression.span.start..expression.span.end],
            "module.forward[\norigin a,\norigin _,\norigin static,\n](1)"
        );
        assert!(parse("fn f()->void{(g[origin static]\n(1))}", 0).is_ok());
        let separated = body("g[origin static]\n(x)");
        assert!(matches!(
            &separated.statements[0].kind,
            StmtKind::Expr(Expr {
                kind: ExprKind::Bracket { .. },
                ..
            })
        ));
        assert!(matches!(&separated.tail.unwrap().kind,ExprKind::Name(name) if name=="x"));
    }

    #[test]
    fn value_type_applications_preserve_nested_types_and_newline_boundaries() {
        let text = "replace[\nResult[Bytes,IoError],\n](slot,Ok(Bytes.new()))";
        let source = format!("fn f()->void{{{text}}}");
        let Decl::Function(function) = parse(&source, 0).unwrap().declarations.remove(0) else {
            panic!("function")
        };
        let expression = function.body.tail.unwrap();
        let ExprKind::Call { callee, .. } = &expression.kind else {
            panic!("call")
        };
        let path = callee.path().unwrap();
        let [TypeArg::Type(ty)] = path.arguments(1, callee.span).unwrap().unwrap() else {
            panic!("type argument")
        };
        assert!(
            matches!(&ty.kind, TypeExprKind::Named { path, args } if path == &["Result"] && args.as_ref().unwrap().len() == 2)
        );
        assert_eq!(&source[ty.span.start..ty.span.end], "Result[Bytes,IoError]");
        assert!(parse("fn f()->void{(replace[i64]\n(x,1))}", 0).is_ok());
        assert!(parse("fn f()->void{replace[i64][i64](x,1)}", 0).is_ok());
    }

    #[test]
    fn empty_applications_remain_distinct_from_absent_arguments() {
        let module = parse("fn f(x:Holder,y:Holder[])->void{g[]()}", 0).unwrap();
        let Decl::Function(function) = &module.declarations[0] else {
            panic!("function")
        };
        assert!(matches!(
            &function.params[0].ty.as_ref().unwrap().kind,
            TypeExprKind::Named { args: None, .. }
        ));
        assert!(matches!(&function.params[1].ty.as_ref().unwrap().kind,
            TypeExprKind::Named { args: Some(args), .. } if args.is_empty()));
        let ExprKind::Call { callee, .. } = &function.body.tail.as_ref().unwrap().kind else {
            panic!("call")
        };
        assert_eq!(
            callee
                .path()
                .unwrap()
                .arguments(1, callee.span)
                .unwrap()
                .unwrap()
                .len(),
            0
        );
    }

    #[test]
    fn retired_parameter_modes_reject_at_the_source_boundary() {
        for prefix in [
            "move", "move mut", "mut move", "read", "take", "var mut", "var ref", "mut", "ref",
            "mut[a]", "ref[a]",
        ] {
            let text = format!("fn f({prefix} x:i64)->void{{}}");
            assert_eq!(parse(&text, 0).unwrap_err().code, "parse", "{text}");
        }
    }

    #[test]
    fn origin_syntax_rejects_unimplemented_or_incomplete_forms() {
        for text in [
            "fn f[]() -> void {}",
            "fn f() -> void where {}",
            "fn f() -> void where origin a {}",
            "fn f() -> void where origin a: {}",
            "fn f() -> void where origin a:b origin c:d {}",
            "fn f(x:ref &) -> void {}",
            "fn f(x: mut 'a Item) -> void {}",
            "fn f['a](x:ref[a] i64) {}",
            "fn f(x:ByteView['static]) {}",
            "fn f(x:ref['static] i64) {}",
            "fn f(){g['static]()}",
            "fn f[origin a,origin b]() where origin a: origin b {}",
        ] {
            assert!(parse(text, 0).is_err(), "{text}");
        }
        // The parser preserves nominal origin applications; their support and
        // origin relationships are deliberately decided by the checker.
        assert!(parse("fn f(x: Custom[origin a]) -> Custom[origin static] {}", 0).is_ok());
        let text = "fn f[origin a](x: mut List[ref[a] Item]) -> ByteView[origin a] where origin a:a { mut deref x }";
        for (end, _) in text.char_indices() {
            if let Err(error) = parse(&text[..end], 0) {
                assert!(error.span.end <= end);
            }
        }
    }

    #[test]
    fn conditions_exclude_records_but_nested_expressions_allow_them() {
        let block = body("if ready { 1 }\nelse { 2 }\n");
        let ExprKind::If {
            condition,
            else_block,
            ..
        } = &block.tail.unwrap().kind
        else {
            panic!()
        };
        assert!(matches!(condition.kind, ExprKind::Name(_)));
        assert!(else_block.is_some());
        let block = body(
            "if check(rows.Flag{value: true}) and (Flag{value: false}).value { 1 } else { 0 }",
        );
        let ExprKind::If { condition, .. } = &block.tail.unwrap().kind else {
            panic!()
        };
        let (call, field) = bin(condition, Binary::And);
        assert!(matches!(call.kind, ExprKind::Call { .. }));
        assert!(matches!(field.kind, ExprKind::Field(_, _)));
        let block = body("match get(Flag{value: true}) { Flag.Yes() => { 1 } }");
        assert!(matches!(block.tail.unwrap().kind, ExprKind::Match { .. }));
        let block = body("f(if\nready\nand valid { 1 } else { 2 }, match\ng() { Ok(x) => { x } })");
        let ExprKind::Call { args, .. } = &block.tail.unwrap().kind else {
            panic!()
        };
        assert!(matches!(args[0].kind, ExprKind::If { .. }));
        assert!(matches!(args[1].kind, ExprKind::Match { .. }));
    }

    #[test]
    fn source_spans_cover_utf8_and_parenthesized_expressions() {
        let text = "# λ\nfn f() -> Bytes { (\"é\\n\") }";
        let module = parse(text, 9).unwrap();
        let Decl::Function(function) = &module.declarations[0] else {
            panic!()
        };
        let tail = function.body.tail.as_ref().unwrap();
        assert_eq!(tail.span.source, 9);
        assert_eq!(&text[tail.span.start..tail.span.end], "(\"é\\n\")");
        assert!(matches!(&tail.kind, ExprKind::Text(bytes) if bytes == b"\xc3\xa9\n"));
        assert_eq!(function.span.start, 5);
        assert_eq!(function.span.end, text.len());
    }

    #[test]
    fn integer_syntax_preserves_digits_signs_and_radix_before_type_selection() {
        for (text, digits, radix, negative) in [
            ("9223372036854775807", "9223372036854775807", 10, false),
            ("-9223372036854775808", "9223372036854775808", 10, true),
            ("-0", "0", 10, true),
            (
                "184467440737095516160000",
                "184467440737095516160000",
                10,
                false,
            ),
            ("0xAB_cd", "AB_cd", 16, false),
            ("-0b10_01", "10_01", 2, true),
        ] {
            let expression = body(text).tail.unwrap();
            let literal = if negative {
                let ExprKind::Unary(Unary::Neg, inner) = &expression.kind else {
                    panic!()
                };
                let ExprKind::Number(literal) = &inner.kind else {
                    panic!()
                };
                literal
            } else {
                let ExprKind::Number(literal) = &expression.kind else {
                    panic!()
                };
                literal
            };
            assert_eq!((literal.digits.as_str(), literal.radix), (digits, radix));
            assert_eq!(expression.span.end - expression.span.start, text.len());
        }
        let expression = body("-(9223372036854775808)").tail.unwrap();
        assert!(
            matches!(expression.kind,ExprKind::Unary(Unary::Neg,inner) if matches!(inner.kind,ExprKind::Number(_)))
        );
    }

    #[test]
    fn invocation_for_lists_scope_origin_binders_and_domain_predicates() {
        for source in [
            "type Inspect=for[origin a] fnptr(ref[a] i64)->i64",
            "type Inspect=for[origin a,origin b where origin a:b] fnptr(ref[a] i64)->ref[b] i64",
            "type Inspect[T]=for[where T:Copy] fnptr(T)->bool",
            "type Inspect[T]=for[origin a where T:origin a] fnptr(ref[a] T)->bool",
            "type Inspect=for[\norigin a,\nwhere origin a:static,\n] fnptr(ref[a] i64)->i64",
        ] {
            let module = parse(source, 3).unwrap();
            let Decl::Alias { ty, .. } = &module.declarations[0] else {
                panic!()
            };
            let TypeExprKind::FunctionPointer {
                invocation: Some(invocation),
                ..
            } = &ty.kind
            else {
                panic!()
            };
            assert!(!invocation.origins.is_empty() || !invocation.bounds.is_empty());
            assert_eq!(ty.span.source, 3);
            assert_eq!(ty.span.start, source.find("for").unwrap());
            assert_eq!(ty.span.end, source.len());
        }
        for source in [
            "type Inspect=for[] fnptr(i64)->i64",
            "type Inspect=for[T] fnptr(T)->T",
            "type Inspect=for[const n] fnptr(i64)->i64",
            "type Inspect=for[origin a origin b] fnptr(i64)->i64",
            "type Inspect=for[where] fnptr(i64)->i64",
            "type Inspect=for[origin a] i64",
        ] {
            assert!(parse(source, 3).is_err(), "{source}");
        }
    }

    #[test]
    fn malformed_and_unsupported_forms_fail_without_panicking() {
        for text in [
            "fn f() -> {}",
            "fn f() -> Int {",
            "fn f() -> Int { let x = }",
            "fn f() -> Int { f(1 2) }",
            "fn f(a: Int b: Int) -> Int {}",
            "struct X { a: Int b: Int }",
            "enum E { A(Int, Int) }",
            "fn f() -> Int { match x { Ok(x,y) => { 1 } } }",
            "fn f() -> Int { match x { Ok(x) => 1\n Err(_) => 0 } }",
            "fn f() -> Int { 1 = 2 }",
            "fn f() -> Int { 1 2 }",
            "fn f() -> Int { if X{value: true} { 1 } }",
            "fn f() -> Int:\n    1",
            "pub import \"x.vro\"",
        ] {
            let error = parse(text, 3).unwrap_err();
            assert_eq!(error.span.source, 3, "{text}");
            assert!(
                error.span.start <= error.span.end && error.span.end <= text.len(),
                "{text}"
            );
        }
        // Every character-boundary truncation exercises EOF in a different
        // grammar state (including UTF-8 strings and nested type lists).
        let text = "fn f(x: List[Result[Int, E]]) -> Int { match g(\"é\")? { Ok(x) => { x } } }";
        for (end, _) in text.char_indices() {
            if let Err(error) = parse(&text[..end], 0) {
                assert!(error.span.end <= end);
                assert!(text.is_char_boundary(error.span.start));
                assert!(text.is_char_boundary(error.span.end));
            }
        }
    }
}
