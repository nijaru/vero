#[cfg(test)]
mod cgu_tests;
mod cuda;
#[cfg(test)]
mod deque_tests;
#[cfg(test)]
mod erasure_tests;
mod freestanding;
pub use freestanding::build_freestanding;
mod gpu_abi;
use llvm::layout;
pub mod llvm;
#[cfg(test)]
mod map_tests;
mod metal;
use llvm::emit::Entry;
#[cfg(test)]
mod pool_tests;
mod shader;
mod spirv;
#[cfg(test)]
mod sync_tests;
#[cfg(test)]
mod table_tests;

use crate::checked::CheckedProgram;
use crate::diag::{DiagClass, Diagnostic, Result as DiagnosticResult, SourceMap};
use crate::util::{TempDir, base64_encode, sha256_hex, sha256_hex16};
use serde::{Deserialize, Serialize};
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Output, Stdio};
use std::time::{Instant, SystemTime};

mod sysroot;
mod thinlto;
pub use sysroot::NativeOptions;
use sysroot::Runtime;
#[cfg(test)]
use sysroot::Sysroot;

#[cfg(test)]
fn qualification() -> Sysroot {
    Sysroot::qualification().expect("build the test sysroot with scripts/build_sysroot.py --out target/vero-sysroot --qualification")
}

// Exercise synthetic specialized MIR through the same target and runtime as
// the CLI, without re-specializing the original checked source.
#[cfg(test)]
fn run_device_mir(
    native: &crate::lower::NativeProgram,
    sources: &SourceMap,
    dir: &Path,
    backend: &str,
) {
    let compiler = NativeOptions::new(0);
    let target = compiler.target(false).unwrap();
    let entry = Entry::Executable(native.checked.entry.unwrap());
    let (ir, adapters) = llvm::lower_native_to_llvm_ir_with_ffi(
        native,
        sources,
        entry,
        target.triple(),
        target.data_layout(),
    )
    .unwrap();
    let runtime = target.select([ir.as_str()], 0, false).unwrap();
    let exe = compile_with_ffi(&runtime, &ir, &adapters, &[], dir, false, 0).unwrap();
    assert!(
        Command::new(exe)
            .env("VERO_GPU_BACKEND", backend)
            .status()
            .unwrap()
            .success()
    );
}

#[cfg(test)]
fn compile_llvm_ir(
    runtime: &Sysroot,
    ir: &str,
    directory: &Path,
    ledger: Option<&str>,
) -> Result<PathBuf, String> {
    let mut ir = ir.replace("__vero_io_init", "__vero_probe_init");
    if let Some(suite) = ledger {
        // Raw and zeroed storage share one observer and one ABI declaration.
        if ir.contains("declare ptr @__vero_alloc_zeroed(") {
            ir = ir.replace("declare ptr @__vero_alloc(i64, i64)\n", "");
        }
        let alloc = format!("@__vero_probe_{suite}_alloc(");
        ir = ir
            .replace("@__vero_alloc(", &alloc)
            .replace("@__vero_alloc_zeroed(", &alloc)
            .replace("@__vero_dealloc(", &format!("@__vero_probe_{suite}_free("));
    }
    let runtime = runtime.select([ir.as_str()], 2, false)?;
    compile_with_ffi(&runtime, &ir, "", &[], directory, false, 2)
}

fn compile_with_ffi(
    runtime: &Runtime,
    source_ir: &str,
    foreign_adapters: &str,
    libraries: &[String],
    directory: &Path,
    library: bool,
    program_opt: u8,
) -> Result<PathBuf, String> {
    let opt = format!("-O{program_opt}");
    let tools = &runtime.tools;
    // A static archive has no final Clang link; its external host owns that link.
    let sanitize = if library { "" } else { runtime.sanitize };
    let address = sanitize.split(',').any(|name| name == "address");
    let clang = || {
        let mut command = tools.command("clang");
        command.arg(&opt).arg("-target").arg(runtime.triple);
        if !sanitize.is_empty() {
            command
                .arg(format!("-fsanitize={sanitize}"))
                .arg("-fno-omit-frame-pointer");
        }
        command
    };
    let translated = directory.join("program.ll");
    let executable = directory.join("program");
    let mut native = clang();
    let translated = runtime.prepare_ir(
        &translated,
        source_ir,
        program_opt,
        address,
        &mut native,
        None,
    )?;
    let adapters = if foreign_adapters.is_empty() {
        None
    } else {
        let source = directory.join("ffi.c");
        let object = directory.join("ffi.o");
        write(&source, foreign_adapters)?;
        execute(
            clang()
                .args(["-std=c11", "-fno-builtin", "-fvisibility=hidden", "-c"])
                .arg(&source)
                .arg("-o")
                .arg(&object),
            "C ABI adapter compiler",
        )?;
        Some(object)
    };
    if library {
        let object = directory.join("program.o");
        execute(
            native.arg("-c").arg(&translated).arg("-o").arg(&object),
            "native object compiler",
        )?;
        // llvm-ar's L modifier flattens each archive into ordinary members.
        let archive = directory.join("library.a");
        execute(
            tools
                .command("llvm-ar")
                .arg("qcsL")
                .arg(&archive)
                .arg(&object)
                .args(adapters)
                .args(&runtime.archives),
            "native archiver",
        )?;
        return Ok(archive);
    }
    // Clang optimizes the program and imported primitives together. The rest
    // of the runtime stays in the archive until the final native link.
    crate::util::time_phase("backend::clang_link", || {
        execute(
            native
                .arg(&translated)
                .args(adapters)
                .args(&runtime.archives)
                .args(&runtime.native_libraries)
                .args(libraries.iter().map(|name| format!("-l{name}")))
                // Discard unreferenced runtime sections so compute/FFI-only
                // programs do not pull in hosted runtime objects they never use.
                .args(link_gc_args(runtime.triple))
                .arg("-o")
                .arg(&executable),
            "native linker",
        )
    })?;
    Ok(executable)
}

