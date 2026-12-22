use super::ast::*;
use super::lexer::{self, Fragment, Kind, Literal, Token};
use crate::diag::{DiagClass, Diagnostic, FileId, Result, Span};

impl File {
    /// Keep complete declarations and original source offsets for editor queries.
    /// Lexical failures still abort the file; there is no reliable token boundary.
    pub fn parse_recovering(text: &str, file: FileId) -> Result<(Self, Vec<Diagnostic>)> {
        let tokens = lexer::lex(text, file)?;
        let mut parser = Parser::new(&tokens);
        parser.errors = Some(Vec::new());
        let declarations = parser.declarations(DeclScope::Module)?;
        Ok((File { declarations }, parser.errors.unwrap()))
    }
}

pub fn parse(text: &str, file: FileId) -> Result<File> {
    parse_tokens(&lexer::lex(text, file)?)
}

pub(super) fn parse_tokens(tokens: &[Token]) -> Result<File> {
    let declarations = Parser::new(tokens).declarations(DeclScope::Module)?;
    Ok(File { declarations })
}

struct Parser<'a> {
    tokens: &'a [Token],
    pos: usize,
    depth: usize,
    attempts: usize,
    in_accessor: bool,
    errors: Option<Vec<Diagnostic>>,
}

#[derive(Clone, Copy)]
enum Layout {
    Statement,
    Delimited,
    ControlHead,
    Condition,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum DeclScope {
    Module,
    Trait,
    InherentImpl,
    TraitImpl,
}

impl Layout {
    fn record(self) -> bool {
        !matches!(self, Self::ControlHead | Self::Condition)
    }
}

impl<'a> Parser<'a> {
    fn new(tokens: &'a [Token]) -> Self {
        Self {
            tokens,
            pos: 0,
            depth: 0,
            attempts: 0,
            in_accessor: false,
            errors: None,
        }
    }

    fn token(&self) -> &'a Token {
        &self.tokens[self.pos]
    }

    fn word(token: &Token) -> Option<&str> {
        match &token.kind {
            Kind::Keyword(word) | Kind::Symbol(word) => Some(word),
            Kind::Ident(word) => Some(word),
            _ => None,
        }
    }

    fn at(&self, expected: &str) -> bool {
        Self::word(self.token()) == Some(expected)
    }

