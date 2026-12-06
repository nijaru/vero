use crate::diag::{Diagnostic, FileId, Result, SourceMap, Span};
use crate::pkg::{self, PackageGraph};
use crate::syntax::ast::{
    Decl, DeclKind, Expr, ExprKind, FunctionFlavor, Import, ImportItem, ImportOrigin,
};
use crate::syntax::{self, lexer::Literal};
use std::collections::{BTreeMap, BTreeSet};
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
    pub module: PathBuf,
    pub declarations: Vec<Decl>,
    pub imports: BTreeMap<String, Binding>,
    pub wildcards: Vec<Binding>,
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

    /// Look up a module-scope name from a file. The checker owns lexical locals and prelude fallback.
    pub fn lookup(&self, file: FileId, name: &str, site: Span) -> Result<Option<Binding>> {
        let file = &self.files[&file];
        let module = &self.modules[&file.module];
        if let Some(binding) = file.imports.get(name) {
            return Ok(Some(binding.clone()));
        }
        if let Some(decl) = module.declarations.get(name) {
            return Ok(Some(Binding::Declaration(*decl)));
        }
        if let Some(binding) = module.exports.get(name) {
            return Ok(Some(binding.clone()));
        }
        self.wildcard_member(file.wildcards.iter().chain(&module.wildcards), name, site)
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
        self.wildcard_member(&module.wildcards, name, site)
    }

    fn wildcard_member<'a>(
        &'a self,
        roots: impl IntoIterator<Item = &'a Binding>,
        name: &str,
        site: Span,
    ) -> Result<Option<Binding>> {
        let mut pending: Vec<_> = roots.into_iter().collect();
        let mut visited = BTreeSet::new();
        let mut candidate = None;
        while let Some(binding) = pending.pop() {
            let Binding::Module(path) = binding else {
                continue;
            };
            if !visited.insert(path) {
                continue;
            }
            let module = &self.modules[path];
            if let Some(binding) = module.exports.get(name) {
                if candidate.is_some_and(|prior| prior != binding) {
                    return Err(Diagnostic::invalid(
                        "V0404",
                        format!("ambiguous wildcard import of {name}"),
                    )
                    .at(site));
                }
                candidate = Some(binding);
            } else if !module.declarations.contains_key(name) {
                pending.extend(&module.wildcards);
            }
        }
        Ok(candidate.cloned())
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
    let mut builder = Builder {
        graph,
        sources,
        overlay,
        program: Program::default(),
        pending: Vec::new(),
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

    // Imports may use aliases introduced later in the same file or through cycles
    // between modules. Resolve bindings only once their route reaches a declaration.
    while !builder.pending.is_empty() {
        let mut deferred = Vec::new();
        let mut progress = false;
        for pending in std::mem::take(&mut builder.pending) {
            match builder.resolve(&pending) {
                Ok(()) => progress = true,
                Err(error) if error.code == "V0402" => deferred.push((pending, error)),
                Err(error) => return Err(error),
            }
        }
        progress |= !builder.pending.is_empty();
        if !progress {
            return Err(deferred.remove(0).1);
        }
        builder
            .pending
            .extend(deferred.into_iter().map(|(pending, _)| pending));
    }
    builder.fold_constants()?;
    Ok(builder.program)
}

struct Pending {
    file: FileId,
    public: bool,
    import: Import,
    span: Span,
}

struct Builder<'a> {
    graph: &'a PackageGraph,
    sources: &'a mut SourceMap,
    overlay: &'a Overlay,
    program: Program,
    pending: Vec<Pending>,
    owners: BTreeMap<PathBuf, PathBuf>,
}

