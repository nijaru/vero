//! Owns the complete file/embedded source graph and its module identities.
use crate::source::{Diagnostic, Span};
use crate::{ast, check, lexer, parser, source, stdlib};

mod derives;
use std::{
    collections::BTreeMap,
    ffi::OsStr,
    fs,
    path::{Path, PathBuf},
    rc::Rc,
};

pub(crate) struct Graph {
    pub inputs: Vec<check::Input>,
    pub sources: Vec<source::Source>,
    pub manifests: Vec<PathBuf>,
    pub module_owners: Vec<usize>,
}

pub(crate) fn memory(text: &str) -> source::Result<Graph> {
    let mut loader = Loader::default();
    loader.sources.push(source::Source::new("<main>", text));
    let syntax = parse_input(&mut loader.sources[0], 0)?;
    loader.inputs.push(None);
    let imports = loader.standard_imports(&syntax)?;
    let member_roots = loader.standard_member_roots(&syntax)?;
    loader.inputs[0] = Some(check::Input {
        name: "main".into(),
        syntax,
        imports,
        member_roots,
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

pub(crate) fn project(root: &Path, target: &Path) -> Result<Graph, String> {
    load_project(root, target, None, false)
}

fn load_project(
    root: &Path,
    target: &Path,
    config: Option<Project>,
    test: bool,
) -> Result<Graph, String> {
    let root = root
        .canonicalize()
        .map_err(|error| format!("cannot open source root {}: {error}", root.display()))?;
    if !root.is_dir() {
        return Err(format!(
            "source root is not a directory: {}",
            root.display()
        ));
    }
    let target = target
        .canonicalize()
        .map_err(|error| format!("cannot open source target {}: {error}", target.display()))?;
    let directory = if target.is_dir() {
        &target
    } else {
        if target.extension() != Some(OsStr::new("vro")) || !target.is_file() {
            return Err(format!(
                "expected a source directory or .vro file: {}",
                target.display()
            ));
        }
        if is_test_source(&target) {
            return Err(format!(
                "{} is a test source; declare its directory in tests and use vero test",
                target.display()
            ));
        }
        target.parent().expect("canonical source parent")
    };
    if target.is_file()
        && config
            .as_ref()
            .is_some_and(|project| !project.includes(&target))
    {
        return Err(format!(
            "{} is not selected for host OS {}",
            target.display(),
            std::env::consts::OS
        ));
    }
    let mut loader = Loader {
        root: Some(root),
        test_module: test.then(|| directory.to_owned()),
        ..Loader::default()
    };
    if let Some(config) = config {
        let project = loader.register_project(config)?;
        loader.use_project(project);
    }
    loader.visit_directory(directory, None, None)?;
    loader
        .prelude()
        .map_err(|error| source::render(&loader.sources, &error))?;
    Ok(loader.finish())
}

const MANIFEST: &str = "vero.toml";

fn is_test_source(path: &Path) -> bool {
    path.file_name()
        .is_some_and(|name| name.as_encoded_bytes().ends_with(b".test.vro"))
}

fn find_manifest(directory: &Path) -> Result<Option<PathBuf>, String> {
    for parent in directory.ancestors() {
        let path = parent.join(MANIFEST);
        match fs::symlink_metadata(&path) {
            Ok(_) => return Ok(Some(path)),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(format!("cannot inspect {}: {error}", path.display())),
        }
    }
    Ok(None)
}

fn project_manifest(
    target: Option<&Path>,
    explicit: Option<&Path>,
) -> Result<Option<PathBuf>, String> {
    if let Some(explicit) = explicit {
        if explicit.file_name() != Some(OsStr::new(MANIFEST)) {
            return Err(format!(
                "expected a {MANIFEST} project file: {}",
                explicit.display()
            ));
        }
        let parent = explicit
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        let manifest = parent
            .canonicalize()
            .map_err(|error| format!("cannot open {}: {error}", parent.display()))?
            .join(MANIFEST);
        Ok(Some(manifest))
    } else {
        let cwd;
        let directory = match target {
            Some(path) if path.is_dir() => path,
            Some(path) => path.parent().expect("canonical source parent"),
            None => {
                cwd = std::env::current_dir()
                    .and_then(|path| path.canonicalize())
                    .map_err(|error| format!("cannot resolve working directory: {error}"))?;
                &cwd
            }
        };
        find_manifest(directory)
    }
}

pub(crate) fn selected_project(
    target: Option<&Path>,
    explicit: Option<&Path>,
) -> Result<Option<(PathBuf, Graph)>, String> {
    let target = target
        .map(|path| {
            path.canonicalize()
                .map_err(|error| format!("cannot open {}: {error}", path.display()))
        })
        .transpose()?;
    let Some(manifest) = project_manifest(target.as_deref(), explicit)? else {
        return if target.is_some() {
            Ok(None)
        } else {
            Err("no project found; supply a source target or --project".into())
        };
    };
    let config = read_project(manifest.clone())?;
    let target = match target {
        Some(target) => target,
        None => config.root.join(config.entry.as_deref().ok_or_else(|| {
            format!(
                "{}: no default entry; supply a source target or set entry",
                manifest.display()
            )
        })?),
    };
    let root = config.root.clone();
    let graph = load_project(&root, &target, Some(config), false)?;
    Ok(Some((manifest, graph)))
}

// Each test is an independent executable module, never an input to the
// application's entry graph merely by being declared here.
pub(crate) fn tests(
    explicit: Option<&Path>,
    filter: Option<&str>,
) -> Result<crate::TestPlan<impl Iterator<Item = crate::TestTarget<Graph>>>, String> {
    let (config, targets) = select_tests(explicit, filter)?;
    Ok(crate::TestPlan {
        working_directory: config.manifest.parent().unwrap().to_owned(),
        targets: targets.into_iter().map(move |(_, target)| {
            let graph = load_project(&config.root, &target, Some(config.clone()), true);
            (target, graph)
        }),
    })
}

pub(crate) fn list_tests(
    explicit: Option<&Path>,
    filter: Option<&str>,
) -> Result<Vec<String>, String> {
    let (_, targets) = select_tests(explicit, filter)?;
    Ok(targets.into_iter().map(|(declared, _)| declared).collect())
}

fn select_tests(
    explicit: Option<&Path>,
    filter: Option<&str>,
) -> Result<(Project, Vec<(String, PathBuf)>), String> {
    let manifest = project_manifest(None, explicit)?.ok_or("no project found; use --project")?;
    let config = read_project(manifest.clone())?;
    if config.tests.is_empty() {
        return Err(format!("{}: no test targets declared", manifest.display()));
    }
    let mut seen = std::collections::BTreeSet::new();
    let mut targets = Vec::new();
    for test in &config.tests {
        let target = config.root.join(test).canonicalize().map_err(|error| {
            format!(
                "{}: cannot open test target {test}: {error}",
                manifest.display()
            )
        })?;
        if !target.is_dir() {
            return Err(format!(
                "{}: test target must be a module directory: {test}",
                manifest.display()
            ));
        }
        if !seen.insert(target.clone()) {
            return Err(format!(
                "{}: duplicate test module: {test}",
                manifest.display()
            ));
        }
        if filter.is_none_or(|filter| test.contains(filter)) {
            targets.push((test.clone(), target));
        }
    }
    if let Some(filter) = filter
        && targets.is_empty()
    {
        return Err(format!(
            "{}: no test modules match filter {filter:?}",
            manifest.display()
        ));
    }
    Ok((config, targets))
}

#[derive(Clone)]
struct Project {
    manifest: PathBuf,
    manifest_file: PathBuf,
    root: PathBuf,
    entry: Option<String>,
    name: Option<String>,
    dependencies: BTreeMap<String, PathBuf>,
    tests: Vec<String>,
    source_os: BTreeMap<PathBuf, String>,
}

impl Project {
    fn includes(&self, file: &Path) -> bool {
        self.source_os
            .get(file)
            .is_none_or(|os| os == std::env::consts::OS)
    }
}

fn read_project(manifest: PathBuf) -> Result<Project, String> {
    let metadata = fs::metadata(&manifest)
        .map_err(|error| format!("cannot open {}: {error}", manifest.display()))?;
    if !metadata.is_file() {
        return Err(format!(
            "expected a regular project file: {}",
            manifest.display()
        ));
    }
    let manifest_file = manifest
        .canonicalize()
        .map_err(|error| format!("cannot resolve {}: {error}", manifest.display()))?;
    let text = fs::read_to_string(&manifest_file)
        .map_err(|error| format!("cannot read {}: {error}", manifest.display()))?;
    let document = text
        .parse::<toml_edit::DocumentMut>()
        .map_err(|error| format!("{}: {error}", manifest.display()))?;
    let mut root = ".";
    let mut entry = None;
    let mut name = None;
    let mut dependencies = BTreeMap::new();
    let mut tests = Vec::new();
    let mut source_os = BTreeMap::new();
    for (key, value) in document.iter() {
        match key {
            "source-root" => {
                root = value.as_str().ok_or_else(|| {
                    format!(
                        "{}: source-root must be a relative path string",
                        manifest.display()
                    )
                })?
            }
            "entry" => {
                entry = Some(
                    value
                        .as_str()
                        .filter(|path| !path.is_empty() && !Path::new(path).is_absolute())
                        .ok_or_else(|| {
                            format!(
                                "{}: entry must be a nonempty relative path",
                                manifest.display()
                            )
                        })?,
                );
            }
            "name" => {
                name = Some(
                    value
                        .as_str()
                        .filter(|name| !name.is_empty())
                        .ok_or_else(|| {
                            format!("{}: name must be a nonempty string", manifest.display())
                        })?
                        .to_owned(),
                );
            }
            "tests" => {
                let array = value.as_array().ok_or_else(|| {
                    format!(
                        "{}: tests must be an array of relative module paths",
                        manifest.display()
                    )
                })?;
                for value in array {
                    let path = value
                        .as_str()
                        .filter(|path| !path.is_empty() && !Path::new(path).is_absolute())
                        .ok_or_else(|| {
                            format!(
                                "{}: test target must be a nonempty relative path",
                                manifest.display()
                            )
                        })?;
                    tests.push(path.to_owned());
                }
            }
            "source-os" => {
                let table = value
                    .as_table_like()
                    .ok_or_else(|| format!("{}: source-os must be a table", manifest.display()))?;
                for (file, os) in table.iter() {
                    let os = os
                        .as_str()
                        .filter(|os| matches!(*os, "macos" | "linux"))
                        .ok_or_else(|| {
                            format!(
                                "{}: source-os for {file} must be macos or linux",
                                manifest.display()
                            )
                        })?;
                    let path = Path::new(file);
                    if path.extension() != Some(OsStr::new("vro"))
                        || path
                            .components()
                            .any(|part| !matches!(part, std::path::Component::Normal(_)))
                    {
                        return Err(format!(
                            "{}: source-os key must name a relative .vro file below source-root: {file}",
                            manifest.display()
                        ));
                    }
                    source_os.insert(path.to_owned(), os.to_owned());
                }
            }
            "dependencies" => {
                let table = value.as_table_like().ok_or_else(|| {
                    format!("{}: dependencies must be a table", manifest.display())
                })?;
                for (alias, path) in table.iter() {
                    if alias == "std" || !valid_identifier(alias) || check::reserved_name(alias) {
                        return Err(format!(
                            "{}: invalid dependency name {alias}",
                            manifest.display()
                        ));
                    }
                    let path = path
                        .as_str()
                        .filter(|path| !path.is_empty() && !Path::new(path).is_absolute())
                        .ok_or_else(|| {
                            format!(
                                "{}: dependency {alias} must name a relative project directory",
                                manifest.display()
                            )
                        })?;
                    dependencies.insert(alias.to_owned(), manifest.parent().unwrap().join(path));
                }
            }
            _ => return Err(format!("{}: unknown project key {key}", manifest.display())),
        }
    }
    let base = manifest.parent().expect("absolute project path");
    if Path::new(root).is_absolute() || root.is_empty() {
        return Err(format!(
            "{}: source-root must be a nonempty relative path",
            manifest.display()
        ));
    }
    let root = base.join(root).canonicalize().map_err(|error| {
        format!(
            "{}: cannot open source-root {root}: {error}",
            manifest.display()
        )
    })?;
    if !root.starts_with(base) {
        return Err(format!(
            "{}: source-root escapes the project directory",
            manifest.display()
        ));
    }
    let mut selected = BTreeMap::new();
    for (relative, os) in source_os {
        let file = root.join(relative);
        let canonical = file.canonicalize().map_err(|error| {
            format!(
                "{}: cannot open source-os file {}: {error}",
                manifest.display(),
                file.display()
            )
        })?;
        if file != canonical
            || !canonical.is_file()
            || find_manifest(canonical.parent().unwrap())?.as_ref() != Some(&manifest)
        {
            return Err(format!(
                "{}: source-os must name a regular source file in this project without symlinks: {}",
                manifest.display(),
                file.display()
            ));
        }
        selected.insert(canonical, os);
    }
    Ok(Project {
        manifest,
        manifest_file,
        root,
        entry: entry.map(str::to_owned),
        name,
        dependencies,
        tests,
        source_os: selected,
    })
}

#[derive(Default)]
struct Loader {
    sources: Vec<source::Source>,
    inputs: Vec<Option<check::Input>>,
    paths: BTreeMap<PathBuf, usize>,
    root: Option<PathBuf>,
    project: Option<Rc<Project>>,
    projects: BTreeMap<PathBuf, Rc<Project>>,
    project_names: BTreeMap<String, PathBuf>,
    directories: BTreeMap<PathBuf, usize>,
    test_module: Option<PathBuf>,
    standard: BTreeMap<stdlib::Module, usize>,
}

impl Loader {
    fn register_project(&mut self, project: Project) -> Result<Rc<Project>, String> {
        if let Some(name) = &project.name {
            if let Some(previous) = self.project_names.get(name)
                && previous != &project.manifest
            {
                return Err(format!(
                    "project identity {name} has two declarations: {} and {}",
                    previous.display(),
                    project.manifest.display()
                ));
            }
            self.project_names
                .insert(name.clone(), project.manifest.clone());
        }
        let project = Rc::new(project);
        self.projects
            .insert(project.manifest.clone(), Rc::clone(&project));
        Ok(project)
    }

    fn use_project(&mut self, project: Rc<Project>) {
        self.root = Some(project.root.clone());
        self.project = Some(project);
    }

    fn dependency(&mut self, name: &str, span: Span) -> Result<usize, String> {
        let directory = self
            .project
            .as_ref()
            .and_then(|project| project.dependencies.get(name))
            .ok_or_else(|| self.error(Some(span), format!("unknown project dependency {name}")))?;
        let manifest = directory
            .canonicalize()
            .map_err(|error| {
                self.error(
                    Some(span),
                    format!("cannot open dependency {name}: {error}"),
                )
            })?
            .join(MANIFEST);
        let project = if let Some(project) = self.projects.get(&manifest) {
            Rc::clone(project)
        } else {
            let project = read_project(manifest).map_err(|error| self.error(Some(span), error))?;
            self.register_project(project)
                .map_err(|error| self.error(Some(span), error))?
        };
        if project.name.is_none() {
            return Err(self.error(
                Some(span),
                format!("dependency {name} must declare its project name"),
            ));
        }
        let root = project.root.clone();
        let previous_project = self.project.take();
        let previous_root = self.root.take();
        self.use_project(project);
        let result = self.visit_directory(&root, Some(span), Some(name));
        self.project = previous_project;
        self.root = previous_root;
        result
    }

    fn prelude(&mut self) -> source::Result<()> {
        self.standard(stdlib::Module::Core)?;
        self.standard(stdlib::Module::Alloc)?;
        self.standard(stdlib::Module::Option)?;
        self.standard(stdlib::Module::Slice)?;
        Ok(())
    }

    fn finish(self) -> Graph {
        let module_owners = self
            .sources
            .iter()
            .enumerate()
            .map(|(id, source)| {
                source
                    .path
                    .parent()
                    .and_then(|parent| self.directories.get(parent))
                    .copied()
                    .unwrap_or(id)
            })
            .collect();
        Graph {
            module_owners,
            manifests: self
                .projects
                .into_values()
                .map(|project| project.manifest_file.clone())
                .collect(),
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

    fn visit_directory(
        &mut self,
        path: &Path,
        span: Option<Span>,
        dependency: Option<&str>,
    ) -> Result<usize, String> {
        let path = path.canonicalize().map_err(|error| {
            self.error(
                span,
                format!("cannot open module {}: {error}", path.display()),
            )
        })?;
        let root = self.root.as_ref().expect("directory build has a root");
        if !path.starts_with(root) {
            return Err(self.error(
                span,
                format!(
                    "module {} is outside source root {}",
                    path.display(),
                    root.display()
                ),
            ));
        }
        if !path.is_dir() {
            return Err(self.error(
                span,
                format!("expected a module directory: {}", path.display()),
            ));
        }
        let manifest = self.project.as_ref().map(|project| &project.manifest);
        let nearest = find_manifest(&path).map_err(|error| self.error(span, error))?;
        if nearest.as_ref() != manifest {
            let message = match (manifest, nearest) {
                (Some(project), _) => format!(
                    "module {} is not in project {}",
                    path.display(),
                    project.display()
                ),
                (None, Some(project)) => format!(
                    "module {} belongs to project {}; use its project declaration instead of --source-root",
                    path.display(),
                    project.display()
                ),
                (None, None) => unreachable!("both project declarations are absent"),
            };
            return Err(self.error(span, message));
        }
        if let Some(&owner) = self.directories.get(&path) {
            return Ok(owner);
        }
        let files = (|| -> std::io::Result<Vec<_>> {
            let mut files = Vec::new();
            for entry in fs::read_dir(&path)? {
                let entry = entry?;
                let file = entry.path();
                if file.extension() == Some(OsStr::new("vro"))
                    && entry.file_type()?.is_file()
                    && self
                        .project
                        .as_ref()
                        .is_none_or(|project| project.includes(&file))
                    && (!is_test_source(&file)
                        || self.test_module.as_deref() == Some(path.as_path()))
                {
                    files.push(file);
                }
            }
            files.sort();
            Ok(files)
        })()
        .map_err(|error| {
            self.error(
                span,
                format!("cannot read module directory {}: {error}", path.display()),
            )
        })?;
        if files.is_empty() {
            let message = match dependency {
                Some(name) => format!(
                    "dependency {name} has no selected .vro files in source-root {}; imports use source-root, not entry",
                    path.display()
                ),
                None => format!(
                    "module directory has no selected .vro files: {}",
                    path.display()
                ),
            };
            return Err(self.error(span, message));
        }
        let owner = self.sources.len();
        self.directories.insert(path, owner);
        for file in files {
            self.visit(&file, None)?;
        }
        Ok(owner)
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
                    "directory import requires --source-root: {}; pass an explicit source root or import a .vro file explicitly",
                    path.display()
                ),
            ));
        }
        if let Some(&id) = self.paths.get(&path) {
            return Ok(id);
        }
        if self.root.is_none()
            && let Some(project) = path
                .parent()
                .map(find_manifest)
                .transpose()
                .map_err(|error| self.error(import_span, error))?
                .flatten()
        {
            let detail = if import_span.is_some() {
                "standalone file imports cannot enter a declared project"
            } else {
                "check this source using its project declaration"
            };
            return Err(self.error(
                import_span,
                format!(
                    "{} belongs to project {}: {detail}",
                    path.display(),
                    project.display()
                ),
            ));
        }
        if !path.is_file() {
            return Err(self.error(
                import_span,
                format!("expected a regular source file: {}", path.display()),
            ));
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
        let syntax = parse_input(&mut self.sources[id], id)
            .map_err(|error| source::render(&self.sources, &error))?;
        let mut imports = BTreeMap::new();
        for import in &syntax.imports {
            if matches!(import.path, ast::ImportPath::Member { .. }) {
                continue;
            }
            let alias = import_alias(import, self.root.is_some())
                .map_err(|error| source::render(&self.sources, &error))?;
            let target = match &import.path {
                ast::ImportPath::File(relative) if self.root.is_some() => {
                    if Path::new(relative).is_absolute() {
                        return Err(self.error(
                            Some(import.span),
                            "module imports must use a relative directory path".into(),
                        ));
                    }
                    self.visit_directory(
                        &path
                            .parent()
                            .expect("canonical source parent")
                            .join(relative),
                        Some(import.span),
                        None,
                    )?
                }
                ast::ImportPath::File(relative) => self.visit(
                    &path.parent().expect("canonical file parent").join(relative),
                    Some(import.span),
                )?,
                ast::ImportPath::Dependency(name) => self.dependency(name, import.span)?,
                ast::ImportPath::Member { .. } => {
                    unreachable!("member imports are resolved by the checker")
                }
                ast::ImportPath::Standard(names) => {
                    let module = standard_module(names, import.span)
                        .map_err(|error| source::render(&self.sources, &error))?;
                    self.standard(module)
                        .map_err(|error| source::render(&self.sources, &error))?
                }
            };
            if let Some(previous) = imports.insert(alias.to_owned(), target)
                && (previous != target || self.root.is_none())
            {
                return Err(
                    self.error(Some(import.span), format!("duplicate import alias {alias}"))
                );
            }
        }
        let mut member_roots = self
            .standard_member_roots(&syntax)
            .map_err(|error| source::render(&self.sources, &error))?;
        for import in &syntax.imports {
            let ast::ImportPath::Member { module, .. } = &import.path else {
                continue;
            };
            if imports.contains_key(module) || member_roots.contains_key(module) {
                continue;
            }
            if module.starts_with('.') {
                if self.root.is_none() {
                    return Err(self.error(
                        Some(import.span),
                        "relative module imports require a project or --source-root".into(),
                    ));
                }
                let suffix = module.trim_start_matches('.');
                let mut directory = path.parent().expect("canonical source parent").to_owned();
                for _ in 1..module.len() - suffix.len() {
                    directory.push("..");
                }
                directory.extend(suffix.split('.').filter(|part| !part.is_empty()));
                member_roots.insert(
                    module.clone(),
                    self.visit_directory(&directory, Some(import.span), None)?,
                );
            } else if self
                .project
                .as_ref()
                .is_some_and(|project| project.dependencies.contains_key(module))
            {
                member_roots.insert(module.clone(), self.dependency(module, import.span)?);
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
        let name = if let Some(root) = &self.root {
            let relative = path
                .parent()
                .unwrap()
                .strip_prefix(root)
                .expect("module within source root");
            let path = relative
                .to_string_lossy()
                .replace(std::path::MAIN_SEPARATOR, "::");
            match self
                .project
                .as_ref()
                .and_then(|project| project.name.as_deref())
            {
                Some(name) if path.is_empty() => name.to_owned(),
                Some(name) => format!("{name}::{path}"),
                None if path.is_empty() => ".".into(),
                None => path,
            }
        } else {
            name
        };
        self.inputs[id] = Some(check::Input {
            name,
            syntax,
            imports,
            member_roots,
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
        let syntax = parse_input(&mut self.sources[id], id)?;
        let imports = self.standard_imports(&syntax)?;
        let member_roots = self.standard_member_roots(&syntax)?;
        self.inputs[id] = Some(check::Input {
            name: module.name().into(),
            syntax,
            imports,
            member_roots,
            standard: Some(module),
        });
        Ok(id)
    }

    fn standard_member_roots(
        &mut self,
        syntax: &ast::Module,
    ) -> source::Result<BTreeMap<String, usize>> {
        let mut roots = BTreeMap::new();
        for import in &syntax.imports {
            let ast::ImportPath::Member { module, .. } = &import.path else {
                continue;
            };
            if let Some(name) = module.strip_prefix("std.")
                && !roots.contains_key(module)
            {
                let target = self.standard(standard_module(&[name.to_owned()], import.span)?)?;
                roots.insert(module.clone(), target);
            }
        }
        Ok(roots)
    }

    fn standard_imports(
        &mut self,
        syntax: &ast::Module,
    ) -> source::Result<BTreeMap<String, usize>> {
        let mut imports = BTreeMap::new();
        for import in &syntax.imports {
            if matches!(import.path, ast::ImportPath::Member { .. }) {
                continue;
            }
            let ast::ImportPath::Standard(names) = &import.path else {
                return Err(Diagnostic::new(
                    import.span,
                    "N004",
                    "file imports require a project source path",
                ));
            };
            let alias = import_alias(import, false)?;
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

fn parse_input(source: &mut source::Source, id: usize) -> source::Result<ast::Module> {
    let mut syntax = parser::parse(source.text(), id)?;
    derives::elaborate(&mut syntax, source);
    Ok(syntax)
}

fn import_alias(import: &ast::Import, directories: bool) -> source::Result<&str> {
    // Frontend-generated aliases never come from a source identifier or file stem.
    if let Some(alias @ (ast::ITERATION_MODULE | ast::DERIVE_DEBUG_MODULE)) =
        import.alias.as_deref()
    {
        return Ok(alias);
    }
    let default = match &import.path {
        ast::ImportPath::File(path) if directories => {
            Path::new(path).file_name().and_then(OsStr::to_str)
        }
        ast::ImportPath::File(path) => Path::new(path).file_stem().and_then(OsStr::to_str),
        ast::ImportPath::Standard(names) => names.last().map(String::as_str),
        ast::ImportPath::Dependency(name) => Some(name.as_str()),
        ast::ImportPath::Member { member, .. } => Some(member.as_str()),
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