    fn bump(&mut self) -> &'a Token {
        let token = self.token();
        if token.kind != Kind::Eof {
            self.pos += 1;
        }
        token
    }

    fn eat(&mut self, expected: &str) -> bool {
        if self.at(expected) {
            self.bump();
            true
        } else {
            false
        }
    }

    fn expect(&mut self, expected: &str) -> Result<()> {
        self.newline();
        if self.eat(expected) {
            Ok(())
        } else {
            Err(self.error(format!("expected `{expected}`")))
        }
    }

    fn newline(&mut self) -> bool {
        let start = self.pos;
        while self.token().kind == Kind::Newline {
            self.bump();
        }
        self.pos != start
    }

    fn eat_after_lines(&mut self, expected: &str) -> bool {
        let start = self.pos;
        self.newline();
        if self.eat(expected) {
            true
        } else {
            self.pos = start;
            false
        }
    }

    fn separated(&mut self) -> bool {
        let start = self.pos;
        while self.eat(";") || self.newline() {}
        self.pos != start
    }

    fn eof(&self) -> bool {
        self.token().kind == Kind::Eof
    }

    fn error(&self, message: impl Into<String>) -> Diagnostic {
        Diagnostic::invalid("V0301", message).at(self.token().span)
    }

    fn span(&self, start: Span) -> Span {
        start.join(self.tokens[self.pos.saturating_sub(1)].span)
    }

    fn nested<T>(&mut self, parse: impl FnOnce(&mut Self) -> Result<T>) -> Result<T> {
        if self.depth == 64 {
            return Err(Diagnostic::new(
                "V0302",
                DiagClass::ImplementationLimit,
                "syntax nesting exceeds 64 levels",
            )
            .at(self.token().span));
        }
        // Speculative parsing of type arguments shares the same work budget
        // when rewinding to try an expression.
        self.attempts += 1;
        if self.attempts > self.tokens.len().saturating_mul(16) {
            return Err(Diagnostic::new(
                "V0302",
                DiagClass::ImplementationLimit,
                "syntax exceeds the parser's work limit",
            )
            .at(self.token().span));
        }
        self.depth += 1;
        let result = parse(self);
        self.depth -= 1;
        result
    }

    fn name(&mut self) -> Result<String> {
        self.newline();
        match &self.token().kind {
            Kind::Ident(name) => {
                self.bump();
                Ok(name.clone())
            }
            Kind::Keyword("_") => {
                Err(self.error("`_` discards a binding and cannot be used as a name"))
            }
            _ => Err(self.error("expected an identifier")),
        }
    }

    fn parameter_name(&mut self) -> Result<String> {
        self.newline();
        if self.eat("_") {
            Ok("_".into())
        } else {
            self.name()
        }
    }

    fn type_name(&mut self) -> Result<String> {
        match &self.token().kind {
            Kind::Keyword(name) if lexer::is_primitive(name) || *name == "Self" => {
                self.bump();
                Ok((*name).into())
            }
            _ => self.name(),
        }
    }

    fn text(&mut self) -> Result<String> {
        self.newline();
        if let Kind::Literal(Literal::Text(value)) = &self.token().kind {
            self.bump();
            Ok(value.clone())
        } else {
            Err(self.error("expected a text literal"))
        }
    }

    fn list<T>(
        &mut self,
        end: &str,
        mut element: impl FnMut(&mut Self) -> Result<T>,
    ) -> Result<Vec<T>> {
        let mut values = Vec::new();
        loop {
            self.newline();
            if self.eat(end) {
                return Ok(values);
            }
            values.push(element(self)?);
            self.newline();
            if !self.eat(",") {
                self.expect(end)?;
                return Ok(values);
            }
        }
    }

    fn synchronize(&mut self, start: usize) {
        // Count braces from the declaration's start, not the point of
        // failure: a method inside a broken impl is not a free function.
        self.in_accessor = false;
        let failure = self.pos;
        self.pos = start;
        let mut braces = 0usize;
        let mut container = false;
        while !self.eof() {
            let token = self.bump();
            match Self::word(token) {
                Some("impl" | "trait" | "struct" | "enum") if braces == 0 => container = true,
                Some("{") => braces += 1,
                Some("}") => braces = braces.saturating_sub(1),
                _ => (),
            }
            if token.kind == Kind::Newline || matches!(Self::word(token), Some(";" | "}")) {
                self.separated();
                if self.pos < failure {
                    continue;
                }
                // A new function cannot be nested in a function body. It can
                // anchor recovery even when the preceding body lost its `}`.
                if braces != 0
                    && (container
                        || !matches!(
                            Self::word(self.token()),
                            Some("fn" | "pub" | "struct" | "enum" | "impl" | "trait" | "test")
                        ))
                {
                    continue;
                }
                if matches!(
                    Self::word(self.token()),
                    Some(
                        "@" | "pub"
                            | "view"
                            | "import"
                            | "const"
                            | "struct"
                            | "enum"
                            | "trait"
                            | "impl"
                            | "type"
                            | "test"
                            | "fn"
                            | "accessor"
                            | "pure"
                            | "portable"
                            | "kernel"
                            | "unsafe"
                            | "extern"
                    )
                ) {
                    break;
                }
            }
        }
    }

    fn declarations(&mut self, scope: DeclScope) -> Result<Vec<Decl>> {
        let mut declarations = Vec::new();
        self.separated();
        let members = scope != DeclScope::Module;
        while !self.eof() && !(members && self.at("}")) {
            let start = self.pos;
            let error = match self.nested(|p| p.declaration(scope)) {
                Ok(decl) => {
                    declarations.push(decl);
                    if self.separated() || self.eof() || (members && self.at("}")) {
                        continue;
                    }
                    self.error("expected a newline or semicolon between declarations")
                }
                Err(error) => error,
            };
            let Some(errors) = self.errors.as_mut().filter(|_| !members) else {
                return Err(error);
            };
            let exhausted = error.code == "V0302";
            errors.push(error);
            if exhausted {
                break;
            }
            self.synchronize(start);
        }
        Ok(declarations)
    }

    fn declaration(&mut self, scope: DeclScope) -> Result<Decl> {
        let start = self.token().span;
        let attributes = self.attributes()?;
        let public = self.eat("pub");
        if public {
            self.newline();
        }
        let view = self.eat("view");
        if view && !self.at("struct") && !self.at("enum") {
            return Err(self.error("expected struct or enum after view"));
        }
        let kind = match Self::word(self.token()) {
            Some("import") => {
                self.bump();
                DeclKind::Import(self.import()?)
            }
            Some("const") => {
                self.bump();
                self.newline();
                if self.eat("fn") {
                    DeclKind::Function(Box::new(self.function(FunctionFlavor::Const, scope)?))
                } else {
                    let name = self.name()?;
                    let ty = self.eat(":").then(|| self.ty()).transpose()?;
                    self.expect("=")?;
                    let value = self.expression(Layout::Statement, 0)?;
                    DeclKind::Const { name, ty, value }
                }
            }
            Some("struct") => {
                self.bump();
                let name = self.name()?;
                let generics = self.generics()?;
                self.newline();
                self.expect("{")?;
                let mut fields = Vec::new();
                let mut regions = Vec::new();
                self.newline();
                while !self.eat("}") {
                    let start = self.token().span;
                    let public = self.eat("pub");
                    if self.eat("region") {
                        let name = self.name()?;
                        self.expect("{")?;
                        let fields = self.list("}", Self::name)?;
                        regions.push(Region {
                            name,
                            public,
                            fields,
                            span: self.span(start),
                        });
                    } else {
                        fields.push(self.field(public)?);
                        if !self.eat_after_lines(",")
                            && !self.at("}")
                            && self.token().kind != Kind::Newline
                        {
                            return Err(self.error("expected a field separator or }"));
                        }
                    }
                    self.newline();
                }
                DeclKind::Struct {
                    name,
                    view,
                    generics,
                    fields,
                    regions,
                }
            }
            Some("enum") => {
                self.bump();
                let name = self.name()?;
                let generics = self.generics()?;
                self.newline();
                self.expect("{")?;
                let variants = self.list("}", |p| {
                    let start = p.token().span;
                    let from = if p.eat("@") {
                        p.expect("from")?;
                        let attribute = p.span(start);
                        p.newline();
                        Some(attribute)
                    } else {
                        None
                    };
                    let name = p.name()?;
                    let payload = if p.eat("(") {
                        VariantPayload::Tuple(p.list(")", Self::ty)?)
                    } else if p.eat("{") {
                        VariantPayload::Record(p.list("}", |p| p.field(false))?)
                    } else {
                        VariantPayload::Unit
                    };
                    Ok(Variant {
                        name,
                        from,
                        span: p.span(start),
                        payload,
                    })
                })?;
                DeclKind::Enum {
                    name,
                    view,
                    generics,
                    variants,
                }
            }
            Some("trait") => {
                self.bump();
                let name = self.name()?;
                let generics = self.generics()?;
                let bounds = if self.eat(":") {
                    self.bounds()?
                } else {
                    Vec::new()
                };
                self.newline();
                self.expect("{")?;
                let members = self.declarations(DeclScope::Trait)?;
                self.expect("}")?;
                DeclKind::Trait {
                    name,
                    generics,
                    bounds,
                    members,
                }
            }
            Some("impl") => {
                self.bump();
                let generics = self.generics()?;
                let first = self.ty()?;
                let (trait_, target) = if self.eat_after_lines("for") {
                    (Some(first), self.ty()?)
                } else {
                    (None, first)
                };
                let predicates = self.predicates()?;
                self.newline();
                self.expect("{")?;
                let member_scope = if trait_.is_some() {
                    DeclScope::TraitImpl
                } else {
                    DeclScope::InherentImpl
                };
                let members = self.declarations(member_scope)?;
                self.expect("}")?;
                DeclKind::Impl {
                    generics,
                    target,
                    trait_,
                    predicates,
                    members,
                }
            }
            Some("type") => {
                self.bump();
                let name = self.name()?;
                let generics = self.generics()?;
                let bounds = if self.eat(":") {
                    self.bounds()?
                } else {
                    Vec::new()
                };
                let value = self.eat("=").then(|| self.ty()).transpose()?;
                if scope != DeclScope::Trait && value.is_none() {
                    return Err(self.error("type alias requires a definition"));
                }
                DeclKind::Type {
                    name,
                    generics,
                    bounds,
                    value,
                }
            }
            Some("test") => {
                self.bump();
                if public || scope != DeclScope::Module {
                    return Err(self.error("tests must be private module declarations"));
                }
                let name = self.text()?;
                let result = self
                    .eat_after_lines("->")
                    .then(|| self.result_header())
                    .transpose()?;
                if let Some(ty) = &result
                    && !matches!(&ty.kind, TypeKind::Fallible(ok, _) if matches!(ok.kind, TypeKind::Void))
                {
                    return Err(Diagnostic::invalid(
                        "V0301",
                        "an explicit test result must be void ! E",
                    )
                    .at(ty.span));
                }
                let body = self.block()?;
                DeclKind::Test { name, result, body }
            }
            Some("fn" | "accessor" | "pure" | "portable" | "kernel" | "unsafe" | "extern") => {
                let flavor = match Self::word(self.bump()).unwrap() {
                    "fn" => FunctionFlavor::Normal,
                    "accessor" => FunctionFlavor::Accessor {
                        // Keep `accessor always(...)` an ordinary method name.
                        always: self
                            .tokens
                            .get(self.pos + 1)
                            .is_some_and(|t| matches!(t.kind, Kind::Ident(_)))
                            && self.eat("always"),
                    },
                    "pure" => {
                        self.expect("fn")?;
                        FunctionFlavor::Pure
                    }
                    "portable" => {
                        self.expect("fn")?;
                        FunctionFlavor::Portable
                    }
                    "unsafe" => {
                        self.expect("fn")?;
                        FunctionFlavor::Unsafe
                    }
                    "kernel" => {
                        self.expect("[")?;
                        let profile = self.name()?;
                        self.expect("]")?;
                        self.expect("fn")?;
                        FunctionFlavor::Kernel(profile)
                    }
                    "extern" => {
                        self.c_abi()?;
                        self.expect("fn")?;
                        FunctionFlavor::ExternC
                    }
                    _ => unreachable!(),
                };
                DeclKind::Function(Box::new(self.function(flavor, scope)?))
            }
            _ => return Err(self.error("expected a declaration")),
        };
        for attribute in &attributes {
            let valid = match attribute {
                Attribute::Derive(_) => {
                    matches!(kind, DeclKind::Struct { .. } | DeclKind::Enum { .. })
                }
                Attribute::ReprC => matches!(kind, DeclKind::Struct { view: false, .. }),
                Attribute::MustUse => matches!(
                    kind,
                    DeclKind::Struct { .. } | DeclKind::Enum { .. } | DeclKind::Function(_)
                ),
            };
            if !valid {
                return Err(Diagnostic::invalid(
                    "V0301",
                    "attribute is misplaced on this declaration",
                )
                .at(start));
            }
        }
        Ok(Decl {
            span: self.span(start),
            public,
            attributes,
            kind,
        })
    }

    fn attributes(&mut self) -> Result<Vec<Attribute>> {
        let mut attributes = Vec::new();
        let mut names = Vec::new();
        while self.eat("@") {
            let name = self.name()?;
            if names.contains(&name) {
                return Err(self.error(format!("duplicate attribute @{name}")));
            }
            let attribute = match name.as_str() {
                "derive" => {
                    self.expect("(")?;
                    let traits = self.list(")", Self::name)?;
                    if traits.is_empty() {
                        return Err(self.error("@derive requires at least one trait"));
                    }
                    Attribute::Derive(traits)
                }
                "repr" => {
                    self.expect("(")?;
                    self.expect("C")?;
                    self.expect(")")?;
                    Attribute::ReprC
                }
                "must_use" => Attribute::MustUse,
                _ => return Err(self.error(format!("unknown attribute @{name}"))),
            };
            names.push(name);
            attributes.push(attribute);
            self.newline();
        }
        Ok(attributes)
    }

    fn field(&mut self, public: bool) -> Result<Field> {
        let start = self.token().span;
        let name = self.name()?;
        self.expect(":")?;
        let ty = self.ty()?;
        Ok(Field {
            name,
            span: self.span(start),
            public,
            ty,
        })
    }

    fn import(&mut self) -> Result<Import> {
        self.newline();
        if matches!(self.token().kind, Kind::Literal(Literal::Text(_))) {
            let path = self.text()?;
            if path.is_empty() || std::path::Path::new(&path).is_absolute() {
                return Err(self.error("quoted import must name a relative directory"));
            }
            let alias = self.eat("as").then(|| self.name()).transpose()?;
            return Ok(Import {
                origin: ImportOrigin::Quoted(path),
                path: Vec::new(),
                items: Vec::new(),
                alias,
            });
        }
        let mut up = 0;
        while let Kind::Symbol(dots @ ("." | ".." | "...")) = self.token().kind {
            self.bump();
            up += dots.len();
        }
        let origin = if up > 0 {
            ImportOrigin::Relative(up - 1)
        } else {
            ImportOrigin::Named
        };
        let mut path = Vec::new();
        let mut items = Vec::new();
        loop {
            self.newline();
            if up != 0 && path.is_empty() && self.at("as") {
                break;
            }
            if self.eat("{") {
                items = self.list("}", Self::import_item)?;
                if items.is_empty() {
                    return Err(self.error("empty import group"));
                }
                break;
            }
            if self.eat("*") {
                items.push(ImportItem::Wildcard);
                break;
            }
            path.push(self.name()?);
            if !self.eat(".") {
                break;
            }
        }
        let alias = if items.is_empty() && self.eat("as") {
            Some(self.name()?)
        } else {
            None
        };
        Ok(Import {
            origin,
            path,
            items,
            alias,
        })
    }

    fn import_item(&mut self) -> Result<ImportItem> {
        if self.eat("*") {
            return Ok(ImportItem::Wildcard);
        }
        let name = self.name()?;
        let alias = self.eat("as").then(|| self.name()).transpose()?;
        Ok(ImportItem::Named { name, alias })
    }

    fn generics(&mut self) -> Result<Vec<Generic>> {
        if !self.eat("[") {
            return Ok(Vec::new());
        }
        self.list("]", |p| {
            let constant = p.eat("const");
            let pack = !constant && p.eat("...");
            let name = p.name()?;
            let bounds = if p.eat(":") { p.bounds()? } else { Vec::new() };
            let default = if p.eat("=") {
                Some(if constant {
                    TypeArgument::Constant(p.expression(Layout::Delimited, 0)?)
                } else {
                    TypeArgument::Type(p.ty()?)
                })
            } else {
                None
            };
            Ok(Generic {
                name,
                constant,
                pack,
                bounds,
                default,
            })
        })
    }

    fn bounds(&mut self) -> Result<Vec<Type>> {
        let mut bounds = vec![self.ty()?];
        while self.eat("+") {
            bounds.push(self.ty()?);
        }
        Ok(bounds)
    }

    fn predicates(&mut self) -> Result<Vec<(Type, Vec<Type>)>> {
        let mut predicates = Vec::new();
        if self.eat_after_lines("where") {
            loop {
                let ty = self.ty()?;
                self.expect(":")?;
                predicates.push((ty, self.bounds()?));
                if !self.eat(",") {
                    break;
                }
                self.newline();
                if self.at("{") {
                    break;
                }
            }
        }
        Ok(predicates)
    }

    fn c_abi(&mut self) -> Result<()> {
        if self.text()? == "C" {
            Ok(())
        } else {
            Err(self.error("expected C ABI"))
        }
    }

    fn dependencies(&mut self, bare_multiple: bool) -> Result<Option<ResultSources>> {
        if !self.eat_after_lines("from") {
            return Ok(None);
        }
        let start = self.tokens[self.pos - 1].span;
        let terms = self.origin_list(bare_multiple)?;
        Ok(Some(ResultSources {
            span: self.span(start),
            terms,
        }))
    }

    fn writeback_sources(&mut self) -> Result<Vec<DependencyTerm>> {
        let terms = self.origin_list(false)?;
        if terms.is_empty() {
            return Err(self.error("expected at least one writeback origin"));
        }
        Ok(terms)
    }

    fn origin_list(&mut self, bare_multiple: bool) -> Result<Vec<DependencyTerm>> {
        self.newline();
        if self.eat("(") {
            return self.list(")", Self::origin_term);
        }
        let mut list = vec![self.origin_term()?];
        while bare_multiple && self.eat(",") {
            self.newline();
            list.push(self.origin_term()?);
        }
        Ok(list)
    }

    fn origin_name(&mut self) -> Result<String> {
        if self.eat("self") {
            Ok("self".into())
        } else {
            self.name()
        }
    }

    fn origin_term(&mut self) -> Result<DependencyTerm> {
        self.newline();
        let start = self.token().span;
        // `value` is contextual: it introduces an inherited source only
        // when followed by a parameter name (or `self`). A parameter
        // actually named `value` remains usable as a bare source.
        let inherited = Self::word(self.token()) == Some("value")
            && self.tokens[self.pos + 1..]
                .iter()
                .find(|t| t.kind != Kind::Newline)
                .is_some_and(|t| {
                    matches!(&t.kind, Kind::Ident(_)) || Self::word(t) == Some("self")
                });
        if inherited {
            self.bump();
            self.newline();
        }
        let name = self.origin_name()?;
        let mut selector = Vec::new();
        if inherited {
            loop {
                if self.eat(".") {
                    self.newline();
                    let span = self.token().span;
                    let field = match &self.token().kind {
                        Kind::Literal(Literal::Integer {
                            digits,
                            radix: 10,
                            suffix: None,
                        }) => {
                            self.bump();
                            digits.clone()
                        }
                        _ => self.name()?,
                    };
                    selector.push(DependencySelector::Field(field, span));
                } else if self.eat("[") {
                    let span = self.token().span;
                    self.newline();
                    if !self.eat("*") {
                        return Err(self.error("expected `[*]` in a dependency selector"));
                    }
                    self.expect("]")?;
                    selector.push(DependencySelector::Element(span));
                } else {
                    break;
                }
            }
        }
        Ok(DependencyTerm {
            name,
            inherited,
            selector,
            span: self.span(start),
        })
    }

    fn function(&mut self, flavor: FunctionFlavor, scope: DeclScope) -> Result<Function> {
        let name = self.name()?;
        let generics = self.generics()?;
        self.newline();
        self.expect("(")?;
        let parameters = self.list(")", |p| p.parameter(scope))?;
        if parameters
            .iter()
            .skip(1)
            .any(|parameter| parameter.name == "self")
        {
            return Err(self.error("self must be the first parameter of a method"));
        }
        let mut result_intent = None;
        let result = if self.eat_after_lines("->") {
            self.newline();
            if matches!(flavor, FunctionFlavor::Accessor { .. }) {
                result_intent = self.intent();
            }
            Some(self.result_header()?)
        } else {
            None
        };
        let from = self.dependencies(true)?;
        let predicates = self.predicates()?;
        let flavor = if flavor == FunctionFlavor::Normal && self.eat_after_lines("via") {
            FunctionFlavor::Via(self.name()?)
        } else {
            flavor
        };
        let requires =
            if matches!(flavor, FunctionFlavor::Kernel(_)) && self.eat_after_lines("requires") {
                Some(self.expression(Layout::Condition, 0)?)
            } else {
                None
            };
        let was_accessor = self.in_accessor;
        self.in_accessor = matches!(flavor, FunctionFlavor::Accessor { .. });
        let body = if self.eat_after_lines("{") {
            self.pos -= 1;
            Some(self.block()?)
        } else if scope == DeclScope::Trait || flavor == FunctionFlavor::ExternC {
            None
        } else {
            return Err(self.error("expected a function body"));
        };
        self.in_accessor = was_accessor;
        Ok(Function {
            name,
            flavor,
            generics,
            parameters,
            result_intent,
            result,
            from,
            predicates,
            requires,
            body,
        })
    }

    fn intent(&mut self) -> Option<Intent> {
        let intent = match Self::word(self.token()) {
            // In a binding or type slot, a bare `read` before a delimiter
            // is the name itself. An intent must introduce another operand.
            Some("read")
                if self.tokens[self.pos + 1..]
                    .iter()
                    .find(|token| token.kind != Kind::Newline)
                    .is_some_and(|token| {
                        matches!(
                            token.kind,
                            Kind::Ident(_)
                                | Kind::Literal(_)
                                | Kind::Symbol("(")
                                | Kind::Keyword("_")
                                | Kind::Keyword(
                                    "self"
                                        | "Self"
                                        | "mut"
                                        | "take"
                                        | "own"
                                        | "once"
                                        | "fn"
                                        | "dyn"
                                        | "some"
                                        | "unsafe"
                                        | "extern"
                                )
                        ) || Self::word(token).is_some_and(lexer::is_primitive)
                    }) =>
            {
                Intent::Read
            }
            Some("mut") => Intent::Mut,
            Some("take") => Intent::Take,
            _ => return None,
        };
        self.bump();
        Some(intent)
    }

    fn parameter(&mut self, scope: DeclScope) -> Result<Parameter> {
        let start = self.token().span;
        let mut accesses = Vec::new();
        while let Some(intent) = self.intent() {
            let mut writeback_from = Vec::new();
            let regions = if self.eat("(") {
                let regions = self.list(")", |p| {
                    let name = p.name()?;
                    if p.eat_after_lines("<=") {
                        writeback_from = p.writeback_sources()?;
                    }
                    Ok(name)
                })?;
                if !writeback_from.is_empty() && regions.len() != 1 {
                    return Err(self.error("a bounded grant must name exactly one region"));
                }
                if regions.is_empty() {
                    return Err(self.error("a regional access requires at least one region name"));
                }
                regions
            } else {
                Vec::new()
            };
            accesses.push(Access {
                intent,
                regions,
                writeback_from,
            });
        }
        let (name, ty) = if self.eat("self") {
            let ty = if scope == DeclScope::Module {
                self.expect(":")?;
                Some(self.ty()?)
            } else {
                None
            };
            ("self".into(), ty)
        } else {
            let name = self.parameter_name()?;
            let ty = if self.eat_after_lines(":") {
                Some(self.ty()?)
            } else if scope == DeclScope::TraitImpl {
                None
            } else {
                return Err(self.error("expected a parameter type after its name"));
            };
            (name, ty)
        };
        let writeback_from = if self.eat_after_lines("<=") {
            self.writeback_sources()?
        } else {
            Vec::new()
        };
        let default = self
            .eat("=")
            .then(|| self.expression(Layout::Delimited, 0))
            .transpose()?;
        Ok(Parameter {
            span: self.span(start),
            name,
            accesses,
            ty,
            writeback_from,
            default,
        })
    }

    fn result_header(&mut self) -> Result<Type> {
        self.newline();
        let start = self.token().span;
        let ok = if self.at("!") {
            Type {
                span: Span {
                    end: start.start,
                    ..start
                },
                kind: TypeKind::Void,
            }
        } else {
            self.nested(Self::type_inner)?
        };
        if !self.eat("!") {
            return Ok(ok);
        }
        let error = self.ty()?;
        Ok(Type {
            span: self.span(start),
            kind: TypeKind::Fallible(Box::new(ok), Box::new(error)),
        })
    }

    fn ty(&mut self) -> Result<Type> {
        let ty = self.nested(Self::type_inner)?;
        if self.at("!") {
            return Err(self
                .error("`!` belongs on a fallible declaration; write `Result[T, E]` for a type"));
        }
        Ok(ty)
    }

    fn type_inner(&mut self) -> Result<Type> {
        self.newline();
        let start = self.token().span;
        let ty = self.type_atom()?;
        if self.at("??") {
            return Err(self.error("`??` is not a type operator; use Option[T?]"));
        }
        if self.eat("?") {
            return Ok(Type {
                span: self.span(start),
                kind: TypeKind::Option(Box::new(ty)),
            });
        }
        Ok(ty)
    }

    fn type_atom(&mut self) -> Result<Type> {
        let start = self.token().span;
        let kind = match Self::word(self.token()) {
            Some("!") => return Err(self.error("write `Result[void, E]` for a fallible void type")),
            Some("...") => {
                self.bump();
                TypeKind::Pack(Box::new(self.nested(Self::type_atom)?))
            }
            Some("type") => {
                self.bump();
                self.expect("[")?;
                let receiver = Box::new(self.ty()?);
                self.expect("as")?;
                let trait_ = Box::new(self.ty()?);
                self.expect("]")?;
                self.expect(".")?;
                TypeKind::Projection {
                    receiver,
                    trait_,
                    name: self.name()?,
                }
            }
            Some("void") => {
                self.bump();
                TypeKind::Void
            }
            Some("never") => {
                self.bump();
                TypeKind::Never
            }
            Some("dyn" | "opaque" | "some") => {
                let mode = static_word(self.bump());
                // A bound does not consume the option or result operators of its enclosing type.
                let mut bounds = vec![self.nested(Self::type_atom)?];
                while self.eat("+") {
                    bounds.push(self.nested(Self::type_atom)?);
                }
                TypeKind::Bound { mode, bounds }
            }
            Some(word @ ("(" | "pure" | "own" | "once" | "mut" | "fn" | "unsafe" | "extern"))
                if word != "pure"
                    || self
                        .tokens
                        .get(self.pos + 1)
                        .is_some_and(|t| Self::word(t) == Some("("))
                    || (self
                        .tokens
                        .get(self.pos + 1)
                        .is_some_and(|t| Self::word(t) == Some("own"))
                        && self
                            .tokens
                            .get(self.pos + 2)
                            .is_some_and(|t| Self::word(t) == Some("("))) =>
            {
                let mode = self.callable_mode()?;
                self.expect("(")?;
                let mut parameters = self.list(")", |p| {
                    let start = p.token().span;
                    let intent = if p.at("mut")
                        && p.tokens
                            .get(p.pos + 1)
                            .is_some_and(|t| Self::word(t) == Some("("))
                    {
                        None
                    } else {
                        p.intent()
                    };
                    let name = if p
                        .tokens
                        .get(p.pos + 1)
                        .is_some_and(|t| Self::word(t) == Some(":"))
                    {
                        let name = p.parameter_name()?;
                        p.expect(":")?;
                        name
                    } else {
                        String::new()
                    };
                    let ty = p.component_type()?;
                    let writeback_from = if p.eat_after_lines("<=") {
                        p.writeback_sources()?
                    } else {
                        Vec::new()
                    };
                    Ok(Parameter {
                        name,
                        ty: Some(ty),
                        span: p.span(start),
                        default: None,
                        writeback_from,
                        accesses: intent
                            .into_iter()
                            .map(|intent| Access {
                                intent,
                                regions: vec![],
                                writeback_from: vec![],
                            })
                            .collect(),
                    })
                })?;
                let trailing_comma = self.tokens[..self.pos - 1]
                    .iter()
                    .rev()
                    .find(|token| token.kind != Kind::Newline)
                    .is_some_and(|token| Self::word(token) == Some(","));
                if self.eat_after_lines("->") {
                    // A trailing `!` belongs to the enclosing declaration.
                    let result = Box::new(self.nested(Self::type_inner)?);
                    let named = parameters.iter().any(|p| !p.name.is_empty());
                    for (i, param) in parameters.iter_mut().enumerate() {
                        if param.name.is_empty() {
                            param.name = format!("$arg{i}");
                        }
                    }
                    // A trailing clause on an unnamed callable belongs
                    // to its enclosing function, not to the invocation.
                    let from = if named {
                        self.dependencies(false)?
                    } else {
                        None
                    };
                    TypeKind::Callable {
                        mode,
                        parameters,
                        result,
                        from,
                    }
                } else {
                    if mode.is_some()
                        || parameters.iter().any(|p| {
                            !p.accesses.is_empty()
                                || !p.name.is_empty()
                                || !p.writeback_from.is_empty()
                        })
                    {
                        return Err(self.error("expected a callable result after `->`"));
                    }
                    let fields: Vec<_> = parameters.into_iter().map(|p| p.ty.unwrap()).collect();
                    match fields.len() {
                        0 => TypeKind::Void,
                        1 if !trailing_comma => {
                            let inner = fields.into_iter().next().unwrap();
                            if matches!(inner.kind, TypeKind::Callable { .. }) && self.eat("+") {
                                let mut markers = vec![self.nested(Self::type_atom)?];
                                while self.eat("+") {
                                    markers.push(self.nested(Self::type_atom)?);
                                }
                                TypeKind::CallableResult(Box::new(inner), markers)
                            } else {
                                return Ok(Type {
                                    span: self.span(start),
                                    ..inner
                                });
                            }
                        }
                        _ => TypeKind::Tuple(fields),
                    }
                }
            }
            _ => {
                let mut path = Vec::new();
                loop {
                    self.newline();
                    let name = self.type_name()?;
                    let arguments = if self.eat("[") {
                        self.list("]", Self::type_argument)?
                    } else {
                        Vec::new()
                    };
                    path.push(TypeSegment { name, arguments });
                    if !self.eat(".") {
                        break;
                    }
                }
                let base = Type {
                    span: self.span(start),
                    kind: TypeKind::Path(path),
                };
                let open = self.token().span;
                if self.eat("(") {
                    let fields = self.field_sources(open)?;
                    return Ok(Type {
                        span: self.span(start),
                        kind: TypeKind::FieldSourced(Box::new(base), fields),
                    });
                }
                base.kind
            }
        };
        Ok(Type {
            span: self.span(start),
            kind,
        })
    }

    fn callable_mode(&mut self) -> Result<Option<&'static str>> {
        Ok(match Self::word(self.token()) {
            Some("own") => {
                self.bump();
                Some(if self.eat("mut") {
                    "own mut"
                } else if self.eat("once") {
                    "own once"
                } else {
                    "own"
                })
            }
            Some("pure") => {
                self.bump();
                Some(if self.eat("own") { "pure own" } else { "pure" })
            }
            Some("mut" | "once" | "fn") => Some(static_word(self.bump())),
            Some("unsafe") => {
                self.bump();
                self.expect("fn")?;
                Some("unsafe fn")
            }
            Some("extern") => {
                self.bump();
                self.c_abi()?;
                self.expect("fn")?;
                Some("extern C fn")
            }
            _ => None,
        })
    }

    fn component_type(&mut self) -> Result<Type> {
        let ty = self.ty()?;
        // A comma here separates components, not additional origins.
        let Some(terms) = self.dependencies(false)? else {
            return Ok(ty);
        };
        Ok(Type {
            span: self.span(ty.span),
            kind: TypeKind::Sourced(Box::new(ty), terms),
        })
    }

    fn field_sources(&mut self, open: Span) -> Result<FieldSources> {
        let fields = self.list(")", Self::result_field)?;
        if fields.is_empty() {
            return Err(self.error("field dependencies require at least one field"));
        }
        Ok(FieldSources {
            span: self.span(open),
            fields,
        })
    }

    fn result_field(&mut self) -> Result<ResultField> {
        let start = self.token().span;
        let mut path = Vec::new();
        loop {
            let span = self.token().span;
            let name = self.name()?;
            path.push((name, span));
            if !self.eat(".") {
                break;
            }
        }
        let sources = self
            .dependencies(false)?
            .ok_or_else(|| self.error("expected `from` after result field"))?;
        Ok(ResultField {
            span: self.span(start),
            path,
            sources,
        })
    }

    fn type_argument(&mut self) -> Result<TypeArgument> {
        if matches!(self.token().kind, Kind::Ident(_))
            && self
                .tokens
                .get(self.pos + 1)
                .is_some_and(|t| Self::word(t) == Some("="))
        {
            let name = self.name()?;
            self.bump();
            return Ok(TypeArgument::Named(
                name,
                Box::new(self.nested(Self::type_argument)?),
            ));
        }
        let start = self.pos;
        let ty = self.component_type();
        self.newline();
        match ty {
            Ok(ty) if self.at(",") || self.at("]") => return Ok(TypeArgument::Type(ty)),
            Err(error)
                if self.at("??")
                    || self.at("!")
                    || error.class == DiagClass::ImplementationLimit =>
            {
                return Err(error);
            }
            _ => {}
        }
        self.pos = start;
        Ok(TypeArgument::Constant(
            self.expression(Layout::Delimited, 0)?,
        ))
    }

    fn block(&mut self) -> Result<Block> {
        self.newline();
        let start = self.token().span;
        self.expect("{")?;
        self.separated();
        let mut statements = Vec::new();
        let mut tail = None;
        while !self.eat("}") {
            let start = self.token().span;
            let kind = if self.at("let") || self.at("var") {
                let mutable = self.eat("var");
                if !mutable {
                    self.bump();
                }
                let pattern = self.pattern()?;
                let ty = self.eat(":").then(|| self.ty()).transpose()?;
                self.expect("=")?;
                let value = self.expression(Layout::Statement, 0)?;
                let otherwise = if self.eat_after_lines("else") {
                    if mutable {
                        return Err(self.error("only let supports an else block"));
                    }
                    Some(self.block()?)
                } else {
                    None
                };
                StmtKind::Binding {
                    mutable,
                    pattern,
                    ty,
                    value,
                    otherwise,
                }
            } else if self.eat("import") {
                StmtKind::Import(self.import()?)
            } else if self.eat("defer") {
                StmtKind::Defer(self.expression(Layout::Statement, 0)?)
            } else if self.in_accessor && self.eat("yield") {
                StmtKind::Yield(self.expression(Layout::Statement, 0)?)
            } else {
                let place = self.expression(Layout::Statement, 0)?;
                if let Some(op) = self.assignment() {
                    let value = self.expression(Layout::Statement, 0)?;
                    StmtKind::Assign { op, place, value }
                } else {
                    // A newline before the closing brace still permits a tail.
                    if self.eat_after_lines("}") {
                        tail = Some(Box::new(place));
                        break;
                    }
                    StmtKind::Expression(place)
                }
            };
            statements.push(Stmt {
                span: self.span(start),
                kind,
            });
            if !self.separated() && !self.at("}") {
                return Err(self.error("expected a newline, semicolon, or end of block"));
            }
        }
        Ok(Block {
            span: self.span(start),
            statements,
            tail,
        })
    }

    fn assignment(&mut self) -> Option<&'static str> {
        match self.token().kind {
            Kind::Symbol(
                "=" | "+=" | "-=" | "*=" | "/=" | "%=" | "<<=" | ">>=" | "&=" | "^=" | "|=",
            ) => Some(static_word(self.bump())),
            _ => None,
        }
    }

    fn pattern(&mut self) -> Result<Pattern> {
        self.nested(Self::pattern_inner)
    }

    fn pattern_inner(&mut self) -> Result<Pattern> {
        let mut pattern = self.pattern_range()?;
        if self.eat("|") {
            let start = pattern.span;
            let mut alternatives = vec![pattern];
            loop {
                alternatives.push(self.pattern_range()?);
                if !self.eat("|") {
                    break;
                }
            }
            pattern = Pattern {
                span: self.span(start),
                kind: PatternKind::Or(alternatives),
            };
        }
        Ok(pattern)
    }

    fn pattern_range(&mut self) -> Result<Pattern> {
        let start = self.pattern_atom()?;
        let inclusive = self.eat("..=");
        if inclusive || self.eat("..") {
            let end = self.pattern_atom()?;
            return Ok(Pattern {
                span: start.span.join(end.span),
                kind: PatternKind::Range {
                    inclusive,
                    start: Box::new(start),
                    end: Box::new(end),
                },
            });
        }
        Ok(start)
    }

    fn pattern_atom(&mut self) -> Result<Pattern> {
        self.newline();
        let start = self.token().span;
        let kind = if let Some(intent) = self.intent() {
            PatternKind::Access(intent, Box::new(self.nested(Self::pattern_atom)?))
        } else if self.eat("_") {
            PatternKind::Wildcard
        } else if self.eat("..") {
            PatternKind::Rest
        } else if self.eat("(") {
            PatternKind::Tuple(self.list(")", Self::pattern)?)
        } else if self.eat("-") {
            let Kind::Literal(literal @ (Literal::Integer { .. } | Literal::Float { .. })) =
                &self.token().kind
            else {
                return Err(self.error("expected a numeric literal"));
            };
            self.bump();
            PatternKind::Negative(literal.clone())
        } else if let Kind::Literal(literal) = &self.token().kind {
            self.bump();
            PatternKind::Literal(literal.clone())
        } else {
            let contextual = self.eat(".");
            let mut names = vec![if contextual {
                self.name()?
            } else {
                self.type_name()?
            }];
            while self.eat(".") {
                names.push(self.name()?);
            }
            let path = Pattern {
                span: self.span(start),
                kind: PatternKind::Path { contextual, names },
            };
            if self.eat("(") {
                PatternKind::Constructor(Box::new(path), self.list(")", Self::pattern)?)
            } else if self.eat("{") {
                let fields = self.list("}", |p| {
                    let start = p.token().span;
                    if p.eat("..") {
                        return Ok((
                            String::new(),
                            Pattern {
                                span: start,
                                kind: PatternKind::Rest,
                            },
                        ));
                    }
                    let field = p.name()?;
                    let pattern = if p.eat(":") {
                        p.pattern()?
                    } else {
                        Pattern {
                            span: start,
                            kind: PatternKind::Path {
                                contextual: false,
                                names: vec![field.clone()],
                            },
                        }
                    };
                    Ok((field, pattern))
                })?;
                PatternKind::Record(Box::new(path), fields)
            } else {
                path.kind
            }
        };
        Ok(Pattern {
            span: self.span(start),
            kind,
        })
    }

    fn expression(&mut self, layout: Layout, minimum: u8) -> Result<Expr> {
        self.nested(|p| p.expression_inner(layout, minimum))
    }

    fn expression_inner(&mut self, layout: Layout, minimum: u8) -> Result<Expr> {
        self.newline();
        let start = self.token().span;
        let mut left = self.prefix(layout)?;
        let mut previous_nonassociative = None;
        // Bound the height of left-nested ASTs as well as recursive grammar calls.
        for _ in 0..256 {
            if matches!(layout, Layout::Delimited) {
                self.newline();
            } else if matches!(layout, Layout::Condition) && self.token().kind == Kind::Newline {
                let start = self.pos;
                self.newline();
                if !matches!(infix(self.token()), Some(("and" | "or", p)) if p >= minimum) {
                    self.pos = start;
                }
            }
            let postfix = match &self.token().kind {
                Kind::Symbol("{") if layout.record() && can_construct(&left.kind) => Some("{"),
                Kind::Symbol(op @ ("(" | "[" | "." | "?")) => Some(*op),
                _ => None,
            };
            if minimum <= 16
                && let Some(op) = postfix
            {
                self.bump();
                let kind = match op {
                    "(" => ExprKind::Call(Box::new(left), self.list(")", Self::argument)?),
                    "[" => self.bracket(left)?,
                    "." => {
                        self.newline();
                        let name = match &self.token().kind {
                            Kind::Literal(Literal::Integer {
                                digits,
                                radix: 10,
                                suffix: None,
                            }) => {
                                self.bump();
                                digits.clone()
                            }
                            _ => self.name()?,
                        };
                        ExprKind::Field(Box::new(left), name)
                    }
                    "?" => ExprKind::Propagate(Box::new(left)),
                    "{" => ExprKind::Record {
                        constructor: Box::new(left),
                        fields: self.list("}", Self::record_field)?,
                    },
                    _ => unreachable!(),
                };
                left = Expr {
                    span: self.span(start),
                    kind,
                };
                continue;
            }
            let Some((op, precedence)) = infix(self.token()) else {
                return Ok(left);
            };
            if precedence < minimum {
                return Ok(left);
            }
            if matches!(op, ".." | "..=") && matches!(left.kind, ExprKind::Range { .. })
                || previous_nonassociative == Some(precedence)
            {
                return Err(self.error("parenthesize repeated comparisons or ranges"));
            }
            self.bump();
            let kind = match op {
                "catch" => ExprKind::Catch {
                    value: Box::new(left),
                    handler: Box::new(self.arm(layout, false)?),
                },
                ".." | "..=" => {
                    let end = if self.has_range_end(layout, op == "..=") {
                        Some(Box::new(self.expression(layout, precedence + 1)?))
                    } else if op == "..=" {
                        return Err(self.error("inclusive range requires an end"));
                    } else {
                        None
                    };
                    ExprKind::Range {
                        inclusive: op == "..=",
                        start: Some(Box::new(left)),
                        end,
                    }
                }
                _ => ExprKind::Binary(
                    op,
                    Box::new(left),
                    Box::new(self.expression(layout, precedence + 1)?),
                ),
            };
            if matches!(precedence, 3 | 7) {
                previous_nonassociative = Some(precedence);
            }
            left = Expr {
                span: self.span(start),
                kind,
            };
        }
        Err(Diagnostic::new(
            "V0302",
            DiagClass::ImplementationLimit,
            "expression chain exceeds 256 operators",
        )
        .at(start))
    }

    fn has_range_end(&mut self, layout: Layout, inclusive: bool) -> bool {
        let start = self.pos;
        if inclusive || matches!(layout, Layout::Delimited) {
            self.newline();
        }
        if !self.transfer_boundary(layout) && infix(self.token()).is_none_or(|(op, _)| op == "-") {
            true
        } else {
            self.pos = start;
            false
        }
    }

    fn transfer_boundary(&self, layout: Layout) -> bool {
        self.eof()
            || self.token().kind == Kind::Newline
            || matches!(
                Self::word(self.token()),
                Some(")" | "]" | "}" | "," | ";" | "else" | "=>")
            )
            || (!layout.record() && self.at("{"))
    }

    fn prefix(&mut self, layout: Layout) -> Result<Expr> {
        let start = self.token().span;
        let kind = match &self.token().kind {
            Kind::Literal(literal) => {
                self.bump();
                ExprKind::Literal(literal.clone())
            }
            Kind::Interpolated(fragments) => {
                self.bump();
                let mut parts = Vec::new();
                for fragment in fragments {
                    parts.push(match fragment {
                        Fragment::Text(text) => Interpolation::Text(text.clone()),
                        Fragment::Expression(tokens) => {
                            let mut parser = Parser::new(tokens);
                            let value = parser.expression(Layout::Delimited, 0)?;
                            if !parser.eof() {
                                return Err(parser.error("expected end of interpolation"));
                            }
                            Interpolation::Expression(value)
                        }
                    });
                }
                ExprKind::Interpolated(parts)
            }
            Kind::Label(label) => {
                self.bump();
                self.expect(":")?;
                self.loop_expr(Some(label.clone()))?
            }
            _ => match Self::word(self.token()) {
                Some("(") => self.parenthesized()?,
                Some("[") => self.array()?,
                Some("{") => ExprKind::Block(self.block()?),
                Some(".") => {
                    self.bump();
                    ExprKind::Case(self.name()?)
                }
                Some(".." | "..=") => {
                    let inclusive = self.eat("..=");
                    if !inclusive {
                        self.bump();
                    }
                    let end = if self.has_range_end(layout, inclusive) {
                        Some(Box::new(self.expression(layout, 4)?))
                    } else if inclusive {
                        return Err(self.error("inclusive range requires an end"));
                    } else {
                        None
                    };
                    ExprKind::Range {
                        inclusive,
                        start: None,
                        end,
                    }
                }
                Some("mut")
                    if self
                        .tokens
                        .get(self.pos + 1)
                        .is_some_and(|t| matches!(Self::word(t), Some("|" | "||"))) =>
                {
                    self.closure(layout)?
                }
                Some("-" | "~" | "mut" | "take" | "not") => {
                    let op = static_word(self.bump());
                    let binding = if op == "not" { 7 } else { 15 };
                    ExprKind::Unary(op, Box::new(self.expression(layout, binding)?))
                }
                Some("with")
                    if self.tokens.get(self.pos + 1).is_some_and(|t| {
                        matches!(t.kind, Kind::Ident(_))
                            || matches!(Self::word(t), Some("mut" | "_"))
                    }) =>
                {
                    self.bump();
                    let pattern = Box::new(self.pattern()?);
                    self.expect("=")?;
                    let source = Box::new(self.expression(Layout::Condition, 0)?);
                    ExprKind::With {
                        pattern,
                        source,
                        body: self.block()?,
                    }
                }
                Some("if") => self.if_expr()?,
                Some("while" | "for" | "loop") => self.loop_expr(None)?,
                Some("match") => {
                    self.bump();
                    let scrutinee = Box::new(self.expression(Layout::ControlHead, 0)?);
                    self.newline();
                    self.expect("{")?;
                    let arms = self.list("}", |p| p.arm(Layout::Delimited, true))?;
                    ExprKind::Match { scrutinee, arms }
                }
                Some("return" | "fail" | "break" | "continue") => {
                    let kind = static_word(self.bump());
                    let label = match &self.token().kind {
                        Kind::Label(label) if matches!(kind, "break" | "continue") => {
                            self.bump();
                            Some(label.clone())
                        }
                        _ => None,
                    };
                    let value = if kind == "continue"
                        || (kind != "fail" && self.transfer_boundary(layout))
                    {
                        None
                    } else {
                        Some(Box::new(self.expression(layout, 0)?))
                    };
                    ExprKind::Transfer { kind, label, value }
                }
                Some("|" | "||" | "own" | "once") => self.closure(layout)?,
                Some("...") => {
                    self.bump();
                    ExprKind::Spread(Box::new(self.expression(layout, 15)?))
                }
                Some("scope") => {
                    self.bump();
                    let (name, options) = if self.eat(".") {
                        self.expect("cleanup")?;
                        self.expect("(")?;
                        (None, self.list(")", Self::argument)?)
                    } else {
                        let name = self.name()?;
                        let options = if self.eat("(") {
                            self.list(")", Self::argument)?
                        } else {
                            Vec::new()
                        };
                        (Some(name), options)
                    };
                    ExprKind::Scope {
                        name,
                        options,
                        body: self.block()?,
                    }
                }
                Some("unsafe") => {
                    self.bump();
                    ExprKind::Unsafe(self.block()?)
                }
                Some("comptime") => {
                    self.bump();
                    self.newline();
                    let start = self.token().span;
                    let kind = match Self::word(self.token()) {
                        Some("if") => self.nested(Self::if_expr)?,
                        Some("for") => self.nested(|p| p.loop_expr(None))?,
                        _ => return Err(self.error("comptime requires if or for")),
                    };
                    ExprKind::Comptime(Box::new(Expr {
                        span: self.span(start),
                        kind,
                    }))
                }
                _ => {
                    if self.eat("self") {
                        ExprKind::Name("self".into())
                    } else {
                        ExprKind::Name(self.type_name()?)
                    }
                }
            },
        };
        Ok(Expr {
            span: self.span(start),
            kind,
        })
    }

    fn parenthesized(&mut self) -> Result<ExprKind> {
        self.bump();
        self.newline();
        if self.eat(")") {
            return Ok(ExprKind::Tuple(Vec::new()));
        }
        let first = self.expression(Layout::Delimited, 0)?;
        if self.eat(",") {
            let mut values = vec![first];
            values.extend(self.list(")", |p| p.expression(Layout::Delimited, 0))?);
            Ok(ExprKind::Tuple(values))
        } else {
            self.expect(")")?;
            Ok(ExprKind::Group(Box::new(first)))
        }
    }

    fn array(&mut self) -> Result<ExprKind> {
        self.bump();
        self.newline();
        if self.eat("]") {
            return Ok(ExprKind::Array(Vec::new()));
        }
        let first = self.expression(Layout::Delimited, 0)?;
        if self.eat(";") {
            let count = self.expression(Layout::Delimited, 0)?;
            self.expect("]")?;
            Ok(ExprKind::Repeat(Box::new(first), Box::new(count)))
        } else {
            let mut values = vec![first];
            if self.eat(",") {
                values.extend(self.list("]", |p| p.expression(Layout::Delimited, 0))?);
            } else {
                self.expect("]")?;
            }
            Ok(ExprKind::Array(values))
        }
    }

    fn argument(&mut self) -> Result<Argument> {
        let name = if matches!(&self.token().kind, Kind::Ident(_))
            && self
                .tokens
                .get(self.pos + 1)
                .is_some_and(|token| Self::word(token) == Some(":"))
        {
            let name = self.name()?;
            self.bump();
            Some(name)
        } else {
            None
        };
        Ok(Argument {
            name,
            value: self.expression(Layout::Delimited, 0)?,
        })
    }

    fn bracket(&mut self, base: Expr) -> Result<ExprKind> {
        let start = self.pos;
        match self.list("]", |p| p.expression(Layout::Delimited, 0)) {
            Ok(values) if values.is_empty() => {
                Err(self.error("index or specialization requires an argument"))
            }
            Ok(values) => Ok(ExprKind::Index(Box::new(base), values)),
            Err(error) if error.class == DiagClass::ImplementationLimit => Err(error),
            Err(error) => {
                // Type-only syntax such as dyn Trait or a callable parameter
                // disambiguates the bracket form before semantic resolution.
                self.pos = start;
                match self.list("]", Self::type_argument) {
                    Ok(types) => Ok(ExprKind::Specialize(Box::new(base), types)),
                    Err(_) => Err(error),
                }
            }
        }
    }

    fn record_field(&mut self) -> Result<Argument> {
        let start = self.token().span;
        let name = self.name()?;
        let value = if self.eat(":") {
            self.expression(Layout::Delimited, 0)?
        } else {
            Expr {
                span: start,
                kind: ExprKind::Name(name.clone()),
            }
        };
        Ok(Argument {
            name: Some(name),
            value,
        })
    }

    fn condition(&mut self) -> Result<Condition> {
        self.newline();
        if self.eat("let") {
            let pattern = self.pattern()?;
            self.expect("=")?;
            Ok(Condition::Let(
                pattern,
                self.expression(Layout::Condition, 0)?,
            ))
        } else {
            Ok(Condition::Value(self.expression(Layout::Condition, 0)?))
        }
    }

    fn if_expr(&mut self) -> Result<ExprKind> {
        self.bump();
        let condition = Box::new(self.condition()?);
        let body = self.block()?;
        let otherwise = if self.eat_after_lines("else") {
            self.newline();
            let start = self.token().span;
            let kind = if self.at("if") {
                self.nested(Self::if_expr)?
            } else if self.at("comptime") {
                self.bump();
                self.newline();
                if !self.at("if") {
                    return Err(self.error("else comptime requires if"));
                }
                let start = self.token().span;
                ExprKind::Comptime(Box::new(Expr {
                    kind: self.nested(Self::if_expr)?,
                    span: self.span(start),
                }))
            } else {
                ExprKind::Block(self.block()?)
            };
            Some(Box::new(Expr {
                span: self.span(start),
                kind,
            }))
        } else {
            None
        };
        Ok(ExprKind::If {
            condition,
            body,
            otherwise,
        })
    }

    fn loop_expr(&mut self, label: Option<String>) -> Result<ExprKind> {
        self.newline();
        let head = if self.eat("loop") {
            LoopHead::Loop
        } else if self.eat("while") {
            LoopHead::While(self.condition()?)
        } else {
            self.expect("for")?;
            let pattern = self.pattern()?;
            let pull = self.at("?").then(|| self.bump().span);
            self.expect("in")?;
            let source = self.expression(Layout::ControlHead, 0)?;
            if let Some(marker) = pull {
                LoopHead::Pull(pattern, marker, source)
            } else {
                LoopHead::For(pattern, source)
            }
        };
        Ok(ExprKind::Loop {
            label,
            head: Box::new(head),
            body: self.block()?,
        })
    }

    fn arm(&mut self, layout: Layout, allow_guard: bool) -> Result<Arm> {
        let pattern = self.pattern()?;
        let guard = if allow_guard && self.eat("if") {
            Some(self.expression(Layout::Condition, 0)?)
        } else {
            None
        };
        self.newline();
        self.expect("=>")?;
        let body = self.expression(layout, 0)?;
        Ok(Arm {
            pattern,
            guard,
            body,
        })
    }

    fn closure(&mut self, layout: Layout) -> Result<ExprKind> {
        let mode = self.callable_mode()?;
        let parameters = if self.eat("||") {
            Vec::new()
        } else {
            self.expect("|")?;
            self.list("|", |p| {
                let intent = p.intent();
                let name = p.parameter_name()?;
                let ty = p.eat(":").then(|| p.ty()).transpose()?;
                Ok(ClosureParam { name, intent, ty })
            })?
        };
        let result = self.eat("->").then(|| self.result_header()).transpose()?;
        let body = Box::new(self.expression(layout, 0)?);
        Ok(ExprKind::Closure {
            mode,
            parameters,
            result,
            body,
        })
    }
}

fn can_construct(kind: &ExprKind) -> bool {
    matches!(
        kind,
        ExprKind::Name(_)
            | ExprKind::Case(_)
            | ExprKind::Field(..)
            | ExprKind::Index(..)
            | ExprKind::Specialize(..)
    )
}

fn static_word(token: &Token) -> &'static str {
    match token.kind {
        Kind::Symbol(word) | Kind::Keyword(word) => word,
        _ => unreachable!("parser expected a keyword or symbol"),
    }
}

fn infix(token: &Token) -> Option<(&'static str, u8)> {
    let (Kind::Symbol(op) | Kind::Keyword(op)) = token.kind else {
        return None;
    };
    let precedence = match op {
        "*" | "/" | "%" => 14,
        "+" | "-" => 13,
        "<<" | ">>" => 12,
        "&" => 11,
        "^" => 10,
        "|" => 9,
        "==" | "!=" | "<" | "<=" | ">" | ">=" | "implements" => 7,
        "and" => 5,
        "or" => 4,
        ".." | "..=" => 3,
        "??" => 2,
        "catch" => 1,
        _ => return None,
    };
    Some((op, precedence))
}
