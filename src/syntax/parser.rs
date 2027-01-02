use super::ast::*;
use super::lexer::{self, Fragment, Kind, Literal, Token};
use super::recovery::*;
use crate::diag::{DiagClass, Diagnostic, FileId, Result, Span};

impl File {
    /// Keep complete declarations and original source offsets for editor queries.
    /// Lexical failures still abort the file; there is no reliable token boundary.
    pub fn parse_recovering(text: &str, file: FileId) -> Result<(Self, Vec<Diagnostic>)> {
        let tokens = lexer::lex(text, file)?;
        let mut parser = Parser::new(&tokens);
        let declarations = parser.declarations(DeclScope::Module)?;
        parser.errors.sort_by_key(|e| e.primary.map(|s| s.start));
        Ok((
            File {
                declarations,
                recovery: parser.tree,
            },
            parser.errors,
        ))
    }
}

pub fn parse(text: &str, file: FileId) -> Result<File> {
    parse_tokens(&lexer::lex(text, file)?)
}

pub(super) fn parse_tokens(tokens: &[Token]) -> Result<File> {
    let mut parser = Parser::new(tokens);
    let declarations = parser.declarations(DeclScope::Module)?;
    if let Some(error) = parser
        .errors
        .into_iter()
        .min_by_key(|e| e.primary.map(|s| s.start))
    {
        return Err(error);
    }
    Ok(File {
        declarations,
        recovery: Recovery::default(),
    })
}

