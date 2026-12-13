//! Successful checks and native outputs. Neither cache supplies semantics to
//! lowering: on a native miss the complete current CheckedProgram is required.
use crate::checked::{CheckedProgram, inspect};
use crate::diag::SourceMap;
use crate::hir::{self, Overlay};
use crate::pkg::{PackageGraph, Target, standard_library};
use crate::util::{TempDir, sha256_hex};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::SystemTime;

// Bump when checked facts, cache keys, or native output semantics change.
const COMPILER_SCHEMA_VERSION: u32 = 1;
const NATIVE_ARTIFACT_LIMIT: usize = 8;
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
    key: String,
    root_source_hash: String,
    root_public_summary: PublicSummary,
    dependency_sources: Hashes,
    dependency_modules: Vec<PathBuf>,
    guard: Option<String>,
    routes: Routes,
}

#[derive(Serialize, Deserialize)]
struct Dependencies {
    sources: Hashes,
    selection: Vec<PathBuf>,
    public_summaries: BTreeMap<PathBuf, PublicSummary>,
    guard: Option<String>,
}

#[derive(Serialize, Deserialize)]
struct PublicSummary {
    hash: String,
    modules: Hashes,
}

#[derive(Serialize, Deserialize)]
struct Build {
    key: String,
    output_hash: String,
    routes: Routes,
}

/// CLI opt-out, including the runtime cache, without modifying the child environment.
pub fn disable_for_process() {
    DISABLED.store(true, Ordering::Relaxed);
}

pub fn enabled() -> bool {
    !DISABLED.load(Ordering::Relaxed)
        && std::env::var_os("VERO_NO_CACHE").as_deref() != Some(std::ffi::OsStr::new("1"))
}

fn digest(value: &impl Serialize) -> String {
    sha256_hex(&serde_json::to_vec(value).expect("cache input is serializable"))
}

pub struct Cache<'a> {
    graph: &'a PackageGraph,
    target: Target<'a>,
    directory: PathBuf,
    artifacts: PathBuf,
    overlay: Overlay,
    files: Hashes,
    sources: Hashes,
}

