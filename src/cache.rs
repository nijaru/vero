//! Successful checks and native outputs. Neither cache supplies semantics to
//! lowering: on a native miss the complete current CheckedProgram is required.
use crate::checked::inspect::{self, Format, Selection};
use crate::checked::{CheckSession, CheckedProgram};
use crate::diag::SourceMap;
use crate::hir::{self, Overlay};
use crate::pkg::{Package, PackageGraph, standard_library};
use crate::util::{TempDir, sha256_hex};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::SystemTime;

mod summary;
pub(crate) use summary::{function_owner_key, instance_type, signature_key};

// Bump when checked facts, cache keys, or native output semantics change.
const COMPILER_SCHEMA_VERSION: u32 = 23;
const NATIVE_ARTIFACT_LIMIT: usize = 8;
const CGU_OBJECT_LIMIT: usize = 256;
static DISABLED: AtomicBool = AtomicBool::new(false);

type Hashes = BTreeMap<PathBuf, String>;
type Routes = BTreeMap<PathBuf, Option<PathBuf>>;

#[derive(Serialize, Deserialize)]
struct Record<T> {
    compiler_schema_version: u32,
    checksum: String,
    data: T,
}

#[derive(Serialize, Deserialize)]
struct Check {
    has_warnings: bool,
    key: String,
    root_context: String,
    root_modules: BTreeMap<PathBuf, Hashes>,
    inspection: Option<Inspection>,
    dependency_sources: Hashes,
    dependency_modules: Vec<PathBuf>,
    gpu_helpers: BTreeMap<String, String>,
    routes: Routes,
}

// Keep one rendered answer per selection, not an unbounded history of cursor positions.
#[derive(Serialize, Deserialize)]
struct Inspection {
    query: String,
    output: String,
}

fn query(selection: Selection<'_>, format: Format) -> String {
    match selection {
        Selection::Module => digest(&(format, "module")),
        Selection::Declaration(name) => digest(&(format, "decl", name)),
        Selection::Position { file, line, col } => digest(&(format, "at", file, line, col)),
    }
}

#[derive(Serialize, Deserialize)]
struct Dependencies {
    sources: Hashes,
    selection: Vec<PathBuf>,
    gpu_helpers: BTreeMap<String, String>,
    public_summaries: BTreeMap<PathBuf, PublicSummary>,
    // The root check keeps its original routes. A body-only recheck may
    // reach the same modules through different filesystem paths.
    rechecked_routes: Routes,
}

#[derive(Serialize, Deserialize)]
struct PublicSummary {
    hash: String,
    modules: Hashes,
}

#[derive(Serialize, Deserialize)]
struct Build {
    key: String,
    source: String,
    output_hash: String,
    total_cgus: usize,
    artifacts: Vec<String>,
}

/// CLI opt-out, without modifying the child environment.
pub fn disable_for_process() {
    DISABLED.store(true, Ordering::Relaxed);
}

pub fn enabled() -> bool {
    !DISABLED.load(Ordering::Relaxed)
        && std::env::var_os("VERO_NO_CACHE").as_deref() != Some(std::ffi::OsStr::new("1"))
}

pub(crate) fn digest(value: &impl Serialize) -> String {
    sha256_hex(&serde_json::to_vec(value).expect("cache input is serializable"))
}

fn graph_paths_utf8(graph: &PackageGraph) -> bool {
    let ok = |p: &Path| p.to_str().is_some();
    ok(&graph.root)
        && graph.selected.iter().all(|p| ok(p))
        && graph.packages.values().all(|pkg| {
            ok(&pkg.id)
                && ok(&pkg.root)
                && pkg.entry.as_ref().is_none_or(|p| ok(p))
                && pkg.dependencies.values().all(|p| ok(p))
                && pkg
                    .modules
                    .iter()
                    .all(|(m, files)| ok(m) && files.iter().all(|f| ok(f)))
        })
}

pub struct Cache<'a> {
    graph: &'a PackageGraph,
    directory: PathBuf,
    artifacts: PathBuf,
    overlay: Overlay,
    files: Hashes,
    dependency_sources: Hashes,
}