impl Runtime<'_> {
    fn prepare_ir(
        &self,
        path: &Path,
        source: &str,
        opt: u8,
        address: bool,
        clang: &mut Command,
        thin_stem: Option<&str>,
    ) -> Result<PathBuf, String> {
        if address && opt > 0 {
            clang.args(["-mllvm", "-force-attribute=sanitize_address"]);
        }
        // Seed the destination before llvm-link: Min flags otherwise merge
        // against an implicit zero. This also covers O0 and cold units.
        let mut ir = match thin_stem {
            Some(stem) => format!("source_filename = \"{stem}\"\n{source}"),
            None => source.to_owned(),
        };
        append_flags(&mut ir, self.flags);
        if opt == 0 && address {
            let mut marked = String::new();
            for line in ir.lines() {
                if line.starts_with("define ") {
                    marked.push_str(
                        line.strip_suffix(" {")
                            .ok_or("unexpected LLVM definition")?,
                    );
                    marked.push_str(" sanitize_address {");
                } else {
                    marked.push_str(line);
                }
                marked.push('\n');
            }
            ir = marked;
        }
        write(path, &ir)?;
        execute(
            self.tools
                .command("opt")
                .args(["-passes=verify", "-disable-output"])
                .arg(path),
            "LLVM IR verifier",
        )?;
        if opt == 0 || !self.imports_hot(source) {
            return Ok(path.to_owned());
        }
        crate::util::time_phase("backend::llvm_link", || {
            let hot = self.hot.as_ref().unwrap();
            let mut link = self.tools.command("llvm-link");
            link.args(["--only-needed", "--internalize"])
                .arg(path)
                .arg(hot);
            if thin_stem.is_some() || opt == 2 {
                // Internalized imports must get local GUIDs from the destination
                // filename, not the producer index or llvm-link's default name.
                let stem = thin_stem.unwrap_or_else(|| path.file_stem().unwrap().to_str().unwrap());
                let output = execute(
                    link.arg("--summary-index").arg(hot).args(["-S", "-o", "-"]),
                    "hot runtime linker",
                )?;
                let text = String::from_utf8(output.stdout).map_err(|e| e.to_string())?;
                let input = path.with_extension("linked.ll");
                write(
                    &input,
                    &without_import_guids(&text).replacen(
                        "source_filename = \"llvm-link\"",
                        &format!("source_filename = \"{stem}\""),
                        1,
                    ),
                )?;
                if thin_stem.is_some() {
                    return Ok(input);
                }
                let linked = path.with_extension("bc");
                execute(
                    self.tools
                        .command("opt")
                        .arg("--module-summary")
                        .arg(input)
                        .arg("-o")
                        .arg(&linked),
                    "hot runtime summary",
                )?;
                return Ok(linked);
            }
            if opt == 1 {
                // Only ABI roots have archive fallbacks. Keep private helpers
                // internal so inlined calls can still reach their definitions.
                let output = execute(link.args(["-S", "-o", "-"]), "hot runtime linker")?;
                let text = String::from_utf8(output.stdout).map_err(|e| e.to_string())?;
                let mut inline = String::with_capacity(text.len());
                for line in text.lines() {
                    if let Some(body) = line.strip_prefix("define internal ")
                        && let Some((_, symbol)) = body.split_once('@')
                        && let Some((name, _)) = symbol.split_once('(')
                        && self.is_hot_export(name)
                    {
                        inline.push_str("define available_externally ");
                        inline.push_str(body);
                    } else {
                        inline.push_str(line);
                    }
                    inline.push('\n');
                }
                let input = path.with_extension("inline.ll");
                write(&input, &inline)?;
                return Ok(input);
            }
            let linked = path.with_extension("bc");
            execute(link.arg("-o").arg(&linked), "hot runtime linker")?;
            Ok(linked)
        })
    }
}

fn without_import_guids(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for line in text.lines() {
        if (line.starts_with("define internal ") || line.starts_with('@'))
            && let Some((head, tail)) = line.rsplit_once(" !guid !")
            // LLVM escapes embedded quotes as hex. Never rewrite a literal.
            && head.matches('"').count().is_multiple_of(2)
            && tail.starts_with(|c: char| c.is_ascii_digit())
        {
            out.push_str(head.strip_suffix(',').unwrap_or(head));
            out.push_str(tail.trim_start_matches(|c: char| c.is_ascii_digit()));
        } else {
            out.push_str(line);
        }
        out.push('\n');
    }
    out
}

