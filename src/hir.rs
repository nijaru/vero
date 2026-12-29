use crate::diag::{Diagnostic, FileId, Result, SourceMap, Span};
use crate::pkg::{self, PackageGraph};
use crate::syntax::ast::{
    Decl, DeclKind, Expr, ExprKind, FunctionFlavor, Import, ImportItem, ImportOrigin,
};
use crate::syntax::{self, ast, lexer::Literal};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct DeclId {
    pub file: FileId,
    pub index: usize,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Binding {
    Module(PathBuf),
    Declaration(DeclId),
    Standard(Vec<String>),
}

impl Binding {
    pub(crate) fn standard_member(mut prefix: Vec<String>, name: &str) -> Self {
        if prefix.is_empty()
            && let Some(module) = pkg::standard_module(name)
        {
            return Self::Module(module);
        }
        prefix.push(name.to_owned());
        Self::Standard(prefix)
    }
}

#[derive(Debug, Default)]
pub struct Module {
    pub package: PathBuf,
    pub files: Vec<FileId>,
    pub declarations: BTreeMap<String, DeclId>,
    pub exports: BTreeMap<String, Binding>,
    pub tests: BTreeMap<String, DeclId>,
    pub wildcards: Vec<Binding>,
}

#[derive(Debug, Default)]
pub struct HirFile {
    pub recovery: syntax::recovery::Recovery,
    pub module: PathBuf,
    pub declarations: Vec<Decl>,
    pub imports: BTreeMap<String, Binding>,
    pub wildcards: Vec<Binding>,
    // Each import opens a new lexical environment through the end of its block.
    // The prior environment resumes at the closing brace, including for tails
    // that the checker visits out of order during branch inference.
    environments: BTreeMap<u32, Option<u32>>,
    block_imports: BTreeMap<u32, BlockImport>,
}

#[derive(Debug)]
pub(crate) struct BlockImport {
    pub start: u32,
    visible_from: u32,
    parent: Option<u32>,
    block: Span,
    pub bindings: BTreeMap<String, Binding>,
    pub wildcard: Option<Binding>,
}

impl HirFile {
    fn environment(&self, at: u32) -> Option<u32> {
        self.environments
            .range(..=at)
            .next_back()
            .and_then(|(_, &id)| id)
    }

    pub(crate) fn block_imports(
        &self,
    ) -> impl Iterator<Item = (std::ops::Range<u32>, &BlockImport)> {
        self.block_imports
            .values()
            .map(|import| (import.visible_from..import.block.end, import))
    }

    pub(crate) fn local_imports(&self, at: u32) -> impl Iterator<Item = &BlockImport> {
        std::iter::successors(self.environment(at), |id| self.block_imports[id].parent)
            .map(|id| &self.block_imports[&id])
    }
}

#[derive(Debug, Default)]
pub struct Program {
    pub modules: BTreeMap<PathBuf, Module>,
    pub files: BTreeMap<FileId, HirFile>,
    /// Mathematical candidates. The checker still determines scalar widths and overflow.
    pub integer_constants: BTreeMap<DeclId, i128>,
    /// Filesystem resolutions made while following imports, including absent children.
    pub import_routes: BTreeMap<PathBuf, Option<PathBuf>>,
    pub import_references: Vec<(Span, String, Binding)>,
    /// Bare names used as record field values, including shorthand. The
    /// editor can distinguish an explicit label by the preceding colon.
    pub(crate) record_names: BTreeSet<(FileId, u32)>,
}

impl Program {
    pub fn declaration(&self, id: DeclId) -> &Decl {
        &self.files[&id.file].declarations[id.index]
    }

    pub fn has_main(&self, module: &Path) -> bool {
        self.modules[module]
            .declarations
            .get("main")
            .is_some_and(|id| {
                matches!(&self.declaration(*id).kind, DeclKind::Function(function)
                if function.flavor == FunctionFlavor::Normal)
            })
    }

    /// Resolve imports and module declarations. The checker owns value locals,
    /// compiler-provided standard declarations and prelude fallback.
    pub fn lookup(&self, file: FileId, name: &str, site: Span) -> Result<Option<Binding>> {
        self.lookup_with_standard(file, name, site, |_| false)
    }

    pub(crate) fn lookup_with_standard(
        &self,
        file: FileId,
        name: &str,
        site: Span,
        standard: impl Fn(&[String]) -> bool,
    ) -> Result<Option<Binding>> {
        let file = &self.files[&file];
        let module = &self.modules[&file.module];
        if let Some(binding) = file
            .local_imports(site.start)
            .find_map(|scope| scope.bindings.get(name))
        {
            return Ok(Some(binding.clone()));
        }
        if let Some(binding) = file.imports.get(name) {
            return Ok(Some(binding.clone()));
        }
        if let Some(decl) = module.declarations.get(name) {
            return Ok(Some(Binding::Declaration(*decl)));
        }
        if let Some(binding) = module.exports.get(name) {
            return Ok(Some(binding.clone()));
        }
        self.wildcard_member(
            file.local_imports(site.start)
                .filter_map(|scope| scope.wildcard.as_ref())
                .chain(&file.wildcards)
                .chain(&module.wildcards),
            name,
            site,
            standard,
        )
    }

    pub(crate) fn public_member(
        &self,
        module: &Path,
        name: &str,
        site: Span,
    ) -> Result<Option<Binding>> {
        let module = &self.modules[module];
        if let Some(binding) = module.exports.get(name) {
            return Ok(Some(binding.clone()));
        }
        if module.declarations.contains_key(name) {
            return Ok(None);
        }
        self.wildcard_member(&module.wildcards, name, site, |_| false)
    }

    fn wildcard_member<'a>(
        &'a self,
        roots: impl IntoIterator<Item = &'a Binding>,
        name: &str,
        site: Span,
        standard: impl Fn(&[String]) -> bool,
    ) -> Result<Option<Binding>> {
        let mut pending: Vec<_> = roots.into_iter().collect();
        let mut visited = BTreeSet::new();
        let mut candidate = None;
        while let Some(binding) = pending.pop() {
            let found = match binding {
                Binding::Standard(prefix) => {
                    let item = Binding::standard_member(prefix.clone(), name);
                    if matches!(&item, Binding::Standard(path) if !standard(path)) {
                        continue;
                    }
                    item
                }
                Binding::Module(path) if visited.insert(path) => {
                    let module = &self.modules[path];
                    let Some(item) = module.exports.get(name) else {
                        if !module.declarations.contains_key(name) {
                            pending.extend(&module.wildcards);
                        }
                        continue;
                    };
                    item.clone()
                }
                _ => continue,
            };
            if candidate.as_ref().is_some_and(|prior| prior != &found) {
                return Err(Diagnostic::invalid(
                    "V0404",
                    format!("ambiguous wildcard import of {name}"),
                )
                .at(site)
                .hint("Import the intended item explicitly or qualify it with a module alias."));
            }
            candidate = Some(found);
        }
        Ok(candidate)
    }
}