impl<'a> Cache<'a> {
    pub fn open(graph: &'a PackageGraph) -> Option<Self> {
        if !enabled() || !graph_paths_utf8(graph) {
            return None;
        }
        let version = graph.root.parent()?.join(".vero-cache/v1");
        let mut cache = Self {
            graph,
            artifacts: version.join("artifacts"),
            directory: version,
            overlay: Overlay::new(),
            files: Hashes::new(),
            dependency_sources: Hashes::new(),
        };
        cache.directory = cache.directory.join(cache.selection_key());
        // Dependency revalidation needs a consistent snapshot. HIR reads
        // root modules on demand, including for native commands.
        for package in graph.packages.values() {
            if package.id == graph.root {
                continue;
            }
            for file in package.modules.values().flatten() {
                let text = fs::read_to_string(file).ok()?;
                cache
                    .files
                    .insert(file.clone(), sha256_hex(text.as_bytes()));
                cache.overlay.insert(file.clone(), text);
            }
            let hash = cache.package_hash(package);
            cache.dependency_sources.insert(package.id.clone(), hash);
        }
        Some(cache)
    }

    pub fn overlay(&self) -> &Overlay {
        &self.overlay
    }

    fn key(&self, input: &impl Serialize) -> String {
        digest(&(
            COMPILER_SCHEMA_VERSION,
            env!("CARGO_PKG_VERSION"),
            env!("VERO_COMPILER_FINGERPRINT"),
            self.graph.target.triple,
            self.graph.target.os,
            self.graph.target.arch,
            input,
        ))
    }

    fn selection_key(&self) -> String {
        self.key(&("selection", &self.graph.root, &self.graph.selected))
    }

    fn package_hash(&self, package: &Package) -> String {
        let modules: Vec<_> = package
            .modules
            .iter()
            .map(|(path, files)| {
                let files: Vec<_> = files.iter().map(|file| (file, &self.files[file])).collect();
                (path, files)
            })
            .collect();
        digest(&(
            &package.manifest_hash,
            &package.root,
            &package.entry,
            &package.dependencies,
            modules,
        ))
    }

    fn root_context(&self) -> String {
        let root = self.graph.root_package();
        // Import lookup also consults module participation, including empty
        // parents and failed probes. Keep the directory topology in the key.
        digest(&(
            self.selection_key(),
            &root.manifest_hash,
            &root.root,
            &root.entry,
            &root.dependencies,
            root.modules.keys().collect::<Vec<_>>(),
        ))
    }

    fn dependency_summaries(
        &self,
        program: &CheckedProgram,
        sources: &SourceMap,
    ) -> BTreeMap<PathBuf, PublicSummary> {
        let mut packages: BTreeMap<_, (Hashes, Hashes)> = self
            .dependency_sources
            .keys()
            .map(|id| (id.clone(), Default::default()))
            .collect();
        for module in &program.modules {
            if module.package_id == self.graph.root || module.package_id == standard_library().id {
                continue;
            }
            let api = inspect::render(
                program,
                &module.path,
                sources,
                Selection::Module,
                Format::Api,
            )
            .expect("rendering a checked module's interface requires no further checking");
            let (modules, facts) = packages.get_mut(&module.package_id).unwrap();
            modules.insert(module.path.clone(), sha256_hex(api.as_bytes()));
            facts.insert(module.path.clone(), summary::module_hash(program, module));
        }
        packages
            .into_iter()
            .map(|(id, (modules, facts))| {
                (
                    id,
                    PublicSummary {
                        hash: digest(&(&modules, facts)),
                        modules,
                    },
                )
            })
            .collect()
    }

    fn check_key(&self, dependencies: &Dependencies) -> String {
        let interfaces: BTreeMap<_, _> = dependencies
            .public_summaries
            .iter()
            .map(|(id, summary)| (id, &summary.hash))
            .collect();
        self.key(&("check", self.selection_key(), interfaces))
    }

    fn matching_check(&self) -> Option<Check> {
        let record: Check = self.read("check.json")?;
        if record.root_context != self.root_context() || !routes_match(&record.routes) {
            return None;
        }
        let root = self.graph.root_package();
        for (module, expected) in &record.root_modules {
            let files = root.modules.get(module)?;
            if files.len() != expected.len() {
                return None;
            }
            for file in files {
                if *expected.get(file)? != sha256_hex(&fs::read(file).ok()?) {
                    return None;
                }
            }
        }
        Some(record)
    }