fn append_flags(ir: &mut String, flags: &[String]) {
    let first = ir
        .lines()
        .filter_map(|line| {
            line.strip_prefix('!')?
                .split_once(" = ")?
                .0
                .parse::<usize>()
                .ok()
        })
        .max()
        .map_or(0, |i| i + 1);
    let prefix = "!llvm.module.flags = !{";
    // LLVM IR can already have a flag list (notably Debug Info Version).
    // Match metadata lines only, never a substring in a program constant.
    let mut pending: Vec<_> = flags.iter().collect();
    let mut ids = Vec::new();
    if let Some(line) = ir.lines().find(|line| line.starts_with(prefix)) {
        ids.extend(
            line[prefix.len()..]
                .trim_end_matches('}')
                .split(',')
                .map(str::trim)
                .filter(|id| !id.is_empty())
                .map(str::to_owned),
        );
        let mut merged = String::with_capacity(ir.len());
        for existing in ir.lines() {
            if existing == line {
                continue;
            }
            if existing.starts_with('!')
                && let Some((id, value)) = existing.split_once(" = ")
                && ids.iter().any(|flag| flag == id)
                && let Some(key) = value.split('"').nth(1)
                && let Some(index) = pending
                    .iter()
                    .position(|f| f.split('"').nth(1) == Some(key))
            {
                merged.push_str(&format!("{id} = {}", pending.remove(index)));
            } else {
                merged.push_str(existing);
            }
            merged.push('\n');
        }
        *ir = merged;
    }
    for (i, value) in pending.iter().enumerate() {
        let id = first + i;
        ids.push(format!("!{id}"));
        ir.push_str(&format!("\n!{id} = {value}\n"));
    }
    ir.push_str(&format!("{prefix}{}}}\n", ids.join(", ")));
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
enum O2Mode {
    Whole,
    Split,
    ThinLto,
}

impl O2Mode {
    fn requested(opt: u8) -> Self {
        if opt < 2 {
            return Self::Split;
        }
        if opt != 2 || std::env::var_os("VERO_SANITIZE").is_some_and(|s| !s.is_empty()) {
            return Self::Whole;
        }
        match std::env::var("VERO_O2_MODE").as_deref() {
            Ok("split") => Self::Split,
            Ok("thinlto") => Self::ThinLto,
            _ => Self::Whole,
        }
    }
}

fn compile_cgu_object(
    runtime: &Runtime,
    stem: &str,
    ir: &str,
    directory: &Path,
    program_opt: u8,
    thinlto: bool,
) -> Result<PathBuf, String> {
    let opt = format!("-O{program_opt}");
    let tools = &runtime.tools;
    let sanitize = runtime.sanitize;
    let address = sanitize.split(',').any(|name| name == "address");
    let translated = directory.join(format!("{stem}.ll"));
    let mut native = tools.command("clang");
    native.arg(&opt).arg("-target").arg(runtime.triple);
    if !sanitize.is_empty() {
        native
            .arg(format!("-fsanitize={sanitize}"))
            .arg("-fno-omit-frame-pointer");
    }
    let translated = runtime.prepare_ir(
        &translated,
        ir,
        program_opt,
        address,
        &mut native,
        thinlto.then_some(stem),
    )?;
    let object = if thinlto {
        native.arg("-flto=thin");
        directory.join(format!("{stem}.thin.bc"))
    } else {
        directory.join(format!("{stem}.o"))
    };
    execute(
        native.arg("-c").arg(&translated).arg("-o").arg(&object),
        "CGU compiler",
    )?;
    Ok(object)
}

#[allow(clippy::too_many_arguments)]
fn compile_cgus_with_ffi(
    runtime: &Runtime,
    units: &[(String, String, String)],
    foreign_adapters: &str,
    libraries: &[String],
    directory: &Path,
    program_opt: u8,
    thinlto: bool,
    cache: Option<&crate::cache::Native<'_>>,
) -> Result<PathBuf, String> {
    let tools = &runtime.tools;
    let sanitize = runtime.sanitize;
    let executable = directory.join("program");

    let mut objects = vec![PathBuf::new(); units.len()];
    let mut misses: Vec<(usize, &str, &str, Option<String>)> = Vec::new();
    let mut hits = 0usize;
    for (i, (stem, ir, ir_hash)) in units.iter().enumerate() {
        let ext = if thinlto { "thin.bc" } else { "o" };
        let dest = directory.join(format!("{stem}.{ext}"));
        if let Some(cache) = cache {
            let key = cache.cgu_key(stem, ir_hash, runtime.imports_hot(ir));
            if cache.cgu_lookup(&key, &dest) {
                objects[i] = dest;
                hits += 1;
                continue;
            }
            misses.push((i, stem.as_str(), ir.as_str(), Some(key)));
        } else {
            misses.push((i, stem.as_str(), ir.as_str(), None));
        }
    }

    crate::util::timing(|t| {
        t.cgu_cache_hits += hits;
        if cache.is_some() {
            t.cgu_cache_misses += misses.len();
        }
        t.changed_cgus += misses.len();
    });

    // A large ThinLTO build can have many more modules than host cores.
    // Limit concurrent clang processes, retaining input order for the index.
    let count = misses.len();
    let queue = std::sync::Mutex::new(misses.into_iter());
    let worker = || {
        let mut results = Vec::new();
        loop {
            let next = queue.lock().unwrap().next();
            let Some((i, stem, ir, key)) = next else {
                break;
            };
            let result = compile_cgu_object(runtime, stem, ir, directory, program_opt, thinlto);
            results.push((i, result, key));
        }
        results
    };
    let compiled = crate::util::time_phase("backend::cgu_compile", || {
        if count <= 1 {
            return worker();
        }
        let jobs = std::thread::available_parallelism()
            .map_or(1, usize::from)
            .min(count);
        std::thread::scope(|scope| {
            let handles: Vec<_> = (0..jobs).map(|_| scope.spawn(worker)).collect();
            handles
                .into_iter()
                .flat_map(|h| h.join().expect("CGU compiler thread panicked"))
                .collect()
        })
    });
    for (i, res, key) in compiled {
        let obj = res?;
        if let (Some(cache), Some(key)) = (cache, key) {
            cache.cgu_store(&key, &obj);
        }
        objects[i] = obj;
    }
    if count > 0
        && let Some(cache) = cache
    {
        cache.prune_cgus(false);
    }

    if thinlto {
        objects = crate::util::time_phase("backend::thinlto", || {
            thinlto::compile(runtime, directory, &objects, cache)
        })?;
    }

    let adapters = if foreign_adapters.is_empty() {
        None
    } else {
        let source = directory.join("ffi.c");
        let object = directory.join("ffi.o");
        write(&source, foreign_adapters)?;
        let mut clang = tools.command("clang");
        clang
            .arg(format!("-O{program_opt}"))
            .arg("-target")
            .arg(runtime.triple);
        if !sanitize.is_empty() {
            clang
                .arg(format!("-fsanitize={sanitize}"))
                .arg("-fno-omit-frame-pointer");
        }
        execute(
            clang
                .args(["-std=c11", "-fno-builtin", "-fvisibility=hidden", "-c"])
                .arg(&source)
                .arg("-o")
                .arg(&object),
            "C ABI adapter compiler",
        )?;
        Some(object)
    };

    crate::util::time_phase("backend::clang_link", || {
        link_native_executable(
            tools,
            runtime.triple,
            sanitize,
            &objects,
            adapters.as_deref(),
            &runtime.archives,
            &runtime.native_libraries,
            libraries,
            &executable,
        )
    })?;
    Ok(executable)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct DirectLinker {
    program: PathBuf,
    prefix: Vec<String>,
    suffix: Vec<String>,
}

const PROBE_INPUT: &str = "__vero_probe_in__.o";
const PROBE_OUTPUT: &str = "__vero_probe_out__";

fn parse_clang_quoted_line(line: &str) -> Option<Vec<String>> {
    let mut tokens = Vec::new();
    let mut chars = line.chars().peekable();
    while let Some(&ch) = chars.peek() {
        if ch.is_ascii_whitespace() {
            chars.next();
            continue;
        }
        if ch == '"' {
            chars.next();
            let mut token = String::new();
            let mut closed = false;
            while let Some(c) = chars.next() {
                if c == '\\' {
                    token.push(chars.next()?);
                } else if c == '"' {
                    closed = true;
                    break;
                } else {
                    token.push(c);
                }
            }
            if !closed {
                return None;
            }
            tokens.push(token);
        } else {
            let mut token = String::new();
            while let Some(&c) = chars.peek() {
                if c.is_ascii_whitespace() {
                    break;
                }
                token.push(c);
                chars.next();
            }
            tokens.push(token);
        }
    }
    (!tokens.is_empty()).then_some(tokens)
}

fn parse_direct_linker_probe(stderr: &str, probe_input: &str) -> Option<DirectLinker> {
    // `clang -###` prints the linker command as the last indented line containing
    // both our probe input and output placeholders.
    let line = stderr
        .lines()
        .rev()
        .find(|line| line.contains(probe_input) && line.contains(PROBE_OUTPUT))?;
    let tokens = parse_clang_quoted_line(line)?;
    let program = PathBuf::from(tokens.first()?);
    if !program.is_file() {
        return None;
    }
    let mut cleaned = Vec::with_capacity(tokens.len());
    let mut i = 1;
    let mut saw_output = false;
    while i < tokens.len() {
        if tokens[i] == "-o" && tokens.get(i + 1).is_some_and(|arg| arg == PROBE_OUTPUT) {
            saw_output = true;
            i += 2;
            continue;
        }
        cleaned.push(tokens[i].clone());
        i += 1;
    }
    if !saw_output {
        return None;
    }
    let mut input_positions = cleaned
        .iter()
        .enumerate()
        .filter_map(|(idx, arg)| (arg == probe_input).then_some(idx));
    let split = input_positions.next()?;
    if input_positions.next().is_some() {
        return None;
    }
    let prefix = cleaned[..split].to_vec();
    let suffix = cleaned[split + 1..].to_vec();
    Some(DirectLinker {
        program,
        prefix,
        suffix,
    })
}

// Relative (including empty) search entries depend on the invocation
// directory. Avoid invalidating ordinary absolute-path builds across cwd.
fn search_base(names: &[&str]) -> Option<Vec<u8>> {
    if names.iter().any(|name| {
        std::env::var_os(name)
            .is_some_and(|val| std::env::split_paths(&val).any(|p| p.is_relative()))
    }) {
        Some(
            std::env::current_dir()
                .ok()?
                .into_os_string()
                .into_encoded_bytes(),
        )
    } else {
        Some(Vec::new())
    }
}

fn direct_linker_cache_record(clang_cmd: &Command, triple: &str) -> Option<(PathBuf, String)> {
    if !crate::cache::enabled() {
        return None;
    }
    let path = resolve(Path::new(clang_cmd.get_program()))?;
    let key_material = (
        stamp(path)?,
        triple,
        std::env::var_os("SDKROOT"),
        std::env::var_os("DEVELOPER_DIR"),
        std::env::var_os("MACOSX_DEPLOYMENT_TARGET"),
        std::env::var_os("LIBRARY_PATH"),
        search_base(&["LIBRARY_PATH"])?,
    );
    let encoded = serde_json::to_vec(&key_material).ok()?;
    let hash = sha256_hex16(&encoded);
    let root = std::env::temp_dir().join("vero-tool-cache");
    Some((root.join(format!("linker-{hash}.json")), hash))
}

fn probe_direct_linker(tools: &Tools, triple: &str) -> Option<DirectLinker> {
    let mut probe = tools.command("clang");
    let record = direct_linker_cache_record(&probe, triple);
    if let Some((file, _)) = &record
        && let Ok(text) = fs::read_to_string(file)
        && let Ok(linker) = serde_json::from_str::<DirectLinker>(&text)
        && linker.program.is_file()
    {
        return Some(linker);
    }
    let probe_dir = TempDir::new(&std::env::temp_dir()).ok()?;
    let probe_input_path = probe_dir.path().join(PROBE_INPUT);
    fs::write(&probe_input_path, b"").ok()?;
    let probe_input = probe_input_path.to_str()?;
    let output = probe
        .arg("-###")
        .arg("-target")
        .arg(triple)
        .args(link_gc_args(triple))
        .arg(probe_input)
        .arg("-o")
        .arg(PROBE_OUTPUT)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let stderr = String::from_utf8_lossy(&output.stderr);
    let linker = parse_direct_linker_probe(&stderr, probe_input)?;
    if let Some((file, _)) = record
        && let Some(parent) = file.parent()
    {
        let _ = fs::create_dir_all(parent);
        if let Ok(temp) = TempDir::new(parent)
            && let Ok(json) = serde_json::to_string(&linker)
        {
            let staged = temp.path().join("linker.json");
            if fs::write(&staged, json).is_ok() {
                let _ = fs::rename(staged, file);
            }
        }
    }
    Some(linker)
}

fn can_direct_link(native_libraries: &[String], libraries: &[String]) -> bool {
    let native_ok = native_libraries.iter().all(|arg| !arg.starts_with("-Wl,"));
    let libs_ok = libraries
        .iter()
        .all(|name| !name.is_empty() && !name.starts_with('-'));
    native_ok && libs_ok
}

#[allow(clippy::too_many_arguments)]
fn link_native_executable(
    tools: &Tools,
    triple: &str,
    sanitize: &str,
    objects: &[PathBuf],
    adapters: Option<&Path>,
    archives: &[PathBuf],
    native_libraries: &[String],
    libraries: &[String],
    executable: &Path,
) -> Result<(), String> {
    if sanitize.is_empty()
        && can_direct_link(native_libraries, libraries)
        && let Some(linker) = probe_direct_linker(tools, triple)
    {
        let mut cmd = Command::new(&linker.program);
        cmd.args(&linker.prefix)
            .args(objects)
            .args(adapters)
            .args(archives);
        for arg in native_libraries {
            // Avoid duplicate `-lSystem` warnings on macOS when the driver suffix
            // already links `-lSystem`.
            if arg == "-lSystem" && linker.suffix.iter().any(|s| s == "-lSystem") {
                continue;
            }
            cmd.arg(arg);
        }
        cmd.args(libraries.iter().map(|name| format!("-l{name}")))
            .args(&linker.suffix)
            .arg("-o")
            .arg(executable);
        execute(&mut cmd, "native linker")?;
        return Ok(());
    }

    let mut link = tools.command("clang");
    link.arg("-target").arg(triple);
    if !sanitize.is_empty() {
        link.arg(format!("-fsanitize={sanitize}"))
            .arg("-fno-omit-frame-pointer");
    }
    execute(
        link.args(objects)
            .args(adapters)
            .args(archives)
            .args(native_libraries)
            .args(libraries.iter().map(|name| format!("-l{name}")))
            .args(link_gc_args(triple))
            .arg("-o")
            .arg(executable),
        "native linker",
    )?;
    Ok(())
}

fn link_gc_args(triple: &str) -> Vec<&'static str> {
    if triple.contains("apple") {
        vec!["-Wl,-dead_strip"]
    } else {
        vec!["-Wl,--gc-sections"]
    }
}

fn consumes_argv(symbol: &str) -> bool {
    matches!(symbol, "__vero_env_len" | "__vero_env_get")
        || symbol.starts_with("__vero_env_program")
}

fn validate_native_target(triple: &str, os: &str, arch: &str) -> Result<(), String> {
    let (cpu, abi) = triple.split_once('-').unwrap_or_default();
    let valid = match os {
        "macos" => {
            (cpu == arch || (arch == "aarch64" && cpu == "arm64"))
                && ["apple-macosx", "apple-darwin"].iter().any(|base| {
                    abi.strip_prefix(base).is_some_and(|v| {
                        v.is_empty()
                            || v.split('.').all(|part| {
                                !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit())
                            })
                    })
                })
        }
        "linux" => cpu == arch && matches!(abi, "unknown-linux-gnu" | "pc-linux-gnu"),
        _ => false,
    };
    if valid {
        Ok(())
    } else {
        Err(format!(
            "runtime target {triple} does not match {arch}-{os}"
        ))
    }
}

