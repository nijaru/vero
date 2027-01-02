//! A restricted native library has explicit roots and no hosted runtime.
//! Check concrete MIR before LLVM optimization, then audit the delivered ELF
//! members as well: instruction selection can introduce new support calls.
use super::*;
use crate::checked::{BuiltinOp, FnId, FunctionBoundary};
use crate::lower::{NativeProgram, Requesters};
use crate::mir::{InstKind, MirBuiltinOp, MirCallTarget, MirConstantValue, ObligationOp};
use crate::pkg::Target;
use std::collections::BTreeSet;

const TARGET: Target<'static> = Target::AARCH64_NONE;
// LLVM 23's little-endian AAPCS64 layout for aarch64-none-elf.
const LAYOUT: &str =
    "e-m:e-p270:32:32-p271:32:32-p272:64:64-i8:8:32-i16:16:32-i64:64-i128:128-n32:64-S128-Fn32";

pub(super) fn unsupported(service: impl std::fmt::Display) -> Diagnostic {
    Diagnostic::new(
        "V0613",
        DiagClass::Unsupported,
        format!("freestanding {} does not support {service}", TARGET.triple),
    )
    .hint("This profile permits only the platform's nonreturning __vero_fault handler.")
}

pub fn build_freestanding(
    program: &CheckedProgram,
    sources: &SourceMap,
    module: &Path,
    exports: &[String],
    opt: u8,
    output: &Path,
) -> DiagnosticResult<()> {
    if program.target != TARGET {
        return Err(native_error(format!(
            "expected a program checked for {}, got {}",
            TARGET.triple, program.target.triple
        )));
    }
    if exports.is_empty() {
        return Err(Diagnostic::invalid(
            "V0602",
            "--freestanding requires at least one --export SYMBOL",
        ));
    }
    let selected = program
        .modules
        .iter()
        .find(|m| m.path == module)
        .ok_or_else(|| Diagnostic::invalid("V0602", "no selected module for freestanding build"))?;
    let mut roots = BTreeSet::new();
    for name in exports {
        let Some((index, f)) = program.functions.iter().enumerate().find(|(_, f)| {
            f.boundary == FunctionBoundary::CExport
                && f.name == *name
                && selected.files.contains(&f.span.file)
        }) else {
            return Err(Diagnostic::invalid(
                "V0602",
                format!("no extern \"C\" definition `{name}` in the selected module"),
            ));
        };
        if !roots.insert(FnId(index)) {
            return Err(Diagnostic::invalid(
                "V0602",
                format!("duplicate export `{name}`"),
            ));
        }
        if !llvm::emit::direct_c(&f.params, &f.return_ty) {
            return Err(unsupported(format!("the C adapter required by `{name}`")).at(f.span));
        }
    }
    let (native, requests) = crate::lower::specialize_exports(program, &roots)?;
    check_services(&native, &requests)?;
    let (ir, adapters) = llvm::lower_native_to_llvm_ir_with_ffi(
        &native,
        sources,
        Entry::Library,
        TARGET.triple,
        LAYOUT,
    )?;
    if !adapters.is_empty() {
        return Err(unsupported("foreign ABI adapters"));
    }
    install_output(output, |directory| {
        compile(directory, &ir, exports, opt).map_err(native_error)
    })
}

