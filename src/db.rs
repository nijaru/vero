//! Selection-granularity semantic queries. A snapshot borrows the live index:
//! mutation (and therefore revision advancement) cannot race a reader.
use crate::cache::Cache;
use crate::checked::{BuiltinContext, CheckSession, CheckedProgram, inspect};
use crate::diag::{Diagnostic, FileId, Result, SourceMap};
use crate::hir::{self, Overlay};
use crate::pkg::{self, Mode, PackageGraph, Target};
use crate::syntax;
use crate::util::time_phase;
use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

pub mod scope;

#[derive(Clone, Copy, Debug, Default, Eq, Ord, PartialEq, PartialOrd)]
pub struct Revision(u64);

#[derive(Default)]
pub struct InputSnapshot {
    pub revision: Revision,
    overlays: Overlay,
    versions: BTreeMap<PathBuf, Option<i64>>,
}

impl InputSnapshot {
    pub fn overlays(&self) -> &Overlay {
        &self.overlays
    }
    pub fn version(&self, path: &Path) -> Option<i64> {
        self.versions.get(path).copied().flatten()
    }
}

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum SelectionKey {
    Module { package: PathBuf, module: PathBuf },
    All { package: PathBuf },
    InvalidTarget(PathBuf),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SelectionMode {
    Compile,
    Test,
}

impl From<SelectionMode> for Mode {
    fn from(mode: SelectionMode) -> Self {
        match mode {
            SelectionMode::Compile => Mode::Compile,
            SelectionMode::Test => Mode::Test,
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct CacheStats {
    pub hits: u64,
    pub misses: u64,
}

#[derive(Default)]
pub struct TrackedInputs {
    modules: BTreeSet<PathBuf>,
    membership_prefixes: BTreeSet<PathBuf>,
    build_files: BTreeSet<PathBuf>,
    pub manifests: BTreeSet<PathBuf>,
    all_root: Option<PathBuf>,
}

impl TrackedInputs {
    pub fn affected(&self, key: &SelectionKey, path: &Path) -> bool {
        let Some(parent) = path.parent() else {
            return false;
        };
        if self
            .build_files
            .iter()
            .any(|tracked| path.starts_with(tracked))
        {
            return true;
        }
        let manifest = path.ends_with("vero.toml");
        if let SelectionKey::InvalidTarget(target) = key {
            // Graph loading failed before it could report dependency manifests.
            return manifest || target == path || target.parent() == Some(parent);
        }
        if manifest {
            self.manifests.contains(path)
                || self
                    .modules
                    .iter()
                    .any(|module| module.starts_with(parent) || parent.starts_with(module))
                || self
                    .membership_prefixes
                    .iter()
                    .any(|prefix| parent.starts_with(prefix))
                || self
                    .all_root
                    .as_ref()
                    .is_some_and(|root| path.starts_with(root))
        } else {
            self.modules.contains(parent)
                || self.modules.contains(path)
                || self
                    .membership_prefixes
                    .iter()
                    .any(|prefix| parent.starts_with(prefix))
                || self
                    .all_root
                    .as_ref()
                    .is_some_and(|root| path.starts_with(root))
        }
    }
}

pub struct VerifiedSelection {
    pub revision: Revision,
    pub sources: SourceMap,
    /// Strict clients keep HIR for artifact keys and rename site validation.
    pub hir: Option<hir::Program>,
    pub checked: Result<CheckedProgram>,
    pub recovery: BTreeMap<FileId, syntax::recovery::Recovery>,
    pub syntax_errors: Vec<Diagnostic>,
    pub scope: scope::Scope,
    pub record_names: BTreeSet<(FileId, u32)>,
    pub inputs: TrackedInputs,
    pub stats: CacheStats,
    // A recovered sibling can answer navigation, never a verification query.
    recovered: Option<Box<CheckedProgram>>,
    #[cfg(candidate_facts)]
    pub(crate) declarations: BTreeMap<FileId, Vec<[u32; 2]>>,
}

impl VerifiedSelection {
    pub(crate) fn navigation(&self) -> Option<&CheckedProgram> {
        self.checked.as_ref().ok().or(self.recovered.as_deref())
    }

    pub fn diagnostics(&self) -> impl Iterator<Item = &Diagnostic> {
        self.syntax_errors
            .iter()
            .chain(
                self.checked
                    .as_ref()
                    .err()
                    .filter(|_| self.syntax_errors.is_empty()),
            )
            .chain(self.checked.iter().flat_map(|program| &program.warnings))
    }
}

type Index = BTreeMap<SelectionKey, VerifiedSelection>;

#[derive(Clone, Copy)]
pub struct AnalysisSnapshot<'a> {
    pub source: &'a InputSnapshot,
    selections: &'a Index,
    targets: &'a BTreeMap<PathBuf, SelectionKey>,
}

impl<'a> AnalysisSnapshot<'a> {
    pub fn get(self, path: &Path) -> Option<&'a VerifiedSelection> {
        self.selections.get(self.key(path)?)
    }
    pub fn key(self, path: &Path) -> Option<&'a SelectionKey> {
        self.targets.get(path)
    }
    pub fn paths(self) -> impl Iterator<Item = &'a PathBuf> {
        self.targets.keys()
    }
    pub fn selections(self) -> impl Iterator<Item = &'a VerifiedSelection> {
        self.selections.values()
    }
}

