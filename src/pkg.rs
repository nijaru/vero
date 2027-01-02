use crate::diag::{Diagnostic, Result, SourceMap, Span};
use crate::syntax::lexer::is_identifier;
use crate::util::sha256_hex16;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use toml_edit::{Document, Item, TableLike};

pub(crate) const OS: &[&str] = &["linux", "macos", "windows", "freebsd", "wasi", "none"];
pub(crate) const ARCH: &[&str] = &["x86_64", "aarch64", "wasm32", "riscv64"];

// Bundle ordinary Vero sources with the compiler. Virtual paths are relative
// and cannot collide with the canonical absolute paths of user packages.
const STD_ROOT: &str = "<std>";
const STD_SOURCES: &[(&str, &str)] = &[
    ("buffer", include_str!("../stdlib/buffer.vro")),
    ("compute", include_str!("../stdlib/compute.vro")),
    ("fmt", include_str!("../stdlib/fmt.vro")),
    ("io", include_str!("../stdlib/io.vro")),
    ("json", include_str!("../stdlib/json.vro")),
    ("map", include_str!("../stdlib/map.vro")),
    ("ops", include_str!("../stdlib/ops.vro")),
    ("path", include_str!("../stdlib/path.vro")),
    ("query", include_str!("../stdlib/query.vro")),
];

// The declaring module of prelude primitives is loaded implicitly.
// It supplies inherent methods, not a new importable namespace.
pub(crate) fn core_module() -> PathBuf {
    Path::new(STD_ROOT).join("core")
}

pub(crate) fn standard_modules() -> impl Iterator<Item = PathBuf> {
    STD_SOURCES
        .iter()
        .map(|(module, _)| Path::new(STD_ROOT).join(module))
}

pub(crate) fn standard_namespace(path: &Path) -> Option<&str> {
    (path.parent()? == Path::new(STD_ROOT)).then_some(path.file_name()?.to_str()?)
}

pub(crate) fn standard_module(name: &str) -> Option<PathBuf> {
    STD_SOURCES
        .iter()
        .any(|(module, _)| *module == name)
        .then(|| Path::new(STD_ROOT).join(name))
}

pub(crate) fn embedded_source(path: &Path) -> Option<&'static str> {
    if path.parent()? != Path::new(STD_ROOT) || path.extension()? != "vro" {
        return None;
    }
    let module = path.file_stem()?.to_str()?;
    if module == "core" {
        return Some(include_str!("../stdlib/core.vro"));
    }
    STD_SOURCES
        .iter()
        .find_map(|(name, text)| (*name == module).then_some(*text))
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct Target<'a> {
    pub os: &'a str,
    pub arch: &'a str,
    pub triple: &'a str,
}

impl Default for Target<'static> {
    fn default() -> Self {
        Self::host()
    }
}

