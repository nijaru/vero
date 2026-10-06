#![forbid(unsafe_code)]

mod ast;
mod backend;
mod check;
mod ir;
mod lexer;
mod parser;
mod source;

use std::collections::BTreeMap;
use std::ffi::{OsStr, OsString};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus};
use std::sync::atomic::{AtomicU64, Ordering};

pub use ir::CheckedProgram;
pub use source::{Diagnostic, Span};

pub struct Compilation {
    program: CheckedProgram,
    sources: Vec<source::Source>,
}

impl Compilation {
    pub fn source_count(&self) -> usize {
        self.sources.len()
    }
    pub fn native_source(&self) -> String {
        backend::emit(&self.program)
    }
}

/// Check a source without imports, useful for embedding and focused diagnostics.
/// Imported projects use compile(), which resolves their explicit file graph.
pub fn check_source(text: &str) -> source::Result<CheckedProgram> {
    let syntax = parser::parse(text, 0)?;
    if let Some(import) = syntax.imports.first() {
        return Err(Diagnostic::new(
            import.span,
            "N004",
            "file imports require a project source path",
        ));
    }
    check::check(&[check::Input {
        syntax,
        imports: BTreeMap::new(),
    }])
}

pub fn compile(path: &Path) -> Result<Compilation, String> {
    let mut loader = Loader {
        sources: vec![],
        inputs: vec![],
        paths: BTreeMap::new(),
    };
    loader.visit(path, None)?;
    let inputs: Vec<_> = loader
        .inputs
        .into_iter()
        .map(|input| input.expect("completed source graph"))
        .collect();
    let program = check::check(&inputs).map_err(|error| source::render(&loader.sources, &error))?;
    Ok(Compilation {
        program,
        sources: loader.sources,
    })
}

struct Loader {
    sources: Vec<source::Source>,
    inputs: Vec<Option<check::Input>>,
    paths: BTreeMap<PathBuf, usize>,
}

impl Loader {
    fn error(&self, span: Option<Span>, message: String) -> String {
        match span {
            Some(span) => source::render(&self.sources, &Diagnostic::new(span, "N004", message)),
            None => message,
        }
    }

    fn visit(&mut self, path: &Path, import_span: Option<Span>) -> Result<usize, String> {
        let path = path.canonicalize().map_err(|error| {
            self.error(
                import_span,
                format!("cannot open {}: {error}", path.display()),
            )
        })?;
        if let Some(&id) = self.paths.get(&path) {
            if self.inputs[id].is_none() {
                return Err(self.error(import_span, "cyclic file imports are not supported".into()));
            }
            return Ok(id);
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
        self.sources.push(source::Source {
            path: path.clone(),
            text,
        });
        self.inputs.push(None);
        let syntax = parser::parse(&self.sources[id].text, id)
            .map_err(|error| source::render(&self.sources, &error))?;
        let mut imports = BTreeMap::new();
        for import in &syntax.imports {
            let alias = Path::new(&import.path)
                .file_stem()
                .and_then(OsStr::to_str)
                .filter(|name| valid_identifier(name))
                .ok_or_else(|| {
                    self.error(
                        Some(import.span),
                        "import filename must supply an ASCII module identifier".into(),
                    )
                })?;
            if check::reserved_name(alias) {
                return Err(self.error(
                    Some(import.span),
                    format!("module alias {alias} conflicts with a reserved builtin name"),
                ));
            }
            let target = self.visit(
                &path
                    .parent()
                    .expect("canonical file parent")
                    .join(&import.path),
                Some(import.span),
            )?;
            if imports.insert(alias.to_owned(), target).is_some() {
                return Err(
                    self.error(Some(import.span), format!("duplicate import alias {alias}"))
                );
            }
        }
        self.inputs[id] = Some(check::Input { syntax, imports });
        Ok(id)
    }
}

fn valid_identifier(name: &str) -> bool {
    !name.is_empty()
        && name.bytes().enumerate().all(|(index, byte)| {
            byte.is_ascii_alphabetic() || byte == b'_' || (index > 0 && byte.is_ascii_digit())
        })
}

/// Emit only from a checked program. Compile to a staging file, then replace the
/// output: failed checking/code generation never destroys an existing binary.
pub fn build(compilation: &Compilation, output: &Path) -> Result<(), String> {
    if let Ok(path) = output.canonicalize()
        && compilation.sources.iter().any(|source| source.path == path)
    {
        return Err(format!(
            "native output would overwrite a source file: {}",
            output.display()
        ));
    }
    let parent = output
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent)
        .map_err(|error| format!("cannot create {}: {error}", parent.display()))?;
    let staging = Temporary::new(parent)?;
    let source = staging.0.join("program.rs");
    let executable = staging.0.join("program");
    fs::write(&source, compilation.native_source())
        .map_err(|error| format!("cannot write native source: {error}"))?;
    let rustc = std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into());
    let result = Command::new(rustc)
        .args([
            "--edition=2024",
            "--crate-name=kero_program",
            "-Copt-level=2",
            "-Cpanic=abort",
        ])
        .arg(&source)
        .arg("-o")
        .arg(&executable)
        .output()
        .map_err(|error| format!("cannot invoke native Rust toolchain: {error}"))?;
    if !result.status.success() {
        return Err(format!(
            "native backend failed (compiler invariant or toolchain error):\n{}",
            String::from_utf8_lossy(&result.stderr)
        ));
    }
    fs::rename(&executable, output)
        .map_err(|error| format!("cannot install {}: {error}", output.display()))?;
    Ok(())
}

pub fn run(compilation: &Compilation, arguments: &[OsString]) -> Result<ExitStatus, String> {
    let staging = Temporary::new(&std::env::temp_dir())?;
    let output = staging.0.join("program");
    build(compilation, &output)?;
    Command::new(&output)
        .args(arguments)
        .status()
        .map_err(|error| format!("cannot execute native program: {error}"))
}

static TEMPORARY_ID: AtomicU64 = AtomicU64::new(0);

struct Temporary(PathBuf);

impl Temporary {
    fn new(parent: &Path) -> Result<Self, String> {
        loop {
            let id = TEMPORARY_ID.fetch_add(1, Ordering::Relaxed);
            let path = parent.join(format!(".kero-{}-{id}", std::process::id()));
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
                    return Err(format!("cannot create build staging directory: {error}"));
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
