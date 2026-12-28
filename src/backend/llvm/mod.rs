//! Direct LLVM 23 host backend (Stage 1 vertical slice).
//!
//! Lowers verified MIR directly to textual LLVM 23 IR, verifies it via
//! `opt -passes=verify -disable-output`, and compiles/links via `clang`
//! without `mlir-translate`.

pub mod emit;
pub mod ir;
pub mod layout;

use super::{NativeOptions, Runtime, Tools, link_gc_args, native_error};
use crate::checked::CheckedProgram;
use crate::diag::{Diagnostic, Result as DiagnosticResult, SourceMap};
use crate::lower::{self, NativeProgram};
use crate::mir::ConcreteTypeEnv;
use crate::mir::lower::build_specialized_module;
use crate::mir::verify::{Verify, VerifyContext};
use std::fs;
use std::path::{Path, PathBuf};

/// Lower a `CheckedProgram` through verified MIR directly into textual LLVM 23 IR.
pub fn lower_to_llvm_ir(
    program: &CheckedProgram,
    sources: &SourceMap,
    triple: &str,
    data_layout: &str,
) -> DiagnosticResult<String> {
    let native = lower::specialize(program)?;
    let entry = native.checked.entry.ok_or_else(|| {
        Diagnostic::invalid("V0602", "direct LLVM lowering requires an executable entry")
    })?;
    lower_native_to_llvm_ir(
        &native,
        sources,
        emit::Entry::Executable(entry),
        triple,
        data_layout,
    )
}

/// Lower an already specialized `NativeProgram` through verified MIR directly to LLVM 23 IR.
pub fn lower_native_to_llvm_ir(
    native: &NativeProgram,
    sources: &SourceMap,
    entry: emit::Entry<'_>,
    triple: &str,
    data_layout: &str,
) -> DiagnosticResult<String> {
    let env = ConcreteTypeEnv::new(&native.checked);
    let mir = build_specialized_module(&native.checked);
    let ctx = VerifyContext::structured(&env);
    for body in mir.functions.values().chain(mir.tests.values()) {
        body.verify(&ctx).map_err(|errs| {
            Diagnostic::invalid(
                "V0901",
                format!("MIR verification failed before direct LLVM emission: {errs:?}"),
            )
        })?;
    }
    let module = emit::emit_module(native, &mir, sources, entry, triple, data_layout)?;
    Ok(module.render())
}

/// Verify textual LLVM 23 IR with `opt -passes=verify -disable-output` and compile
/// directly to a native executable via `clang` and the runtime archive.
fn compile_llvm_ir(
    runtime: &Runtime,
    llvm_ir: &str,
    libraries: &[String],
    directory: &Path,
    program_opt: u8,
) -> Result<PathBuf, String> {
    let ll_path = directory.join("program.ll");
    let executable = directory.join("program");
    fs::write(&ll_path, llvm_ir).map_err(|e| format!("cannot write LLVM IR: {e}"))?;

    // Explicitly verify the directly emitted LLVM 23 IR using LLVM's verifier.
    super::execute(
        runtime
            .tools
            .command("opt")
            .args(["-passes=verify", "-disable-output"])
            .arg(&ll_path),
        "LLVM IR verifier (opt -passes=verify)",
    )?;

    let opt = format!("-O{program_opt}");
    let mut clang = runtime.tools.command("clang");
    if !runtime.sanitize.is_empty() {
        clang
            .arg(format!("-fsanitize={}", runtime.sanitize))
            .arg("-fno-omit-frame-pointer");
    }
    let address = runtime.sanitize.split(',').any(|s| s == "address");
    let input = runtime.prepare_ir(&ll_path, llvm_ir, program_opt, address, &mut clang)?;
    clang
        .arg(&opt)
        .arg("-target")
        .arg(runtime.triple)
        .arg(input)
        .args(&runtime.archives)
        .args(&runtime.native_libraries)
        .args(libraries.iter().map(|name| format!("-l{name}")))
        .args(link_gc_args(runtime.triple))
        .arg("-o")
        .arg(&executable);

    super::execute(&mut clang, "direct LLVM native linker")?;
    Ok(executable)
}

pub fn discover_tools() -> Result<Tools, String> {
    Tools::find_installation(&["opt", "clang"])
        .map_err(|reason| format!("direct LLVM requires LLVM 23 opt and clang: {reason}"))
}

/// Build the program entry or a harness for the selected test indices.
pub fn build_executable_via_llvm(
    program: &CheckedProgram,
    sources: &SourceMap,
    libraries: &[String],
    directory: &Path,
    compiler: &NativeOptions,
    tests: Option<&[usize]>,
) -> DiagnosticResult<(PathBuf, String)> {
    let native = lower::specialize(program)?;
    let entry = match tests {
        Some(indices) => emit::Entry::Tests(indices),
        None => emit::Entry::Executable(native.checked.entry.ok_or_else(|| {
            Diagnostic::invalid("V0602", "direct LLVM lowering requires an executable entry")
        })?),
    };
    let runtime = compiler.target(false).map_err(native_error)?;
    let llvm_ir = lower_native_to_llvm_ir(
        &native,
        sources,
        entry,
        runtime.triple(),
        runtime.data_layout(),
    )?;
    let runtime = runtime
        .select([llvm_ir.as_str()], compiler.program_opt, false, true)
        .map_err(native_error)?;
    let exe = compile_llvm_ir(
        &runtime,
        &llvm_ir,
        libraries,
        directory,
        compiler.program_opt,
    )
    .map_err(native_error)?;
    Ok((exe, llvm_ir))
}