impl Target<'static> {
    pub const AARCH64_NONE: Self = Self {
        os: "none",
        arch: "aarch64",
        triple: "aarch64-none-elf",
    };

    pub fn host() -> Self {
        let triple = match (std::env::consts::OS, std::env::consts::ARCH) {
            ("macos", "aarch64") => "arm64-apple-darwin",
            ("macos", "x86_64") => "x86_64-apple-darwin",
            ("windows", "aarch64") => "aarch64-pc-windows-msvc",
            ("windows", "x86_64") => "x86_64-pc-windows-msvc",
            ("linux", "aarch64") => "aarch64-unknown-linux-gnu",
            ("linux", "x86_64") => "x86_64-unknown-linux-gnu",
            ("linux", "riscv64") => "riscv64-unknown-linux-gnu",
            ("freebsd", "aarch64") => "aarch64-unknown-freebsd",
            ("freebsd", "x86_64") => "x86_64-unknown-freebsd",
            ("wasi", "wasm32") => "wasm32-wasip1",
            _ => "unknown",
        };
        Target {
            os: std::env::consts::OS,
            arch: std::env::consts::ARCH,
            triple,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Mode {
    Compile,
    Test,
    Format,
}

#[derive(Debug)]
pub struct Package {
    pub id: PathBuf,
    pub name: Option<String>,
    pub root: PathBuf,
    pub entry: Option<PathBuf>,
    pub dependencies: BTreeMap<String, PathBuf>,
    pub links: Vec<String>,
    pub modules: BTreeMap<PathBuf, Vec<PathBuf>>,
    /// False for dependencies even during a test invocation.
    pub include_tests: bool,
    pub(crate) manifest_hash: Option<String>,
}

impl Package {
    pub(crate) fn has_test_files(&self) -> bool {
        self.modules
            .values()
            .flatten()
            .any(|path| file_kind(path).0)
    }

    pub fn module_identity(&self, module: &Path) -> String {
        if self.name.is_none() {
            return path_string(&self.id);
        }
        let relative = module
            .strip_prefix(&self.root)
            .expect("module belongs to package");
        if relative.as_os_str().is_empty() {
            ".".into()
        } else {
            path_string(relative)
        }
    }

    pub fn test_id(&self, module: &Path, name: &str) -> String {
        serde_json::json!([path_string(&self.id), self.module_identity(module), name]).to_string()
    }

    pub fn output_path(&self, module: &Path, target: Target<'_>, executable: bool) -> PathBuf {
        let identity = self.module_identity(module);
        let hash =
            || sha256_hex16(&[target.triple.as_bytes(), b"\0", identity.as_bytes()].concat());
        let name = match &self.name {
            Some(name) if executable => name.clone(),
            Some(name) => format!("{name}-{}", hash()),
            None => {
                let stem = self
                    .id
                    .file_stem()
                    .expect("standalone source has a stem")
                    .to_string_lossy();
                format!("{}-{}", &stem[..stem.floor_char_boundary(64)], hash())
            }
        };
        let suffix = match (executable, target.os) {
            (true, "windows") => ".exe",
            (false, "windows") => ".lib",
            (false, _) => ".a",
            _ => "",
        };
        self.id
            .parent()
            .unwrap()
            .join(if executable { "build/bin" } else { "build/lib" })
            .join(format!("{name}{suffix}"))
    }
}

#[derive(Debug)]
pub struct PackageGraph {
    pub target: Target<'static>,
    pub root: PathBuf,
    pub packages: BTreeMap<PathBuf, Package>,
    pub selected: Vec<PathBuf>,
}

impl PackageGraph {
    // Breadth first, with aliases in BTreeMap order. The first route to a
    // canonical manifest is the lexicographically first shortest one.
    pub(crate) fn stable_routes(&self) -> BTreeMap<&Path, String> {
        let root = self.root_package();
        let name = root
            .name
            .clone()
            .unwrap_or_else(|| root.id.file_name().unwrap().to_string_lossy().into_owned());
        let mut routes = BTreeMap::from([(root.id.as_path(), name)]);
        let mut pending = std::collections::VecDeque::from([root]);
        while let Some(package) = pending.pop_front() {
            for (alias, id) in &package.dependencies {
                if !routes.contains_key(id.as_path()) {
                    let route = format!("{}/{alias}", routes[package.id.as_path()]);
                    routes.insert(id.as_path(), route);
                    pending.push_back(self.package(id));
                }
            }
        }
        routes.insert(standard_library().id.as_path(), "<std>".into());
        routes
    }

    pub fn root_package(&self) -> &Package {
        &self.packages[&self.root]
    }

    pub(crate) fn package(&self, id: &Path) -> &Package {
        if standard_library().id == id {
            standard_library()
        } else {
            &self.packages[id]
        }
    }
}

// This package has no disk manifest, filesystem search path, or user overlays.
pub(crate) fn standard_library() -> &'static Package {
    static STANDARD: OnceLock<Package> = OnceLock::new();
    STANDARD.get_or_init(|| {
        let root = PathBuf::from(STD_ROOT);
        Package {
            id: root.join("vero.toml"),
            name: Some("std".into()),
            root,
            entry: None,
            dependencies: BTreeMap::new(),
            links: Vec::new(),
            modules: standard_modules()
                .chain([core_module()])
                .map(|module| {
                    let source = module.with_extension("vro");
                    (module, vec![source])
                })
                .collect(),
            include_tests: false,
            manifest_hash: None,
        }
    })
}

pub fn load(
    cwd: &Path,
    target_path: Option<&Path>,
    manifest: Option<&Path>,
    target: Target<'static>,
    mode: Mode,
) -> Result<PackageGraph> {
    load_with_overlay(
        cwd,
        target_path,
        manifest,
        target,
        mode,
        &crate::hir::Overlay::new(),
    )
}

pub fn load_with_sources(
    cwd: &Path,
    target_path: Option<&Path>,
    manifest: Option<&Path>,
    target: Target<'static>,
    mode: Mode,
    sources: &mut SourceMap,
) -> Result<PackageGraph> {
    load_graph(
        cwd,
        target_path,
        manifest,
        target,
        mode,
        &crate::hir::Overlay::new(),
        GraphReport {
            sources: Some(sources),
            ..Default::default()
        },
    )
}

pub(crate) fn load_with_overlay(
    cwd: &Path,
    target_path: Option<&Path>,
    manifest: Option<&Path>,
    target: Target<'static>,
    mode: Mode,
    overlay: &crate::hir::Overlay,
) -> Result<PackageGraph> {
    load_graph(
        cwd,
        target_path,
        manifest,
        target,
        mode,
        overlay,
        GraphReport::default(),
    )
}

#[derive(Default)]
pub(crate) struct GraphReport<'a> {
    pub sources: Option<&'a mut SourceMap>,
    pub build_files: Option<&'a mut BTreeSet<PathBuf>>,
}

