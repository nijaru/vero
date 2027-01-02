use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use usage::{Args, Cli, Subcommands};
use vero::checked::inspect::{self, Format as InspectFormat, Selection};
use vero::db::{CompilerHost, SelectionMode};
use vero::diag::{DiagClass, Diagnostic, Result, SourceMap, Span};
use vero::pkg::{self, Mode, Target};
use vero::util::TempDir;
use vero::{backend, cache, hir, lsp, syntax};

/// Vero compiler and toolchain.
#[derive(Cli)]
#[usage(bin = "vero", version, unknown_flags = "error")]
struct Vero {
    #[usage(subcommand)]
    command: Commands,
}

#[derive(Subcommands)]
enum Commands {
    /// Create a package without overwriting existing files.
    Init(Init),
    /// Check a module or the entire package.
    Check(Check),
    /// Build an executable or native library.
    Build(Build),
    /// Build and run an executable.
    Run(Run),
    /// Run the selected package tests.
    Test(Test),
    /// Format source files.
    Fmt(Format),
    /// Inspect a checked interface or operation.
    Inspect(Inspect),
    /// Serve the Language Server Protocol over stdin and stdout.
    Lsp,
}

#[derive(Args)]
struct Options {
    /// Override discovery with this vero.toml.
    #[usage(long, value_hint = usage::ValueHint::FilePath)]
    manifest: Option<PathBuf>,
    /// Select human-readable diagnostics or compiler JSONL on stderr.
    #[usage(long, choices("human", "json"), default = "human")]
    message_format: String,
    /// Bypass compiler and native artifact caches.
    #[usage(long)]
    no_cache: bool,
    /// Report compiler timings and cache reuse on stderr.
    #[usage(long)]
    timings: bool,
}

#[derive(Args)]
struct Compile {
    #[usage(flatten)]
    options: Options,
    /// Select a module directory or one of its source files.
    #[usage(value_name = "TARGET")]
    target: Option<PathBuf>,
}

#[derive(Args)]
struct Init {
    /// Package directory (defaults to the current directory).
    dir: Option<PathBuf>,
    /// Package name (defaults to the directory name).
    #[usage(long)]
    name: Option<String>,
    /// Create a library instead of an executable.
    #[usage(long)]
    lib: bool,
    #[usage(long, choices("human", "json"), default = "human")]
    message_format: String,
}

#[derive(Args)]
struct Check {
    #[usage(flatten)]
    compile: Compile,
    /// Include unimported modules. Use `vero test` for test files.
    #[usage(long, conflicts("target"))]
    all: bool,
}

#[derive(Args)]
struct Native {
    /// Native optimization level (0 for faster builds).
    #[usage(long, choices("0", "1", "2", "3"), default = "2")]
    opt: u8,
}

#[derive(Args)]
struct Build {
    #[usage(flatten)]
    compile: Compile,
    #[usage(flatten)]
    native: Native,
    /// Build a bare static library without the hosted runtime.
    #[usage(long, choices("aarch64-none-elf"), value_name = "TRIPLE")]
    freestanding: Option<String>,
    /// Select a C export for a freestanding library. Repeat for more exports.
    #[usage(long, value_name = "SYMBOL")]
    export: Vec<String>,
    /// Set the exact output path.
    #[usage(short = 'o', value_name = "PATH")]
    output: Option<PathBuf>,
}

#[derive(Args)]
struct Run {
    #[usage(flatten)]
    compile: Compile,
    #[usage(flatten)]
    native: Native,
    /// Forward arguments after -- to the executable.
    #[usage(double_dash = "required", value_name = "ARGS")]
    arguments: Vec<OsString>,
}

#[derive(Args)]
struct Test {
    #[usage(flatten)]
    compile: Compile,
    #[usage(flatten)]
    native: Native,
    /// List selected test IDs without compiling or running tests.
    #[usage(long)]
    list: bool,
    /// Select tests whose ID or name contains this case-sensitive substring.
    #[usage(long)]
    filter: Option<String>,
}

#[derive(Args)]
struct Format {
    #[usage(flatten)]
    options: Options,
    /// Check for formatting drift without writing files.
    #[usage(long)]
    check: bool,
    /// Format source files or directory subtrees.
    #[usage(value_name = "PATH")]
    paths: Vec<PathBuf>,
}

