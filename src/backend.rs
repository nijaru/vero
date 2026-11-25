//! Checked-program MLIR lowering and the native toolchain lifecycle.
mod mlir;

use crate::ir::CheckedProgram;
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

pub(crate) struct Runtime {
    directory: crate::Temporary,
    tools: Tools,
    triple: String,
    data_layout: String,
    native_libraries: String,
}

pub(crate) fn prepare_runtime() -> Result<Runtime, String> {
    if !cfg!(unix) {
        return Err("native output requires a 64-bit Unix runtime".into());
    }
    let directory = crate::Temporary::new(&std::env::temp_dir())?;
    let runtime_source = directory.0.join("runtime.rs");
    let runtime_ir = directory.0.join("vero_runtime.ll");
    write(&runtime_source, include_str!("runtime.rs"))?;
    let mut rustc = Command::new(std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into()));
    let runtime = rustc
        .args([
            "--edition=2024",
            "--crate-type=staticlib",
            "--crate-name=vero_runtime",
            "-Ccodegen-units=1",
            "-Cpanic=abort",
            "-Copt-level=2",
            "--color=never",
            "--print=native-static-libs",
            "--emit=llvm-ir,link",
        ])
        .arg("--out-dir")
        .arg(&directory.0)
        .arg(&runtime_source)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| format!("cannot invoke runtime Rust compiler: {error}"))?;
    // Tool discovery does not depend on runtime artifacts. Always collect the
    // runtime child, even when discovery fails, before releasing staging.
    let tools = Tools::discover();
    let output = checked_output(runtime.wait_with_output(), "runtime Rust compiler")?;
    let diagnostics = String::from_utf8_lossy(&output.stderr);
    let native_libraries = diagnostics
        .lines()
        .find_map(|line| line.strip_prefix("note: native-static-libs: "))
        .ok_or("runtime Rust compiler did not report native library requirements")?;
    let runtime_text = fs::read_to_string(&runtime_ir)
        .map_err(|error| format!("cannot read runtime LLVM IR: {error}"))?;
    let triple = llvm_header(&runtime_text, "target triple")?;
    validate_native_target(triple, std::env::consts::OS, std::env::consts::ARCH)?;
    let data_layout = llvm_header(&runtime_text, "target datalayout")?;
    Ok(Runtime {
        directory,
        tools: tools?,
        triple: triple.into(),
        data_layout: data_layout.into(),
        native_libraries: native_libraries.into(),
    })
}

/// Build in the caller's private staging directory; installation is its owner.
pub(crate) fn build(
    runtime: &Runtime,
    program: &CheckedProgram,
    sources: &[crate::source::Source],
    directory: &Path,
) -> Result<PathBuf, String> {
    let tools = &runtime.tools;
    let runtime_ir = runtime.directory.0.join("vero_runtime.ll");
    let runtime_archive = runtime.directory.0.join("libvero_runtime.a");
    let source = directory.join("program.mlir");
    let lowered = directory.join("program.lowered.mlir");
    let translated = directory.join("program.ll");
    let linked = directory.join("program.bc");
    let optimized = directory.join("program.opt.bc");
    let executable = directory.join("program");
    write(
        &source,
        &mlir::emit(program, sources, &runtime.triple, &runtime.data_layout)?,
    )?;
    execute(
        tools
            .command("mlir-opt")
            .arg(&source)
            .args([
                "--convert-arith-to-llvm",
                "--convert-cf-to-llvm",
                "--reconcile-unrealized-casts",
            ])
            .arg("-o")
            .arg(&lowered),
        "MLIR verifier/lowerer",
    )?;
    execute(
        tools
            .command("mlir-translate")
            .arg("--mlir-to-llvmir")
            .arg(&lowered)
            .arg("-o")
            .arg(&translated),
        "MLIR LLVM translator",
    )?;
    execute(
        tools
            .command("llvm-link")
            .arg(&translated)
            .arg(&runtime_ir)
            .arg("-o")
            .arg(&linked),
        "LLVM runtime linker",
    )?;
    execute(
        tools
            .command("opt")
            .arg("-O2")
            .arg(&linked)
            .arg("-o")
            .arg(&optimized),
        "LLVM optimizer",
    )?;
    execute(
        tools
            .command("clang")
            .arg("-O2")
            .arg("-target")
            .arg(&runtime.triple)
            .arg(&optimized)
            .arg(&runtime_archive)
            .args(runtime.native_libraries.split_ascii_whitespace())
            .arg("-o")
            .arg(&executable),
        "native linker",
    )?;
    Ok(executable)
}