pub(crate) fn load_graph(
    cwd: &Path,
    target_path: Option<&Path>,
    manifest: Option<&Path>,
    target: Target<'static>,
    mode: Mode,
    overlay: &crate::hir::Overlay,
    mut report: GraphReport<'_>,
) -> Result<PackageGraph> {
    let is_file = |path: &Path| overlay.contains_key(path) || path.is_file();
    let target_path = target_path
        .map(|path| {
            let path = cwd.join(path);
            if overlay.contains_key(&path) {
                Ok(path)
            } else {
                canonical(&path)
            }
        })
        .transpose()?;
    let manifest = match manifest {
        Some(path) => Some(
            canonical(&cwd.join(path))
                .map_err(|e| e.hint("Point --manifest at an existing vero.toml file."))?,
        ),
        None => target_path
            .as_deref()
            .and_then(enclosing_manifest)
            .or_else(|| enclosing_manifest(cwd))
            .map(|path| canonical(&path))
            .transpose()?,
    };
    let Some(root) = manifest else {
        if let Some(path) = target_path.filter(|path| is_file(path) && is_source(path)) {
            let package = Package {
                id: path.clone(),
                name: None,
                root: path.clone(),
                entry: None,
                dependencies: BTreeMap::new(),
                links: Vec::new(),
                modules: BTreeMap::from([(path.clone(), vec![path.clone()])]),
                include_tests: mode == Mode::Test,
                manifest_hash: None,
            };
            return Ok(PackageGraph {
                target,
                root: path.clone(),
                selected: vec![path.clone()],
                packages: BTreeMap::from([(path, package)]),
            });
        }
        return Err(
            error("no enclosing vero.toml; specify a manifest or a standalone .vro file")
                .hint("Run `vero init` to create a package, or pass --manifest PATH."),
        );
    };

    let mut packages = BTreeMap::<PathBuf, Package>::new();
    let mut pending = vec![root.clone()];
    while let Some(id) = pending.pop() {
        if packages.contains_key(&id) {
            continue;
        }
        let package_mode = if id == root { mode } else { Mode::Compile };
        let package = read_manifest(&id, target, package_mode, overlay, &mut report)?;
        for prior in packages.values() {
            if prior.root.starts_with(&package.root) || package.root.starts_with(&prior.root) {
                return Err(error(format!(
                    "overlapping source roots in {} and {}",
                    prior.id.display(),
                    id.display()
                )));
            }
        }
        pending.extend(package.dependencies.values().cloned());
        // Keep every alias while visiting each canonical manifest once.
        packages.insert(id, package);
    }

    let package = &packages[&root];
    let selected = match target_path {
        Some(path) if is_file(&path) => {
            if !is_source(&path)
                || !path.starts_with(&package.root)
                || !owned(&path, &package.root, &package.id)
            {
                return Err(error(format!(
                    "{} is not a source file in the selected package",
                    path.display()
                )));
            }
            let module = path.parent().unwrap();
            if mode != Mode::Format
                && !package
                    .modules
                    .get(module)
                    .is_some_and(|files| files.contains(&path))
            {
                let (test, qualified) = file_kind(&path);
                let reason = if test && mode != Mode::Test {
                    "test-only file is excluded from this command"
                } else if qualified {
                    "target-qualified file is not selected by the manifest for this target"
                } else {
                    "source file does not participate in this build"
                };
                return Err(error(format!("{}: {reason}", path.display())));
            }
            vec![module.to_owned()]
        }
        Some(path)
            if mode == Mode::Format
                && path.is_dir()
                && path.starts_with(&package.root)
                && owned(&path, &package.root, &package.id) =>
        {
            package
                .modules
                .keys()
                .filter(|module| module.starts_with(&path))
                .cloned()
                .collect()
        }
        Some(path) if package.modules.contains_key(&path) => vec![path],
        Some(path) => {
            return Err(error(format!(
                "{} is not a participating module in the selected package",
                path.display()
            )));
        }
        None if mode != Mode::Compile => package.modules.keys().cloned().collect(),
        None => vec![package.entry.as_ref().unwrap_or(&package.root).clone()],
    };
    Ok(PackageGraph {
        target,
        root,
        packages,
        selected,
    })
}