pub type Overlay = BTreeMap<PathBuf, String>;

pub fn build(graph: &PackageGraph, sources: &mut SourceMap) -> Result<Program> {
    build_with_overlay(graph, sources, &Overlay::new())
}

pub fn build_with_overlay(
    graph: &PackageGraph,
    sources: &mut SourceMap,
    overlay: &Overlay,
) -> Result<Program> {
    build_selected(graph, &graph.selected, sources, overlay)
}

pub(crate) fn build_selected(
    graph: &PackageGraph,
    selection: &[PathBuf],
    sources: &mut SourceMap,
    overlay: &Overlay,
) -> Result<Program> {
    build_tracking(graph, selection, sources, overlay, &mut |_| {}, None)
}

/// Report attempted modules and filesystem probes even when construction fails.
pub(crate) fn build_tracking(
    graph: &PackageGraph,
    selection: &[PathBuf],
    sources: &mut SourceMap,
    overlay: &Overlay,
    observe: &mut dyn FnMut(&Path),
    syntax_errors: Option<&mut Vec<Diagnostic>>,
) -> Result<Program> {
    let mut builder = Builder {
        graph,
        sources,
        overlay,
        observe,
        syntax_errors,
        exports: BTreeMap::new(),
        imports: BTreeMap::new(),
        program: Program::default(),
        pending: Vec::new(),
        local: VecDeque::new(),
        owners: BTreeMap::new(),
    };
    for package in graph.packages.values().chain([pkg::standard_library()]) {
        for module in package.modules.keys() {
            builder.owners.insert(module.clone(), package.id.clone());
        }
    }
    for module in selection {
        builder.load_module(module)?;
    }

    // Prelude receiver methods are available without a module import.
    builder.load_module(&pkg::core_module())?;
    builder.load_module(&pkg::standard_module("map").unwrap())?;

    // Imports may use aliases introduced later in the same file or through cycles
    // between modules. Resolve bindings only once their route reaches a declaration.
    while !builder.pending.is_empty() || !builder.local.is_empty() {
        // File imports are unordered. Block imports instead see only preceding
        // statements; finish any newly loaded module's exports before advancing.
        if builder.pending.is_empty() {
            let local = builder.local.pop_front().unwrap();
            match builder.resolve(&local) {
                Ok(()) => continue,
                Err(ImportFailure::Invalid(e)) => return Err(e),
                Err(failure) if builder.pending.is_empty() => {
                    return Err(failure.diagnostic(local.span));
                }
                Err(_) => builder.local.push_front(local),
            }
        }
        let mut deferred = Vec::new();
        let mut progress = false;
        for pending in std::mem::take(&mut builder.pending) {
            match builder.resolve(&pending) {
                Ok(()) => progress = true,
                Err(ImportFailure::Invalid(e)) => return Err(e),
                Err(failure) => deferred.push((pending, failure)),
            }
        }
        progress |= !builder.pending.is_empty();
        if !progress {
            // An unresolved edge is a cycle only if every missing name has a
            // pending provider. Otherwise report the missing leaf, not its users.
            for (pending, failure) in &deferred {
                if !deferred.iter().any(|(provider, _)| {
                    let module = &builder.program.files[&provider.file].module;
                    match failure {
                        ImportFailure::Root(name) => {
                            provider.span != pending.span
                                && (provider.file == pending.file
                                    || (provider.public
                                        && module == &builder.program.files[&pending.file].module))
                                && provider.provides(name)
                        }
                        ImportFailure::Member(path, name) => {
                            provider.public && module == path && provider.provides(name)
                        }
                        ImportFailure::Invalid(_) => unreachable!(),
                    }
                }) {
                    return Err(failure.diagnostic(pending.span));
                }
            }
            return Err(Diagnostic::invalid(
                "V0406",
                "import alias cycle without a canonical declaration",
            )
            .at(deferred[0].0.span)
            .hint("Point one alias at a declared item or a concrete module path."));
        }
        builder
            .pending
            .extend(deferred.into_iter().map(|(pending, _)| pending));
    }
    builder.fold_constants()?;
    Ok(builder.program)
}