#[cfg(test)]
fn codegen_units(source: &str, helper: Option<&str>) -> Vec<(String, String)> {
    let dir = crate::util::TempDir::new(&std::env::temp_dir()).unwrap();
    let input = if let Some(helper) = helper {
        fs::write(
            dir.path().join("vero.toml"),
            "[package]\nname = 'callbacks'\nentry = 'src'\n",
        )
        .unwrap();
        fs::create_dir_all(dir.path().join("src/helper")).unwrap();
        fs::write(dir.path().join("src/helper/lib.vro"), helper).unwrap();
        dir.path().join("src/main.vro")
    } else {
        dir.path().join("main.vro")
    };
    fs::write(&input, source).unwrap();
    split_units(dir.path(), &input, None)
}

#[cfg(test)]
fn split_units(root: &Path, input: &Path, runtime: Option<&Sysroot>) -> Vec<(String, String)> {
    let graph = crate::pkg::load(
        root,
        Some(input),
        None,
        crate::pkg::Target::host(),
        crate::pkg::Mode::Compile,
    )
    .unwrap();
    let mut sources = SourceMap::default();
    let hir = crate::hir::build(&graph, &mut sources).unwrap();
    let checked = crate::checked::check_package(&hir, &graph).unwrap();
    let native = crate::lower::specialize(&checked).unwrap();
    let entry = Entry::Executable(native.checked.entry.unwrap());
    llvm::lower_cgus_with_ffi(
        &native,
        &sources,
        entry,
        runtime.map_or("", Sysroot::triple),
        runtime.map_or("", Sysroot::data_layout),
        &NativeOptions::new(u8::from(runtime.is_some())),
        None,
    )
    .unwrap()
    .0
}

