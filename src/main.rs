use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use usage::{Args, Cli, Subcommands};

/// Compile the supported Vero CPU subset.
#[derive(Cli)]
#[usage(bin = "vero", version)]
struct Vero {
    #[usage(subcommand)]
    command: Commands,
}

#[derive(Subcommands)]
enum Commands {
    /// Parse, resolve, and type/access-check a source graph; main is optional.
    Check(Check),
    /// Show the checked target module interface; no native tools or main required.
    Inspect(Inspect),
    /// Format a source file, or check or rewrite a directory tree.
    Fmt(Format),
    /// Build a native executable from the checked program.
    Build(Build),
    /// Build and run natively; program arguments follow --.
    Run(Run),
    /// Run or list the project’s declared executable test modules.
    Test(Test),
}

#[derive(Args)]
struct Check {
    /// Check directory modules within this explicit local source root.
    #[usage(long, conflicts("--project"), value_hint = usage::ValueHint::DirPath)]
    source_root: Option<PathBuf>,
    /// Select a vero.toml project instead of discovering one from the source target.
    #[usage(long, conflicts("--source-root"), value_hint = usage::ValueHint::FilePath)]
    project: Option<PathBuf>,
    /// List the checked source files, including embedded standard sources.
    #[usage(long)]
    list_sources: bool,
    #[usage(value_hint = usage::ValueHint::FilePath)]
    source: Option<PathBuf>,
}

#[derive(Args)]
struct Inspect {
    /// Select directory modules within this explicit local source root.
    #[usage(long, conflicts("--project"), value_hint = usage::ValueHint::DirPath)]
    source_root: Option<PathBuf>,
    /// Select a vero.toml project instead of discovering one from the source target.
    #[usage(long, conflicts("--source-root"), value_hint = usage::ValueHint::FilePath)]
    project: Option<PathBuf>,
    /// Show one declaration in the target module, or an inherent member (Type.method).
    #[usage(long, value_name = "NAME")]
    decl: Option<String>,
    /// Show a checked expression at a one-based line and byte column in SOURCE.
    #[usage(long, value_name = "LINE:COLUMN", conflicts("--decl"))]
    at: Option<String>,
    /// Emit the inspection as JSON (not a stable API artifact).
    #[usage(long)]
    json: bool,
    /// A source file or directory module; defaults to the project's entry.
    #[usage(value_hint = usage::ValueHint::FilePath)]
    source: Option<PathBuf>,
}

#[derive(Args)]
struct Format {
    /// A source file or a directory to scan for .vro files.
    source: PathBuf,
    /// Replace changed files after successful formatting.
    #[usage(long, conflicts("--check"))]
    write: bool,
    /// List files that need formatting and exit unsuccessfully if any changed.
    #[usage(long, conflicts("--write"))]
    check: bool,
}

#[derive(Args)]
struct Build {
    /// Check directory modules within this explicit local source root.
    #[usage(long, conflicts("--project"), value_hint = usage::ValueHint::DirPath)]
    source_root: Option<PathBuf>,
    /// Select a vero.toml project instead of discovering one from the source target.
    #[usage(long, conflicts("--source-root"), value_hint = usage::ValueHint::FilePath)]
    project: Option<PathBuf>,
    #[usage(value_hint = usage::ValueHint::FilePath)]
    source: Option<PathBuf>,
    #[usage(short = 'o', long, default = "a.out", value_hint = usage::ValueHint::FilePath)]
    out: PathBuf,
}

#[derive(Args)]
struct Run {
    /// Check directory modules within this explicit local source root.
    #[usage(long, conflicts("--project"), value_hint = usage::ValueHint::DirPath)]
    source_root: Option<PathBuf>,
    /// Select a vero.toml project instead of discovering one from the source target.
    #[usage(long, conflicts("--source-root"), value_hint = usage::ValueHint::FilePath)]
    project: Option<PathBuf>,
    #[usage(value_hint = usage::ValueHint::FilePath)]
    source: Option<PathBuf>,
    #[usage(double_dash = "required")]
    arguments: Vec<OsString>,
}

#[derive(Args)]
struct Test {
    /// Select a vero.toml project instead of discovering one from the working directory.
    #[usage(long, value_hint = usage::ValueHint::FilePath)]
    project: Option<PathBuf>,
    /// List selected manifest test paths without compiling or running them.
    #[usage(long, conflicts("--keep-going"))]
    list: bool,
    /// Run remaining test modules after a failure and report totals.
    #[usage(long)]
    keep_going: bool,
    /// Select test modules whose declared path contains this case-sensitive substring.
    #[usage(long)]
    filter: Option<String>,
}

fn compile(
    source: Option<&std::path::Path>,
    root: Option<&std::path::Path>,
    project: Option<&std::path::Path>,
) -> Result<(Option<PathBuf>, vero::Compilation), String> {
    match root {
        Some(root) => Ok((
            None,
            vero::compile_project(
                root,
                source.ok_or("--source-root requires a source target")?,
            )?,
        )),
        None => vero::compile_target(source, project),
    }
}