enum ImportFailure {
    Root(String),
    Member(PathBuf, String),
    Invalid(Diagnostic),
}

impl From<Diagnostic> for ImportFailure {
    fn from(error: Diagnostic) -> Self {
        Self::Invalid(error)
    }
}

impl ImportFailure {
    fn diagnostic(&self, span: Span) -> Diagnostic {
        match self {
            Self::Root(name) => unresolved(span, format!("unresolved import root {name:?}"))
                .hint("Declare the alias in [dependencies], import a module alias, or use a leading dot for a local module."),
            Self::Member(path, name) if let Some(module) = pkg::standard_namespace(path) =>
                unresolved(span, format!("std.{module} has no public member {name:?}"))
                    .hint("Check the spelling and the standard library module."),
            Self::Member(path, name) => unresolved(span, format!("{} has no public member {name:?}", path.display()))
                .hint("Check the spelling and module path. A dependency must expose the item through its public facade."),
            Self::Invalid(error) => error.clone(),
        }
    }
}

struct Pending {
    file: FileId,
    public: bool,
    import: Import,
    span: Span,
    block: Option<Span>,
}

impl Pending {
    fn names(&self) -> impl Iterator<Item = &String> {
        let import = &self.import;
        let single = import
            .alias
            .as_ref()
            .or(import.path.last())
            .filter(|_| import.items.is_empty());
        single
            .into_iter()
            .chain(import.items.iter().filter_map(|item| match item {
                ImportItem::Named { name, alias } => Some(alias.as_ref().unwrap_or(name)),
                ImportItem::Wildcard => None,
            }))
    }

    fn provides(&self, name: &str) -> bool {
        self.names().any(|alias| alias == name)
    }
}

// Traverse the parsed tree once for graph edges, without interpreting calls,
// types or control flow. Even an import in a nested closure can load a module.
struct BodySites<'a> {
    imports: &'a mut VecDeque<Pending>,
    record_names: &'a mut BTreeSet<(FileId, u32)>,
}