#[derive(Args)]
struct Inspect {
    #[usage(flatten)]
    compile: Compile,
    /// Inspect one named declaration.
    #[usage(long, value_name = "NAME", conflicts("--at"))]
    decl: Option<String>,
    /// Inspect an operation at a one-based line and Unicode-scalar column.
    #[usage(long, value_name = "LINE:COL", conflicts("--api"))]
    at: Option<String>,
    /// Emit structured JSON.
    #[usage(long, conflicts("--api"))]
    json: bool,
    /// Emit the versioned public interface as indented JSON.
    #[usage(long)]
    api: bool,
    /// Render only the public interface as readable text.
    #[usage(long, conflicts("--api", "--json", "--at"))]
    public: bool,
    /// Show verified Generic MIR, or reachable host instances with --opt.
    #[usage(long, conflicts("--api", "--public", "--at"))]
    mir: bool,
    /// Show the native artifact's LLVM input, one module per codegen unit.
    #[usage(long, conflicts("--mir", "--api", "--public", "--at"))]
    llvm: bool,
    /// Show concrete host struct and enum layouts.
    #[usage(long, conflicts("--llvm", "--mir", "--api", "--public", "--at"))]
    layout: bool,
    /// Select a native optimization profile for --mir or --llvm.
    #[usage(long, value_name = "LEVEL", choices("0", "1", "2", "3"))]
    opt: Option<u8>,
}

impl Commands {
    fn message_format(&self) -> &str {
        match self {
            Self::Init(init) => &init.message_format,
            Self::Check(check) => &check.compile.options.message_format,
            Self::Build(build) => &build.compile.options.message_format,
            Self::Run(run) => &run.compile.options.message_format,
            Self::Test(test) => &test.compile.options.message_format,
            Self::Fmt(format) => &format.options.message_format,
            Self::Inspect(inspect) => &inspect.compile.options.message_format,
            Self::Lsp => unreachable!("language server owns its stdio protocol"),
        }
    }