impl<'a> Cache<'a> {
    pub fn open(graph: &'a PackageGraph, target: Target<'a>) -> Option<Self> {
        if !enabled() {
            return None;
        }
        let version = graph.root.parent()?.join(".vero-cache/v1");
        let mut cache = Self {
            graph,
            target,
            artifacts: version.join("artifacts"),
            directory: version,
            overlay: Overlay::new(),
            files: Hashes::new(),
            sources: Hashes::new(),
        };
        cache.directory = cache.directory.join(cache.selection_key());
        // Hash and parse one source snapshot. An unreadable unselected source
        // disables reuse, but must not make the normal compiler reject it.
        for file in graph
            .packages
            .values()
            .flat_map(|p| p.modules.values().flatten())
        {
            let text = fs::read_to_string(file).ok()?;
            cache
                .files
                .insert(file.clone(), sha256_hex(text.as_bytes()));
            cache.overlay.insert(file.clone(), text);
        }
        cache.sources = cache.package_hashes(&Hashes::new());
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
            self.target.triple,
            input,
        ))
    }

    fn selection_key(&self) -> String {
        self.key(&("selection", &self.graph.root, &self.graph.selected))
    }

    fn package_hashes(&self, replacements: &Hashes) -> Hashes {
        self.graph
            .packages
            .iter()
            .map(|(id, package)| {
                let modules: Vec<_> = package
                    .modules
                    .iter()
                    .map(|(path, files)| {
                        let files: Vec<_> = files
                            .iter()
                            .map(|file| (file, replacements.get(file).unwrap_or(&self.files[file])))
                            .collect();
                        (path, files)
                    })
                    .collect();
                (
                    id.clone(),
                    digest(&(&package.manifest_hash, &package.dependencies, modules)),
                )
            })
            .collect()
    }

    fn dependency_hashes(&self, mut hashes: Hashes) -> Hashes {
        hashes.remove(&self.graph.root);
        hashes
    }

    fn summaries(
        &self,
        program: &CheckedProgram,
        sources: &SourceMap,
    ) -> BTreeMap<PathBuf, PublicSummary> {
        let mut packages: BTreeMap<_, Hashes> = self
            .graph
            .packages
            .keys()
            .map(|id| (id.clone(), Hashes::new()))
            .collect();
        for module in &program.modules {
            if module.package_id == standard_library().id {
                continue;
            }
            let api = inspect::render(
                program,
                &module.path,
                sources,
                inspect::Selection::Module,
                inspect::Format::Api,
            )
            .expect("rendering a checked module's interface requires no further checking");
            packages
                .get_mut(&module.package_id)
                .unwrap()
                .insert(module.path.clone(), sha256_hex(api.as_bytes()));
        }
        packages
            .into_iter()
            .map(|(id, modules)| {
                (
                    id,
                    PublicSummary {
                        hash: digest(&modules),
                        modules,
                    },
                )
            })
            .collect()
    }

    /// Exported facts do not yet describe every whole-program proof (e.g.
    /// GPU reachability and exact wrapping reducers). Until they do, only
    /// reuse across ordinary run-time body edits with unchanged headers,
    /// layouts, imports, const code, and source membership. Body ranges come
    /// from the checked program, not a scan for language constructs.
    fn guard(&self, program: &CheckedProgram, sources: &SourceMap) -> Option<String> {
        if program.body_sensitive_checks {
            return None;
        }
        let mut ranges = BTreeMap::<_, Vec<_>>::new();
        for span in &program.source_index.runtime_bodies {
            ranges
                .entry(span.file)
                .or_default()
                .push((span.start as usize, span.end as usize));
        }
        let mut replacements = Hashes::new();
        for (file, mut ranges) in ranges {
            let source = sources.get(file);
            // Bundled bodies are immutable for this compiler fingerprint.
            if source.bundled {
                continue;
            }
            let path = &source.path;
            let text = self.overlay.get(path)?;
            ranges.sort_unstable_by_key(|&(start, end)| (start, std::cmp::Reverse(end)));
            let mut chunks = Vec::new();
            let mut last = 0;
            for (start, end) in ranges {
                if end <= last {
                    continue;
                } // nested closure
                chunks.push(text.get(last..start)?);
                last = end;
            }
            chunks.push(text.get(last..)?);
            replacements.insert(path.clone(), digest(&chunks));
        }
        Some(digest(
            &self.dependency_hashes(self.package_hashes(&replacements)),
        ))
    }

    fn check_key(&self, dependencies: &Dependencies) -> String {
        let interfaces: BTreeMap<_, _> = dependencies
            .public_summaries
            .iter()
            .map(|(id, summary)| (id, &summary.hash))
            .collect();
        self.key(&("check", &self.sources[&self.graph.root], interfaces))
    }

    pub fn checked(&self) -> bool {
        let Some(record): Option<Check> = self.read("check.json") else {
            return false;
        };
        if record.root_source_hash != self.sources[&self.graph.root]
            || !routes_match(&record.routes)
        {
            return false;
        }
        let dep_sources = self.dependency_hashes(self.sources.clone());
        let deps = self
            .read::<Dependencies>("dependencies.json")
            .filter(|deps| {
                deps.sources == dep_sources && deps.selection == record.dependency_modules
            });
        let deps = match deps {
            Some(deps) => deps,
            None if dep_sources != record.dependency_sources => {
                let Some(deps) = self.check_dependencies(&record.dependency_modules, dep_sources)
                else {
                    return false;
                };
                self.write("dependencies.json", &deps);
                deps
            }
            None => return false,
        };
        record.key == self.check_key(&deps)
            && (deps.sources == record.dependency_sources
                || (record.guard.is_some() && record.guard == deps.guard))
    }

    fn check_dependencies(&self, selection: &[PathBuf], hashes: Hashes) -> Option<Dependencies> {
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
        let checked = crate::checked::check_package(&hir, self.graph).ok()?;
        let mut summaries = self.summaries(&checked, &sources);
        summaries.remove(&self.graph.root);
        Some(Dependencies {
            sources: hashes,
            selection: selection.to_vec(),
            public_summaries: summaries,
            guard: self.guard(&checked, &sources),
        })
    }

    pub fn store_check(&self, hir: &hir::Program, checked: &CheckedProgram, sources: &SourceMap) {
        let mut summaries = self.summaries(checked, sources);
        let root_public_summary = summaries.remove(&self.graph.root).unwrap();
        let deps = Dependencies {
            sources: self.dependency_hashes(self.sources.clone()),
            selection: checked
                .modules
                .iter()
                .filter(|m| {
                    m.package_id != self.graph.root && m.package_id != standard_library().id
                })
                .map(|m| m.path.clone())
                .collect(),
            public_summaries: summaries,
            guard: self.guard(checked, sources),
        };
        self.write("dependencies.json", &deps);
        self.write(
            "check.json",
            &Check {
                key: self.check_key(&deps),
                root_source_hash: self.sources[&self.graph.root].clone(),
                root_public_summary,
                dependency_sources: deps.sources,
                dependency_modules: deps.selection,
                guard: deps.guard,
                routes: hir.import_routes.clone(),
            },
        );
    }

    pub fn native(&self, compiler: &crate::backend::Rustc) -> Option<Native<'_>> {
        // Hash all manifest link lists, including transitive ones. The subset
        // passed to the linker is determined by the checked import graph.
        // This does not hash the contents of the system's native libraries;
        // use --no-cache when replacing an external link input in place.
        let links: Vec<_> = self.graph.packages.values().map(|p| &p.links).collect();
        Some(Native {
            directory: &self.artifacts,
            key: self.key(&(
                "native",
                self.selection_key(),
                &self.sources,
                links,
                crate::backend::native_cache_inputs(compiler)?,
            )),
        })
    }

    pub(crate) fn test_harness(
        &self,
        program: &CheckedProgram,
        tests: &[usize],
        compiler: &crate::backend::Rustc,
    ) -> Option<Native<'_>> {
        // The harness dispatches by ordinal. Different filters selecting the
        // same ordered cases can share code; an ordinary executable never can.
        let cases: Vec<_> = tests
            .iter()
            .map(|&i| (i, &program.tests[i].id_json))
            .collect();
        let mut native = self.native(compiler)?;
        native.key = digest(&("test-harness", &native.key, cases));
        Some(native)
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
    directory: &'a Path,
    key: String,
}