fn check_services(native: &NativeProgram, requests: &Requesters) -> DiagnosticResult<()> {
    let functions = &native.checked.functions;
    let violation = |mut id: FnId, mut error: Diagnostic| {
        // Compiler-supplied bodies have no file in the source map. Attribute
        // their requirement to the nearest real call, not a synthetic span.
        error.primary = error.primary.filter(|s| s.file.0 != u32::MAX);
        while let Some(&(caller, site)) = requests.get(&id) {
            let f = &functions[caller.0];
            let callee = &functions[id.0];
            let label = if native.drop_hooks.values().any(|hook| *hook == id) {
                format!("`{}` requires cleanup by `{}`", f.name, callee.name)
            } else {
                format!("`{}` requires `{}`", f.name, callee.name)
            };
            if let Some(span) = site
                .filter(|s| s.file.0 != u32::MAX)
                .or_else(|| (f.span.file.0 != u32::MAX).then_some(f.span))
            {
                if error.primary.is_none() {
                    error.primary = Some(span);
                } else {
                    error.related.push((span, label));
                }
            }
            id = caller;
        }
        let root = &functions[id.0];
        error
            .related
            .push((root.span, format!("freestanding export `{}`", root.name)));
        error
    };
    for (&id, body) in &native.mir.functions {
        let body = &body.0;
        for inst in body.blocks.iter().flat_map(|b| &b.instructions) {
            let span = body.source.span(inst.origin);
            let service = match &inst.kind {
                InstKind::Spawn { .. }
                | InstKind::JoinTask(_)
                | InstKind::Effect(
                    ObligationOp::DrainScope { .. } | ObligationOp::EnterCancelContext { .. },
                ) => "task runtime",
                InstKind::Device(_) | InstKind::Effect(ObligationOp::InitGpuScope { .. }) => {
                    "device runtime"
                }
                InstKind::Constant(c)
                    if matches!(
                        body.semantics.constants[*c].value,
                        MirConstantValue::FunctionAddress { .. }
                    ) =>
                {
                    "function addresses"
                }
                InstKind::Call(call) => match &body.semantics.calls[*call].target {
                    MirCallTarget::Function { id: target, .. }
                    | MirCallTarget::Callable {
                        direct: Some(target),
                        ..
                    } => {
                        let f = &functions[target.0];
                        if f.boundary == FunctionBoundary::CImport {
                            return Err(violation(
                                id,
                                unsupported(format!("foreign import `{}`", f.name)).at(span),
                            ));
                        }
                        continue;
                    }
                    MirCallTarget::Builtin(MirBuiltinOp::Checked(op)) => {
                        let Some(service) = required_service(op) else {
                            continue;
                        };
                        service
                    }
                    MirCallTarget::Builtin(_) => "device or collection runtime",
                    _ => "unresolved indirect dispatch",
                },
                _ => continue,
            };
            return Err(violation(id, unsupported(service).at(span)));
        }
    }
    Ok(())
}

fn required_service(op: &BuiltinOp) -> Option<&'static str> {
    use BuiltinOp::*;
    Some(match op {
        Assert
        | Trap
        | Drop
        | Integer(_)
        | Simd(_)
        | Min
        | Max
        | Raw(_)
        | IndexNew
        | IndexWiden
        | Len
        | IsEmpty
        | Span
        | SpanMut
        | MutView
        | MutTarget
        | Get
        | SpanInspect
        | Slice { .. }
        | SplitAt
        | BytesView
        | IntegerBytes { .. }
        | ReadEndian { .. }
        | ToBits
        | FromBits
        | MulAdd => return None,
        Print { .. } | WriteSink(_) | DisplayScalar(_) | Report => {
            "hosted output (print or formatting)"
        }
        Io(_) | Net(_) | Hosted(_) | Time(_) => "hosted I/O, networking or time",
        Gpu(_) | GpuSubmit(..) | Compute(_) => "device or compute runtime",
        TaskJoin | ScopeCancel | ScopeIsCancelled | Sync(_) => "task or synchronization runtime",
        EmptyCollection | Box(_) | Arena(_) | List(_) | Deque(_) | Map(..) | Set(..) | Table(_)
        | Pool(_) | Text(_) => "allocation or owning collections",
        _ => "this standard library operation",
    })
}