    fn execute(&self, sources: &mut SourceMap) -> Result<u8> {
        let cwd = std::env::current_dir().map_err(|error| {
            Diagnostic::new(
                "V0601",
                DiagClass::ToolchainTargetFailure,
                format!("cannot read working directory: {error}"),
            )
        })?;
        let position;
        let mut inspection = None;
        let (compile, mode) = match self {
            Self::Init(init) => return init.execute(&cwd),
            Self::Check(check) => (&check.compile, SelectionMode::Compile),
            Self::Build(build) => (&build.compile, SelectionMode::Compile),
            Self::Run(run) => (&run.compile, SelectionMode::Compile),
            Self::Test(test) => (&test.compile, SelectionMode::Test),
            Self::Fmt(format) => {
                vero::util::start_timings(format.options.timings, self.message_format() == "json");
                return vero::util::time_phase("fmt", || format.execute(&cwd, sources));
            }
            Self::Inspect(inspect) => {
                position = if let Some(at) = &inspect.at {
                    let Some((file, line, col)) = inspect.position(at) else {
                        eprintln!(
                            "vero inspect: --at requires a file target and one-based LINE:COL"
                        );
                        return Ok(2);
                    };
                    Some((
                        file.canonicalize().map_err(|e| input_error(file, e))?,
                        line,
                        col,
                    ))
                } else {
                    None
                };
                inspection = Some(inspect.query(position.as_ref()));
                (&inspect.compile, SelectionMode::Compile)
            }
            Self::Lsp => unreachable!("language server owns its stdio protocol"),
        };
        vero::util::start_timings(compile.options.timings, self.message_format() == "json");
        let restricted = match self {
            Self::Build(build) if build.freestanding.is_some() => Some(build),
            Self::Build(build) if !build.export.is_empty() => {
                return Err(Diagnostic::invalid(
                    "V0602",
                    "--export requires --freestanding",
                ));
            }
            _ => None,
        };
        let target = if restricted.is_some() {
            Target::AARCH64_NONE
        } else {
            Target::host()
        };
        if compile.options.no_cache {
            cache::disable_for_process();
        }
        let host = CompilerHost::default();
        let db = host.database(mode);
        let input = db.load_disk_for_target(
            &cwd,
            compile.target.as_deref(),
            compile.options.manifest.as_deref(),
            matches!(self, Self::Check(check) if check.all),
            sources,
            target,
        )?;
        let graph = input.graph();
        let package = graph.root_package();
        let selected = &graph.selected;
        let disk = input.query();
        let cache = &disk.cache;
        if matches!(self, Self::Check(_)) && disk.cached_check() {
            return Ok(0);
        }
        if let Some((selection, format)) = inspection
            && let Some(output) = disk.cached_inspection(selection, format)
        {
            println!("{output}");
            return Ok(0);
        }
        let lookup = cache
            .as_ref()
            .filter(|_| matches!(self, Self::Build(_) | Self::Run(_)));
        let parsed = disk.prepare(sources)?;
        // Export selection is an artifact requirement, not a property of a
        // hosted native cache entry. Never restore or link one on this path.
        if let Some(build) = restricted {
            let verified = parsed.verify();
            *sources = verified.sources;
            let checked = verified.checked?;
            let output = build
                .output
                .clone()
                .unwrap_or_else(|| package.output_path(&selected[0], target, false));
            backend::build_freestanding(
                &checked,
                sources,
                &selected[0],
                &build.export,
                build.native.opt,
                &output,
            )?;
            return Ok(0);
        }
        let program = parsed.program();
        let compiler = std::cell::LazyCell::new(|| {
            let opt = match self {
                Self::Build(build) => build.native.opt,
                Self::Run(run) => run.native.opt,
                Self::Test(test) => test.native.opt,
                _ => unreachable!("only native commands use the compiler"),
            };
            backend::NativeOptions::new(opt)
        });
        let configured_entry = package
            .entry
            .as_ref()
            .is_some_and(|entry| selected.contains(entry));
        let native =
            lookup.and_then(|cache| cache.native(&compiler, false, program, parsed.sources()));
        let mut library = None;
        let build_output = |build: &Build, executable| {
            build
                .output
                .clone()
                .unwrap_or_else(|| package.output_path(&selected[0], target, executable))
        };
        match self {
            Self::Build(build) => {
                if native
                    .as_ref()
                    .is_some_and(|n| n.restore(true, &build_output(build, true)))
                {
                    return Ok(0);
                }
                if !configured_entry {
                    library = lookup
                        .and_then(|cache| cache.native(&compiler, true, program, parsed.sources()));
                    if library
                        .as_ref()
                        .is_some_and(|n| n.restore(false, &build_output(build, false)))
                    {
                        return Ok(0);
                    }
                }
            }
            Self::Run(run) => {
                // Use the same private execution staging as a cold run. The
                // process never depends on a cache entry surviving eviction.
                if let Some(native) = &native
                    && let Ok(stage) = TempDir::new(&std::env::temp_dir())
                {
                    let executable = stage.path().join("program");
                    if native.restore(true, &executable) {
                        return backend::run_artifact(&executable, &run.arguments);
                    }
                }
            }
            _ => (),
        }
        let test_ids = if let Self::Test(test) = self {
            let ids = test.select(graph, program)?;
            if test.list {
                for id in ids {
                    if self.message_format() == "json" {
                        println!(
                            "{}",
                            serde_json::json!({"schema_version": 1, "event": "test_list", "id": id})
                        );
                    } else {
                        println!("{id}");
                    }
                }
                return Ok(0);
            }
            ids
        } else {
            BTreeSet::new()
        };
        let verified = parsed.verify();
        *sources = verified.sources;
        let checked = verified.checked?;
        let program = verified.hir.expect("strict disk selection");
        if configured_entry
            && checked.entry.is_none()
            && (matches!(self, Self::Build(_) | Self::Run(_))
                || matches!(inspection, Some((_, InspectFormat::Llvm { .. }))))
        {
            return Err(Diagnostic::invalid("V0602", format!("configured package.entry {} has no main function", selected[0].display()))
                .hint("Define `fn main() { ... }` in the entry module, change package.entry, or remove it for a library-only package."));
        }
        if let Some((selection, format)) = inspection {
            let output = inspect::render(&checked, &selected[0], sources, selection, format)?;
            disk.store_check(
                &program,
                &checked,
                sources,
                Some((selection, format, &output)),
            );
            println!("{output}");
            return Ok(0);
        }
        disk.store_check(&program, &checked, sources, None);
        let libraries = std::iter::once(package)
            .chain(graph.packages.values().filter(|dependency| {
                dependency.id != package.id
                    && checked
                        .modules
                        .iter()
                        .any(|module| module.package_id == dependency.id)
            }))
            .flat_map(|package| package.links.iter().cloned())
            .collect::<Vec<_>>();
        // Downstream commands consume exactly the checked program used for inspection.
        match self {
            Self::Check(_) => {
                for warning in &checked.warnings {
                    emit(warning, sources, self.message_format());
                }
                Ok(0)
            }
            Self::Build(build) => {
                let executable = checked.entry.is_some();
                let output = build_output(build, executable);
                backend::build_with_artifact(
                    &checked,
                    sources,
                    &libraries,
                    &output,
                    &compiler,
                    if executable {
                        native.as_ref()
                    } else {
                        library.as_ref()
                    },
                )
                .map(|()| 0)
            }
            Self::Run(run) => backend::run_with_artifact(
                &checked,
                sources,
                &libraries,
                &run.arguments,
                &compiler,
                native.as_ref(),
            ),
            Self::Test(_) => backend::test(
                &checked,
                sources,
                &libraries,
                &test_ids,
                &compiler,
                compile.options.message_format == "json",
                cache
                    .as_ref()
                    .and_then(|cache| cache.native(&compiler, false, &program, sources)),
            ),
            Self::Init(_) | Self::Fmt(_) | Self::Inspect(_) | Self::Lsp => {
                unreachable!("handled above")
            }
        }
    }
}