    pub fn inspect(&self, selection: Selection<'_>, format: Format) -> Option<String> {
        // LLVM also depends on the active sysroot and partitioning policy.
        if matches!(format, Format::Llvm { .. }) {
            return None;
        }
        let record = self.matching_check()?;
        // A dependency body edit can shift inspected locations even when the
        // public summary still permits reusing a successful check.
        if record.dependency_sources != self.dependency_sources {
            return None;
        }
        let answer = record.inspection?;
        (answer.query == query(selection, format)).then_some(answer.output)
    }

    pub(crate) fn checked(&self, checks: &CheckSession<'_>) -> bool {
        let Some(record) = self.matching_check() else {
            return false;
        };
        // A success marker cannot replay source diagnostics.
        if record.has_warnings {
            return false;
        }
        // The successful check already covers this exact snapshot, even if
        // a later dependency-only recheck replaced dependencies.json.
        if record.dependency_sources == self.dependency_sources {
            return true;
        }
        let deps = self
            .read::<Dependencies>("dependencies.json")
            .filter(|deps| {
                deps.sources == self.dependency_sources
                    && deps.selection == record.dependency_modules
                    && deps.gpu_helpers.keys().eq(record.gpu_helpers.keys())
                    && routes_match(&deps.rechecked_routes)
            });
        let deps = match deps {
            Some(deps) => deps,
            None => {
                let Some(deps) = self.check_dependencies(&record, checks) else {
                    return false;
                };
                self.write("dependencies.json", &deps);
                deps
            }
        };
        record.gpu_helpers == deps.gpu_helpers && record.key == self.check_key(&deps)
    }

    fn check_dependencies(
        &self,
        record: &Check,
        checks: &CheckSession<'_>,
    ) -> Option<Dependencies> {
        let selection = &record.dependency_modules;
        // A removed module (or a newly introduced cycle back into the root)
        // needs the full route so normal compiler diagnostics are preserved.
        if selection.iter().any(|path| {
            !self
                .graph
                .packages
                .values()
                .any(|p| p.id != self.graph.root && p.modules.contains_key(path))
        }) {
            return None;
        }
        let mut sources = SourceMap::default();
        let hir = hir::build_selected(self.graph, selection, &mut sources, &self.overlay).ok()?;
        if hir.modules.values().any(|m| m.package == self.graph.root) {
            return None;
        }
        let checked = checks.check(&hir, self.graph).ok()?;
        Some(Dependencies {
            sources: self.dependency_sources.clone(),
            selection: selection.to_vec(),
            gpu_helpers: summary::gpu_helpers(
                &checked,
                selection,
                Some(&record.gpu_helpers),
                &sources,
                &self.files,
            ),
            public_summaries: self.dependency_summaries(&checked, &sources),
            rechecked_routes: hir.import_routes,
        })
    }

    fn module_files(&self, module: &hir::Module, sources: &SourceMap) -> Hashes {
        module
            .files
            .iter()
            .map(|&id| {
                let source = sources.get(id);
                let hash = self
                    .files
                    .get(&source.path)
                    .cloned()
                    .unwrap_or_else(|| sha256_hex(source.text.as_bytes()));
                (source.path.clone(), hash)
            })
            .collect()
    }