pub fn enclosing_manifest(path: &Path) -> Option<PathBuf> {
    let dir = if path.is_file() { path.parent()? } else { path };
    dir.ancestors()
        .map(|dir| dir.join("vero.toml"))
        .find(|candidate| candidate.is_file())
}

pub fn valid_package_name(name: &str) -> bool {
    name.len() <= 200
        && name.as_bytes().first().is_some_and(u8::is_ascii_lowercase)
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'-' | b'_'))
}

// Keep TOML byte ranges local to parsing. Only a failed manifest needs a
// source-map entry, and callers without a source map still get its path.
struct ManifestError(Box<Diagnostic>, Option<Range<usize>>);
type ManifestResult<T> = std::result::Result<T, ManifestError>;

impl From<Diagnostic> for ManifestError {
    fn from(error: Diagnostic) -> Self {
        Self(Box::new(error), None)
    }
}

fn at_range(error: Diagnostic, span: Option<Range<usize>>) -> ManifestError {
    ManifestError(Box::new(error), span)
}

fn at_item(error: Diagnostic, item: Option<&Item>) -> ManifestError {
    at_range(error, item.and_then(Item::span))
}

fn read_manifest(
    id: &Path,
    target: Target<'_>,
    mode: Mode,
    overlay: &crate::hir::Overlay,
    report: &mut GraphReport<'_>,
) -> Result<Package> {
    let sources = report.sources.as_deref_mut();
    let dir = id.parent().unwrap();
    let source = fs::read_to_string(id).map_err(|e| error(format!("{}: {e}", id.display())))?;
    let mut parse = || -> ManifestResult<Package> {
        let doc = Document::parse(source.as_str()).map_err(|e| {
            let message = if sources.is_some() {
                e.message().to_owned()
            } else {
                e.to_string()
            };
            at_range(error(message), e.span())
        })?;
        keys(doc.as_table(), &["package", "dependencies", "ffi", "build"])?;
        let package = table(doc.get("package"), "package")?;
        keys(package, &["name", "root", "entry"])?;
        let name = package.get("name").and_then(Item::as_str).ok_or_else(|| {
            at_item(
                error("package.name must be a string")
                    .hint("Set name under [package], for example name = \"app\"."),
                package.get("name").or_else(|| doc.get("package")),
            )
        })?;
        if !valid_package_name(name) {
            return Err(at_item(
                error("invalid package.name; expected [a-z][a-z0-9_-]* (at most 200 bytes)"),
                package.get("name"),
            ));
        }
        let root = match package.get("root") {
            Some(value) => relative(dir, string(Some(value), "package.root")?)
                .map_err(|e| at_item(e, Some(value)))?,
            None => canonical(&dir.join("src")).map_err(|e| e.hint("Create the src directory or set package.root to the source directory in vero.toml."))?,
        };
        if !root.is_dir() || !root.starts_with(dir) || !owned(&root, dir, id) {
            return Err(at_item(
                error("package.root must be a directory inside the manifest's package"),
                package.get("root"),
            ));
        }
        let entry = package
            .get("entry")
            .map(|value| {
                let raw = string(Some(value), "package.entry")?;
                relative(dir, raw).map_err(|e| {
                    if let Some(files) = report.build_files.as_deref_mut() {
                        files.insert(normalize_probe(dir, raw));
                    }
                    at_item(
                        e.hint(
                            "Set package.entry to a module directory relative to vero.toml, not a .vro file.",
                        ),
                        Some(value),
                    )
                })
            })
            .transpose()?;
        if let Some(path) = &entry
            && (!path.is_dir() || !path.starts_with(&root) || !owned(path, &root, id))
        {
            if let Some(files) = report.build_files.as_deref_mut() {
                files.insert(path.clone());
            }
            return Err(at_item(
                error("package.entry must be a module directory inside package.root"),
                package.get("entry"),
            ));
        }
        let mut dependencies = BTreeMap::new();
        if let Some(value) = doc.get("dependencies") {
            let deps = table(Some(value), "dependencies")?;
            for (alias, dep) in deps.iter() {
                if alias == "std" || !is_identifier(alias) {
                    return Err(at_range(
                        error(format!("invalid dependency alias {alias:?}")),
                        deps.key(alias).and_then(|key| key.span()),
                    ));
                }
                let dep = table(Some(dep), alias)?;
                keys(dep, &["path"])?;
                let site = dep.get("path");
                let path = relative(dir, string(site, "dependency path")?)
                    .map_err(|e| at_item(e, site))?;
                if !path.is_dir() {
                    return Err(at_item(
                        error(format!("dependency {alias} must name a package directory")),
                        site,
                    ));
                }
                dependencies.insert(
                    alias.to_owned(),
                    canonical(&path.join("vero.toml")).map_err(|e| {
                        at_item(
                            e.hint("Set the dependency path to a directory containing vero.toml."),
                            site,
                        )
                    })?,
                );
            }
        }
        let links = if let Some(value) = doc.get("ffi") {
            let ffi = table(Some(value), "ffi")?;
            keys(ffi, &["links"])?;
            strings(ffi.get("links"), "ffi.links")?
                .into_iter()
                .map(|(name, _)| name.to_owned())
                .collect()
        } else {
            Vec::new()
        };
        let mut selected = BTreeSet::new();
        if let Some(value) = doc.get("build") {
            let build = table(Some(value), "build")?;
            let mut lists = Vec::new();
            keys(build, &["files", "os", "arch", "target"])?;
            lists.push((build.get("files"), true));
            for (key, names, current) in [("os", OS, target.os), ("arch", ARCH, target.arch)] {
                if let Some(value) = build.get(key) {
                    let group = table(Some(value), key)?;
                    keys(group, names)?;
                    for (name, entry) in group.iter() {
                        lists.push((files_table(entry)?, name == current));
                    }
                }
            }
            if let Some(value) = build.get("target") {
                let targets = table(Some(value), "build.target")?;
                keys(targets, OS)?;
                for (os, item) in targets.iter() {
                    let arches = table(Some(item), os)?;
                    keys(arches, ARCH)?;
                    for (arch, entry) in arches.iter() {
                        lists.push((files_table(entry)?, os == target.os && arch == target.arch));
                    }
                }
            }
            for (item, active) in lists {
                for (spelling, value) in strings(item, "build files")? {
                    // Preserve the normalized probe even if canonicalization or later validation fails.
                    if let Some(files) = &mut report.build_files {
                        files.insert(normalize_probe(dir, spelling));
                    }
                    let path = relative(dir, spelling).map_err(|e| at_range(e, value.span()))?;
                    if let Some(files) = &mut report.build_files {
                        files.insert(path.clone());
                    }
                    if !path.starts_with(&root) || !path.is_file() || !is_source(&path) {
                        return Err(at_range(
                            error(format!(
                                "build file {spelling:?} must resolve to a .vro file inside package.root"
                            )),
                            value.span(),
                        ));
                    }
                    if (active || mode == Mode::Format)
                        && owned(&dir.join(spelling), &root, id)
                        && owned(&path, &root, id)
                    {
                        selected.insert(path);
                    }
                }
            }
        }
        for path in overlay.keys() {
            if path.starts_with(&root)
                && is_source(path)
                && owned(path, &root, id)
                && !file_kind(path).1
            {
                selected.insert(path.clone());
            }
        }
        let mut modules = discover(&root, id, &selected, mode)?;
        modules.entry(root.clone()).or_default();
        if let Some(entry) = &entry {
            modules.entry(entry.clone()).or_default();
        }
        Ok(Package {
            id: id.to_owned(),
            name: Some(name.into()),
            root,
            entry,
            dependencies,
            links,
            modules,
            include_tests: mode == Mode::Test,
            manifest_hash: Some(crate::util::sha256_hex(source.as_bytes())),
        })
    };
    match parse() {
        Ok(package) => Ok(package),
        Err(ManifestError(error, range)) => {
            let mut diagnostic = *error;
            if let (Some(sources), Some(range)) = (sources, range) {
                let file = sources.add(id.to_owned(), None, source)?;
                diagnostic = diagnostic.at(Span {
                    file,
                    start: range.start as u32,
                    end: range.end as u32,
                });
            } else {
                diagnostic.message = format!("{}: {}", id.display(), diagnostic.message);
            }
            Err(diagnostic)
        }
    }
}