impl BodySites<'_> {
    fn declaration(&mut self, decl: &Decl) {
        match &decl.kind {
            DeclKind::Function(f) => {
                for p in &f.parameters {
                    if let Some(value) = &p.default {
                        self.expr(value);
                    }
                }
                if let Some(expr) = &f.requires {
                    self.expr(expr);
                }
                if let Some(block) = &f.body {
                    self.block(block);
                }
            }
            DeclKind::Impl { members, .. } | DeclKind::Trait { members, .. } => {
                for member in members {
                    self.declaration(member);
                }
            }
            DeclKind::Test { body, .. } => self.block(body),
            DeclKind::Const { value, .. } => self.expr(value),
            _ => {}
        }
    }

    fn block(&mut self, block: &ast::Block) {
        use ast::StmtKind::*;
        for stmt in &block.statements {
            match &stmt.kind {
                Import(import) => self.imports.push_back(Pending {
                    file: stmt.span.file,
                    public: false,
                    import: import.clone(),
                    span: stmt.span,
                    block: Some(block.span),
                }),
                Binding {
                    value, otherwise, ..
                } => {
                    self.expr(value);
                    if let Some(other) = otherwise {
                        self.block(other);
                    }
                }
                Assign { place, value, .. } => {
                    self.expr(place);
                    self.expr(value);
                }
                Expression(e) | Defer(e) | Yield(e) => self.expr(e),
            }
        }
        if let Some(tail) = &block.tail {
            self.expr(tail);
        }
    }

    fn arm(&mut self, arm: &ast::Arm) {
        if let Some(guard) = &arm.guard {
            self.expr(guard);
        }
        self.expr(&arm.body);
    }

    fn condition(&mut self, condition: &ast::Condition) {
        let (ast::Condition::Value(expr) | ast::Condition::Let(_, expr)) = condition;
        self.expr(expr);
    }

    fn expr(&mut self, expr: &Expr) {
        use ExprKind::*;
        match &expr.kind {
            Missing => unreachable!("incomplete expression admitted to HIR"),
            Name(_) | Case(_) | Literal(_) => {}
            Block(body) | Unsafe(body) => self.block(body),
            Group(e)
            | Spread(e)
            | Field(e, _)
            | Propagate(e)
            | Unary(_, e)
            | Comptime(e)
            | Closure { body: e, .. } => self.expr(e),
            Array(items) | Tuple(items) => {
                for item in items {
                    self.expr(item);
                }
            }
            Index(base, items) => {
                self.expr(base);
                for item in items {
                    self.expr(item);
                }
            }
            Specialize(base, args) => {
                self.expr(base);
                for arg in args {
                    if let ast::TypeArgument::Constant(e) = arg {
                        self.expr(e);
                    }
                }
            }
            Record {
                constructor,
                fields,
            } => {
                self.expr(constructor);
                for field in fields {
                    if let Name(name) = &field.value.kind
                        && field.name.as_ref() == Some(name)
                    {
                        let span = field.value.span;
                        self.record_names.insert((span.file, span.start));
                    }
                    self.expr(&field.value);
                }
            }
            Call(base, args) => {
                self.expr(base);
                for arg in args {
                    self.expr(&arg.value);
                }
            }
            Binary(_, a, b) | Repeat(a, b) => {
                self.expr(a);
                self.expr(b);
            }
            Range { start, end, .. } => {
                for e in start.iter().chain(end) {
                    self.expr(e);
                }
            }
            Transfer { value, .. } => {
                if let Some(value) = value {
                    self.expr(value);
                }
            }
            Interpolated(parts) => {
                for part in parts {
                    if let ast::Interpolation::Expression(e) = part {
                        self.expr(e);
                    }
                }
            }
            If {
                condition,
                body,
                otherwise,
            } => {
                self.condition(condition);
                self.block(body);
                if let Some(other) = otherwise {
                    self.expr(other);
                }
            }
            For { head, body, .. } => {
                match &**head {
                    ast::ForHead::Repeat => {}
                    ast::ForHead::Condition(c) => self.condition(c),
                    ast::ForHead::In(_, e) => self.expr(e),
                }
                self.block(body);
            }
            Match { scrutinee, arms } => {
                self.expr(scrutinee);
                for arm in arms {
                    self.arm(arm);
                }
            }
            Catch { value, handler } => {
                self.expr(value);
                self.arm(handler);
            }
            With { source, body, .. } => {
                self.expr(source);
                self.block(body);
            }
            Scope { options, body, .. } => {
                for arg in options {
                    self.expr(&arg.value);
                }
                self.block(body);
            }
        }
    }
}

fn syntax_error(text: &str, mut error: Diagnostic) -> Diagnostic {
    // The parser rejects visibility before a block statement at the `pub`
    // token. Give that token a targeted repair, without reparsing the file.
    if let Some(span) = error.primary
        && error.code == "V0301"
    {
        if error.message.starts_with("unknown attribute")
            || error.message.contains("attribute is misplaced")
        {
            return error.hint("Use @derive on structs or enums, @repr(C) on ordinary structs, or @must_use on structs, enums or functions.");
        }
        match &text[span.start as usize..span.end as usize] {
            "pub" if error.message == "expected an identifier" => {
                error.message =
                    "misplaced `pub`: `pub import` is only allowed at module scope".into();
                return error.hint("Use `import` for a block-local binding, or move the re-export to module scope.");
            }
            "import" => {
                return error
                    .hint("Place `import` at module scope or at the start of a block statement.");
            }
            _ if error.message == "expected a declaration" => {
                return error.hint("Move statements into a function or test body.");
            }
            _ => {}
        }
    }
    error
}

struct Builder<'a> {
    graph: &'a PackageGraph,
    sources: &'a mut SourceMap,
    overlay: &'a Overlay,
    program: Program,
    observe: &'a mut dyn FnMut(&Path),
    syntax_errors: Option<&'a mut Vec<Diagnostic>>,
    // Reserve explicit names when loading a module, before resolving any
    // file's imports. Only a provider itself can reach past its own binding.
    exports: BTreeMap<PathBuf, BTreeMap<String, Span>>,
    imports: BTreeMap<FileId, BTreeMap<String, Span>>,
    pending: Vec<Pending>,
    local: VecDeque<Pending>,
    owners: BTreeMap<PathBuf, PathBuf>,
}