impl Builder<'_> {
    fn import_route(&mut self, path: PathBuf) -> std::io::Result<PathBuf> {
        let resolved = path.canonicalize();
        self.program
            .import_routes
            .insert(path, resolved.as_ref().ok().cloned());
        resolved
    }

    fn load_module(&mut self, path: &Path) -> Result<()> {
        if self.program.modules.contains_key(path) {
            return Ok(());
        }
        let package = self.graph.package(&self.owners[path]);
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
            let mut ast = syntax::parse(&self.sources.get(file).text, file)?;
            if package.id != self.graph.root {
                ast.declarations
                    .retain(|decl| !matches!(decl.kind, DeclKind::Test { .. }));
            }
            for (index, decl) in ast.declarations.iter().enumerate() {
                let id = DeclId { file, index };
                match &decl.kind {
                    DeclKind::Import(import) => self.pending.push(Pending {
                        file,
                        public: decl.public,
                        import: import.clone(),
                        span: decl.span,
                    }),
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
            module.files.push(file);
            self.program.files.insert(
                file,
                HirFile {
                    module: path.to_owned(),
                    declarations: ast.declarations,
                    ..HirFile::default()
                },
            );
        }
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

    fn resolve(&mut self, pending: &Pending) -> Result<()> {
        let Pending {
            file,
            public,
            import,
            span,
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
                let binding = if name == "std" {
                    Binding::Standard(Vec::new())
                } else if let Some(dependency) = current.dependencies.get(name) {
                    Binding::Module(self.graph.package(dependency).root.clone())
                } else {
                    self.program.lookup(*file, name, *span)?.ok_or_else(|| {
                        unresolved(
                            *span,
                            format!("unresolved import root {name:?} (or an alias cycle)"),
                        )
                    })?
                };
                (binding, Some(name.clone()))
            }
            ImportOrigin::Quoted(path) => {
                if self.graph.package(&package).name.is_none() {
                    return Err(invalid(
                        *span,
                        "standalone source cannot import relative modules",
                    ));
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
                    return Err(invalid(
                        *span,
                        "standalone source cannot import relative modules",
                    ));
                }
                let mut base = module.clone();
                for _ in 0..*up {
                    if !base.pop() {
                        return Err(invalid(
                            *span,
                            "relative import escapes the filesystem root",
                        ));
                    }
                }
                // Relative components may reach a dependency facade, but never enter it
                // through a private submodule.
                while !self.owners.contains_key(&base) {
                    let Some(name) = parts.next() else {
                        return Err(invalid(
                            *span,
                            "relative import does not select a participating module",
                        ));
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
                            return Err(invalid(*span, "wildcard import requires a module"));
                        }
                        if wildcard {
                            return Err(invalid(*span, "duplicate wildcard import"));
                        }
                        wildcard = true;
                    }
                }
            }
        }
        if let Binding::Module(path) = &binding {
            self.load_module(path)?;
        } else if matches!(&binding, Binding::Standard(parts) if parts.is_empty())
            && import.items.is_empty()
        {
            // A bare std alias can later qualify any bundled module.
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
            if !names.insert(alias)
                || module.declarations.contains_key(alias)
                || if *public {
                    module.exports.contains_key(alias)
                } else {
                    file.imports.contains_key(alias)
                }
            {
                return Err(invalid(
                    *span,
                    format!("duplicate import binding {alias:?}"),
                ));
            }
        }
        self.program.import_references.extend(references);
        self.program.import_references.extend(
            bindings
                .iter()
                .map(|(name, binding)| (*span, name.clone(), binding.clone())),
        );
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
        })?;
        if owner != caller {
            let caller = self.graph.package(caller);
            let dep = self.graph.package(owner);
            if dep.root != module || !caller.dependencies.values().any(|id| id == owner) {
                return Err(invalid(
                    span,
                    "cross-package imports must enter through a declared dependency's root facade",
                ));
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
    ) -> Result<Binding> {
        match binding {
            Binding::Standard(path) => Ok(Binding::standard_member(path, name)),
            Binding::Module(path) => {
                self.load_module(&path)?;
                let module = &self.program.modules[&path];
                if let Some(binding) = self.program.public_member(&path, name, span)? {
                    return Ok(binding);
                }
                if module.declarations.contains_key(name) {
                    return Err(invalid(
                        span,
                        format!("{name:?} is private in {}", path.display()),
                    ));
                }
                if module.package == caller {
                    let child = path.join(name);
                    if let Ok(child) = self.import_route(child)
                        && self.owners.get(&child).is_some_and(|owner| owner == caller)
                    {
                        return Ok(Binding::Module(child));
                    }
                }
                Err(unresolved(
                    span,
                    format!(
                        "{} has no public member {name:?} (or its alias is cyclic)",
                        path.display()
                    ),
                ))
            }
            Binding::Declaration(_) => Err(invalid(
                span,
                "an import path cannot traverse a declaration",
            )),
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
    Diagnostic::invalid("V0403", message).at(span)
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