#[test]
fn direct_scalar_leaf_is_exposed_across_units_when_optimizing() {
    let dir = crate::util::TempDir::new(&std::env::temp_dir()).unwrap();
    let root = dir.path();
    fs::write(
        root.join("vero.toml"),
        "[package]\nname = 'leaf'\nroot = '.'\nentry = 'src'\n",
    )
    .unwrap();
    fs::create_dir_all(root.join("src/helper")).unwrap();
    fs::write(
        root.join("src/helper/lib.vro"),
        "pub fn widen(b: u8) -> u64 { return b.widen.[u64]() }\n",
    )
    .unwrap();
    fs::write(
        root.join("src/main.vro"),
        "import .helper.widen\nfn sum(xs: [u8]) -> u64 { var s = 0u64; for b in xs { s = s.wrapping_add(widen(b)) }; return s }\nfn main() { assert(sum(\"abc\".bytes()) == 294) }\n",
    )
    .unwrap();
    let graph = crate::pkg::load(
        root,
        None,
        None,
        crate::pkg::Target::host(),
        crate::pkg::Mode::Compile,
    )
    .unwrap();
    let mut sources = SourceMap::default();
    let hir = crate::hir::build(&graph, &mut sources).unwrap();
    let checked = crate::checked::check_package(&hir, &graph).unwrap();
    let native = crate::lower::specialize(&checked).unwrap();
    let entry_id = native.checked.entry.unwrap();
    let has_import = |opt| {
        llvm::lower_cgus_with_ffi(
            &native,
            &sources,
            Entry::Executable(entry_id),
            "",
            "",
            &NativeOptions::new(opt),
            None,
        )
        .unwrap()
        .0
        .iter()
        .any(|(_, ir)| {
            ir.lines().any(|line| {
                line.contains("define available_externally")
                    && line.contains("(i8 %arg0)")
                    && line.contains("i64 @")
            })
        })
    };
    assert!(!has_import(0));
    assert!(has_import(1));
}

#[test]
fn traversal_unit_sees_both_scalar_callbacks() {
    let units = codegen_units(
        r#"
import .helper.sum
fn widen(x: u8) -> u64 { return x.widen.[u64]() }
fn add(s: u64, n: u64) -> u64 { return s.wrapping_add(n) }
fn main() { assert(sum("abc".bytes(), widen, add) == 294) }
"#,
        Some(
            r#"
pub fn sum(xs: [u8], map: (u8) -> u64, combine: (u64, u64) -> u64) -> u64 {
    var result = 0u64
    for byte in xs { result = combine(result, map(byte)) }
    return result
}
"#,
        ),
    );
    // Static dispatch alone still left two out-of-line calls per byte.
    assert!(units.iter().any(|(_, ir)| {
        let imports: Vec<_> = ir
            .lines()
            .filter(|line| line.contains("define available_externally"))
            .collect();
        imports
            .iter()
            .any(|line| line.contains("(i8 %arg0)") && line.contains("i64 @"))
            && imports
                .iter()
                .any(|line| line.contains("(i64 %arg0, i64 %arg1)") && line.contains("i64 @"))
    }));
}

#[test]
fn mask_operator_body_is_visible_to_the_calling_unit() {
    let units = codegen_units(
        r#"
import std.simd.Mask
fn combine(a: Mask[32], b: Mask[32]) -> u64 { return (a & b).to_bits() }
fn main() { assert(combine(Mask.from([true; 32]), Mask.from([false; 32])) == 0) }
"#,
        None,
    );
    // A declaration alone forces all lanes through the aggregate ABI.
    assert!(units.iter().any(|(_, ir)| ir.lines().any(|line| {
        line.contains("define available_externally")
            && line.contains("alwaysinline")
            && line.contains("[32 x i1]")
    })));
}

#[test]
fn runtime_target_must_match_the_checked_host() {
    for (triple, os, arch) in [
        ("arm64-apple-macosx15.0.0", "macos", "aarch64"),
        ("x86_64-apple-macosx10.12.0", "macos", "x86_64"),
        ("aarch64-unknown-linux-gnu", "linux", "aarch64"),
        ("x86_64-pc-linux-gnu", "linux", "x86_64"),
    ] {
        assert!(validate_native_target(triple, os, arch).is_ok());
    }
    assert!(validate_native_target("x86_64-unknown-linux-musl", "linux", "x86_64").is_err());
    assert!(validate_native_target("aarch64-unknown-linux-gnu", "macos", "aarch64").is_err());
    assert!(validate_native_target("arm64-apple-ios18.0.0", "macos", "aarch64").is_err());
    assert!(validate_native_target("x86_64-apple-macosx15.0.0", "macos", "aarch64").is_err());
}