fn llvm_header<'a>(source: &'a str, key: &str) -> Result<&'a str, String> {
    source
        .lines()
        .find_map(|line| {
            line.strip_prefix(key)?
                .strip_prefix(" = \"")?
                .strip_suffix('"')
        })
        .ok_or_else(|| format!("runtime LLVM IR has no {key}"))
}

// Checking and source selection are native to the Vero binary. An overridden
// RUSTC must build that same target, rather than silently changing it at lowering.
fn validate_native_target(triple: &str, os: &str, arch: &str) -> Result<(), String> {
    let mut components = triple.split('-');
    let target_arch = components.next().unwrap_or_default();
    let same_arch = target_arch == arch || (arch == "aarch64" && target_arch == "arm64");
    let same_os = match os {
        "macos" => components.any(|part| part.starts_with("macosx") || part == "darwin"),
        "linux" => components.any(|part| part == "linux"),
        _ => false,
    };
    if same_os && same_arch {
        Ok(())
    } else {
        Err(format!(
            "runtime compiler emitted target {triple}, but Vero checked for {arch}-{os}; use a native RUSTC"
        ))
    }
}

#[test]
fn runtime_target_must_match_the_checked_host() {
    for (triple, os, arch) in [
        ("arm64-apple-macosx15.0.0", "macos", "aarch64"),
        ("x86_64-apple-macosx10.12.0", "macos", "x86_64"),
        ("aarch64-unknown-linux-gnu", "linux", "aarch64"),
        ("x86_64-unknown-linux-musl", "linux", "x86_64"),
    ] {
        assert!(validate_native_target(triple, os, arch).is_ok());
    }
    assert!(validate_native_target("aarch64-unknown-linux-gnu", "macos", "aarch64").is_err());
    assert!(validate_native_target("arm64-apple-ios18.0.0", "macos", "aarch64").is_err());
    assert!(validate_native_target("x86_64-apple-macosx15.0.0", "macos", "aarch64").is_err());
}

fn write(path: &Path, text: &str) -> Result<(), String> {
    fs::write(path, text).map_err(|error| format!("cannot write {}: {error}", path.display()))
}

fn execute(command: &mut Command, role: &str) -> Result<Output, String> {
    checked_output(command.output(), role)
}

fn checked_output(output: std::io::Result<Output>, role: &str) -> Result<Output, String> {
    let output = output.map_err(|error| format!("cannot invoke {role}: {error}"))?;
    if !output.status.success() {
        return Err(format!(
            "{role} failed ({}; compiler invariant or toolchain error):\n{}{}",
            output.status,
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        ));
    }
    Ok(output)
}

struct Tools {
    directory: Option<OsString>,
}

impl Tools {
    fn discover() -> Result<Self, String> {
        let tools = Self {
            directory: std::env::var_os("LLVM_BIN_DIR"),
        };
        // Matching tools avoid dialect/bitcode readers from different installs.
        // LLVM 23 is the qualified toolchain, not a language-version boundary.
        for name in ["mlir-opt", "mlir-translate", "llvm-link", "opt", "clang"] {
            let output = execute(tools.command(name).arg("--version"), name)?;
            let version = String::from_utf8_lossy(&output.stdout);
            if !version.lines().any(|line| {
                line.split_once("version ")
                    .is_some_and(|(_, value)| value.starts_with("23."))
            }) {
                return Err(format!(
                    "{name} requires LLVM 23; select its tool directory with LLVM_BIN_DIR"
                ));
            }
        }
        Ok(tools)
    }

    fn command(&self, name: &str) -> Command {
        match &self.directory {
            Some(directory) => Command::new(Path::new(directory).join(name)),
            None => Command::new(name),
        }
    }
}