impl Builder<'_> {
    fn import_route(&mut self, path: PathBuf) -> std::io::Result<PathBuf> {
        if let Some(Some(real)) = self.program.import_routes.get(&path) {
            return Ok(real.clone());
        }
        (self.observe)(&path);
        let resolved = path.canonicalize();
        if let Ok(real) = &resolved
            && real != &path
        {
            (self.observe)(real);
        }
        self.program
            .import_routes
            .insert(path, resolved.as_ref().ok().cloned());
        resolved
    }

    fn load_module(&mut self, path: &Path) -> Result<()> {
        if self.program.modules.contains_key(path) {
            return Ok(());
        }
        (self.observe)(path);
        let package = self.graph.package(&self.owners[path]);
        let mut exports = BTreeMap::new();
        let mut module = Module {
            package: package.id.clone(),
            ..Module::default()
        };
        for source in &package.modules[path] {
            let file = if let Some(text) = pkg::embedded_source(source) {
                self.sources.add_bundled(source.clone(), text)?
            } else {
                let text = if let Some(text) = self.overlay.get(source) {
                    text.clone()
                } else {
                    fs::read_to_string(source).map_err(|e| {
                        Diagnostic::invalid("V0401", format!("{}: {e}", source.display()))
                    })?
                };
                self.sources
                    .add(source.clone(), package.name.clone(), text)?
            };
            let text = &self.sources.get(file).text;
            let mut ast = if let Some(errors) = &mut self.syntax_errors {
                let (ast, recovered) = syntax::ast::File::parse_recovering(text, file)
                    .map_err(|e| syntax_error(text, e))?;
                errors.extend(recovered.into_iter().map(|e| syntax_error(text, e)));
                ast
            } else {
                syntax::parse(text, file).map_err(|e| syntax_error(text, e))?
            };
            if !package.include_tests {
                ast.declarations
                    .retain(|decl| !matches!(decl.kind, DeclKind::Test { .. }));
            }
            let mut imports = BTreeMap::new();
            for (index, decl) in ast.declarations.iter().enumerate() {
                let id = DeclId { file, index };
                BodySites {
                    imports: &mut self.local,
                    record_names: &mut self.program.record_names,
                }
                .declaration(decl);
                match &decl.kind {
                    DeclKind::Import(import) => {
                        let mut pending = Pending {
                            file,
                            public: decl.public,
                            import: import.clone(),
                            span: decl.span,
                            block: None,
                        };
                        // Quoted imports default to the canonical directory name.
                        if let ImportOrigin::Quoted(dir) = &import.origin
                            && import.alias.is_none()
                            && package.name.is_some()
                        {
                            pending.import.alias = self
                                .import_route(path.join(dir))
                                .ok()
                                .and_then(|real| real.file_name()?.to_str().map(str::to_owned));
                        }
                        let scope = if decl.public {
                            &mut exports
                        } else {
                            &mut imports
                        };
                        scope.extend(pending.names().map(|name| (name.clone(), decl.span)));
                        self.pending.push(pending);
                    }
                    DeclKind::Test { name, .. } => {
                        if let Some(prior) = module.tests.insert(name.clone(), id) {
                            return Err(self.duplicate(
                                "test",
                                name,
                                decl.span,
                                prior,
                                &ast.declarations,
                            ));
                        }
                    }
                    _ => {
                        if let Some(name) = decl.name() {
                            if let Some(prior) = module.declarations.insert(name.into(), id) {
                                return Err(self.duplicate(
                                    "declaration",
                                    name,
                                    decl.span,
                                    prior,
                                    &ast.declarations,
                                ));
                            }
                            if decl.public {
                                module.exports.insert(name.into(), Binding::Declaration(id));
                            }
                        }
                    }
                }
            }
            self.imports.insert(file, imports);
            module.files.push(file);
            self.program.files.insert(
                file,
                HirFile {
                    module: path.to_owned(),
                    declarations: ast.declarations,
                    recovery: ast.recovery,
                    ..HirFile::default()
                },
            );
        }
        if let Some(namespace) = pkg::standard_namespace(path) {
            for name in crate::checked::intrinsic_names(namespace) {
                assert!(!module.declarations.contains_key(name));
                module.exports.insert(
                    name.into(),
                    Binding::Standard(vec![namespace.into(), name.into()]),
                );
            }
        }
        self.exports.insert(path.to_owned(), exports);
        self.program.modules.insert(path.to_owned(), module);
        Ok(())
    }

    fn duplicate(
        &self,
        kind: &str,
        name: &str,
        span: Span,
        prior: DeclId,
        current: &[Decl],
    ) -> Diagnostic {
        let mut error = Diagnostic::invalid("V0403", format!("duplicate {kind} {name:?}")).at(span);
        let first = if span.file == prior.file {
            &current[prior.index]
        } else {
            self.program.declaration(prior)
        };
        error
            .related
            .push((first.span, "first declared here".into()));
        error
    }

    fn resolve(&mut self, pending: &Pending) -> std::result::Result<(), ImportFailure> {
        let Pending {
            file,
            public,
            import,
            span,
            block,
        } = pending;
        let module = self.program.files[file].module.clone();
        let package = self.program.modules[&module].package.clone();
        let mut parts = import.path.iter();
        let (mut binding, mut default_alias) = match &import.origin {
            ImportOrigin::Named => {
                let name = parts
                    .next()
                    .ok_or_else(|| invalid(*span, "import requires a module path"))?;
                let current = self.graph.package(&package);
                let local = block.and_then(|_| {
                    self.program.files[file]
                        .local_imports(span.start)
                        .find_map(|scope| scope.bindings.get(name))
                });
                let binding = if let Some(local) = local {
                    local.clone()
                } else if name == "std" {
                    Binding::Standard(Vec::new())
                } else if let Some(dependency) = current.dependencies.get(name) {
                    Binding::Module(self.graph.package(dependency).root.clone())
                } else if current.name.is_some() && {
                    let candidate = module.join(name);
                    (self.observe)(&candidate);
                    current.modules.contains_key(&candidate)
                } {
                    let real = self
                        .import_route(module.join(name))
                        .map_err(|_| ImportFailure::Root(name.clone()))?;
                    self.validate_route(&package, &real, *span)?;
                    Binding::Module(real)
                } else {
                    // An unresolved file-local alias still shadows the module's
                    // export, just as an explicit export shadows a wildcard.
                    if !self.program.files[file].imports.contains_key(name)
                        && (self.imports[file].get(name).is_some_and(|s| s != span)
                            || (!self.program.modules[&module].exports.contains_key(name)
                                && self.exports[&module].get(name).is_some_and(|s| s != span)))
                    {
                        return Err(ImportFailure::Root(name.clone()));
                    }
                    self.program
                        .lookup(*file, name, *span)?
                        .ok_or_else(|| ImportFailure::Root(name.clone()))?
                };
                (binding, Some(name.clone()))
            }
            ImportOrigin::Quoted(path) => {
                if self.graph.package(&package).name.is_none() {
                    return Err(
                        invalid(*span, "standalone source cannot import relative modules").into(),
                    );
                }
                let real = self.import_route(module.join(path)).map_err(|e| {
                    invalid(
                        *span,
                        format!("cannot resolve relative import {path:?}: {e}"),
                    )
                })?;
                self.validate_route(&package, &real, *span)?;
                let alias = real
                    .file_name()
                    .and_then(|name| name.to_str())
                    .map(str::to_owned);
                (Binding::Module(real), alias)
            }
            ImportOrigin::Relative(up) => {
                if self.graph.package(&package).name.is_none() {
                    return Err(
                        invalid(*span, "standalone source cannot import relative modules").into(),
                    );
                }
                let mut base = module.clone();
                for _ in 0..*up {
                    if !base.pop() {
                        return Err(
                            invalid(*span, "relative import escapes the filesystem root").into(),
                        );
                    }
                }
                // Relative components may reach a dependency facade, but never enter it
                // through a private submodule.
                while !self.owners.contains_key(&base) {
                    let Some(name) = parts.next() else {
                        return Err(invalid(
                            *span,
                            "relative import does not select a participating module",
                        )
                        .into());
                    };
                    base.push(name);
                    base = self.import_route(base.clone()).map_err(|e| {
                        invalid(
                            *span,
                            format!("cannot resolve relative import {}: {e}", base.display()),
                        )
                    })?;
                }
                self.validate_route(&package, &base, *span)?;
                let alias = base
                    .file_name()
                    .and_then(|name| name.to_str())
                    .map(str::to_owned);
                (Binding::Module(base), alias)
            }
        };
        let initial_name = match &import.origin {
            ImportOrigin::Quoted(path) => Some(path),
            _ => default_alias.as_ref(),
        };
        let mut references = initial_name
            .into_iter()
            .map(|name| (*span, name.clone(), binding.clone()))
            .collect::<Vec<_>>();
        for name in parts {
            binding = self.member(&package, binding, name, *span)?;
            references.push((*span, name.clone(), binding.clone()));
            default_alias = Some(name.clone());
        }
        let mut bindings = Vec::new();
        let mut wildcard = false;
        if import.items.is_empty() {
            let alias = import
                .alias
                .clone()
                .or(default_alias)
                .filter(|name| syntax::lexer::is_identifier(name))
                .ok_or_else(|| invalid(*span, "import requires an explicit identifier alias"))?;
            bindings.push((alias, binding.clone()));
        } else {
            for item in &import.items {
                match item {
                    ImportItem::Named { name, alias } => {
                        let resolved = self.member(&package, binding.clone(), name, *span)?;
                        if alias.is_some() {
                            references.push((*span, name.clone(), resolved.clone()));
                        }
                        bindings.push((alias.as_ref().unwrap_or(name).clone(), resolved));
                    }
                    ImportItem::Wildcard => {
                        if !matches!(binding, Binding::Module(_) | Binding::Standard(_)) {
                            return Err(invalid(*span, "wildcard import requires a module").into());
                        }
                        if wildcard {
                            return Err(invalid(*span, "duplicate wildcard import").into());
                        }
                        wildcard = true;
                    }
                }
            }
        }
        if let Binding::Module(path) = &binding {
            self.load_module(path)?;
        } else if matches!(&binding, Binding::Standard(parts) if parts.is_empty())
            && (import.items.is_empty() || wildcard)
        {
            // A bare std alias or wildcard can later qualify any bundled module.
            for path in pkg::standard_modules() {
                self.load_module(&path)?;
            }
        }
        for (_, binding) in &bindings {
            if let Binding::Module(path) = binding {
                self.load_module(path)?;
            }
        }
        let file = self.program.files.get_mut(file).unwrap();
        let module = self.program.modules.get_mut(&module).unwrap();
        let mut names = BTreeSet::new();
        for (alias, _) in &bindings {
            let occupied = match block {
                Some(block) => file
                    .local_imports(span.start)
                    .take_while(|scope| scope.block == *block)
                    .any(|scope| scope.bindings.contains_key(alias)),
                None if module.declarations.contains_key(alias) => true,
                None if *public => module.exports.contains_key(alias),
                None => file.imports.contains_key(alias),
            };
            if occupied || !names.insert(alias) {
                return Err(
                    invalid(*span, format!("duplicate import binding {alias:?}"))
                        .hint("Use `as` to give one import a different local name.")
                        .into(),
                );
            }
        }
        self.program.import_references.extend(references);
        self.program.import_references.extend(
            bindings
                .iter()
                .map(|(name, binding)| (*span, name.clone(), binding.clone())),
        );
        if let Some(block) = *block {
            let parent = file.environment(span.start);
            file.environments.entry(block.end).or_insert(parent);
            file.environments.insert(span.end, Some(span.start));
            file.block_imports.insert(
                span.start,
                BlockImport {
                    start: span.start,
                    visible_from: span.end,
                    parent,
                    block,
                    bindings: bindings.into_iter().collect(),
                    wildcard: wildcard.then_some(binding),
                },
            );
            return Ok(());
        }
        let (scope, wildcards) = if *public {
            (&mut module.exports, &mut module.wildcards)
        } else {
            (&mut file.imports, &mut file.wildcards)
        };
        scope.extend(bindings);
        if wildcard {
            wildcards.push(binding);
        }
        Ok(())
    }

    fn validate_route(&self, caller: &Path, module: &Path, span: Span) -> Result<()> {
        let owner = self.owners.get(module).ok_or_else(|| {
            invalid(
                span,
                format!("{} is not a participating module", module.display()),
            )
            .hint("Import a directory with participating .vro files under the package root.")
        })?;
        if owner != caller {
            let caller = self.graph.package(caller);
            let dep = self.graph.package(owner);
            if dep.root != module || !caller.dependencies.values().any(|id| id == owner) {
                return Err(invalid(
                    span,
                    "cross-package imports must enter through a declared dependency's root facade",
                ).hint("Declare the package in [dependencies] and import a public item or re-export from its root."));
            }
        }
        Ok(())
    }

    fn member(
        &mut self,
        caller: &Path,
        binding: Binding,
        name: &str,
        span: Span,
    ) -> std::result::Result<Binding, ImportFailure> {
        match binding {
            Binding::Standard(path) => Ok(Binding::standard_member(path, name)),
            Binding::Module(path) => {
                self.load_module(&path)?;
                let module = &self.program.modules[&path];
                if let Some(binding) = module.exports.get(name) {
                    return Ok(binding.clone());
                }
                if self.exports[&path]
                    .get(name)
                    .is_some_and(|provider| *provider != span)
                {
                    return Err(ImportFailure::Member(path, name.to_owned()));
                }
                if module.declarations.contains_key(name) {
                    return Err(invalid(
                        span,
                        format!("{name:?} is private in {}", path.display()),
                    )
                    .hint(
                        "Use a public member or mark the declaration `pub` in its defining module.",
                    )
                    .into());
                }
                // A concrete child is an explicit path, not a wildcard. Never
                // let a partially loaded wildcard decide which child is used.
                if module.package == caller {
                    let child = path.join(name);
                    if let Ok(child) = self.import_route(child)
                        && self.owners.get(&child).is_some_and(|owner| owner == caller)
                    {
                        return Ok(Binding::Module(child));
                    }
                }
                self.program
                    .public_member(&path, name, span)?
                    .ok_or_else(|| ImportFailure::Member(path, name.to_owned()))
            }
            Binding::Declaration(_) => Err(invalid(
                span,
                "an import path cannot traverse a declaration",
            )
            .hint("Qualify the item with a module alias instead.")
            .into()),
        }
    }

    fn fold_constants(&mut self) -> Result<()> {
        let mut folder = Folder {
            program: &self.program,
            values: BTreeMap::new(),
            stack: BTreeSet::new(),
        };
        for module in self.program.modules.values() {
            for &decl in module.declarations.values() {
                folder.fold(decl)?;
            }
        }
        self.program.integer_constants = folder
            .values
            .into_iter()
            .filter_map(|(id, value)| value.map(|value| (id, value)))
            .collect();
        Ok(())
    }
}