#[test]
fn parse_direct_linker_probe_extracts_prefix_and_suffix() {
    let exe = std::env::current_exe().unwrap();
    let exe_str = exe.to_string_lossy();
    let stderr = format!(
        "clang version 23.1.7\n \"{exe_str}\" \"-demangle\" \"-dynamic\" \"-o\" \"{PROBE_OUTPUT}\" \"-dead_strip\" \"{PROBE_INPUT}\" \"-lSystem\" \"/opt/lib/libclang_rt.a\"\n"
    );
    let parsed = parse_direct_linker_probe(&stderr, PROBE_INPUT).expect("should parse probe");
    assert_eq!(parsed.program, exe);
    assert_eq!(parsed.prefix, vec!["-demangle", "-dynamic", "-dead_strip"]);
    assert_eq!(parsed.suffix, vec!["-lSystem", "/opt/lib/libclang_rt.a"]);
    assert!(can_direct_link(
        &["-lSystem", "-liconv", "-lm"].map(String::from),
        &["z".to_owned()]
    ));
    assert!(!can_direct_link(
        &["-Wl,-rpath,/tmp".into(), "-lm".into()],
        &[]
    ));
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

pub struct Tools {
    directory: Option<OsString>,
}

const LLVM_TOOLS: [&str; 4] = ["llvm-link", "opt", "clang", "llvm-ar"];

fn toolchain_error(reason: String) -> String {
    format!(
        "{reason}. Native builds require LLVM 23 ({}). Set LLVM_BIN_DIR=/path/to/llvm-23/bin.",
        LLVM_TOOLS.join(", ")
    )
}

// Probe complete installations, not a fallback per missing executable.
// Cache invalidation must consider the same search order as discovery.
fn llvm_directories() -> Vec<Option<OsString>> {
    if let Some(dir) = std::env::var_os("LLVM_BIN_DIR") {
        return vec![Some(dir)];
    }
    let paths: &[&str] = match std::env::consts::OS {
        "macos" => &[
            "/opt/homebrew/opt/llvm@23/bin",
            "/opt/homebrew/opt/llvm/bin",
        ],
        "linux" => &["/usr/lib/llvm/23/bin", "/usr/lib/llvm-23/bin"],
        _ => &[],
    };
    let mut dirs = vec![None]; // PATH
    dirs.extend(paths.iter().map(|path| Some((*path).into())));
    dirs
}

impl Tools {
    pub fn discover() -> Result<Self, String> {
        Self::find_installation(&LLVM_TOOLS).map_err(toolchain_error)
    }

    fn for_build(library: bool, hot_opt: Option<u8>) -> Result<Self, String> {
        let required = LLVM_TOOLS
            .into_iter()
            .filter(|name| match *name {
                "llvm-link" => hot_opt.is_some(),
                "llvm-ar" => library,
                _ => true,
            })
            .collect::<Vec<_>>();
        Self::find_installation(&required).map_err(toolchain_error)
    }

    fn find_installation(required: &[&str]) -> Result<Self, String> {
        let mut errors = Vec::new();
        for directory in llvm_directories() {
            let tools = Self {
                directory: directory.clone(),
            };
            match tools.validated(required) {
                Ok(tools) => return Ok(tools),
                Err(error) => {
                    let location = directory
                        .as_deref()
                        .unwrap_or_else(|| std::ffi::OsStr::new("PATH"));
                    errors.push(format!("{}: {error}", location.to_string_lossy()));
                }
            }
        }
        Err(errors.join("; "))
    }

    fn validated(self, required: &[&str]) -> Result<Self, String> {
        // Matching tools avoid dialect/bitcode readers from different installs.
        // LLVM 23 is the qualified toolchain, not a language-version boundary.
        for &name in required {
            let mut command = self.command(name);
            let record = version_record(&command, name);
            if let Some((file, identity)) = &record
                && let Ok(cached) = fs::read_to_string(file)
                && cached
                    .split_once(' ')
                    .is_some_and(|(id, version)| id == identity && version.starts_with("23."))
            {
                continue;
            }
            let output = execute(command.arg("--version"), name)?;
            let version = String::from_utf8_lossy(&output.stdout);
            let found = version.lines().find_map(|line| {
                line.split_once("version ")
                    .and_then(|(_, value)| value.split_whitespace().next())
            });
            let Some(valid) = found.filter(|value| value.starts_with("23.")) else {
                return Err(format!(
                    "{name} requires LLVM 23; found {}",
                    found.unwrap_or_else(|| version.trim())
                ));
            };
            if let Some((file, identity)) = record
                && let Ok(temp) = TempDir::new(file.parent().unwrap())
            {
                let staged = temp.path().join("version");
                if fs::write(&staged, format!("{identity} {valid}")).is_ok() {
                    let _ = fs::rename(staged, file);
                }
            }
        }
        Ok(self)
    }

    fn program(&self, name: &str) -> PathBuf {
        self.directory
            .as_ref()
            .map_or_else(|| PathBuf::from(name), |dir| Path::new(dir).join(name))
    }

    fn command(&self, name: &str) -> Command {
        Command::new(self.program(name))
    }
}

// One atomic record per tool path. A replaced binary invalidates the record
// without leaving a new cache file behind for every update.
fn version_record(command: &Command, name: &str) -> Option<(PathBuf, String)> {
    if !crate::cache::enabled() {
        return None;
    }
    let path = resolve(Path::new(command.get_program()))?;
    let key = sha256_hex16(path.as_os_str().as_encoded_bytes());
    let identity = serde_json::to_vec(&stamp(path)?).ok()?;
    let root = std::env::temp_dir().join("vero-tool-cache");
    Some((
        root.join(format!("{name}-{key}.version")),
        sha256_hex16(&identity),
    ))
}

fn resolve(name: &Path) -> Option<PathBuf> {
    if name.is_absolute() || name.components().count() > 1 {
        name.canonicalize().ok()
    } else {
        std::env::var_os("PATH").and_then(|path| {
            std::env::split_paths(&path).find_map(|dir| {
                let candidate = dir.join(name);
                let meta = candidate.metadata().ok()?;
                #[cfg(unix)]
                if std::os::unix::fs::PermissionsExt::mode(&meta.permissions()) & 0o111 == 0 {
                    return None;
                }
                meta.is_file()
                    .then(|| candidate.canonicalize().ok())
                    .flatten()
            })
        })
    }
}

fn stamp(path: PathBuf) -> Option<(PathBuf, u64, SystemTime)> {
    let metadata = path.metadata().ok()?;
    Some((path, metadata.len(), metadata.modified().ok()?))
}

/// Include tool identities and the environment that selects the native SDK.
/// This is a local artifact cache, not a reproducible cross-machine build key.
pub(crate) fn native_cache_inputs(
    compiler: &NativeOptions,
    library: bool,
) -> Option<impl Serialize> {
    let manifest = &compiler.target(library).ok()?.identity;
    let tools: Vec<_> = llvm_directories()
        .into_iter()
        .map(|directory| {
            let tools = Tools { directory };
            LLVM_TOOLS
                .into_iter()
                .chain((compiler.o2_mode == O2Mode::ThinLto).then_some("llvm-lto2"))
                .map(|name| resolve(&tools.program(name)).and_then(stamp))
                .collect::<Vec<_>>()
        })
        .collect();
    let env = [
        "PATH",
        "LLVM_BIN_DIR",
        "SDKROOT",
        "DEVELOPER_DIR",
        "MACOSX_DEPLOYMENT_TARGET",
        "LIBRARY_PATH",
        "CPATH",
        "C_INCLUDE_PATH",
    ]
    .map(|name| std::env::var_os(name).map(|value| value.as_encoded_bytes().to_vec()));
    Some((
        manifest,
        tools,
        env,
        search_base(&["LIBRARY_PATH", "CPATH", "C_INCLUDE_PATH"])?,
        compiler.program_opt,
        compiler.o2_mode,
    ))
}

fn native_error(message: impl Into<String>) -> Diagnostic {
    Diagnostic::new("V0606", DiagClass::ToolchainTargetFailure, message)
}

fn staging(parent: &Path) -> DiagnosticResult<TempDir> {
    TempDir::new(parent).map_err(|error| {
        native_error(format!(
            "cannot stage native output in {}: {error}",
            parent.display()
        ))
    })
}

fn native(
    program: &CheckedProgram,
    sources: &SourceMap,
    libraries: &[String],
    entry: Entry<'_>,
    directory: &Path,
    compiler: &NativeOptions,
    cache: Option<&crate::cache::Native<'_>>,
) -> DiagnosticResult<PathBuf> {
    if program.target != crate::pkg::Target::host() {
        return Err(native_error(format!(
            "cannot use a hosted runtime with a program checked for {}",
            program.target.triple
        )));
    }
    let library = matches!(entry, Entry::Library);
    let mono = crate::util::time_phase("lower::specialize", || {
        crate::lower::specialize_for_artifact(program, library)
    })?;
    let runtime = compiler.target(library).map_err(native_error)?;
    let mono_entry = match entry {
        Entry::Executable(_) => {
            Entry::Executable(mono.checked.entry.expect("monomorphized entry point"))
        }
        Entry::Library => Entry::Library,
        Entry::Tests(tests) => Entry::Tests(tests),
    };
    let (units, foreign_adapters) = crate::util::time_phase("backend::llvm_emit", || {
        llvm::lower_cgus_with_ffi(
            &mono,
            sources,
            mono_entry,
            runtime.triple(),
            runtime.data_layout(),
            compiler,
            None,
        )
    })?;
    record_emission(&units);
    let mut runtime = crate::util::time_phase("backend::sysroot", || {
        runtime.select(
            units.iter().map(|(_, ir)| ir.as_str()),
            compiler.program_opt,
            library,
        )
    })
    .map_err(native_error)?;
    let thinlto = compiler.o2_mode == O2Mode::ThinLto && units.len() > 1;
    if thinlto {
        runtime.tools = runtime
            .tools
            .validated(&["llvm-lto2"])
            .map_err(native_error)?;
    }
    let units_with_hashes: Vec<(String, String, String)> = units
        .into_iter()
        .map(|(stem, text)| {
            let hash = sha256_hex(text.as_bytes());
            (stem, text, hash)
        })
        .collect();
    let compile = || {
        if units_with_hashes.len() == 1 {
            crate::util::timing(|t| {
                t.changed_cgus += 1;
                t.cgu_cache_misses += usize::from(cache.is_some());
            });
            compile_with_ffi(
                &runtime,
                &units_with_hashes[0].1,
                &foreign_adapters,
                libraries,
                directory,
                library,
                compiler.program_opt,
            )
            .map_err(native_error)
        } else {
            compile_cgus_with_ffi(
                &runtime,
                &units_with_hashes,
                &foreign_adapters,
                libraries,
                directory,
                compiler.program_opt,
                thinlto,
                cache,
            )
            .map_err(native_error)
        }
    };
    let Some(cache) = cache else { return compile() };
    // Compare the actual optimizer and linker inputs, not the checked API.
    // LLVM IR includes the target layout and any observable source locations.
    let unit_hashes: Vec<(&str, &str)> = units_with_hashes
        .iter()
        .map(|(stem, _, hash)| (stem.as_str(), hash.as_str()))
        .collect();
    let inputs = (
        &runtime.native_libraries,
        libraries,
        unit_hashes,
        sha256_hex(foreign_adapters.as_bytes()),
    );
    let staged = directory.join(if library { "library.a" } else { "program" });
    let artifacts = runtime
        .archives
        .iter()
        .chain(&runtime.hot)
        .map(|path| path.file_name().unwrap().to_string_lossy().into_owned())
        .collect();
    cache.reuse_or_compile(
        !library,
        &inputs,
        units_with_hashes.len(),
        artifacts,
        staged,
        compile,
    )
}

fn record_emission(units: &[(String, String)]) {
    crate::util::timing(|t| {
        t.total_cgus += units.len();
        t.emitted_bytes += units.iter().map(|(_, ir)| ir.len()).sum::<usize>();
    });
}

pub(crate) fn inspect_llvm(
    program: &CheckedProgram,
    sources: &SourceMap,
    declaration: Option<crate::checked::FnId>,
    opt: Option<u8>,
    json: bool,
) -> DiagnosticResult<String> {
    use std::fmt::Write;
    let compiler = NativeOptions::new(opt.unwrap_or(2));
    let mono = crate::util::time_phase("lower::specialize", || crate::lower::specialize(program))?;
    let entry = mono.checked.entry.map_or(Entry::Library, Entry::Executable);
    let runtime = crate::util::time_phase("backend::sysroot", || {
        compiler.target(program.entry.is_none())
    })
    .map_err(native_error)?;
    let triple = runtime.triple();
    let data_layout = runtime.data_layout();
    let (units, _) = crate::util::time_phase("backend::llvm_emit", || {
        llvm::lower_cgus_with_ffi(
            &mono,
            sources,
            entry,
            triple,
            data_layout,
            &compiler,
            declaration,
        )
    })?;
    record_emission(&units);
    #[derive(Serialize)]
    struct Module {
        stem: String,
        hash: String,
        bytes: usize,
        ir: String,
    }
    let modules = units.into_iter().map(|(stem, ir)| Module {
        stem,
        hash: sha256_hex(ir.as_bytes()),
        bytes: ir.len(),
        ir,
    });
    if json {
        // Serialize directly: do not copy every IR string into a JSON value tree.
        #[derive(Serialize)]
        struct Envelope {
            schema_version: u8,
            compiler_revision: &'static str,
            mode: &'static str,
            opt: Option<u8>,
            target: serde_json::Value,
            modules: Vec<Module>,
        }
        return Ok(serde_json::to_string(&Envelope {
            schema_version: 1,
            compiler_revision: env!("VERO_COMPILER_FINGERPRINT"),
            mode: "llvm",
            opt,
            target: serde_json::json!({"triple":triple,"data_layout":data_layout}),
            modules: modules.collect(),
        })
        .expect("serializable LLVM inspection"));
    }
    let mut text = String::new();
    for Module {
        stem,
        hash,
        bytes,
        ir,
    } in modules
    {
        writeln!(text, "; cgu: {stem} ({hash}, {bytes} bytes)\n{ir}").unwrap();
    }
    if text.is_empty() {
        return Ok("; 0 concrete instances".into());
    }
    text.truncate(text.trim_end().len());
    Ok(text)
}

pub fn emit_llvm_ir(program: &CheckedProgram, sources: &SourceMap) -> DiagnosticResult<String> {
    let mono = crate::lower::specialize(program)?;
    let entry = mono.checked.entry.map_or(Entry::Library, Entry::Executable);
    llvm::lower_native_to_llvm_ir(&mono, sources, entry, "", "")
}

pub fn build(
    program: &CheckedProgram,
    sources: &SourceMap,
    libraries: &[String],
    output: &Path,
) -> DiagnosticResult<()> {
    build_with_artifact(
        program,
        sources,
        libraries,
        output,
        &NativeOptions::new(2),
        None,
    )
}

pub fn build_with_artifact(
    program: &CheckedProgram,
    sources: &SourceMap,
    libraries: &[String],
    output: &Path,
    compiler: &NativeOptions,
    cache: Option<&crate::cache::Native<'_>>,
) -> DiagnosticResult<()> {
    let entry = program.entry.map_or(Entry::Library, Entry::Executable);
    install_output(output, |dir| {
        native(program, sources, libraries, entry, dir, compiler, cache)
    })
}

fn install_output(
    output: &Path,
    build: impl FnOnce(&Path) -> DiagnosticResult<PathBuf>,
) -> DiagnosticResult<()> {
    let parent = output
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    fs::create_dir_all(parent)
        .map_err(|error| native_error(format!("cannot create {}: {error}", parent.display())))?;
    let directory = staging(parent)?;
    let staged = build(directory.path())?;
    fs::rename(staged, output).map_err(|error| {
        native_error(format!(
            "cannot install native output {}: {error}",
            output.display()
        ))
    })
}

pub fn run(
    program: &CheckedProgram,
    sources: &SourceMap,
    libraries: &[String],
    arguments: &[OsString],
) -> DiagnosticResult<u8> {
    run_with_artifact(
        program,
        sources,
        libraries,
        arguments,
        &NativeOptions::new(2),
        None,
    )
}

pub fn run_with_artifact(
    program: &CheckedProgram,
    sources: &SourceMap,
    libraries: &[String],
    arguments: &[OsString],
    compiler: &NativeOptions,
    cache: Option<&crate::cache::Native<'_>>,
) -> DiagnosticResult<u8> {
    let entry = program.entry.ok_or_else(|| {
        Diagnostic::invalid("V0602", "run requires an executable entry module with main").hint(
            "Select the module named by package.entry or a standalone file defining `fn main()`.",
        )
    })?;
    let directory = staging(&std::env::temp_dir())?;
    let executable = native(
        program,
        sources,
        libraries,
        Entry::Executable(entry),
        directory.path(),
        compiler,
        cache,
    )?;
    run_artifact(&executable, arguments)
}

pub fn run_artifact(executable: &Path, arguments: &[OsString]) -> DiagnosticResult<u8> {
    crate::util::before_execution();
    let status = Command::new(executable)
        .args(arguments)
        .status()
        .map_err(|error| native_error(format!("cannot run native executable: {error}")))?;
    Ok(exit_code(status))
}

fn exit_code(status: ExitStatus) -> u8 {
    if let Some(code) = status.code() {
        return code as u8;
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        if let Some(signal) = status.signal() {
            return (128 + signal) as u8;
        }
    }
    1
}

#[derive(Serialize)]
#[serde(tag = "event", rename_all = "snake_case")]
enum Event<'a> {
    TestResult {
        schema_version: u8,
        id: &'a str,
        status: &'a str,
        duration_ms: u128,
        #[serde(skip_serializing_if = "Option::is_none")]
        error: Option<&'a str>,
        stdout_b64: String,
        stderr_b64: String,
    },
    Summary {
        schema_version: u8,
        passed: usize,
        failed: usize,
        trapped: usize,
        duration_ms: u128,
    },
}