impl Test {
    fn select(
        &self,
        graph: &pkg::PackageGraph,
        program: &hir::Program,
    ) -> Result<BTreeSet<String>> {
        let mut ids = BTreeSet::new();
        for path in &graph.selected {
            for name in program.modules[path].tests.keys() {
                let id = graph.root_package().test_id(path, name);
                if self
                    .filter
                    .as_ref()
                    .is_none_or(|needle| id.contains(needle) || name.contains(needle))
                {
                    ids.insert(id);
                }
            }
        }
        if ids.is_empty()
            && let Some(filter) = &self.filter
        {
            return Err(Diagnostic::invalid(
                "V0612",
                format!("no tests matched --filter {filter:?}"),
            )
            .hint(
                "Run `vero test --list` to see test IDs. Filters are case-sensitive substrings.",
            ));
        }
        Ok(ids)
    }
}

impl Init {
    fn execute(&self, cwd: &Path) -> Result<u8> {
        let dir = self
            .dir
            .as_ref()
            .map_or_else(|| cwd.to_owned(), |dir| cwd.join(dir));
        let name = self
            .name
            .as_deref()
            .or_else(|| dir.file_name()?.to_str())
            .unwrap_or_default();
        if !pkg::valid_package_name(name) {
            return Err(
                Diagnostic::invalid("V0608", format!("invalid package name {name:?}"))
                    .hint("Pass --name NAME matching [a-z][a-z0-9_-]* (at most 200 bytes)."),
            );
        }
        let mut manifest = format!("[package]\nname = \"{name}\"\n");
        let (stem, body, test) = if self.lib {
            (
                "lib",
                "pub fn add(a: int, b: int) -> int {\n    return a + b\n}\n",
                "test \"addition\" {\n    assert(add(2, 3) == 5)\n}\n",
            )
        } else {
            manifest.push_str("entry = \"src\"\n");
            (
                "main",
                "fn greeting() -> Str {\n    return \"Hello, Vero!\"\n}\n\nfn main() {\n    print(greeting())?\n}\n",
                "test \"greeting\" {\n    assert(greeting() == \"Hello, Vero!\")\n}\n",
            )
        };
        let src = dir.join("src");
        let files = [
            (dir.join("vero.toml"), manifest.as_str()),
            (src.join(format!("{stem}.vro")), body),
            (src.join(format!("{stem}_test.vro")), test),
        ];
        for (path, _) in &files {
            if path.symlink_metadata().is_ok() {
                return Err(Diagnostic::invalid(
                    "V0608",
                    format!("refusing to overwrite {}", path.display()),
                )
                .hint("Choose another directory or move the existing file first."));
            }
        }
        fs::create_dir_all(&src).map_err(|e| input_error(&src, e))?;
        for (i, (path, text)) in files.iter().enumerate() {
            let mut created = i;
            let result = fs::File::create_new(path).and_then(|mut file| {
                created += 1;
                file.write_all(text.as_bytes())
            });
            if let Err(error) = result {
                for (path, _) in &files[..created] {
                    let _ = fs::remove_file(path);
                }
                return Err(input_error(path, error));
            }
        }
        Ok(0)
    }
}

