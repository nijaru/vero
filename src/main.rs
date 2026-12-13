use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use usage::{Args, Cli, Subcommands};
use vero::diag::{DiagClass, Diagnostic, Result, SourceMap, Span};
use vero::pkg::{self, Mode, Target};
use vero::util::TempDir;
use vero::{backend, cache, checked, hir, lsp, syntax};

/// Vero compiler and toolchain.
#[derive(Cli)]
#[usage(bin = "vero", version)]
struct Vero {
    #[usage(subcommand)]
    command: Commands,
}

#[derive(Subcommands)]
enum Commands {
    /// Check a module.
    Check(Compile),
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
struct Build {
    #[usage(flatten)]
    compile: Compile,
    /// Set the exact output path.
    #[usage(short = 'o', value_name = "PATH")]
    output: Option<PathBuf>,
}

#[derive(Args)]
struct Run {
    #[usage(flatten)]
    compile: Compile,
    /// Forward arguments after -- to the executable.
    #[usage(double_dash = "required", value_name = "ARGS")]
    arguments: Vec<OsString>,
}

#[derive(Args)]
struct Test {
    #[usage(flatten)]
    compile: Compile,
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
    #[usage(long, value_name = "LINE:COL")]
    at: Option<String>,
    /// Emit structured JSON.
    #[usage(long, conflicts("--api"))]
    json: bool,
    /// Emit a versioned public interface.
    #[usage(long)]
    api: bool,
}

impl Commands {
    fn options(&self) -> &Options {
        match self {
            Self::Check(compile) => &compile.options,
            Self::Build(build) => &build.compile.options,
            Self::Run(run) => &run.compile.options,
            Self::Test(test) => &test.compile.options,
            Self::Fmt(format) => &format.options,
            Self::Inspect(inspect) => &inspect.compile.options,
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
        let (compile, mode) = match self {
            Self::Check(compile) => (compile, Mode::Compile),
            Self::Build(build) => (&build.compile, Mode::Compile),
            Self::Run(run) => (&run.compile, Mode::Compile),
            Self::Test(test) => (&test.compile, Mode::Test),
            Self::Fmt(format) => return format.execute(&cwd, sources),
            Self::Inspect(inspect) => {
                inspect.validate(&cwd)?;
                (&inspect.compile, Mode::Compile)
            }
            Self::Lsp => unreachable!("language server owns its stdio protocol"),
        };
        let target = Target::host();
        let graph = pkg::load(
            &cwd,
            compile.target.as_deref(),
            compile.options.manifest.as_deref(),
            target,
            mode,
        )?;
        let package = graph.root_package();
        let selected = &graph.selected;
        let cache = match self {
            Self::Inspect(_) => None,
            _ => cache::Cache::open(&graph, target),
        };
        if matches!(self, Self::Check(_)) && cache.as_ref().is_some_and(cache::Cache::checked) {
            return Ok(0);
        }
        let compiler = std::cell::LazyCell::new(backend::Rustc::probe);
        let native = if matches!(self, Self::Build(_) | Self::Run(_)) {
            cache.as_ref().and_then(|cache| cache.native(&compiler))
        } else {
            None
        };
        let build_output = |build: &Build, executable| {
            build
                .output
                .clone()
                .unwrap_or_else(|| package.output_path(&selected[0], target, executable))
        };
        if let Some(native) = &native {
            match self {
                Self::Build(build) => {
                    if [true, false]
                        .into_iter()
                        .any(|kind| native.restore(kind, &build_output(build, kind)))
                    {
                        return Ok(0);
                    }
                }
                Self::Run(run) => {
                    // Use the same private execution staging as a cold run. The
                    // process never depends on a cache entry surviving eviction.
                    if let Ok(stage) = TempDir::new(&std::env::temp_dir()) {
                        let executable = stage.path().join("program");
                        if native.restore(true, &executable) {
                            return backend::run_artifact(&executable, &run.arguments);
                        }
                    }
                }
                _ => unreachable!("only build and run select a native cache"),
            }
        }
        let program = match &cache {
            Some(cache) => hir::build_with_overlay(&graph, sources, cache.overlay())?,
            None => hir::build(&graph, sources)?,
        };
        let checked = checked::check_package(&program, &graph)?;
        // A test graph includes test-only sources and is not a compile-mode check.
        if let Some(cache) = &cache
            && mode == Mode::Compile
        {
            cache.store_check(&program, &checked, sources);
        }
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
            Self::Check(_) => Ok(0),
            Self::Build(build) => {
                let executable = checked.entry.is_some();
                let output = build_output(build, executable);
                backend::build_with_artifact(
                    &checked,
                    sources,
                    &libraries,
                    &output,
                    &compiler,
                    |artifact| {
                        if let Some(native) = &native {
                            native.store(executable, artifact, &program);
                        }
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
                |artifact| {
                    if let Some(native) = &native {
                        native.store(true, artifact, &program);
                    }
                },
            ),
            Self::Test(test) => backend::test(
                &checked,
                sources,
                &libraries,
                selected,
                test.filter.as_deref(),
                compile.options.message_format == "json",
                cache.as_ref().map(|cache| (cache, &program)),
            ),
            Self::Inspect(inspect) => {
                use checked::inspect::{Format, Selection};
                let mode = if inspect.api {
                    Format::Api
                } else if inspect.json {
                    Format::Json
                } else {
                    Format::Human
                };
                let file = inspect
                    .at
                    .as_ref()
                    .map(|_| {
                        let file = inspect.compile.target.as_ref().unwrap();
                        cwd.join(file)
                            .canonicalize()
                            .map_err(|error| input_error(file, error))
                    })
                    .transpose()?;
                let selection =
                    if let Some((position, file)) = inspect.at.as_ref().zip(file.as_deref()) {
                        let (line, col) = position.split_once(':').unwrap();
                        Selection::Position {
                            file,
                            line: line.parse().unwrap(),
                            col: col.parse().unwrap(),
                        }
                    } else if let Some(name) = &inspect.decl {
                        Selection::Declaration(name)
                    } else {
                        Selection::Module
                    };
                println!(
                    "{}",
                    checked::inspect::render(&checked, &selected[0], sources, selection, mode)?
                );
                Ok(0)
            }
            Self::Fmt(_) | Self::Lsp => unreachable!("handled before checking"),
        }
    }
}

impl Inspect {
    fn validate(&self, cwd: &Path) -> Result<()> {
        if let Some(at) = &self.at {
            let valid = at.split_once(':').is_some_and(|(line, col)| {
                [line, col]
                    .into_iter()
                    .all(|n| n.parse::<usize>().is_ok_and(|n| n > 0))
            });
            if !valid
                || !self
                    .compile
                    .target
                    .as_ref()
                    .is_some_and(|path| cwd.join(path).is_file())
            {
                return Err(Diagnostic::invalid(
                    "V0603",
                    "--at requires a file target and one-based LINE:COL",
                ));
            }
        }
        Ok(())
    }
}

impl Format {
    fn execute(&self, cwd: &Path, sources: &mut SourceMap) -> Result<u8> {
        let mut files = BTreeMap::new();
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
                .or_else(|| real.as_deref().and_then(pkg::enclosing_manifest));
            if let Some(real) = &real {
                if real.is_file() {
                    if real.extension().is_none_or(|ext| ext != "vro") {
                        return Err(Diagnostic::invalid(
                            "V0604",
                            format!("{} is not a .vro file", real.display()),
                        ));
                    }
                    let name = file_manifest
                        .as_ref()
                        .map(|manifest| {
                            pkg::load(cwd, None, Some(manifest), target, Mode::Format)
                                .map(|graph| graph.root_package().name.clone())
                        })
                        .transpose()?
                        .flatten();
                    files.insert(real.clone(), name);
                    continue;
                }
                if !real.is_dir() || file_manifest.is_none() {
                    return Err(Diagnostic::invalid(
                        "V0604",
                        format!(
                            "{}: expected a .vro file or a directory with an enclosing vero.toml",
                            real.display()
                        ),
                    ));
                }
            }
            let graph = pkg::load(cwd, None, file_manifest.as_deref(), target, Mode::Format)?;
            let package = graph.root_package();
            if let Some(dir) = &real {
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
                    emit(&error, sources, &self.options);
                    failed = true;
                }
                Err(error) => return Err(error),
            }
        }
        for (file, formatted) in changes {
            fs::write(&file, formatted).map_err(|e| input_error(&file, e))?;
        }
        Ok(u8::from(failed))
    }
}

fn input_error(path: &Path, error: std::io::Error) -> Diagnostic {
    Diagnostic::invalid("V0604", format!("{}: {error}", path.display()))
}

fn emit(error: &Diagnostic, sources: &SourceMap, options: &Options) {
    let rendered = if options.message_format == "json" {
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
    if cli.command.options().no_cache {
        cache::disable_for_process();
    }
    let mut sources = SourceMap::default();
    match cli.command.execute(&mut sources) {
        Ok(code) => ExitCode::from(code),
        Err(error) => {
            emit(&error, &sources, cli.command.options());
            ExitCode::FAILURE
        }
    }
}