fn confirmation(path: &Path) -> Option<Option<String>> {
    let record = fs::read(path).ok()?;
    let record = record.strip_prefix(b"VERO\x01")?;
    let (status, record) = record.split_first_chunk::<4>()?;
    let (len, payload) = record.split_first_chunk::<8>()?;
    if u64::from_le_bytes(*len) != payload.len() as u64 {
        return None;
    }
    match i32::from_le_bytes(*status) {
        0 if payload.is_empty() => Some(None),
        1 => Some(Some(std::str::from_utf8(payload).ok()?.into())),
        _ => None,
    }
}

fn trap_message(output: &Output) -> String {
    let errors = String::from_utf8_lossy(&output.stderr);
    if let Some(line) = errors.lines().rev().find(|line| line.contains(": trap: ")) {
        return line.into();
    }
    let notice = format!(
        "child exited before harness confirmation ({})",
        output.status
    );
    if errors.trim_end().is_empty() {
        notice
    } else {
        format!("{notice}\n{}", errors.trim_end())
    }
}

/// Build the native harness without running its selected cases.
pub fn build_test_harness(
    program: &CheckedProgram,
    sources: &SourceMap,
    libraries: &[String],
    tests: &[usize],
    directory: &Path,
    compiler: &NativeOptions,
    cache: Option<&crate::cache::Native<'_>>,
) -> DiagnosticResult<PathBuf> {
    native(
        program,
        sources,
        libraries,
        Entry::Tests(tests),
        directory,
        compiler,
        cache,
    )
}

