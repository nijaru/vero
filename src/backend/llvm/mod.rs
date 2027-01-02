//! Direct LLVM 23 host backend.
//!
//! Lowers verified MIR directly to textual LLVM 23 IR, verifies it via
//! `opt -passes=verify -disable-output`, and compiles/links via `clang`
//! using the target sysroot.

pub mod emit;
pub mod ir;
pub mod layout;

use super::{NativeOptions, native_error};
use crate::checked::CheckedProgram;
use crate::diag::{Diagnostic, Result as DiagnosticResult, SourceMap};
use crate::lower::{self, NativeProgram};
use crate::mir::ConcreteTypeEnv;
use crate::mir::verify::{Verify, VerifyContext};
pub(super) use emit::lower_cgus_with_ffi;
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
    let (ir, adapters) =
        lower_native_to_llvm_ir_with_ffi(native, sources, entry, triple, data_layout)?;
    if !adapters.is_empty() {
        return Err(Diagnostic::invalid(
            "V0602",
            "C adapters required; use lower_native_to_llvm_ir_with_ffi",
        ));
    }
    Ok(ir)
}

/// Return LLVM IR and the companion C translation unit for target ABI adapters.
/// An empty translation unit requires no separate compilation.
pub fn lower_native_to_llvm_ir_with_ffi(
    native: &NativeProgram,
    sources: &SourceMap,
    entry: emit::Entry<'_>,
    triple: &str,
    data_layout: &str,
) -> DiagnosticResult<(String, String)> {
    let mir = verified(native)?;
    let (module, adapters) = emit::emit_module(native, mir, sources, entry, triple, data_layout)?;
    if module.freestanding()
        && let Some(symbol) = module.imports().find(|name| *name != "__vero_fault")
    {
        return Err(super::freestanding::unsupported(format!(
            "runtime import `{symbol}`"
        )));
    }
    Ok((module.render(), adapters))
}
fn verified(
    native: &NativeProgram,
) -> DiagnosticResult<&crate::mir::MirModule<crate::checked::Type, crate::mir::Specialized>> {
    let env = ConcreteTypeEnv::new(&native.checked);
    let mir = &native.mir;
    let ctx = VerifyContext::structured(&env);
    for body in mir.functions.values().chain(mir.tests.values()) {
        body.verify(&ctx).map_err(|errs| {
            Diagnostic::invalid(
                "V0901",
                format!("MIR verification failed before direct LLVM emission: {errs:?}"),
            )
        })?;
    }
    Ok(mir)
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
    build_artifact(&native, sources, libraries, directory, compiler, entry)
}

pub fn build_library_via_llvm(
    program: &CheckedProgram,
    sources: &SourceMap,
    directory: &Path,
    compiler: &NativeOptions,
) -> DiagnosticResult<(PathBuf, String)> {
    let native = lower::specialize_for_artifact(program, true)?;
    build_artifact(
        &native,
        sources,
        &[],
        directory,
        compiler,
        emit::Entry::Library,
    )
}

fn build_artifact(
    native: &NativeProgram,
    sources: &SourceMap,
    libraries: &[String],
    directory: &Path,
    compiler: &NativeOptions,
    entry: emit::Entry<'_>,
) -> DiagnosticResult<(PathBuf, String)> {
    let library = matches!(entry, emit::Entry::Library);
    let runtime = compiler.target(library).map_err(native_error)?;
    let (llvm_ir, adapters) = lower_native_to_llvm_ir_with_ffi(
        native,
        sources,
        entry,
        runtime.triple(),
        runtime.data_layout(),
    )?;
    let runtime = runtime
        .select([llvm_ir.as_str()], compiler.program_opt, library)
        .map_err(native_error)?;
    let exe = super::compile_with_ffi(
        &runtime,
        &llvm_ir,
        &adapters,
        libraries,
        directory,
        library,
        compiler.program_opt,
    )
    .map_err(native_error)?;
    Ok((exe, llvm_ir))
}
