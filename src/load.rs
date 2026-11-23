//! Owns the complete file/embedded source graph and its module identities.
use crate::source::{Diagnostic, Span};
use crate::{ast, check, lexer, parser, source, stdlib};
use std::{
    collections::BTreeMap,
    ffi::OsStr,
    fs,
    path::{Path, PathBuf},
};

pub(crate) struct Graph {
    pub inputs: Vec<check::Input>,
    pub sources: Vec<source::Source>,
}

pub(crate) fn memory(text: &str) -> source::Result<Graph> {
    let syntax = parser::parse(text, 0)?;
    let mut loader = Loader::default();
    loader.sources.push(source::Source::new("<main>", text));
    loader.inputs.push(None);
    let imports = loader.standard_imports(&syntax)?;
    loader.inputs[0] = Some(check::Input {
        name: "main".into(),
        syntax,
        imports,
        standard: None,
    });
    loader.prelude()?;
    Ok(loader.finish())
}

pub(crate) fn file(path: &Path) -> Result<Graph, String> {
    let mut loader = Loader::default();
    loader.visit(path, None)?;
    loader
        .prelude()
        .map_err(|error| source::render(&loader.sources, &error))?;
    Ok(loader.finish())
}

#[derive(Default)]
struct Loader {
    sources: Vec<source::Source>,
    inputs: Vec<Option<check::Input>>,
    paths: BTreeMap<PathBuf, usize>,
    standard: BTreeMap<stdlib::Module, usize>,
}

impl Loader {
    fn prelude(&mut self) -> source::Result<()> {
        self.standard(stdlib::Module::Core)?;
        self.standard(stdlib::Module::Alloc)?;
        self.standard(stdlib::Module::Option)?;
        self.standard(stdlib::Module::Slice)?;
        Ok(())
    }

    fn finish(self) -> Graph {
        Graph {
            inputs: self
                .inputs
                .into_iter()
                .map(|input| input.expect("completed source graph"))
                .collect(),
            sources: self.sources,
        }
    }

    fn error(&self, span: Option<Span>, message: String) -> String {
        match span {
            Some(span) => source::render(&self.sources, &Diagnostic::new(span, "N004", message)),
            None => message,
        }
    }

    fn visit(&mut self, path: &Path, import_span: Option<Span>) -> Result<usize, String> {
        let path = path.canonicalize().map_err(|error| {
            self.error(
                import_span,
                format!("cannot open {}: {error}", path.display()),
            )
        })?;
        if import_span.is_some() && path.is_dir() {
            return Err(self.error(
                import_span,
                format!(
                    "directory imports are not supported yet: {}; import a .vro file explicitly",
                    path.display()
                ),
            ));
        }
        if let Some(&id) = self.paths.get(&path) {
            return Ok(id);
        }
        let bytes = fs::read(&path).map_err(|error| {
            self.error(
                import_span,
                format!("cannot read {}: {error}", path.display()),
            )
        })?;
        let text = String::from_utf8(bytes).map_err(|error| {
            format!(
                "{}:byte {}: L001: source is not UTF-8",
                path.display(),
                error.utf8_error().valid_up_to()
            )
        })?;
        let id = self.sources.len();
        self.paths.insert(path.clone(), id);
        self.sources.push(source::Source::new(path.clone(), text));
        self.inputs.push(None);
        let syntax = parser::parse(self.sources[id].text(), id)
            .map_err(|error| source::render(&self.sources, &error))?;
        let mut imports = BTreeMap::new();
        for import in &syntax.imports {
            let alias =
                import_alias(import).map_err(|error| source::render(&self.sources, &error))?;
            let target = match &import.path {
                ast::ImportPath::File(relative) => self.visit(
                    &path.parent().expect("canonical file parent").join(relative),
                    Some(import.span),
                )?,
                ast::ImportPath::Standard(names) => {
                    let module = standard_module(names, import.span)
                        .map_err(|error| source::render(&self.sources, &error))?;
                    self.standard(module)
                        .map_err(|error| source::render(&self.sources, &error))?
                }
            };
            if imports.insert(alias.to_owned(), target).is_some() {
                return Err(
                    self.error(Some(import.span), format!("duplicate import alias {alias}"))
                );
            }
        }
        // Diagnostic qualification follows canonical files, not the alias used
        // by a particular importer. Preserve nested folders in that identity.
        let base = self.sources[0].path.parent().expect("entry file parent");
        let name = path
            .strip_prefix(base)
            .unwrap_or(&path)
            .with_extension("")
            .to_string_lossy()
            .replace(std::path::MAIN_SEPARATOR, "::");
        self.inputs[id] = Some(check::Input {
            name,
            syntax,
            imports,
            standard: None,
        });
        Ok(id)
    }

    fn standard(&mut self, module: stdlib::Module) -> source::Result<usize> {
        if let Some(&id) = self.standard.get(&module) {
            return Ok(id);
        }
        let id = self.sources.len();
        self.standard.insert(module, id);
        self.sources.push(module.source());
        self.inputs.push(None);
        let syntax = parser::parse(self.sources[id].text(), id)?;
        let imports = self.standard_imports(&syntax)?;
        self.inputs[id] = Some(check::Input {
            name: module.name().into(),
            syntax,
            imports,
            standard: Some(module),
        });
        Ok(id)
    }

    fn standard_imports(
        &mut self,
        syntax: &ast::Module,
    ) -> source::Result<BTreeMap<String, usize>> {
        let mut imports = BTreeMap::new();
        for import in &syntax.imports {
            let ast::ImportPath::Standard(names) = &import.path else {
                return Err(Diagnostic::new(
                    import.span,
                    "N004",
                    "file imports require a project source path",
                ));
            };
            let alias = import_alias(import)?;
            let target = self.standard(standard_module(names, import.span)?)?;
            if imports.insert(alias.to_owned(), target).is_some() {
                return Err(Diagnostic::new(
                    import.span,
                    "N004",
                    "duplicate import alias",
                ));
            }
        }
        Ok(imports)
    }
}

fn standard_module(names: &[String], span: Span) -> source::Result<stdlib::Module> {
    stdlib::Module::named(names).ok_or_else(|| {
        Diagnostic::new(
            span,
            "N004",
            format!("unsupported standard module std.{}", names.join(".")),
        )
    })
}

fn import_alias(import: &ast::Import) -> source::Result<&str> {
    let default = match &import.path {
        ast::ImportPath::File(path) => Path::new(path).file_stem().and_then(OsStr::to_str),
        ast::ImportPath::Standard(names) => names.last().map(String::as_str),
    };
    let alias = import
        .alias
        .as_deref()
        .or(default)
        .filter(|name| valid_identifier(name))
        .ok_or_else(|| {
            Diagnostic::new(
                import.span,
                "N004",
                "import needs an ASCII module identifier; add an explicit as alias",
            )
        })?;
    if check::reserved_name(alias) {
        return Err(Diagnostic::new(
            import.span,
            "N004",
            format!("module alias {alias} conflicts with a reserved builtin name"),
        ));
    }
    Ok(alias)
}

fn valid_identifier(name: &str) -> bool {
    lexer::lex(name, 0).is_ok_and(|tokens| matches!(tokens.as_slice(),
        [lexer::Token {kind: lexer::Kind::Ident(word), ..}, lexer::Token {kind: lexer::Kind::Eof, ..}] if *word == name
    ))
}