#[derive(Default)]
pub struct CompilerHost {
    builtins: BuiltinContext,
}

impl CompilerHost {
    /// Mode is fixed for the lifetime of an index. Test proofs never satisfy compile queries.
    pub fn database(&self, mode: SelectionMode) -> CompilerDb<'_> {
        CompilerDb {
            mode,
            checks: self.builtins.session(),
            inputs: InputSnapshot::default(),
            selections: Index::new(),
            targets: BTreeMap::new(),
            stats: Cell::default(),
        }
    }
}

pub struct CompilerDb<'a> {
    mode: SelectionMode,
    checks: CheckSession<'a>,
    inputs: InputSnapshot,
    selections: Index,
    targets: BTreeMap<PathBuf, SelectionKey>,
    stats: Cell<CacheStats>,
}

impl<'host> CompilerDb<'host> {
    pub fn snapshot(&self) -> AnalysisSnapshot<'_> {
        AnalysisSnapshot {
            source: &self.inputs,
            selections: &self.selections,
            targets: &self.targets,
        }
    }
    pub fn overlays(&self) -> &Overlay {
        self.inputs.overlays()
    }
    pub fn stats(&self) -> CacheStats {
        self.stats.get()
    }
    fn record(&self, hit: bool) {
        let mut stats = self.stats();
        if hit {
            stats.hits += 1;
        } else {
            stats.misses += 1;
        }
        self.stats.set(stats);
        crate::util::timing(|t| {
            if hit {
                t.db_hits += 1;
            } else {
                t.db_misses += 1;
            }
        });
    }

    /// Return displaced results to the caller, e.g. for completion-only fallback.
    pub fn set_overlay(&mut self, path: PathBuf, text: String, version: Option<i64>) -> Index {
        self.inputs.overlays.insert(path.clone(), text);
        self.inputs.versions.insert(path.clone(), version);
        self.notify_fs_change(&[path])
    }
    pub fn remove_overlay(&mut self, path: &Path) -> Index {
        self.inputs.overlays.remove(path);
        self.inputs.versions.remove(path);
        self.notify_fs_change(&[path.to_owned()])
    }
    pub fn notify_fs_change(&mut self, paths: &[PathBuf]) -> Index {
        let revision = Revision(
            self.inputs
                .revision
                .0
                .checked_add(1)
                .expect("revision overflow"),
        );
        self.inputs.revision = revision;
        let stale: Index = self
            .selections
            .extract_if(.., |key, result| {
                paths.iter().any(|path| result.inputs.affected(key, path))
            })
            .collect();
        self.targets.retain(|_, key| !stale.contains_key(key));
        for result in self.selections.values_mut() {
            result.revision = revision;
        }
        stale
    }

    pub(crate) fn load(
        &self,
        path: &Path,
        overlays: &Overlay,
        sources: &mut SourceMap,
        build_files: Option<&mut BTreeSet<PathBuf>>,
    ) -> Result<PackageGraph> {
        pkg::load_graph(
            path.parent().unwrap_or(path),
            Some(path),
            None,
            Target::host(),
            self.mode.into(),
            overlays,
            pkg::GraphReport {
                sources: Some(sources),
                build_files,
            },
        )
    }

    pub fn verified_selection(&mut self, path: &Path) -> &VerifiedSelection {
        if !self.targets.contains_key(path) {
            let mut sources = SourceMap::default();
            let mut build_files = BTreeSet::new();
            let graph = self.load(path, self.overlays(), &mut sources, Some(&mut build_files));
            let key = match &graph {
                Ok(graph) => {
                    let module = &graph.selected[0];
                    let key = SelectionKey::Module {
                        package: graph.root.clone(),
                        module: module.clone(),
                    };
                    for sibling in &graph.root_package().modules[module] {
                        if self.inputs.overlays.contains_key(sibling) {
                            self.targets.insert(sibling.clone(), key.clone());
                        }
                    }
                    key
                }
                Err(_) => SelectionKey::InvalidTarget(path.to_owned()),
            };
            self.targets.insert(path.to_owned(), key.clone());
            if !self.selections.contains_key(&key) {
                self.record(false);
                let mut result = ParsedSelection::parse(
                    self,
                    graph.as_ref().map_err(Clone::clone),
                    self.overlays(),
                    sources,
                    true,
                )
                .verify();
                result.inputs.build_files = build_files;
                return self.selections.entry(key).or_insert(result);
            }
        }
        self.record(true);
        &self.selections[&self.targets[path]]
    }

    /// Strict, disposable package or module check. Never populates the live index.
    pub fn check_speculative(&self, path: &Path, overlays: &Overlay) -> VerifiedSelection {
        self.speculative(path, overlays, false)
    }

    pub(crate) fn check_graph(
        &self,
        graph: &PackageGraph,
        overlays: &Overlay,
    ) -> VerifiedSelection {
        ParsedSelection::parse(self, Ok(graph), overlays, SourceMap::default(), false).verify()
    }

    pub(crate) fn repair(&self, path: &Path, overlays: &Overlay) -> VerifiedSelection {
        self.speculative(path, overlays, true)
    }

    fn speculative(&self, path: &Path, overlays: &Overlay, editor: bool) -> VerifiedSelection {
        let mut sources = SourceMap::default();
        let graph = self.load(path, overlays, &mut sources, None);
        ParsedSelection::parse(
            self,
            graph.as_ref().map_err(Clone::clone),
            overlays,
            sources,
            editor,
        )
        .verify()
    }

    pub fn load_disk(
        &self,
        cwd: &Path,
        target: Option<&Path>,
        manifest: Option<&Path>,
        all: bool,
        sources: &mut SourceMap,
    ) -> Result<DiskInput<'_, 'host>> {
        self.load_disk_for_target(cwd, target, manifest, all, sources, Target::host())
    }

    pub fn load_disk_for_target(
        &self,
        cwd: &Path,
        target_path: Option<&Path>,
        manifest: Option<&Path>,
        all: bool,
        sources: &mut SourceMap,
        target: Target<'static>,
    ) -> Result<DiskInput<'_, 'host>> {
        assert!(self.overlays().is_empty());
        let mut graph = time_phase("pkg::load", || {
            pkg::load_with_sources(
                cwd,
                target_path,
                manifest,
                target,
                self.mode.into(),
                sources,
            )
        })?;
        if all {
            graph.selected = graph.root_package().modules.keys().cloned().collect();
        }
        let package = graph.root.clone();
        let key = if all || (target_path.is_none() && self.mode == SelectionMode::Test) {
            SelectionKey::All { package }
        } else {
            SelectionKey::Module {
                package,
                module: graph.selected[0].clone(),
            }
        };
        Ok(DiskInput {
            db: self,
            graph,
            key,
        })
    }
}