fn format_directory(root: &Path, write: bool) -> Result<ExitCode, String> {
    let mut pending = vec![root.to_owned()];
    let mut files = Vec::new();
    while let Some(directory) = pending.pop() {
        let entries = std::fs::read_dir(&directory)
            .map_err(|error| format!("cannot read {}: {error}", directory.display()))?;
        for entry in entries {
            let entry =
                entry.map_err(|error| format!("cannot read {}: {error}", directory.display()))?;
            let path = entry.path();
            let kind = entry
                .file_type()
                .map_err(|error| format!("cannot inspect {}: {error}", path.display()))?;
            if kind.is_dir() {
                pending.push(path);
            } else if kind.is_file() && path.extension().is_some_and(|ext| ext == "vro") {
                files.push(path);
            }
        }
    }
    files.sort_unstable();
    let mut failed = false;
    for path in files {
        match vero::format_file(&path, write) {
            Ok((_, true)) if !write => {
                eprintln!("needs formatting: {}", path.display());
                failed = true;
            }
            Ok(_) => {}
            Err(error) => {
                eprintln!("{error}");
                failed = true;
            }
        }
    }
    Ok(if failed {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    })
}

fn report_warnings(compilation: &vero::Compilation) {
    for warning in compilation.warnings() {
        eprintln!("{warning}");
    }
}

fn execute(command: Commands) -> Result<ExitCode, String> {
    match command {
        Commands::Check(command) => {
            let (project, compilation) = compile(
                command.source.as_deref(),
                command.source_root.as_deref(),
                command.project.as_deref(),
            )?;
            report_warnings(&compilation);
            if command.list_sources {
                if let Some(project) = project {
                    eprintln!("project: {}", project.display());
                }
                for path in compilation.source_paths() {
                    println!("{}", path.display());
                }
            } else {
                println!("checked {} source file(s)", compilation.source_count());
            }
            Ok(ExitCode::SUCCESS)
        }
        Commands::Inspect(command) => {
            let site = command
                .at
                .as_deref()
                .map(|site| {
                    let (line, column) = site.split_once(':').ok_or("expected --at LINE:COLUMN")?;
                    let index = |part: &str| {
                        part.parse::<std::num::NonZeroUsize>()
                            .map(|value| value.get())
                            .map_err(|_| "expected positive integer line and column for --at")
                    };
                    let file = command
                        .source
                        .as_deref()
                        .filter(|path| path.is_file())
                        .ok_or("--at requires an explicit source file")?;
                    Ok::<_, &str>((file, index(line)?, index(column)?))
                })
                .transpose()?;
            let (_, compilation) = compile(
                command.source.as_deref(),
                command.source_root.as_deref(),
                command.project.as_deref(),
            )?;
            report_warnings(&compilation);
            let view = if let Some((file, line, column)) = site {
                compilation.inspect_at(file, line, column, command.json)?
            } else {
                compilation.inspect(command.decl.as_deref(), command.json)?
            };
            use std::io::Write;
            std::io::stdout()
                .lock()
                .write_all(view.as_bytes())
                .map_err(|error| format!("cannot print checked interface: {error}"))?;
            Ok(ExitCode::SUCCESS)
        }
        Commands::Fmt(command) => {
            if command.source.is_dir() {
                if !command.check && !command.write {
                    return Err("formatting a directory requires --check or --write".into());
                }
                return format_directory(&command.source, command.write);
            }
            let (formatted, changed) = vero::format_file(&command.source, command.write)?;
            if command.check && changed {
                return Err(format!("needs formatting: {}", command.source.display()));
            }
            if !command.check && !command.write {
                use std::io::Write;
                std::io::stdout()
                    .lock()
                    .write_all(formatted.as_bytes())
                    .map_err(|error| format!("cannot print formatted source: {error}"))?;
            }
            Ok(ExitCode::SUCCESS)
        }
        Commands::Build(command) => {
            let (_, compilation) = compile(
                command.source.as_deref(),
                command.source_root.as_deref(),
                command.project.as_deref(),
            )?;
            report_warnings(&compilation);
            vero::build(&compilation, &command.out)?;
            Ok(ExitCode::SUCCESS)
        }
        Commands::Test(command) => {
            if command.list {
                for path in vero::list_tests(command.project.as_deref(), command.filter.as_deref())?
                {
                    println!("{path}");
                }
                return Ok(ExitCode::SUCCESS);
            }
            let plan = vero::compile_filtered_tests(
                command.project.as_deref(),
                command.filter.as_deref(),
            )?;
            let mut runner = vero::NativeRunner::default();
            let mut passed = 0;
            let mut failed = 0;
            for (path, compilation) in plan.targets {
                let result = compilation.and_then(|compilation| {
                    report_warnings(&compilation);
                    runner.run_in(&compilation, &[], Some(&plan.working_directory))
                });
                let error = match result {
                    Ok(status) if status.success() => {
                        println!("ok {}", path.display());
                        passed += 1;
                        continue;
                    }
                    Ok(status) => format!("test {} failed: {status}", path.display()),
                    Err(error) => format!("test {}: {error}", path.display()),
                };
                if !command.keep_going {
                    return Err(error);
                }
                eprintln!("{error}");
                failed += 1;
            }
            if command.keep_going {
                println!("test modules: {passed} passed, {failed} failed");
            }
            Ok(if failed == 0 {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            })
        }
        Commands::Run(command) => {
            let (_, compilation) = compile(
                command.source.as_deref(),
                command.source_root.as_deref(),
                command.project.as_deref(),
            )?;
            report_warnings(&compilation);
            let status = vero::run(&compilation, &command.arguments)?;
            // Native signal termination has no portable integer exit status.
            let code = status
                .code()
                .and_then(|code| u8::try_from(code).ok())
                .unwrap_or(1);
            Ok(ExitCode::from(code))
        }
    }
}

fn main() -> ExitCode {
    match execute(Vero::parse().command) {
        Ok(code) => code,
        Err(message) => {
            eprintln!("{message}");
            ExitCode::FAILURE
        }
    }
}