fn invalid(span: Span, message: impl Into<String>) -> Diagnostic {
    let error = Diagnostic::invalid("V0403", message).at(span);
    if error.message.contains("relative import") || error.message.contains("relative modules") {
        error.hint("Check the module directory relative to the importing file and its package root in vero.toml.")
    } else {
        error
    }
}

fn unresolved(span: Span, message: impl Into<String>) -> Diagnostic {
    Diagnostic::invalid("V0402", message).at(span)
}

struct Folder<'a> {
    program: &'a Program,
    values: BTreeMap<DeclId, Option<i128>>,
    stack: BTreeSet<DeclId>,
}

impl Folder<'_> {
    fn fold(&mut self, id: DeclId) -> Result<Option<i128>> {
        if let Some(value) = self.values.get(&id) {
            return Ok(*value);
        }
        let DeclKind::Const { value, .. } = &self.program.declaration(id).kind else {
            return Ok(None);
        };
        if !self.stack.insert(id) {
            return Err(invalid(value.span, "cyclic constant definition"));
        }
        if self.stack.len() > 128 {
            return Err(Diagnostic::new(
                "V0405",
                crate::diag::DiagClass::ImplementationLimit,
                "constant dependency depth exceeds 128 declarations",
            )
            .at(value.span));
        }
        let folded = self.eval(value)?;
        self.stack.remove(&id);
        self.values.insert(id, folded);
        Ok(folded)
    }

    fn resolve_expr(&self, expr: &Expr) -> Result<Option<Binding>> {
        match &expr.kind {
            ExprKind::Name(name) => self.program.lookup(expr.span.file, name, expr.span),
            ExprKind::Field(base, field) => match self.resolve_expr(base)? {
                Some(Binding::Module(path)) => self.program.public_member(&path, field, expr.span),
                Some(Binding::Standard(path)) => Ok(Some(Binding::standard_member(path, field))),
                _ => Ok(None),
            },
            _ => Ok(None),
        }
    }

    fn eval(&mut self, expr: &Expr) -> Result<Option<i128>> {
        let answer = match &expr.kind {
            ExprKind::Name(_) | ExprKind::Field(..) => {
                if let Some(Binding::Declaration(id)) = self.resolve_expr(expr)? {
                    return self.fold(id);
                }
                None
            }
            ExprKind::Literal(Literal::Integer { digits, radix, .. }) => {
                i128::from_str_radix(digits, *radix).ok()
            }
            ExprKind::Literal(Literal::Byte(value)) => Some(i128::from(*value)),
            ExprKind::Group(expr) => return self.eval(expr),
            ExprKind::Unary(op, expr) => self.eval(expr)?.and_then(|value| match *op {
                "-" => value.checked_neg(),
                "~" => Some(!value),
                _ => None,
            }),
            ExprKind::Binary(op, left, right) => match (self.eval(left)?, self.eval(right)?) {
                (Some(left), Some(right)) => match *op {
                    "+" => left.checked_add(right),
                    "-" => left.checked_sub(right),
                    "*" => left.checked_mul(right),
                    "/" => left.checked_div(right),
                    "%" => left.checked_rem(right),
                    "&" => Some(left & right),
                    "|" => Some(left | right),
                    "^" => Some(left ^ right),
                    "<<" => u32::try_from(right)
                        .ok()
                        .and_then(|n| left.checked_shl(n).filter(|shifted| shifted >> n == left)),
                    ">>" => u32::try_from(right).ok().and_then(|n| left.checked_shr(n)),
                    _ => None,
                },
                _ => None,
            },
            _ => None,
        };
        Ok(answer)
    }
}