/// Keep the discovered graph tied to the database and mode that loaded it.
pub struct DiskInput<'a, 'host> {
    db: &'a CompilerDb<'host>,
    graph: PackageGraph,
    pub key: SelectionKey,
}

impl<'host> DiskInput<'_, 'host> {
    pub fn graph(&self) -> &PackageGraph {
        &self.graph
    }

    pub fn query(&self) -> DiskSelection<'_, 'host> {
        DiskSelection {
            db: self.db,
            graph: &self.graph,
            key: &self.key,
            cache: time_phase("cache::open", || {
                Cache::open(&self.graph, self.graph.target)
            }),
        }
    }
}

/// Disk queries may stop at a validated verdict, rendered inspection, or
/// resolved HIR (native artifact lookup). Only a full check supplies bodies.
pub struct DiskSelection<'a, 'host> {
    db: &'a CompilerDb<'host>,
    graph: &'a PackageGraph,
    key: &'a SelectionKey,
    pub cache: Option<Cache<'a>>,
}

impl<'a, 'host> DiskSelection<'a, 'host> {
    pub fn cached_check(&self) -> bool {
        let Some(cache) = self
            .cache
            .as_ref()
            .filter(|_| self.db.mode == SelectionMode::Compile)
        else {
            return false;
        };
        let hit = time_phase("cache::checked", || cache.checked(&self.db.checks));
        self.db.record(hit);
        crate::util::timing(|t| t.check_cache_hit = hit);
        hit
    }
    pub fn cached_inspection(
        &self,
        selection: inspect::Selection<'_>,
        format: inspect::Format,
    ) -> Option<String> {
        if self.db.mode != SelectionMode::Compile || matches!(format, inspect::Format::Llvm { .. })
        {
            return None;
        }
        let output = self.cache.as_ref()?.inspect(selection, format);
        self.db.record(output.is_some());
        crate::util::timing(|t| t.check_cache_hit = output.is_some());
        output
    }
    pub fn store_check(
        &self,
        hir: &hir::Program,
        checked: &CheckedProgram,
        sources: &SourceMap,
        inspection: Option<(inspect::Selection<'_>, inspect::Format, &str)>,
    ) {
        if self.db.mode == SelectionMode::Compile
            && let Some(cache) = &self.cache
        {
            time_phase("cache::store_check", || {
                cache.store_check(hir, checked, sources, inspection)
            });
        }
    }

    pub fn prepare(&self, sources: &mut SourceMap) -> Result<ParsedSelection<'a, 'host>> {
        let overlays = self
            .cache
            .as_ref()
            .map_or(self.db.overlays(), Cache::overlay);
        let mut parsed = ParsedSelection::parse(
            self.db,
            Ok(self.graph),
            overlays,
            std::mem::take(sources),
            false,
        );
        if let Err(error) = parsed.hir {
            *sources = parsed.sources;
            return Err(error);
        }
        if matches!(self.key, SelectionKey::All { .. }) {
            parsed.inputs.all_root = Some(self.graph.root_package().root.clone());
        }
        Ok(parsed)
    }
}

pub struct ParsedSelection<'a, 'host> {
    db: &'a CompilerDb<'host>,
    sources: SourceMap,
    graph: Result<&'a PackageGraph>,
    hir: Result<hir::Program>,
    inputs: TrackedInputs,
    errors: Vec<Diagnostic>,
    editor: bool,
}

impl<'a, 'host> ParsedSelection<'a, 'host> {
    fn parse(
        db: &'a CompilerDb<'host>,
        graph: Result<&'a PackageGraph>,
        overlays: &Overlay,
        mut sources: SourceMap,
        editor: bool,
    ) -> Self {
        let mut inputs = TrackedInputs::default();
        let mut errors = Vec::new();
        let hir = graph.clone().and_then(|graph| {
            inputs.manifests.extend(
                graph
                    .packages
                    .keys()
                    .filter(|p| p.ends_with("vero.toml"))
                    .cloned(),
            );
            time_phase("hir::build", || {
                hir::build_tracking(
                    graph,
                    &graph.selected,
                    &mut sources,
                    overlays,
                    &mut |path| {
                        if path.is_absolute() {
                            inputs.modules.insert(path.to_owned());
                        }
                    },
                    editor.then_some(&mut errors),
                )
            })
        });
        if let Ok(graph) = &graph {
            // Absent and empty modules can appear or disappear solely through descendants.
            inputs.membership_prefixes.extend(
                inputs
                    .modules
                    .iter()
                    .filter(|path| {
                        !graph
                            .packages
                            .values()
                            .any(|p| p.modules.get(*path).is_some_and(|files| !files.is_empty()))
                    })
                    .cloned(),
            );
        }
        Self {
            db,
            sources,
            graph,
            hir,
            inputs,
            errors,
            editor,
        }
    }