fn compile(directory: &Path, ir: &str, exports: &[String], opt: u8) -> Result<PathBuf, String> {
    let tools = Tools::find_installation(&["opt", "clang", "llvm-ar", "llvm-readobj"])?;
    let input = directory.join("program.ll");
    let object = directory.join("program.o");
    let archive = directory.join("library.a");
    write(&input, ir)?;
    execute(
        tools
            .command("opt")
            .args(["-passes=verify", "-disable-output"])
            .arg(&input),
        "LLVM verification",
    )?;
    execute(
        tools
            .command("clang")
            .args([
                "--no-default-config",
                "-target",
                TARGET.triple,
                "-ffreestanding",
                "-fno-stack-protector",
                "-fno-unwind-tables",
                "-fno-asynchronous-unwind-tables",
                "-c",
            ])
            .arg(format!("-O{opt}"))
            .arg(&input)
            .arg("-o")
            .arg(&object),
        "freestanding code generation",
    )?;
    execute(
        tools
            .command("llvm-ar")
            .arg("rcsD")
            .arg(&archive)
            .arg(&object),
        "freestanding archive",
    )?;
    let report = execute(
        tools
            .command("llvm-readobj")
            .args([
                "--elf-output-style=JSON",
                "--file-headers",
                "--sections",
                "--symbols",
            ])
            .arg(&archive),
        "freestanding archive inspection",
    )?;
    audit(&report.stdout, exports)?;
    Ok(archive)
}

fn audit(report: &[u8], exports: &[String]) -> Result<(), String> {
    let members: Vec<serde_json::Value> =
        serde_json::from_slice(report).map_err(|e| format!("invalid LLVM object report: {e}"))?;
    let [member] = members.as_slice() else {
        return Err("expected one freestanding archive member".into());
    };
    if member["FileSummary"]["Format"] != "elf64-littleaarch64"
        || member["ElfHeader"]["Type"] != "Relocatable (0x1)"
    {
        return Err("expected an AArch64 little-endian ELF object".into());
    }
    for record in member["Sections"]
        .as_array()
        .ok_or("missing ELF sections")?
    {
        let section = &record["Section"];
        let name = section["Name"]["Name"]
            .as_str()
            .ok_or("missing ELF section name")?;
        let flags = section["Flags"]["Value"]
            .as_u64()
            .ok_or("missing ELF section flags")?;
        // Allocatable sections must be immutable code or constant data. No
        // constructors, TLS, exception tables, writable state or startup.
        if flags & 2 != 0
            && (flags & 1 != 0
                || !(name == ".text" || name.starts_with(".text.") || name.starts_with(".rodata")))
        {
            return Err(format!("unexpected freestanding section `{name}`"));
        }
    }
    let mut expected: BTreeSet<_> = exports.iter().map(String::as_str).collect();
    for record in member["Symbols"].as_array().ok_or("missing ELF symbols")? {
        let symbol = &record["Symbol"];
        if symbol["Binding"]["Name"] == "Local" {
            continue;
        }
        let name = symbol["Name"]["Name"]
            .as_str()
            .ok_or("missing ELF symbol name")?;
        if symbol["Section"]["Value"] == 0 {
            if name != "__vero_fault" {
                return Err(format!("unapproved freestanding import `{name}`"));
            }
        } else if symbol["Binding"]["Name"] != "Global"
            || symbol["Type"]["Name"] != "Function"
            || !expected.remove(name)
        {
            return Err(format!("unexpected freestanding definition `{name}`"));
        }
    }
    if !expected.is_empty() {
        return Err(format!("missing freestanding exports: {expected:?}"));
    }
    Ok(())
}

#[test]
fn archive_rejects_support_calls_introduced_by_instruction_selection() {
    // No foreign declaration in the input. LLVM 23 lowers this variable-size
    // intrinsic to a libc call on AArch64, after our IR import check.
    let ir = format!(
        r#"target datalayout = "{LAYOUT}"
target triple = "{}"
declare void @llvm.memset.p0.i64(ptr, i8, i64, i1 immarg)
define void @fill(ptr %dst, i64 %len) nounwind {{
    call void @llvm.memset.p0.i64(ptr %dst, i8 7, i64 %len, i1 false)
    ret void
}}
"#,
        TARGET.triple
    );
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    let error = compile(dir.path(), &ir, &["fill".into()], 2).unwrap_err();
    assert_eq!(error, "unapproved freestanding import `memset`");
}