fn discover(
    root: &Path,
    id: &Path,
    selected: &BTreeSet<PathBuf>,
    mode: Mode,
) -> Result<BTreeMap<PathBuf, Vec<PathBuf>>> {
    let mut pending = vec![root.to_owned()];
    let mut sources = selected.clone();
    while let Some(dir) = pending.pop() {
        let entries = fs::read_dir(&dir).map_err(|e| error(format!("{}: {e}", dir.display())))?;
        for entry in entries {
            let entry = entry.map_err(|e| error(format!("{}: {e}", dir.display())))?;
            let path = entry.path();
            let kind = entry
                .file_type()
                .map_err(|e| error(format!("{}: {e}", path.display())))?;
            // The root was validated by read_manifest. Walk only real
            // directories, checking each package boundary once on entry.
            // Ordinary files inherit their parent's canonical path and owner.
            if kind.is_dir() {
                if belongs_to_package(&path, id) {
                    pending.push(path);
                }
            } else if !is_source(&path) {
                continue;
            } else if kind.is_file() && !file_kind(&path).1 {
                sources.insert(path);
            } else if kind.is_symlink() {
                let real = canonical(&path)?;
                if real.starts_with(root)
                    && real.is_file()
                    && is_source(&real)
                    && owned(&real, root, id)
                    && !file_kind(&real).1
                {
                    sources.insert(real);
                }
            }
        }
    }
    let mut modules = BTreeMap::<PathBuf, Vec<PathBuf>>::new();
    for source in sources {
        if mode != Mode::Compile || !file_kind(&source).0 {
            modules
                .entry(source.parent().unwrap().to_owned())
                .or_default()
                .push(source);
        }
    }
    // Keep parent modules addressable on paths to participating descendants.
    let mut parents = BTreeSet::new();
    for module in modules.keys() {
        parents.extend(
            module
                .ancestors()
                .skip(1)
                .take_while(|path| path.starts_with(root)),
        );
    }
    let parents: Vec<_> = parents.into_iter().map(Path::to_owned).collect();
    for parent in parents {
        modules.entry(parent).or_default();
    }
    Ok(modules)
}

