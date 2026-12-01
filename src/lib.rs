#![forbid(unsafe_code)]

mod ast;
mod backend;
mod check;
mod format;
mod ir;
mod lexer;
mod load;
mod parser;
mod source;
mod stdlib;

use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus};
use std::sync::atomic::{AtomicU64, Ordering};

pub use ir::CheckedProgram;
pub use source::{Diagnostic, Span};

/// Format one parsed source without loading imports or requiring native tools.
pub fn format_source(text: &str) -> source::Result<String> {
    format::format(text)
}

/// Format one file. With `write`, replace it only after successful parsing and
/// staging; preserve symlinks and permission bits. Return text and change state.
pub fn format_file(path: &Path, write: bool) -> Result<(String, bool), String> {
    let target = if write {
        Some(
            path.canonicalize()
                .map_err(|error| format!("cannot resolve {}: {error}", path.display()))?,
        )
    } else {
        None
    };
    let input = target.as_deref().unwrap_or(path);
    let permissions = if write {
        let metadata = fs::metadata(input)
            .map_err(|error| format!("cannot inspect {}: {error}", path.display()))?;
        if !metadata.is_file() {
            return Err(format!(
                "formatting replacement requires a regular file: {}",
                path.display()
            ));
        }
        Some(metadata.permissions())
    } else {
        None
    };
    let source = source::Source::new(
        path,
        fs::read_to_string(input)
            .map_err(|error| format!("cannot read {}: {error}", path.display()))?,
    );
    let formatted = format_source(source.text())
        .map_err(|error| source::render(std::slice::from_ref(&source), &error))?;
    let changed = source.text() != formatted;
    if write && changed {
        let target = target.expect("write resolved the target");
        let permissions = permissions.expect("write validated the file");
        let staging = Temporary::new(target.parent().expect("canonical source parent"))?;
        let staged = staging.0.join("source");
        fs::write(&staged, &formatted)
            .and_then(|()| fs::set_permissions(&staged, permissions))
            .map_err(|error| format!("cannot stage {}: {error}", path.display()))?;
        let current = fs::read_to_string(&target)
            .map_err(|error| format!("cannot reread {}: {error}", path.display()))?;
        if current != source.text() {
            return Err(format!(
                "source changed during formatting: {}",
                path.display()
            ));
        }
        fs::rename(staged, target)
            .map_err(|error| format!("cannot replace {}: {error}", path.display()))?;
    }
    Ok((formatted, changed))
}

pub struct Compilation {
    program: CheckedProgram,
    interface: check::interface::Interface,
    sources: Vec<source::Source>,
    manifests: Vec<PathBuf>,
}

impl Compilation {
    /// Inspect declarations in the checked target module, optionally as JSON.
    /// This neither prepares native output nor requires an executable entry.
    pub fn inspect(&self, declaration: Option<&str>, json: bool) -> Result<String, String> {
        self.interface.inspect(&self.program, declaration, json)
    }

    /// Inspect the innermost checked expression at one-based line and byte column.
    /// The file must be in the checked target module, not an imported dependency.
    pub fn inspect_at(
        &self,
        path: &Path,
        line: usize,
        column: usize,
        json: bool,
    ) -> Result<String, String> {
        let path = path
            .canonicalize()
            .map_err(|error| format!("cannot locate {}: {error}", path.display()))?;
        let file = self
            .sources
            .iter()
            .position(|source| source.path == path)
            .ok_or_else(|| format!("{} is not a checked source file", path.display()))?;
        self.interface
            .inspect_site(&self.program, &self.sources, file, (line, column), json)
    }

    pub fn source_count(&self) -> usize {
        self.sources.len()
    }

    /// Inputs to the checked program, including embedded standard sources.
    pub fn source_paths(&self) -> impl ExactSizeIterator<Item = &Path> + '_ {
        self.sources.iter().map(|source| source.path.as_path())
    }

    /// Render warnings lazily, retaining only shared source indexes between items.
    pub fn warnings(&self) -> impl ExactSizeIterator<Item = String> + '_ {
        self.program
            .warnings()
            .iter()
            .map(|warning| source::render(&self.sources, warning))
    }
}

/// Check an in-memory source, including embedded standard modules, without
/// requiring main. A root main is validated when present. File imports require
/// compile(), which resolves their explicit source graph.
pub fn check_source(text: &str) -> source::Result<CheckedProgram> {
    let graph = load::memory(text)?;
    check::check(&graph.inputs).map_err(|error| source::written_diagnostic(&graph.sources, error))
}

/// Check a file and its imports, including library roots without main.
pub fn compile(path: &Path) -> Result<Compilation, String> {
    compile_graph(load::file(path)?)
}

/// Check a source target in an explicitly declared local source root.
pub fn compile_project(root: &Path, target: &Path) -> Result<Compilation, String> {
    compile_graph(load::project(root, target)?)
}

/// Check a target in its enclosing project or an explicitly selected project.
/// With no project declaration, use the legacy file graph.
pub fn compile_target(
    path: Option<&Path>,
    project: Option<&Path>,
) -> Result<(Option<std::path::PathBuf>, Compilation), String> {
    match load::selected_project(path, project)? {
        Some((manifest, graph)) => Ok((Some(manifest), compile_graph(graph)?)),
        None => Ok((None, compile(path.ok_or("expected a source target")?)?)),
    }
}