pub fn test(
    program: &CheckedProgram,
    sources: &SourceMap,
    libraries: &[String],
    selected: &std::collections::BTreeSet<String>,
    compiler: &NativeOptions,
    json: bool,
    cache: Option<crate::cache::Native<'_>>,
) -> DiagnosticResult<u8> {
    let tests = program
        .tests
        .iter()
        .enumerate()
        .filter_map(|(index, case)| selected.contains(&case.id_json).then_some(index))
        .collect::<Vec<_>>();
    let directory = staging(&std::env::temp_dir())?;
    let artifact = cache.map(|native| native.test_harness(program, &tests));
    let staged = directory.path().join("program");
    let harness = if artifact
        .as_ref()
        .is_some_and(|native| native.restore(true, &staged))
    {
        staged
    } else {
        build_test_harness(
            program,
            sources,
            libraries,
            &tests,
            directory.path(),
            compiler,
            artifact.as_ref(),
        )?
    };
    crate::util::before_execution();
    let started = Instant::now();
    let (mut passed, mut failed, mut trapped) = (0, 0, 0);
    for (index, test) in tests.into_iter().enumerate() {
        let case = &program.tests[test];
        let path = directory.path().join(format!("confirm-{index}"));
        let start = Instant::now();
        let output = Command::new(&harness)
            .env("VERO_TEST_INDEX", index.to_string())
            .env("VERO_TEST_CONFIRM_PATH", &path)
            .output()
            .map_err(|error| native_error(format!("cannot run test {}: {error}", case.id_json)))?;
        let duration_ms = start.elapsed().as_millis();
        let (status, error) = match confirmation(&path).filter(|_| output.status.code().is_some()) {
            Some(None) if output.status.success() => {
                passed += 1;
                ("pass", None)
            }
            Some(Some(error)) => {
                failed += 1;
                ("fail", Some(error))
            }
            _ => {
                trapped += 1;
                ("trap", Some(trap_message(&output)))
            }
        };
        if json {
            println!(
                "{}",
                serde_json::to_string(&Event::TestResult {
                    schema_version: 1,
                    id: &case.id_json,
                    status,
                    duration_ms,
                    error: error.as_deref(),
                    stdout_b64: base64_encode(&output.stdout),
                    stderr_b64: base64_encode(&output.stderr),
                })
                .expect("test event serializes")
            );
        } else {
            println!("{status} {} ({duration_ms} ms)", case.id_json);
            if let Some(error) = error {
                println!("  {error}");
            }
        }
    }
    let duration_ms = started.elapsed().as_millis();
    if json {
        println!(
            "{}",
            serde_json::to_string(&Event::Summary {
                schema_version: 1,
                passed,
                failed,
                trapped,
                duration_ms,
            })
            .expect("summary serializes")
        );
    } else {
        println!("{passed} passed, {failed} failed, {trapped} trapped ({duration_ms} ms)");
    }
    Ok(u8::from(failed + trapped != 0))
}

#[cfg(test)]
mod container_tests;