fn owned(path: &Path, root: &Path, id: &Path) -> bool {
    let dir = if path.is_file() {
        path.parent().unwrap()
    } else {
        path
    };
    dir.ancestors()
        .take_while(|dir| dir.starts_with(root))
        .all(|dir| belongs_to_package(dir, id))
}

fn belongs_to_package(dir: &Path, id: &Path) -> bool {
    let manifest = dir.join("vero.toml");
    manifest == id || !manifest.is_file() || manifest.canonicalize().is_ok_and(|p| p == id)
}

fn file_kind(path: &Path) -> (bool, bool) {
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    let (base, qualifier) = stem.split_once('.').unwrap_or((&stem, ""));
    (
        base.ends_with("_test"),
        !qualifier.is_empty() || stem.ends_with('.'),
    )
}

fn is_source(path: &Path) -> bool {
    path.extension().is_some_and(|ext| ext == "vro")
}

fn path_string(path: &Path) -> String {
    let value = path.to_string_lossy();
    if cfg!(windows) {
        value.replace('\\', "/")
    } else {
        value.into_owned()
    }
}

fn normalize_probe(dir: &Path, spelling: &str) -> PathBuf {
    let mut cur = dir.canonicalize().unwrap_or_else(|_| dir.to_path_buf());
    for component in Path::new(spelling).components() {
        match component {
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir => {
                if let Ok(real) = cur.canonicalize() {
                    cur = real;
                }
                if !matches!(
                    cur.components().next_back(),
                    None | Some(std::path::Component::RootDir | std::path::Component::Prefix(_))
                ) {
                    cur.pop();
                }
            }
            std::path::Component::Prefix(p) => cur = PathBuf::from(p.as_os_str()),
            std::path::Component::RootDir => cur.push(component.as_os_str()),
            std::path::Component::Normal(seg) => {
                cur.push(seg);
                if let Ok(real) = cur.canonicalize() {
                    cur = real;
                }
            }
        }
    }
    cur
}