pub struct TestPlan<I> {
    pub working_directory: PathBuf,
    pub targets: I,
}

pub type TestTarget<T> = (PathBuf, Result<T, String>);

/// List selected test paths as declared in the manifest, without loading their sources.
pub fn list_tests(project: Option<&Path>, filter: Option<&str>) -> Result<Vec<String>, String> {
    load::list_tests(project, filter)
}

/// Check each explicitly declared test module as an independent executable target.
pub fn compile_tests(
    project: Option<&Path>,
) -> Result<TestPlan<impl Iterator<Item = TestTarget<Compilation>>>, String> {
    compile_filtered_tests(project, None)
}

/// Like `compile_tests`, optionally selecting manifest test paths that contain
/// the given case-sensitive substring. Unselected graphs are not loaded.
pub fn compile_filtered_tests(
    project: Option<&Path>,
    filter: Option<&str>,
) -> Result<TestPlan<impl Iterator<Item = TestTarget<Compilation>>>, String> {
    let plan = load::tests(project, filter)?;
    Ok(TestPlan {
        working_directory: plan.working_directory,
        targets: plan
            .targets
            .map(|(path, graph)| (path, graph.and_then(compile_graph))),
    })
}

fn compile_graph(graph: load::Graph) -> Result<Compilation, String> {
    let (program, interface) = check::check_modules(&graph.inputs, &graph.module_owners)
        .map_err(|error| source::render(&graph.sources, &error))?;
    Ok(Compilation {
        program,
        interface,
        sources: graph.sources,
        manifests: graph.manifests,
    })
}

/// Emit only from a checked program. Compile to a staging file, then replace the
/// output: failed checking/code generation never destroys an existing binary.
pub fn build(compilation: &Compilation, output: &Path) -> Result<(), String> {
    build_with(compilation, output, &mut NativeRunner::default())
}

fn build_with(
    compilation: &Compilation,
    output: &Path,
    runner: &mut NativeRunner,
) -> Result<(), String> {
    if compilation.program.entry.is_none() {
        return Err(source::render(
            &compilation.sources,
            &Diagnostic::new(
                Span {
                    source: 0,
                    start: 0,
                    end: 0,
                },
                "N002",
                "native output requires a main function in the root module",
            ),
        ));
    }
    if let Ok(path) = output.canonicalize() {
        let input = if compilation.sources.iter().any(|source| source.path == path) {
            Some("source file")
        } else if compilation.manifests.contains(&path) {
            Some("project manifest")
        } else {
            None
        };
        if let Some(input) = input {
            return Err(format!(
                "native output would overwrite a {input}: {}",
                output.display()
            ));
        }
    }
    let parent = output
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent)
        .map_err(|error| format!("cannot create {}: {error}", parent.display()))?;
    let staging = Temporary::new(parent)?;
    let runtime = match &mut runner.runtime {
        Some(runtime) => runtime,
        slot @ None => slot.insert(backend::prepare_runtime()?),
    };
    let executable = backend::build(
        runtime,
        &compilation.program,
        &compilation.sources,
        &staging.0,
    )?;
    fs::rename(&executable, output)
        .map_err(|error| format!("cannot install {}: {error}", output.display()))?;
    Ok(())
}

pub fn run(compilation: &Compilation, arguments: &[OsString]) -> Result<ExitStatus, String> {
    run_in(compilation, arguments, None)
}

/// Run a native program with an optional child working directory.
pub fn run_in(
    compilation: &Compilation,
    arguments: &[OsString],
    cwd: Option<&Path>,
) -> Result<ExitStatus, String> {
    NativeRunner::default().run_in(compilation, arguments, cwd)
}

/// Runs a batch of checked programs with one lazily prepared native runtime.
/// The first build selects the toolchain. Dropping the runner removes its private
/// runtime staging directory; each executable has its own short-lived stage.
#[derive(Default)]
pub struct NativeRunner {
    runtime: Option<backend::Runtime>,
}

impl NativeRunner {
    pub fn run_in(
        &mut self,
        compilation: &Compilation,
        arguments: &[OsString],
        cwd: Option<&Path>,
    ) -> Result<ExitStatus, String> {
        let staging = Temporary::new(&std::env::temp_dir())?;
        let output = staging.0.join("program");
        build_with(compilation, &output, self)?;
        let mut command = Command::new(&output);
        if let Some(cwd) = cwd {
            command.current_dir(cwd);
        }
        command
            .args(arguments)
            .status()
            .map_err(|error| format!("cannot execute native program: {error}"))
    }
}

static TEMPORARY_ID: AtomicU64 = AtomicU64::new(0);

struct Temporary(PathBuf);

impl Temporary {
    fn new(parent: &Path) -> Result<Self, String> {
        loop {
            let id = TEMPORARY_ID.fetch_add(1, Ordering::Relaxed);
            let path = parent.join(format!(".vero-{}-{id}", std::process::id()));
            let mut builder = fs::DirBuilder::new();
            #[cfg(unix)]
            {
                use std::os::unix::fs::DirBuilderExt;
                builder.mode(0o700);
            }
            match builder.create(&path) {
                Ok(()) => return Ok(Self(path)),
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(error) => {
                    return Err(format!("cannot create staging directory: {error}"));
                }
            }
        }
    }
}

impl Drop for Temporary {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