    pub fn store_check(
        &self,
        hir: &hir::Program,
        checked: &CheckedProgram,
        sources: &SourceMap,
        rendered: Option<(Selection<'_>, Format, &str)>,
    ) {
        let root_modules = hir
            .modules
            .iter()
            .filter(|(_, module)| module.package == self.graph.root)
            .map(|(path, module)| (path.clone(), self.module_files(module, sources)))
            .collect();
        let inspection = match rendered {
            Some((_, Format::Llvm { .. }, _)) => None,
            Some((selection, format, output)) => Some(Inspection {
                query: query(selection, format),
                output: output.to_owned(),
            }),
            None if self.graph.selected.len() == 1 => inspect::render(
                checked,
                &self.graph.selected[0],
                sources,
                Selection::Module,
                Format::Api,
            )
            .ok()
            .map(|output| Inspection {
                query: query(Selection::Module, Format::Api),
                output,
            }),
            None => None,
        };
        let selection: Vec<_> = checked
            .modules
            .iter()
            .filter(|m| m.package_id != self.graph.root && m.package_id != standard_library().id)
            .map(|m| m.path.clone())
            .collect();
        let deps = Dependencies {
            sources: self.dependency_sources.clone(),
            gpu_helpers: summary::gpu_helpers(checked, &selection, None, sources, &self.files),
            selection,
            public_summaries: self.dependency_summaries(checked, sources),
            rechecked_routes: Routes::new(),
        };
        self.write("dependencies.json", &deps);
        self.write(
            "check.json",
            &Check {
                key: self.check_key(&deps),
                has_warnings: !checked.warnings.is_empty(),
                root_context: self.root_context(),
                root_modules,
                inspection,
                dependency_sources: deps.sources,
                dependency_modules: deps.selection,
                gpu_helpers: deps.gpu_helpers,
                routes: hir.import_routes.clone(),
            },
        );
    }

    pub fn native<'b>(
        &'b self,
        compiler: &'b crate::backend::NativeOptions,
        library: bool,
        hir: &hir::Program,
        sources: &SourceMap,
    ) -> Option<Native<'b>> {
        // HIR has resolved imports, including local imports and facades.
        // Key every loaded body, not just public interfaces. Bundled sources
        // are already covered by the compiler fingerprint.
        let modules: Vec<_> = hir
            .modules
            .iter()
            .filter(|(_, module)| module.package != standard_library().id)
            .map(|(path, module)| (path, &module.package, self.module_files(module, sources)))
            .collect();
        // The fast path precedes checking: package links and loaded module
        // membership together determine the ordered libraries in the final link.
        let packages: Vec<_> = self
            .graph
            .packages
            .values()
            .map(|p| {
                (
                    &p.id,
                    &p.manifest_hash,
                    &p.root,
                    &p.entry,
                    &p.dependencies,
                    &p.links,
                )
            })
            .collect();
        let context = self.key(&(
            "native",
            self.selection_key(),
            packages,
            crate::backend::native_cache_inputs(compiler, library)?,
        ));
        Some(Native {
            compiler,
            directory: &self.artifacts,
            context,
            sources: digest(&(modules, &hir.import_routes)),
        })
    }

    fn read<T: Serialize + DeserializeOwned>(&self, name: &str) -> Option<T> {
        read_record(&self.directory, name)
    }

    fn write<T: Serialize>(&self, name: &str, data: &T) {
        let _ = write_record(&self.directory, name, data);
    }
}

fn routes_match(routes: &Routes) -> bool {
    routes
        .iter()
        .all(|(path, expected)| &path.canonicalize().ok() == expected)
}

fn read_record<T: Serialize + DeserializeOwned>(dir: &Path, name: &str) -> Option<T> {
    let record: Record<T> = serde_json::from_slice(&fs::read(dir.join(name)).ok()?).ok()?;
    (record.compiler_schema_version == COMPILER_SCHEMA_VERSION
        && record.checksum == digest(&record.data))
    .then_some(record.data)
}

fn write_record<T: Serialize>(dir: &Path, name: &str, data: &T) -> io::Result<()> {
    let record = Record {
        compiler_schema_version: COMPILER_SCHEMA_VERSION,
        checksum: digest(data),
        data,
    };
    install(&dir.join(name), &serde_json::to_vec(&record)?, None)
}

fn install(path: &Path, bytes: &[u8], permissions: Option<fs::Permissions>) -> io::Result<()> {
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    fs::create_dir_all(parent)?;
    let stage = TempDir::new(parent)?;
    let file = stage.path().join("artifact");
    fs::write(&file, bytes)?;
    if let Some(permissions) = permissions {
        fs::set_permissions(&file, permissions)?;
    }
    fs::rename(file, path)
}

/// The native backend specializes and lowers one graph, not independently
/// linkable package units. This artifact includes all compiled dependencies.
pub struct Native<'a> {
    compiler: &'a crate::backend::NativeOptions,
    directory: &'a Path,
    context: String,
    sources: String,
}