    pub fn program(&self) -> &hir::Program {
        self.hir.as_ref().expect("prepared selection")
    }

    pub fn sources(&self) -> &SourceMap {
        &self.sources
    }

    pub fn verify(self) -> VerifiedSelection {
        let db = self.db;
        let mut recovery = BTreeMap::new();
        let mut scope = scope::Scope::default();
        let mut record_names = BTreeSet::new();
        #[cfg(candidate_facts)]
        let mut declarations = BTreeMap::new();
        let mut strict = None;
        let mut checked = self.hir.and_then(|hir| {
            let graph = self.graph?;
            let checked = time_phase("check_package", || db.checks.check(&hir, graph));
            if self.editor {
                scope = scope::Scope::new(&hir, &graph.selected);
                record_names = hir.record_names;
                for (id, file) in hir.files {
                    #[cfg(candidate_facts)]
                    declarations.insert(
                        id,
                        file.declarations
                            .iter()
                            .map(|d| [d.span.start, d.span.end])
                            .collect(),
                    );
                    recovery.insert(id, file.recovery);
                }
            } else {
                strict = Some(hir);
            }
            checked
        });
        let recovered = self
            .errors
            .first()
            .and_then(|error| std::mem::replace(&mut checked, Err(error.clone())).ok())
            .map(Box::new);
        VerifiedSelection {
            revision: db.inputs.revision,
            sources: self.sources,
            hir: strict,
            checked,
            recovery,
            syntax_errors: self.errors,
            inputs: self.inputs,
            scope,
            record_names,
            recovered,
            stats: db.stats(),
            #[cfg(candidate_facts)]
            declarations,
        }
    }
}