impl Native<'_> {
    fn slot(&self, executable: bool) -> (&'static str, String) {
        let artifact = if executable {
            "executable"
        } else {
            "library.a"
        };
        (artifact, digest(&(&self.key, artifact)))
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
        use std::io::Read;

        let restored = (|| -> io::Result<bool> {
            let (artifact, key) = self.slot(executable);
            let directory = self.directory.join(&key);
            if !directory.is_dir() {
                return Ok(false);
            }
            let _lock = self.lock()?;
            let Some(record): Option<Build> = read_record(&directory, "build.json") else {
                return Ok(false);
            };
            if record.key != key || !routes_match(&record.routes) {
                return Ok(false);
            }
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
            let _ = fs::File::open(directory).and_then(|dir| dir.set_modified(SystemTime::now()));
            Ok(true)
        })();
        restored.unwrap_or(false)
    }

    pub fn store(&self, executable: bool, output: &Path, hir: &hir::Program) {
        let _ = self.publish(executable, output, hir);
    }

    fn publish(&self, executable: bool, output: &Path, hir: &hir::Program) -> io::Result<()> {
        let (artifact, key) = self.slot(executable);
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
                output_hash: sha256_hex(&bytes),
                routes: hir.import_routes.clone(),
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
        let Ok(entries) = fs::read_dir(self.directory) else {
            return;
        };
        let mut candidates = Vec::new();
        for entry in entries.flatten() {
            let name = entry.file_name();
            let name = name.as_encoded_bytes();
            if name.len() == 64
                && name.iter().all(u8::is_ascii_hexdigit)
                && entry.file_type().is_ok_and(|kind| kind.is_dir())
                && let Ok(modified) = entry.metadata().and_then(|meta| meta.modified())
            {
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