fn canonical(path: &Path) -> Result<PathBuf> {
    let path = path
        .canonicalize()
        .map_err(|e| error(format!("{}: {e}", path.display())))?;
    if path.to_str().is_none() {
        return Err(error(format!(
            "{}: canonical Vero paths must be UTF-8",
            path.display()
        )));
    }
    Ok(path)
}

fn relative(dir: &Path, path: &str) -> Result<PathBuf> {
    let path = Path::new(path);
    if path.has_root()
        || matches!(
            path.components().next(),
            Some(std::path::Component::Prefix(_))
        )
    {
        return Err(error("manifest paths must be relative"));
    }
    canonical(&dir.join(path))
}

fn error(message: impl Into<String>) -> Diagnostic {
    Diagnostic::invalid("V0101", message)
}

fn table<'a>(item: Option<&'a Item>, name: &str) -> ManifestResult<&'a dyn TableLike> {
    item.and_then(Item::as_table_like)
        .ok_or_else(|| at_item(error(format!("{name} must be a table")), item))
}

fn keys(table: &dyn TableLike, allowed: &[&str]) -> ManifestResult<()> {
    if let Some((key, _)) = table.iter().find(|(key, _)| !allowed.contains(key)) {
        return Err(at_range(
            error(format!("unknown manifest key {key:?}"))
                .hint(format!("Expected one of: {}.", allowed.join(", "))),
            table.key(key).and_then(|key| key.span()),
        ));
    }
    Ok(())
}

fn string<'a>(item: Option<&'a Item>, name: &str) -> ManifestResult<&'a str> {
    item.and_then(Item::as_str)
        .ok_or_else(|| at_item(error(format!("{name} must be a string")), item))
}

fn strings<'a>(
    item: Option<&'a Item>,
    name: &str,
) -> ManifestResult<Vec<(&'a str, &'a toml_edit::Value)>> {
    let Some(item) = item else {
        return Ok(Vec::new());
    };
    item.as_array()
        .ok_or_else(|| at_item(error(format!("{name} must be an array")), Some(item)))?
        .iter()
        .map(|value| {
            value.as_str().map(|text| (text, value)).ok_or_else(|| {
                at_range(
                    error(format!("{name} entries must be strings")),
                    value.span(),
                )
            })
        })
        .collect()
}

fn files_table(item: &Item) -> ManifestResult<Option<&Item>> {
    let sub = table(Some(item), "build selector")?;
    keys(sub, &["files"])?;
    Ok(sub.get("files"))
}
