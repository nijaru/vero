use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use usage::{Args, Cli, Subcommands};
use vero::diag::{DiagClass, Diagnostic, Result, SourceMap};
use vero::pkg::{self, Mode, Target};
use vero::{backend, checked, hir, syntax};

/// Clean-Slate Vero compiler and toolchain.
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
}

#[derive(Args)]
struct Options {
    /// Override discovery with this vero.toml.
    #[usage(long, value_hint = usage::ValueHint::FilePath)]
    manifest: Option<PathBuf>,
    /// Select human-readable diagnostics or compiler JSONL on stderr.
    #[usage(long, choices("human", "json"), default = "human")]
    message_format: String,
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
            Self::Fmt(format) => return format.execute(&cwd, sources).map(|()| 0),
            Self::Inspect(inspect) => {
                inspect.validate(&cwd)?;
                (&inspect.compile, Mode::Compile)
            }
        };
        let target = Target::host();
        let graph = pkg::load(
            &cwd,
            compile.target.as_deref(),
            compile.options.manifest.as_deref(),
            target,
            mode,
        )?;
        let program = hir::build(&graph, sources)?;
        let package = graph.root_package();
        let selected = &graph.selected;
        let checked = checked::check_package(&program, &graph)?;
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
                let output = build.output.clone().unwrap_or_else(|| {
                    package.output_path(&selected[0], target, checked.entry.is_some())
                });
                backend::build(&checked, sources, &libraries, &output).map(|()| 0)
            }
            Self::Run(run) => backend::run(&checked, sources, &libraries, &run.arguments),
            Self::Test(test) => backend::test(
                &checked,
                sources,
                &libraries,
                selected,
                test.filter.as_deref(),
                compile.options.message_format == "json",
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
            Self::Fmt(_) => unreachable!("formatter does not require a checked program"),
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
    fn execute(&self, cwd: &Path, sources: &mut SourceMap) -> Result<()> {
        let mut files = BTreeMap::new();
        let target = Target::host();
        let manifest = self.options.manifest.as_deref();
        let paths: Vec<_> = if self.paths.is_empty() {
            vec![None]
        } else {
            self.paths.iter().map(|path| Some(path.as_path())).collect()
        };
        for path in paths {
            if let Some(path) = path {
                let real = cwd
                    .join(path)
                    .canonicalize()
                    .map_err(|e| input_error(path, e))?;
                if real.is_file() {
                    if real.extension().is_none_or(|ext| ext != "vro") {
                        return Err(Diagnostic::invalid(
                            "V0604",
                            format!("{} is not a .vro file", real.display()),
                        ));
                    }
                    let file_manifest = manifest
                        .map(|path| cwd.join(path))
                        .or_else(|| pkg::enclosing_manifest(&real));
                    let name = file_manifest
                        .as_ref()
                        .map(|manifest| {
                            pkg::load(cwd, None, Some(manifest), target, Mode::Format)
                                .map(|graph| graph.root_package().name.clone())
                        })
                        .transpose()?
                        .flatten();
                    files.insert(real, name);
                    continue;
                }
            }
            let graph = pkg::load(cwd, path, manifest, target, Mode::Format)?;
            let package = graph.root_package();
            for module in &graph.selected {
                for file in &package.modules[module] {
                    files.insert(file.clone(), package.name.clone());
                }
            }
        }
        for (file, package) in files {
            let text = fs::read_to_string(&file).map_err(|e| input_error(&file, e))?;
            let id = sources.add(file, package, text)?;
            syntax::parse(&sources.get(id).text, id)?;
        }
        unsupported(if self.check {
            "canonical format checking is not implemented in Stage 1"
        } else {
            "canonical formatting is not implemented in Stage 1"
        })
    }
}

fn input_error(path: &Path, error: std::io::Error) -> Diagnostic {
    Diagnostic::invalid("V0604", format!("{}: {error}", path.display()))
}

fn unsupported(message: impl Into<String>) -> Result<()> {
    Err(Diagnostic::new("V0605", DiagClass::Unsupported, message))
}

fn main() -> ExitCode {
    let cli = Vero::parse();
    let mut sources = SourceMap::default();
    match cli.command.execute(&mut sources) {
        Ok(code) => ExitCode::from(code),
        Err(error) => {
            let rendered = if cli.command.options().message_format == "json" {
                error.render_json_line(&sources)
            } else {
                error.render_human(&sources)
            };
            eprintln!("{rendered}");
            ExitCode::FAILURE
        }
    }
}
