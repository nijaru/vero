//! Checked-program MLIR lowering and the native toolchain lifecycle.
mod mlir;

use crate::ir::CheckedProgram;
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

/// Build in the caller's private staging directory; installation is its owner.
pub(crate) fn build(
    program: &CheckedProgram,
    sources: &[crate::source::Source],
    directory: &Path,
) -> Result<PathBuf, String> {
    if !cfg!(unix) {
        return Err("native output requires a 64-bit Unix runtime".into());
    }
    let runtime_source = directory.join("runtime.rs");
    let runtime_ir = directory.join("vero_runtime.ll");
    let runtime_archive = directory.join("libvero_runtime.a");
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
        .arg(directory)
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
    let data_layout = llvm_header(&runtime_text, "target datalayout")?;
    let tools = tools?;
    let source = directory.join("program.mlir");
    let lowered = directory.join("program.lowered.mlir");
    let translated = directory.join("program.ll");
    let linked = directory.join("program.bc");
    let optimized = directory.join("program.opt.bc");
    let executable = directory.join("program");
    write(&source, &mlir::emit(program, sources, triple, data_layout)?)?;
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
            .arg(triple)
            .arg(&optimized)
            .arg(&runtime_archive)
            .args(native_libraries.split_ascii_whitespace())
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