impl Native<'_> {
    pub(crate) fn test_harness(mut self, program: &CheckedProgram, tests: &[usize]) -> Self {
        // The harness dispatches by ordinal. Different filters selecting the
        // same ordered cases can share code; an ordinary executable never can.
        let cases: Vec<_> = tests
            .iter()
            .map(|&i| (i, &program.tests[i].id_json))
            .collect();
        self.context = digest(&("test-harness", &self.context, cases));
        self
    }

    fn source_key(&self, executable: bool) -> String {
        digest(&(&self.context, executable, &self.sources))
    }

    pub(crate) fn reuse_or_compile<E>(
        &self,
        executable: bool,
        inputs: &impl Serialize,
        total_cgus: usize,
        artifacts: Vec<String>,
        staged: PathBuf,
        compile: impl FnOnce() -> Result<PathBuf, E>,
    ) -> Result<PathBuf, E> {
        let key = digest(&(&self.context, executable, inputs));
        if self
            .lookup(executable, &staged, Some(&key))
            .unwrap_or(false)
        {
            return Ok(staged);
        }
        let output = compile()?;
        let _ = self.publish(executable, &output, key, total_cgus, artifacts);
        Ok(output)
    }

    fn cgu_dir(&self) -> PathBuf {
        self.directory
            .parent()
            .unwrap_or(self.directory)
            .join("cgu")
    }

    pub(crate) fn thinlto_dir(&self) -> PathBuf {
        self.cgu_dir().join("thinlto")
    }

    // Context includes the sysroot manifest (ABI, flags, hot bitcode checksum,
    // sanitizer and target), optimizer mode and LLVM installation identities.
    pub(crate) fn cgu_key(&self, stem: &str, ir_hash: &str, hot: bool) -> String {
        digest(&("cgu", &self.context, stem, ir_hash, hot))
    }

    pub(crate) fn cgu_lookup(&self, key: &str, dest: &Path) -> bool {
        let path = self
            .cgu_dir()
            .join(key)
            .with_extension(dest.extension().unwrap());
        let Ok(meta) = fs::metadata(&path) else {
            return false;
        };
        if !meta.is_file() || meta.len() == 0 {
            return false;
        }
        let linked = fs::hard_link(&path, dest)
            .or_else(|_| fs::copy(&path, dest).map(|_| ()))
            .is_ok();
        if linked {
            let _ = fs::File::open(&path).and_then(|f| f.set_modified(SystemTime::now()));
        }
        linked
    }

    pub(crate) fn cgu_store(&self, key: &str, object: &Path) {
        let dir = self.cgu_dir();
        if fs::create_dir_all(&dir).is_err() {
            return;
        }
        let dest = dir.join(key).with_extension(object.extension().unwrap());
        let Ok(stage) = TempDir::new(&dir) else {
            return;
        };
        let tmp = stage.path().join("artifact");
        if fs::copy(object, &tmp).is_ok() {
            let _ = fs::rename(tmp, dest);
        }
    }

    // Prune once per batch, not once per generated module. LLVM touches
    // access times on hits; Vero touches modification times on CGU lookup.
    pub(crate) fn prune_cgus(&self, backend: bool) {
        let dir = if backend {
            self.thinlto_dir()
        } else {
            self.cgu_dir()
        };
        let Ok(entries) = fs::read_dir(dir) else {
            return;
        };
        let mut candidates = Vec::new();
        for entry in entries.flatten() {
            let path = entry.path();
            let eligible = if backend {
                entry
                    .file_name()
                    .to_string_lossy()
                    .starts_with("llvmcache-")
            } else {
                matches!(path.extension().and_then(|e| e.to_str()), Some("o" | "bc"))
            };
            if eligible
                && let Ok(last_use) = entry
                    .metadata()
                    .and_then(|m| if backend { m.accessed() } else { m.modified() })
            {
                candidates.push((last_use, path));
            }
        }
        if candidates.len() > CGU_OBJECT_LIMIT {
            candidates.sort_unstable_by(|a, b| b.cmp(a));
            for (_, path) in candidates.into_iter().skip(CGU_OBJECT_LIMIT) {
                let _ = fs::remove_file(path);
            }
        }
    }

    fn entries(&self) -> impl Iterator<Item = fs::DirEntry> {
        fs::read_dir(self.directory)
            .into_iter()
            .flatten()
            .flatten()
            .filter(|entry| {
                let name = entry.file_name();
                let name = name.as_encoded_bytes();
                name.len() == 64
                    && name.iter().all(u8::is_ascii_hexdigit)
                    && entry.file_type().is_ok_and(|kind| kind.is_dir())
            })
    }

    // Serialize publication, recency updates and eviction per manifest. Never
    // hold the lock while compiling or running an executable.
    fn lock(&self) -> io::Result<fs::File> {
        let lock = fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .open(self.directory.join(".lock"))?;
        lock.lock()?;
        Ok(lock)
    }

    pub fn restore(&self, executable: bool, output: &Path) -> bool {
        self.lookup(executable, output, None).unwrap_or(false)
    }

    fn lookup(&self, executable: bool, output: &Path, lowered: Option<&str>) -> io::Result<bool> {
        use std::io::Read;

        let _lock = self.lock()?;
        let source = self.source_key(executable);
        // One directory per distinct lowered program. Search the bounded set
        // of records rather than maintaining a separate source-to-output index.
        let found = if let Some(key) = lowered {
            let dir = self.directory.join(key);
            read_record::<Build>(&dir, "build.json")
                .filter(|b| b.key == key)
                .map(|b| (dir, b))
        } else {
            self.entries().find_map(|entry| {
                let dir = entry.path();
                let build: Build = read_record(&dir, "build.json")?;
                (build.source == source && entry.file_name() == build.key.as_str())
                    .then_some((dir, build))
            })
        };
        let Some((directory, mut record)) = found else {
            return Ok(false);
        };
        // Lowered lookups already verified the current selection. On early
        // failure fall through to normal selection for the sysroot diagnostic.
        if lowered.is_none()
            && self
                .compiler
                .verify_artifacts(!executable, &record.artifacts)
                .is_err()
        {
            return Ok(false);
        }
        let artifact = if executable {
            "executable"
        } else {
            "library.a"
        };
        let mut file = fs::File::open(directory.join(artifact))?;
        let permissions = file.metadata()?.permissions();
        #[cfg(unix)]
        if executable {
            use std::os::unix::fs::PermissionsExt;
            if permissions.mode() & 0o777 != 0o755 {
                return Ok(false);
            }
        }
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes)?;
        if sha256_hex(&bytes) != record.output_hash {
            return Ok(false);
        }
        install(output, &bytes, Some(permissions))?;
        crate::util::timing(|t| {
            t.native_cache_hit = true;
            t.total_cgus = record.total_cgus;
            t.sysroot_components.clone_from(&record.artifacts);
        });
        if record.source != source {
            // Remember just the latest matching edit. Older edits can still
            // hit after lowering, without duplicating a binary or growing aliases.
            record.source = source;
            let _ = write_record(&directory, "build.json", &record);
        }
        let _ = fs::File::open(directory).and_then(|dir| dir.set_modified(SystemTime::now()));
        Ok(true)
    }

    fn publish(
        &self,
        executable: bool,
        output: &Path,
        key: String,
        total_cgus: usize,
        artifacts: Vec<String>,
    ) -> io::Result<()> {
        let artifact = if executable {
            "executable"
        } else {
            "library.a"
        };
        let bytes = fs::read(output)?;
        let permissions = output.metadata()?.permissions();
        #[cfg(unix)]
        let permissions = if executable {
            use std::os::unix::fs::PermissionsExt;
            fs::Permissions::from_mode(0o755)
        } else {
            permissions
        };
        fs::create_dir_all(self.directory)?;
        let stage = TempDir::new(self.directory)?;
        let staged = stage.path().join(artifact);
        fs::write(&staged, &bytes)?;
        fs::set_permissions(staged, permissions)?;
        write_record(
            stage.path(),
            "build.json",
            &Build {
                key: key.clone(),
                source: self.source_key(executable),
                output_hash: sha256_hex(&bytes),
                total_cgus,
                artifacts,
            },
        )?;
        let _lock = self.lock()?;
        let destination = self.directory.join(key);
        match fs::remove_dir_all(&destination) {
            Ok(()) => (),
            Err(error) if error.kind() == io::ErrorKind::NotFound => (),
            Err(error) => return Err(error),
        }
        fs::rename(stage.path(), &destination)?;
        let _ = fs::File::open(&destination).and_then(|dir| dir.set_modified(SystemTime::now()));
        self.prune(&destination);
        Ok(())
    }

    // Called with the cache lock held. Staging directories and other files
    // aren't eviction candidates. Keep the just-published artifact even on a tie.
    fn prune(&self, active: &Path) {
        let mut candidates = Vec::new();
        for entry in self.entries() {
            if let Ok(modified) = entry.metadata().and_then(|meta| meta.modified()) {
                let path = entry.path();
                candidates.push((path == active, modified, path));
            }
        }
        candidates.sort_unstable_by(|a, b| b.cmp(a));
        for (_, _, path) in candidates.into_iter().skip(NATIVE_ARTIFACT_LIMIT) {
            let _ = fs::remove_dir_all(path);
        }
    }
}