impl Inspect {
    fn position(&self, at: &str) -> Option<(&Path, usize, usize)> {
        let file = self
            .compile
            .target
            .as_deref()
            .filter(|p| p.is_file() && p.extension().and_then(|e| e.to_str()) == Some("vro"))?;
        let (line, col) = at.split_once(':')?;
        let positive = |s: &str| {
            if !s.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            s.parse::<usize>().ok().filter(|&n| n > 0)
        };
        Some((file, positive(line)?, positive(col)?))
    }

    fn query<'a>(
        &'a self,
        position: Option<&'a (PathBuf, usize, usize)>,
    ) -> (Selection<'a>, InspectFormat) {
        let format = if self.llvm {
            InspectFormat::Llvm {
                json: self.json,
                opt: self.opt,
            }
        } else if self.layout {
            InspectFormat::Layout { json: self.json }
        } else if self.mir {
            InspectFormat::Mir {
                json: self.json,
                opt: self.opt,
            }
        } else if self.api {
            InspectFormat::Api
        } else if self.json {
            InspectFormat::Json
        } else if self.public {
            InspectFormat::Public
        } else {
            InspectFormat::Human
        };
        let selection = if let Some((file, line, col)) = position {
            Selection::Position {
                file,
                line: *line,
                col: *col,
            }
        } else if let Some(name) = &self.decl {
            Selection::Declaration(name)
        } else {
            Selection::Module
        };
        (selection, format)
    }
}

impl Format {
    fn execute(&self, cwd: &Path, sources: &mut SourceMap) -> Result<u8> {
        let mut files = BTreeMap::new();
        let mut graphs = BTreeMap::new();
        let target = Target::host();
        let manifest = self.options.manifest.as_deref();
        let paths: Vec<_> = if self.paths.is_empty() {
            vec![None]
        } else {
            self.paths.iter().map(|path| Some(path.as_path())).collect()
        };
        for path in paths {
            let real = path
                .map(|path| {
                    cwd.join(path)
                        .canonicalize()
                        .map_err(|e| input_error(path, e))
                })
                .transpose()?;
            // Unlike compile target selection, an explicit formatter path
            // never inherits an unrelated manifest from the working directory.
            let file_manifest = manifest
                .map(|path| cwd.join(path))
                .or_else(|| real.as_deref().and_then(pkg::enclosing_manifest))
                .map(|path| path.canonicalize().map_err(|e| input_error(&path, e)))
                .transpose()?;
            let is_file = real.as_ref().is_some_and(|path| path.is_file());
            if let Some(real) = &real {
                if is_file {
                    if real.extension().is_none_or(|ext| ext != "vro") {
                        return Err(Diagnostic::invalid(
                            "V0604",
                            format!("{} is not a .vro file", real.display()),
                        ));
                    }
                    if file_manifest.is_none() {
                        files.insert(real.clone(), None);
                        continue;
                    }
                } else if !real.is_dir() || file_manifest.is_none() {
                    return Err(Diagnostic::invalid(
                        "V0604",
                        format!(
                            "{}: expected a .vro file or a directory with an enclosing vero.toml",
                            real.display()
                        ),
                    ));
                }
            }
            // Discovery walks the entire package tree, even for one file.
            use std::collections::btree_map::Entry;
            let graph = match graphs.entry(file_manifest) {
                Entry::Occupied(entry) => entry.into_mut(),
                Entry::Vacant(entry) => {
                    let graph = pkg::load_with_sources(
                        cwd,
                        None,
                        entry.key().as_deref(),
                        target,
                        Mode::Format,
                        sources,
                    )?;
                    entry.insert(graph)
                }
            };
            let package = graph.root_package();
            if let Some(dir) = &real {
                if is_file {
                    files.insert(dir.clone(), package.name.clone());
                    continue;
                }
                // A package directory (or another ancestor of its source root)
                // selects the whole source tree, not just a single module.
                let above_root =
                    package.root.starts_with(dir) && dir.starts_with(package.id.parent().unwrap());
                let in_root = dir.starts_with(&package.root)
                    && dir
                        .ancestors()
                        .take_while(|p| p.starts_with(&package.root))
                        .all(|p| {
                            let manifest = p.join("vero.toml");
                            !manifest.is_file()
                                || manifest.canonicalize().is_ok_and(|id| id == package.id)
                        });
                if !above_root && !in_root {
                    return Err(Diagnostic::invalid(
                        "V0604",
                        format!(
                            "{} is not a participating subtree in the selected package",
                            dir.display()
                        ),
                    ));
                }
            }
            for (module, selected) in &package.modules {
                if real.as_ref().is_none_or(|dir| module.starts_with(dir)) {
                    for file in selected {
                        files.insert(file.clone(), package.name.clone());
                    }
                }
            }
        }
        let mut changes = Vec::new();
        let mut failed = false;
        for (file, package) in files {
            let result = (|| -> Result<_> {
                let text = fs::read_to_string(&file).map_err(|e| input_error(&file, e))?;
                let id = sources.add(file, package, text)?;
                let source = sources.get(id);
                let formatted = syntax::format(&source.text, id)?;
                if formatted == source.text {
                    return Ok(None);
                }
                if self.check {
                    return Err(
                        Diagnostic::invalid("V0605", "source needs formatting").at(Span {
                            file: id,
                            start: 0,
                            end: 0,
                        }),
                    );
                }
                Ok(Some((source.path.clone(), formatted)))
            })();
            match result {
                Ok(change) => changes.extend(change),
                Err(error) if self.check => {
                    emit(&error, sources, &self.options.message_format);
                    failed = true;
                }
                Err(error) => return Err(error),
            }
        }
        for (file, formatted) in changes {
            replace_source(&file, formatted.as_bytes()).map_err(|e| input_error(&file, e))?;
        }
        Ok(u8::from(failed))
    }
}