struct Parser<'a> {
    tokens: &'a [Token],
    pos: usize,
    depth: usize,
    attempts: usize,
    in_accessor: bool,
    errors: Vec<Diagnostic>,
    tree: Recovery,
    owner: Option<String>,
    container: Option<String>,
    signature: usize,
    arm_depth: usize,
    probing: bool,
    closed_blocks: Vec<(Span, Span)>,
    written_callables: Vec<Span>,
    broken_boundaries: Vec<Span>,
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
            errors: Vec::new(),
            tree: Recovery::default(),
            owner: None,
            container: None,
            signature: 0,
            arm_depth: 0,
            probing: false,
            closed_blocks: vec![],
            written_callables: vec![],
            broken_boundaries: vec![],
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

    fn additional_capabilities(&mut self, delimiter: &str) -> Result<AdditionalCapabilities> {
        if !self.eat_after_lines(delimiter) {
            return Ok(AdditionalCapabilities::default());
        }
        self.newline();
        if !self.eat("f64") {
            return Err(self.error("unknown compute capability; expected `f64`"));
        }
        Ok(AdditionalCapabilities { f64: true })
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
        // Lookahead and ordinary parsing share a work budget.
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
        element: impl FnMut(&mut Self) -> Result<T>,
    ) -> Result<Vec<T>> {
        self.list_after(self.tokens[self.pos.saturating_sub(1)].span, end, element)
    }

    fn list_after<T>(
        &mut self,
        opener: Span,
        end: &str,
        mut element: impl FnMut(&mut Self) -> Result<T>,
    ) -> Result<Vec<T>> {
        let mut values = Vec::new();
        loop {
            self.newline();
            if self.eat(end) {
                return Ok(values);
            }
            // Leave an incompatible closer or the next declaration to its owner.
            if self.eof()
                || matches!(Self::word(self.token()), Some(")" | "]" | "}"))
                || (!self.probing && !self.at("const") && self.declaration_fence())
            {
                self.close(end, opener);
                return Ok(values);
            }
            values.push(element(self)?);
            let line = self.newline();
            if !self.eat(",") && !(end == "}" && line) {
                if !self.at(end) && matches!(end, ")" | "}" | "]" | "|") {
                    self.close(end, opener);
                    return Ok(values);
                }
                self.expect(end)?;
                return Ok(values);
            }
        }
    }

    fn synchronize(&mut self, start: usize) {
        self.in_accessor = false;
        if self.pos == start {
            self.bump();
        }
        while !self.eof() && !self.at("}") && !self.declaration_fence() && !self.at("import") {
            // A failed header may leave its entire body unread. Only a brace
            // outside that body can close the enclosing declaration list.
            if self.eat("{") {
                let mut depth = 1;
                while depth != 0 && !self.eof() && (self.at("const") || !self.declaration_fence()) {
                    if self.at("{") {
                        depth += 1;
                    } else if self.at("}") {
                        depth -= 1;
                    }
                    self.bump();
                }
                self.separated();
                break;
            }
            self.bump();
        }
    }

    fn declaration_fence(&self) -> bool {
        self.header_fence(false)
    }

    // Probe a complete prefix, never a residual brace depth. A separate
    // cursor prevents speculative attributes from publishing diagnostics.
    fn header_fence(&self, module_only: bool) -> bool {
        if !matches!(
            Self::word(self.token()),
            Some(
                "@" | "pub"
                    | "view"
                    | "kernel"
                    | "extern"
                    | "pure"
                    | "portable"
                    | "unsafe"
                    | "impl"
                    | "test"
                    | "fn"
                    | "const"
                    | "accessor"
                    | "struct"
                    | "enum"
                    | "trait"
                    | "type"
            )
        ) {
            return false;
        }
        let mut p = Parser::new(self.tokens);
        p.pos = self.pos;
        p.probing = true;
        if p.attributes().is_err() {
            return false;
        }
        if p.eat("pub") {
            p.newline();
        }
        if p.eat("view") {
            p.newline();
        }
        if p.eat("test") {
            return p.text().is_ok();
        }
        if module_only {
            return matches!(
                Self::word(p.token()),
                Some("struct" | "enum" | "impl" | "trait" | "import")
            );
        }
        if p.eat("kernel") {
            if !p.eat("[")
                || p.name().is_err()
                || p.additional_capabilities(",").is_err()
                || !p.eat("]")
            {
                return false;
            }
        } else if p.eat("extern") {
            if p.c_abi().is_err() {
                return false;
            }
        } else if p.eat("unsafe") {
            p.newline();
        } else {
            if p.eat("pure") {
                p.newline();
            }
            if p.eat("portable") && p.additional_capabilities("[").is_ok_and(|c| c.f64) {
                p.eat("]");
            }
            p.newline();
        }
        if p.at("impl") {
            return true;
        }
        if !matches!(
            Self::word(p.token()),
            Some("fn" | "const" | "accessor" | "struct" | "enum" | "trait" | "type")
        ) {
            return false;
        }
        let constant = p.eat("const");
        if !constant || p.at("fn") {
            p.bump();
        }
        p.newline();
        matches!(p.token().kind, Kind::Ident(_))
            && (!constant
                || matches!(
                    p.tokens.get(p.pos + 1).and_then(Self::word),
                    Some(":" | "=" | "(")
                ))
    }

    fn probe(&mut self, check: impl FnOnce(&mut Self) -> bool) -> bool {
        let mut p = Self::new(self.tokens);
        p.pos = self.pos;
        p.depth = self.depth;
        p.attempts = self.attempts;
        p.probing = true;
        let found = check(&mut p);
        self.attempts = p.attempts;
        found
    }
    fn arm_fence(&mut self) -> bool {
        !self.probing
            && self.probe(|p| {
                if p.pattern().is_err() {
                    return false;
                }
                if p.eat("if") && p.expression(Layout::Condition, 0).is_err() {
                    return false;
                }
                p.newline();
                p.at("=>") && p.errors.is_empty()
            })
    }
    fn for_pattern(&mut self) -> bool {
        self.probe(|p| {
            let Ok(pattern) = p.pattern() else {
                return false;
            };
            p.newline();
            p.at("in")
                || matches!(pattern.kind, PatternKind::Record(..))
                    && matches!(p.token().kind, Kind::Ident(_))
        })
    }
    fn report(&mut self, error: Diagnostic) {
        self.tree.errors.push(ErrorNode {
            span: error.primary.unwrap_or(self.token().span),
            openers: error.related.iter().map(|r| r.0).collect(),
        });
        self.errors.push(error);
    }
    fn missing(&mut self, end: &str, site: Span, opens: &[Span]) {
        let open = match end {
            ")" => "(",
            "}" => "{",
            "]" => "[",
            _ => "|",
        };
        let mut error = Diagnostic::invalid("V0301", format!("expected `{end}`")).at(site);
        for &s in opens {
            error
                .related
                .push((s, format!("`{open}` opened here; expected `{end}`")));
        }
        self.report(error);
    }
    fn close(&mut self, end: &str, open: Span) {
        let site = self.tokens[self.pos..]
            .iter()
            .find(|t| t.kind != Kind::Newline)
            .unwrap()
            .span;
        self.missing(end, site, &[open]);
        while self.pos > 0 && self.tokens[self.pos - 1].kind == Kind::Newline {
            self.pos -= 1;
        }
        if end != "|" {
            self.broken_boundaries.push(open.join(site));
            // The closer can move across the entire argument region, not
            // just its last token. Only a written callable pins its transfers;
            // an ordinary value block can move across the closer intact.
            for t in &mut self.tree.transfers {
                if open.end <= t.token.start
                    && t.token.end <= site.start
                    && !self.written_callables.iter().any(|body| {
                        open.start < body.start
                            && body.end <= site.start
                            && body.start <= t.token.start
                            && t.token.end <= body.end
                    })
                {
                    t.owner = None;
                    // A propagation on the callback itself can also apply to
                    // the enclosing call. Keep a written inner operand intact.
                    if let Some(value) = t.operand
                        && self.tree.roles.iter().any(|(role, header)| {
                            matches!(role, Role::Closure { .. }) && header.start == value.start
                        })
                    {
                        t.incomplete = true;
                    }
                }
            }
        }
    }
    fn block_fence(&mut self, open: Span) {
        let mut opens = vec![open];
        // A final written brace can close either body. No indentation or
        // previous parse can distinguish transfers between those boundaries.
        if (self.eof() || self.declaration_fence())
            && let Some(&(inner, close)) = self.closed_blocks.last()
            && inner.start > open.start
            && self.tokens[..self.pos]
                .iter()
                .rev()
                .find(|t| t.kind != Kind::Newline)
                .is_some_and(|t| t.span == close)
        {
            opens.push(inner);
            self.tree.compete(inner, close);
        }
        self.missing("}", self.token().span, &opens);
        self.broken_boundaries.push(open.join(self.token().span));
    }
    fn transfer(&mut self, token: Span, operand: Option<Span>) {
        let incomplete = operand.is_some_and(|s| {
            self.broken_boundaries
                .iter()
                .any(|b| s.start <= b.start && b.start <= s.end && b.end >= s.end)
        });
        self.tree.transfers.push(Transfer {
            token,
            operand,
            incomplete,
            owner: if incomplete { None } else { self.owner.clone() },
        });
    }

    fn declarations(&mut self, scope: DeclScope) -> Result<Vec<Decl>> {
        let mut declarations = Vec::new();
        self.separated();
        let members = scope != DeclScope::Module;
        while !self.eof() && !(members && self.at("}")) {
            if members && (self.at("import") || self.header_fence(true)) {
                break;
            }
            let start = self.pos;
            let errors = self.errors.len();
            let withheld = self.tree.withheld.len();
            let headers = self.tree.headers.len();
            let result = self.nested(|p| p.declaration(scope));
            self.owner = None;
            match result {
                Ok(decl) => {
                    if errors == self.errors.len() {
                        declarations.push(decl);
                    } else if !members {
                        let name = match &decl.kind {
                            DeclKind::Impl { target, .. } => match &target.kind {
                                TypeKind::Path(path) => {
                                    format!("impl {}", path.last().unwrap().name)
                                }
                                _ => "impl".into(),
                            },
                            _ => decl.name().unwrap_or("<declaration>").into(),
                        };
                        self.tree.withheld.insert(withheld, name);
                    }
                    if self.separated()
                        || self.eof()
                        || (members && self.at("}"))
                        || errors != self.errors.len() && self.declaration_fence()
                    {
                        continue;
                    }
                    self.report(self.error("expected a newline or semicolon between declarations"));
                }
                Err(error) => {
                    let exhausted = error.code == "V0302";
                    self.report(error);
                    if !members && let Some(h) = self.tree.headers.get(headers) {
                        self.tree.withheld.push(h.name.clone());
                    }
                    if exhausted {
                        break;
                    }
                }
            }
            self.synchronize(start);
        }
        Ok(declarations)
    }

    fn declaration(&mut self, scope: DeclScope) -> Result<Decl> {
        let start = self.token().span;
        self.signature = self.pos;
        let attributes = self.attributes()?;
        let public = self.eat("pub");
        if public {
            self.newline();
        }
        let view = self.eat("view");
        if view && !self.at("struct") && !self.at("enum") {
            return Err(self.error("expected struct or enum after view"));
        }
        let keyword = self.pos;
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
                let open = self.tokens[self.pos - 1].span;
                let name = match &target.kind {
                    TypeKind::Path(path) => format!("impl {}", path.last().unwrap().name),
                    _ => "impl".into(),
                };
                let parent = self.container.replace(name);
                let first_header = self.tree.headers.len();
                let members = self.declarations(member_scope)?;
                self.container = parent;
                if !self.eat("}") {
                    let mut fence = self.token().span;
                    for h in self.tree.headers[first_header..].iter_mut().rev() {
                        if h.receiver {
                            break;
                        }
                        h.parent = Parent::Uncertain;
                        fence = h.signature;
                        self.tree.withheld.push(h.name.clone());
                    }
                    fence = self.tokens
                        [self.tokens.partition_point(|t| t.span.start < fence.start)]
                    .span;
                    self.missing("}", fence, &[open]);
                }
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
                    "fn" => FunctionFlavor::PLAIN,
                    "accessor" => FunctionFlavor::Accessor {
                        // Keep `accessor always(...)` an ordinary method name.
                        always: self
                            .tokens
                            .get(self.pos + 1)
                            .is_some_and(|t| matches!(t.kind, Kind::Ident(_)))
                            && self.eat("always"),
                    },
                    modifier @ ("pure" | "portable") => {
                        let pure = modifier == "pure";
                        let portable = modifier == "portable" || self.eat_after_lines("portable");
                        let portable = if portable {
                            let additions = self.additional_capabilities("[")?;
                            if additions.f64 {
                                self.expect("]")?;
                            }
                            Some((additions, start))
                        } else {
                            None
                        };
                        self.expect("fn")?;
                        FunctionFlavor::Native { pure, portable }
                    }
                    "unsafe" => {
                        self.expect("fn")?;
                        FunctionFlavor::Unsafe
                    }
                    "kernel" => {
                        self.expect("[")?;
                        self.newline();
                        let site = self.token().span;
                        let profile = self.name()?;
                        let capabilities = self.additional_capabilities(",")?;
                        self.expect("]")?;
                        self.expect("fn")?;
                        FunctionFlavor::Kernel((profile, site), capabilities)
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
        let decl = Decl {
            span: self.span(start),
            public,
            attributes,
            kind,
        };
        let symbol = match &decl.kind {
            DeclKind::Const { name, .. } => Some((name, 14)),
            DeclKind::Struct { name, .. } => Some((name, 23)),
            DeclKind::Enum { name, .. } => Some((name, 10)),
            DeclKind::Type { name, .. } => Some((name, 26)),
            DeclKind::Trait { name, .. } => Some((name, 11)),
            DeclKind::Test { name, .. } => Some((name, 12)),
            DeclKind::Impl { target, .. } => {
                if let TypeKind::Path(path) = &target.kind {
                    self.tree.symbols.push((
                        format!("impl {}", path.last().unwrap().name),
                        3,
                        target.span,
                        decl.span,
                    ));
                }
                None
            }
            _ => None,
        };
        if let Some((name, kind)) = symbol
            && let Some(token) = self.tokens[keyword + 1..self.pos].iter().find(|t| {
                Self::word(t) == Some(name.as_str())
                    || matches!(&t.kind,Kind::Literal(Literal::Text(text)) if text==name)
            })
        {
            self.tree
                .symbols
                .push((name.clone(), kind, token.span, decl.span));
        }
        Ok(decl)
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
        // A bare parameter named value or shape is still an ordinary source.
        let word = Self::word(self.token());
        let inherited = matches!(word, Some("value" | "shape"))
            && self.tokens[self.pos + 1..]
                .iter()
                .find(|t| t.kind != Kind::Newline)
                .is_some_and(|t| {
                    matches!(&t.kind, Kind::Ident(_)) || Self::word(t) == Some("self")
                });
        let kind = match (inherited, word) {
            (true, Some("shape")) => SourceKind::Shape,
            (true, _) => SourceKind::Value,
            _ => SourceKind::Broad,
        };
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
        let mut operation = Vec::new();
        while !inherited && self.eat(".") {
            operation.push(self.name()?);
        }
        let substitutions = if !operation.is_empty() && self.eat("(") {
            self.list(")", |p| {
                p.expect("value")?;
                let formal = p.name()?;
                p.expect("from")?;
                Ok((formal, p.origin_list(false)?))
            })?
        } else {
            Vec::new()
        };
        Ok(DependencyTerm {
            name,
            operation,
            substitutions,
            kind,
            selector,
            span: self.span(start),
        })
    }

    fn lending_clauses(&mut self) -> Result<Vec<LendingClause>> {
        if !self.eat_after_lines("lends") {
            return Ok(vec![]);
        }
        self.expect("(")?;
        self.list(")", |p| {
            let start = p.token().span;
            let mut path = vec![p.name()?];
            while p.eat(".") {
                path.push(p.name()?);
            }
            let growth = p.eat_after_lines("<=");
            if !growth {
                p.expect("from")?;
            }
            let terms = p.origin_list(false)?;
            Ok(LendingClause {
                path,
                growth,
                terms,
                span: p.span(start),
            })
        })
    }

    fn function(&mut self, flavor: FunctionFlavor, scope: DeclScope) -> Result<Function> {
        let errors = self.errors.len();
        self.newline();
        let selection = self.token().span;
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
        let lends = self.lending_clauses()?;
        let predicates = self.predicates()?;
        let flavor = if flavor == FunctionFlavor::PLAIN && self.eat_after_lines("via") {
            FunctionFlavor::Via(self.name()?)
        } else {
            flavor
        };
        let requires =
            if matches!(flavor, FunctionFlavor::Kernel(..)) && self.eat_after_lines("requires") {
                Some(self.expression(Layout::Condition, 0)?)
            } else {
                None
            };
        let signature = self.span(self.tokens[self.signature].span);
        let flavor = match flavor {
            FunctionFlavor::Native { pure, portable } => FunctionFlavor::Native {
                pure,
                portable: portable.map(|(profile, _)| (profile, signature)),
            },
            other => other,
        };
        self.tree.headers.push(Header {
            name: name.clone(),
            selection,
            signature,
            extent: signature,
            parent: if scope == DeclScope::Module {
                Parent::Module
            } else {
                Parent::Member(self.container.clone().unwrap_or_else(|| "trait".into()))
            },
            receiver: parameters
                .first()
                .is_some_and(|p| p.name == "self" && p.ty.is_none()),
        });
        self.owner = (errors == self.errors.len()).then(|| name.clone());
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
        let extent = self.span(self.tokens[self.signature].span);
        self.tree.headers.last_mut().unwrap().extent = extent;
        Ok(Function {
            name,
            flavor,
            generics,
            parameters,
            result_intent,
            result,
            from,
            lends,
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
        let lends = self.lending_clauses()?;
        let default = self
            .eat("=")
            .then(|| self.expression(Layout::Delimited, 0))
            .transpose()?;
        Ok(Parameter {
            lends,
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
            Some("[" | "view") => {
                let stored = self.eat("view");
                let mutable = stored && self.eat("mut");
                self.expect("[")?;
                let elem = Box::new(self.ty()?);
                self.expect("]")?;
                if stored {
                    TypeKind::RangeView { mutable, elem }
                } else {
                    TypeKind::BorrowedRange(elem)
                }
            }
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
                        lends: p.lending_clauses()?,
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
                    let result = Box::new(self.result_header()?);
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
                        lends: if named {
                            self.lending_clauses()?
                        } else {
                            vec![]
                        },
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
                        self.type_arguments(false)?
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

    // Resume at a separator of this list, not one inside a failed child.
    // Replay delimiter depth only; never reinterpret a specialization as indexing.
    fn recover_element(&mut self, start: usize, block: bool) {
        let mut stack = Vec::new();
        self.pos = start;
        while !self.eof() {
            if self.pos > start
                && (block || stack.is_empty() && !self.at("const"))
                && self.declaration_fence()
            {
                break;
            }
            match Self::word(self.token()) {
                Some("(") => stack.push(")"),
                Some("[") => stack.push("]"),
                Some("{") => stack.push("}"),
                Some(c @ (")" | "]" | "}")) => {
                    if stack.last() == Some(&c) {
                        stack.pop();
                    } else if !block || c == "}" {
                        break;
                    }
                }
                Some(",") if !block && stack.is_empty() => break,
                _ if block && stack.is_empty() && self.token().kind == Kind::Newline => break,
                _ => (),
            }
            self.bump();
        }
    }

    fn type_arguments(&mut self, observe: bool) -> Result<Vec<TypeArgument>> {
        let mut roles = Vec::new();
        let args = self.list("]", |p| {
            let start = p.pos;
            let begin = p.token().span;
            let constant = p.at("const");
            let errors = p.errors.len();
            let parsed = p.type_argument().and_then(|arg| {
                let end = p.pos;
                p.newline();
                if !matches!(Self::word(p.token()), Some("," | "]" | ")" | "}"))
                    && !p.eof()
                    && (p.at("const") || !p.declaration_fence())
                {
                    return Err(p.error("expected `,` or `]`"));
                }
                p.pos = end;
                Ok(arg)
            });
            let arg = match parsed {
                Ok(arg) => Some(arg),
                Err(e) if e.code != "V0302" && !p.probing => {
                    p.report(e);
                    p.recover_element(start, false);
                    constant.then(|| {
                        TypeArgument::Constant(Expr {
                            span: p.span(begin),
                            kind: ExprKind::Missing,
                        })
                    })
                }
                Err(e) => return Err(e),
            };
            if observe {
                let form = arg.as_ref().map_or(ArgumentForm::DamagedUnknown, |a| {
                    ArgumentForm::of(a, errors != p.errors.len())
                });
                roles.push((Role::Argument(form), p.span(begin)));
            }
            Ok(arg)
        })?;
        if observe {
            self.tree.roles.extend(roles);
        }
        Ok(args.into_iter().flatten().collect())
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
        if self.eat("const") {
            return Ok(TypeArgument::Constant(
                self.expression(Layout::Delimited, 0)?,
            ));
        }
        if matches!(self.token().kind, Kind::Literal(_)) {
            return Ok(TypeArgument::Constant(self.prefix(Layout::Delimited, 0)?));
        }
        let ty = self.component_type()?;
        Ok(
            if matches!(&ty.kind,TypeKind::Path(path) if path.iter().all(|p|p.arguments.is_empty()))
            {
                TypeArgument::PathArg(ty)
            } else {
                TypeArgument::Type(ty)
            },
        )
    }

    fn block(&mut self) -> Result<Block> {
        self.newline();
        let start = self.token().span;
        self.expect("{")?;
        self.separated();
        let mut statements = Vec::new();
        let mut tail = None;
        while !self.eat("}") {
            if self.eof() || self.at(")") || self.at("]") || self.declaration_fence() {
                self.block_fence(start);
                return Ok(Block {
                    span: self.span(start),
                    statements,
                    tail,
                });
            }
            let statement = self.pos;
            let start = self.token().span;
            let kind = match self.statement() {
                Ok(StmtKind::Expression(place)) if self.eat_after_lines("}") => {
                    tail = Some(Box::new(place));
                    break;
                }
                Ok(kind) => kind,
                Err(error) if !self.probing && error.code != "V0302" => {
                    self.report(error);
                    self.recover_element(statement, true);
                    self.separated();
                    continue;
                }
                Err(error) => return Err(error),
            };
            statements.push(Stmt {
                span: self.span(start),
                kind,
            });
            if !self.separated()
                && !self.at("}")
                && !self.eof()
                && !self.at(")")
                && !self.at("]")
                && !self.declaration_fence()
            {
                let error = self.error("expected a newline, semicolon, or end of block");
                if self.probing {
                    return Err(error);
                }
                self.report(error);
                self.recover_element(self.pos, true);
                self.separated();
            }
        }
        self.closed_blocks
            .push((start, self.tokens[self.pos - 1].span));
        Ok(Block {
            span: self.span(start),
            statements,
            tail,
        })
    }

    fn statement(&mut self) -> Result<StmtKind> {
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
                StmtKind::Expression(place)
            }
        };
        Ok(kind)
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
        let before_lines = self.pos;
        let crossed_line = self.newline();
        let sibling = crossed_line
            && matches!(
                self.token().kind,
                Kind::Keyword("let" | "var" | "defer" | "import")
            );
        let start = self.token().span;
        if sibling
            || self.at(")")
            || self.at("]")
            || self.at("}")
            || self.at(",")
            || self.at(";")
            || self.eof()
            || self.declaration_fence()
        {
            // Leave the separator for the enclosing block, not the missing operand.
            if sibling {
                self.pos = before_lines;
            }
            let mut site = start;
            if (sibling || (minimum > 0 && (crossed_line || self.at(";")))) && before_lines > 0 {
                site = self.tokens[before_lines - 1].span;
                site.start = site.end;
            }
            self.report(Diagnostic::invalid("V0301", "expected expression").at(site));
            self.broken_boundaries.push(site.join(start));
            return Ok(Expr {
                span: Span {
                    end: site.start,
                    ..site
                },
                kind: ExprKind::Missing,
            });
        }
        let mut left = self.prefix(layout, minimum)?;
        let mut previous_nonassociative = None;
        // Bound the height of left-nested ASTs as well as recursive grammar calls.
        for _ in 0..256 {
            if matches!(layout, Layout::Delimited) {
                let before = self.pos;
                if self.newline() && self.arm_depth > 0 && self.arm_fence() {
                    self.pos = before;
                    return Ok(left);
                }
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
                    "(" => {
                        match left.kind {
                            ExprKind::Specialize(..) => {
                                self.tree.roles.push((Role::SpecializedCallee, left.span))
                            }
                            ExprKind::Index(..) => {
                                self.tree.roles.push((Role::IndexedCallee, left.span))
                            }
                            _ => (),
                        }
                        ExprKind::Call(Box::new(left), self.list(")", Self::argument)?)
                    }
                    "[" => self.bracket(left)?,
                    "." if self.eat("[") => {
                        let errors = self.errors.len();
                        let args = self.type_arguments(true)?;
                        if args.is_empty() && errors == self.errors.len() {
                            return Err(self.error("specialization requires an argument"));
                        }
                        ExprKind::Specialize(Box::new(left), args)
                    }
                    "." => {
                        let continued =
                            self.pos >= 2 && self.tokens[self.pos - 2].kind == Kind::Newline;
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
                        if continued {
                            self.tree
                                .roles
                                .push((Role::ContinuedMember, self.span(start)));
                        }
                        ExprKind::Field(Box::new(left), name)
                    }
                    "?" => {
                        self.transfer(self.tokens[self.pos - 1].span, Some(left.span));
                        ExprKind::Propagate(Box::new(left))
                    }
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
            if precedence == RECOVERY && previous_nonassociative == Some(RECOVERY) {
                return Err(self.error("group nested recovery with parentheses or a block"));
            }
            if matches!(op, ".." | "..=") && matches!(left.kind, ExprKind::Range { .. })
                || previous_nonassociative == Some(precedence)
            {
                return Err(self.error("parenthesize repeated comparisons or ranges"));
            }
            self.bump();
            let kind = match op {
                "catch" => {
                    let errors = self.errors.len();
                    let handler = Box::new(self.arm(layout, false)?);
                    let anchor = self.tokens[self
                        .tokens
                        .partition_point(|t| t.span.start < handler.body.span.start)]
                    .span;
                    self.tree.catches.push(Handler {
                        value: Some(left.span),
                        pattern: handler.pattern.span,
                        body: handler.body.span,
                        anchor,
                        uncertain: errors != self.errors.len(),
                    });
                    ExprKind::Catch {
                        value: Box::new(left),
                        handler,
                    }
                }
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
            if matches!(precedence, RECOVERY | COMPARISON | RANGE) {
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

    fn prefix(&mut self, layout: Layout, minimum: u8) -> Result<Expr> {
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
                            parser.owner.clone_from(&self.owner);
                            let value = parser.expression(Layout::Delimited, 0)?;
                            if !parser.eof() {
                                return Err(parser.error("expected end of interpolation"));
                            }
                            self.tree.transfers.extend(parser.tree.transfers);
                            self.tree.roles.extend(parser.tree.roles);
                            self.tree.arms.extend(parser.tree.arms);
                            self.tree.catches.extend(parser.tree.catches);
                            for error in parser.errors {
                                self.report(error);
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
                self.for_expr(Some(label.clone()))?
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
                        Some(Box::new(self.expression(layout, RANGE + 1)?))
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
                Some("take")
                    if self.tokens[self.pos + 1..]
                        .iter()
                        .find(|t| t.kind != Kind::Newline)
                        .and_then(Self::word)
                        == Some("(") =>
                {
                    self.closure(layout)?
                }
                Some("-" | "~" | "mut" | "take" | "not") => {
                    let op = static_word(self.bump());
                    ExprKind::Unary(op, Box::new(self.expression(layout, 15)?))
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
                Some("for") => self.for_expr(None)?,
                Some("match") => {
                    self.bump();
                    let scrutinee = Box::new(self.expression(Layout::ControlHead, 0)?);
                    self.newline();
                    self.expect("{")?;
                    let mut first = true;
                    self.arm_depth += 1;
                    let arms = self.list("}", |p| {
                        let errors = p.errors.len();
                        p.tree.match_heads.push((p.token().span, scrutinee.span));
                        let arm = p.arm(Layout::Statement, true)?;
                        if !first && errors == p.errors.len() {
                            p.tree.arms.push(arm.pattern.span.join(arm.body.span));
                        }
                        first = false;
                        Ok(arm)
                    });
                    self.arm_depth -= 1;
                    let arms = arms?;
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
                        // A transfer in a handler cannot absorb a second recovery.
                        Some(Box::new(
                            self.expression(layout, minimum.min(RECOVERY + 1))?,
                        ))
                    };
                    if kind == "return" {
                        self.transfer(start, value.as_ref().map(|v| v.span));
                    }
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
                        Some("for") => self.nested(|p| p.for_expr(None))?,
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
        let open = self.bump().span;
        let catches = self.tree.catches.len();
        self.newline();
        if self.eat(")") {
            return Ok(ExprKind::Tuple(Vec::new()));
        }
        let first = self.expression(Layout::Delimited, 0)?;
        if self.eat(",") {
            let mut values = vec![first];
            values.extend(self.list_after(open, ")", |p| p.expression(Layout::Delimited, 0))?);
            Ok(ExprKind::Tuple(values))
        } else {
            if !self.eat(")") {
                self.close(")", open);
                for handler in &mut self.tree.catches[catches..] {
                    handler.value = None;
                    handler.uncertain = true;
                }
            }
            Ok(ExprKind::Group(Box::new(first)))
        }
    }

    fn array(&mut self) -> Result<ExprKind> {
        let open = self.bump().span;
        self.newline();
        if self.eat("]") {
            return Ok(ExprKind::Array(Vec::new()));
        }
        let first = self.expression(Layout::Delimited, 0)?;
        if self.eat(";") {
            let count = self.expression(Layout::Delimited, 0)?;
            if !self.eat("]") {
                self.close("]", open);
            }
            Ok(ExprKind::Repeat(Box::new(first), Box::new(count)))
        } else {
            let mut values = vec![first];
            if self.eat(",") {
                values.extend(self.list_after(open, "]", |p| p.expression(Layout::Delimited, 0))?);
            } else if !self.eat("]") {
                self.close("]", open);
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
        let values = self.list("]", |p| p.expression(Layout::Delimited, 0))?;
        if values.is_empty() {
            return Err(self.error("index requires an argument"));
        }
        Ok(ExprKind::Index(Box::new(base), values))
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
            if !self.eat("=") {
                self.report(self.error("expected `=`"));
            }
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

    fn for_expr(&mut self, label: Option<String>) -> Result<ExprKind> {
        self.newline();
        let start = self.token().span;
        self.expect("for")?;
        let head = if self.at("{") {
            ForHead::Repeat
        } else if self.at("let") || !self.for_pattern() {
            ForHead::Condition(self.condition()?)
        } else {
            let pattern = self.pattern()?;
            if !self.eat("in") {
                self.report(self.error("expected `in`"));
            }
            ForHead::In(pattern, self.expression(Layout::ControlHead, 0)?)
        };
        let body = self.block()?;
        match head {
            ForHead::Condition(Condition::Let(..)) => {
                self.tree.roles.push((Role::ForLet, self.span(start)))
            }
            ForHead::In(..) => self.tree.roles.push((Role::ForIn, self.span(start))),
            _ => (),
        }
        Ok(ExprKind::For {
            label,
            head: Box::new(head),
            body,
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
        if !self.eat("=>") {
            self.report(self.error("expected `=>`"));
            if self.at("=") || self.at(">") {
                self.bump();
            }
        }
        let body = self.expression(layout, if allow_guard { 0 } else { RECOVERY + 1 })?;
        Ok(Arm {
            pattern,
            guard,
            body,
        })
    }

    fn closure(&mut self, layout: Layout) -> Result<ExprKind> {
        let start = self.token().span;
        let errors = self.errors.len();
        let captures = if self.eat("take") {
            self.newline();
            self.expect("(")?;
            let names = self.list(")", Self::name)?;
            self.newline();
            Some(names)
        } else {
            None
        };
        let mode = if captures.is_some() {
            Some("own")
        } else {
            self.callable_mode()?
        };
        let mut written = Vec::new();
        let parameters = if self.eat("||") {
            Vec::new()
        } else {
            if !self.eat("|") {
                self.report(self.error(if captures.is_some() {
                    "expected `|parameters|` or `||` after capture list; use `take value` to move a value"
                } else {
                    "expected `|`"
                }));
            }
            self.list("|", |p| {
                written.push(p.token().span);
                let intent = p.intent();
                let name = p.parameter_name()?;
                let ty = p.eat(":").then(|| p.ty()).transpose()?;
                Ok(ClosureParam { name, intent, ty })
            })?
        };
        let result = self.eat("->").then(|| self.result_header()).transpose()?;
        let complete = errors == self.errors.len();
        let header = self.span(start);
        let block = self.at("{");
        let role = self.tree.roles.len();
        self.tree.roles.push((
            Role::Closure {
                complete,
                parameters: written,
                result: result.as_ref().map(|ty| ty.span),
                captures: captures.is_some(),
                expression: None,
            },
            header,
        ));
        let outer = std::mem::replace(&mut self.owner, complete.then(|| "closure".into()));
        let body = if block {
            self.block().map(|body| Expr {
                span: body.span,
                kind: ExprKind::Block(body),
            })
        } else {
            self.expression(layout, 0)
        };
        self.owner = outer;
        let body = Box::new(body?);
        if complete {
            // Include the written terminator in the proof of containment.
            // A delimiter still at the recovery site cannot pin this body.
            let boundary = if block {
                self.closed_blocks
                    .last()
                    .and_then(|(l, r)| (l.join(*r) == body.span).then_some(*r))
            } else if matches!(layout, Layout::Statement) && self.token().kind == Kind::Newline {
                // Expression parsing already consumed continuation lines. Only
                // statement layout makes a remaining newline a terminator.
                Some(self.token().span)
            } else {
                self.tokens[self.pos..]
                    .iter()
                    .find(|t| t.kind != Kind::Newline)
                    .filter(|t| matches!(Self::word(t), Some(")" | "]" | "}" | "," | ";")))
                    .map(|t| t.span)
            };
            if let Some(end) = boundary {
                self.written_callables.push(header.join(end));
            }
        }
        if !block && let Role::Closure { expression, .. } = &mut self.tree.roles[role].0 {
            *expression = Some(body.span);
        }
        Ok(ExprKind::Closure {
            captures,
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

const RECOVERY: u8 = 1;
const COMPARISON: u8 = 7;
const RANGE: u8 = 8;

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
        ".." | "..=" => RANGE,
        "==" | "!=" | "<" | "<=" | ">" | ">=" | "implements" => COMPARISON,
        "and" => 5,
        "or" => 4,
        "catch" | "??" => RECOVERY,
        _ => return None,
    };
    Some((op, precedence))
}