fn replace_source(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    // Open without truncating: directory write access alone must not let fmt
    // overwrite a read-only source. Stage beside the canonical destination.
    let permissions = fs::File::options()
        .write(true)
        .open(path)?
        .metadata()?
        .permissions();
    let mut options = fs::File::options();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    for attempt in 0..128 {
        let temp = path.with_file_name(format!(".vero-fmt-{}-{attempt}.tmp", std::process::id()));
        let mut file = match options.open(&temp) {
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            result => result?,
        };
        let result = (|| {
            file.write_all(bytes)?;
            file.set_permissions(permissions)?;
            file.sync_all()?;
            drop(file);
            fs::rename(&temp, path)
        })();
        if result.is_err() {
            let _ = fs::remove_file(temp);
        }
        return result;
    }
    Err(std::io::ErrorKind::AlreadyExists.into())
}

fn input_error(path: &Path, error: std::io::Error) -> Diagnostic {
    Diagnostic::invalid("V0604", format!("{}: {error}", path.display()))
}

fn emit(error: &Diagnostic, sources: &SourceMap, message_format: &str) {
    let rendered = if message_format == "json" {
        error.render_json_line(sources)
    } else {
        error.render_human(sources)
    };
    eprintln!("{rendered}");
}

fn main() -> ExitCode {
    let cli = Vero::parse();
    if matches!(cli.command, Commands::Lsp) {
        return match lsp::serve(std::io::stdin().lock(), std::io::stdout().lock()) {
            Ok(code) => ExitCode::from(code),
            Err(error) => {
                eprintln!("vero lsp: {error}");
                ExitCode::FAILURE
            }
        };
    }
    if let Commands::Inspect(view) = &cli.command
        && view.opt.is_some()
        && !view.mir
        && !view.llvm
    {
        eprintln!("vero inspect: --opt requires --mir or --llvm");
        return ExitCode::from(2);
    }
    let mut sources = SourceMap::default();
    let result = cli.command.execute(&mut sources);
    vero::util::report_timings();
    match result {
        Ok(code) => ExitCode::from(code),
        Err(error) => {
            emit(&error, &sources, cli.command.message_format());
            ExitCode::FAILURE
        }
    }
}
