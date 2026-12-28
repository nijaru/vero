#[cfg(test)]
mod cgu_tests;
mod cuda;
#[cfg(test)]
mod deque_tests;
#[cfg(test)]
mod erasure_tests;
mod gpu_abi;
mod layout;
pub mod llvm;
#[cfg(test)]
mod map_tests;
mod metal;
mod mlir;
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

const RUNTIME_CACHE_LIMIT: usize = 4;
const ARCHIVE: &str = "libvero_runtime.a";
const HOT_BC: &str = "vero_hot.bc";
const HOT_FLAGS: &str = "vero_hot.flags";
// Slim the runtime once. Force specialization of the branches selected by
// constant radix, cursor mode and scalar kind, even at -O1.
const HOT_ROOTS: &str = concat!(
    "__vero_hash_write,__vero_text_view,",
    "__vero_compare_bytes,__vero_str_boundary,__vero_parse_int,__vero_parse_f32,",
    "__vero_parse_f64,__vero_text_find,__vero_split_next,__vero_format_integer,",
    "__vero_format_radix"
);
const HOT_PASSES: &[&str] = &[
    "-passes=internalize,globaldce,forceattrs",
    "-internalize-public-api-list",
    HOT_ROOTS,
    "-force-attribute=__vero_parse_int:alwaysinline",
    "-force-attribute=__vero_split_next:alwaysinline",
    "-force-attribute=__vero_format_integer:alwaysinline",
    "-force-attribute=__vero_text_find:alwaysinline",
];

enum RuntimeDir {
    Cached {
        path: PathBuf,
        // Keep both artifacts available until the last linker using them is done.
        _lease: fs::File,
    },
    Temp(TempDir),
}

impl RuntimeDir {
    fn path(&self) -> &Path {
        match self {
            Self::Cached { path, .. } => path,
            Self::Temp(dir) => dir.path(),
        }
    }
}

pub struct Runtime {
    directory: RuntimeDir,
    tools: Tools,
    sanitize: String,
    triple: String,
    data_layout: String,
    native_libraries: String,
}

impl Runtime {
    pub fn triple(&self) -> &str {
        &self.triple
    }
    pub fn data_layout(&self) -> &str {
        &self.data_layout
    }
}

// A path can be removed and republished between open and lock. Check that the
// lock protects the directory currently at the path, not a stale inode.
fn locked_cache_metadata(path: &Path, file: &fs::File) -> Option<fs::Metadata> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;

        let locked = file.metadata().ok()?;
        let current = fs::symlink_metadata(path).ok()?;
        (current.is_dir() && locked.dev() == current.dev() && locked.ino() == current.ino())
            .then_some(locked)
    }
    #[cfg(not(unix))]
    {
        let _ = (path, file);
        None
    }
}

fn cache_lease(path: &Path) -> Option<fs::File> {
    let file = fs::File::open(path).ok()?;
    file.try_lock_shared().ok()?;
    locked_cache_metadata(path, &file)?;
    Some(file)
}

fn prune_runtime_cache(root: &Path, active: &Path) {
    let Ok(entries) = fs::read_dir(root) else {
        return;
    };
    let mut candidates = Vec::new();
    for entry in entries.flatten() {
        if !entry.file_name().as_encoded_bytes().starts_with(b"v1-")
            || !entry.file_type().is_ok_and(|kind| kind.is_dir())
        {
            continue;
        }
        if let Ok(modified) = entry.metadata().and_then(|meta| meta.modified()) {
            let path = entry.path();
            candidates.push((modified, path == active, path));
        }
    }
    candidates.sort_unstable_by(|a, b| b.cmp(a));
    for (modified, is_active, path) in candidates.into_iter().skip(RUNTIME_CACHE_LIMIT) {
        if is_active {
            continue;
        }
        // Readers hold a shared lease. Skip busy, vanished, or recently used
        // entries and let a later publication try again.
        if let Ok(file) = fs::File::open(&path)
            && file.try_lock().is_ok()
            && let Some(meta) = locked_cache_metadata(&path, &file)
            && meta.modified().is_ok_and(|current| current == modified)
        {
            let _ = fs::remove_dir_all(&path);
        }
    }
}

fn fingerprints(dir: &Path, hot: bool) -> Option<String> {
    let mut records = String::new();
    for file in [
        Some(ARCHIVE),
        hot.then_some(HOT_BC),
        hot.then_some(HOT_FLAGS),
    ]
    .into_iter()
    .flatten()
    {
        // The archive includes libstd. Verify every byte without keeping a
        // second copy of the entire archive in the compiler's heap.
        let input = fs::File::open(dir.join(file)).ok()?;
        let reader = std::io::BufReader::with_capacity(128 * 1024, input);
        let (size, digest) = crate::util::sha256_reader(reader).ok()?;
        if size == 0 {
            return None;
        }
        records.push_str(&format!("{file} {size} {digest}\n"));
    }
    Some(records)
}

fn load_cached_runtime(
    cache_dir: &Path,
    hot: bool,
) -> Option<(RuntimeDir, String, String, String)> {
    let lease = cache_lease(cache_dir)?;
    let meta = fs::read_to_string(cache_dir.join("meta.txt")).ok()?;
    let mut lines = meta.lines();
    let triple = lines.next()?.to_owned();
    let data_layout = lines.next()?.to_owned();
    let native_libraries = lines.next()?.to_owned();
    if !lines.eq(fingerprints(cache_dir, hot)?.lines()) {
        return None;
    }
    validate_native_target(&triple, std::env::consts::OS, std::env::consts::ARCH).ok()?;
    let _ = lease.set_modified(SystemTime::now());
    let directory = RuntimeDir::Cached {
        path: cache_dir.to_path_buf(),
        _lease: lease,
    };
    Some((directory, triple, data_layout, native_libraries))
}

// Serialize publishers of a key, including repairs. A bounded set of lock
// files survives directory replacement; readers still lease the actual inode.
fn publisher_lock(root: &Path, key: &str) -> Option<fs::File> {
    fs::create_dir_all(root).ok()?;
    let file = fs::File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(root.join(format!(".build-{}", &key[..2])))
        .ok()?;
    file.lock().ok()?;
    Some(file)
}

pub fn prepare_runtime(source: &str) -> Result<Runtime, String> {
    prepare_runtime_for_target(
        source,
        false,
        RuntimeTarget::Mlir { library: false },
        &Rustc::probe(),
    )
}

/// One invocation's runtime compiler identity, shared by the artifact and runtime keys.
pub struct Rustc {
    bin: OsString,
    version: Option<Vec<u8>>,
    // Nonzero program profiles share the same optimized runtime and hot IR.
    program_opt: u8,
    sanitize: OsString,
}

impl Rustc {
    pub fn probe() -> Self {
        Self::probe_while(|| ()).0
    }

    pub fn probe_while<T>(work: impl FnOnce() -> T) -> (Self, T) {
        let bin = std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into());
        let child = Command::new(&bin)
            .args(["--version", "--verbose"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn();
        let result = work();
        let version = child
            .and_then(|child| child.wait_with_output())
            .ok()
            .filter(|o| o.status.success())
            .map(|o| o.stdout);
        let compiler = Self {
            bin,
            version,
            program_opt: 2,
            sanitize: std::env::var_os("VERO_SANITIZE").unwrap_or_default(),
        };
        (compiler, result)
    }

    pub fn with_program_opt(mut self, level: u8) -> Self {
        self.program_opt = level;
        self
    }
}

enum RuntimeTarget {
    Mlir { library: bool },
    DirectLlvm,
}

fn prepare_runtime_for_target(
    source: &str,
    gpu: bool,
    target: RuntimeTarget,
    compiler: &Rustc,
) -> Result<Runtime, String> {
    if !cfg!(all(
        target_pointer_width = "64",
        any(target_os = "macos", target_os = "linux"),
        any(target_arch = "aarch64", target_arch = "x86_64"),
    )) {
        return Err("native output requires macOS or Linux on AArch64 or x86-64".into());
    }
    let sources = [
        ("runtime.rs", source),
        ("runtime_hosted.rs", include_str!("runtime_hosted.rs")),
        (
            "runtime_hosted/atomic_write.rs",
            include_str!("runtime_hosted/atomic_write.rs"),
        ),
        (
            "runtime_hosted/dir_entries.rs",
            include_str!("runtime_hosted/dir_entries.rs"),
        ),
        ("runtime_sched.rs", include_str!("runtime_sched.rs")),
        ("runtime_sync.rs", include_str!("runtime_sync.rs")),
        ("runtime_text.rs", include_str!("runtime_text.rs")),
        ("runtime_gpu.rs", include_str!("runtime_gpu.rs")),
        (
            "runtime_retirement.rs",
            include_str!("runtime_retirement.rs"),
        ),
        ("gpu_abi.rs", include_str!("gpu_abi.rs")),
        ("runtime_cuda.rs", include_str!("runtime_cuda.rs")),
        ("runtime_vulkan.rs", include_str!("runtime_vulkan.rs")),
        ("runtime_net.rs", include_str!("runtime_net.rs")),
        ("runtime_net/poll.rs", include_str!("runtime_net/poll.rs")),
        (
            "runtime_net/socket.rs",
            include_str!("runtime_net/socket.rs"),
        ),
    ];
    let rustc_version = compiler.version.as_deref().ok_or_else(|| {
        toolchain_error(format!("cannot run rustc ({:?} --version)", compiler.bin))
    })?;
    // rustc --verbose includes its normalized host triple (including GNU vs
    // musl). Darwin also folds the deployment target into the emitted triple.
    let deployment = std::env::var_os("MACOSX_DEPLOYMENT_TARGET").unwrap_or_default();
    let library = matches!(target, RuntimeTarget::Mlir { library: true });
    // Direct LLVM links the archive, not extracted runtime bitcode.
    let hot = matches!(target, RuntimeTarget::Mlir { .. }) && compiler.program_opt != 0;
    let discover = |extract| match target {
        RuntimeTarget::Mlir { .. } => Tools::for_build(library, hot, extract),
        RuntimeTarget::DirectLlvm => llvm::discover_tools(),
    };
    let sanitize = compiler
        .sanitize
        .to_str()
        .ok_or("invalid VERO_SANITIZE")?
        .to_owned();
    // Length-prefix each input so source boundaries are part of the key.
    let gpu_asan = gpu && !library && sanitize.split(',').any(|s| s == "address");
    let mut hash_input = vec![u8::from(gpu), u8::from(hot), u8::from(gpu_asan)];
    for input in [
        rustc_version,
        deployment.as_encoded_bytes(),
        sanitize.as_bytes(),
    ]
    .into_iter()
    .chain(HOT_PASSES.iter().map(|arg| arg.as_bytes()))
    .chain(
        sources
            .iter()
            .flat_map(|(path, contents)| [path.as_bytes(), contents.as_bytes()]),
    ) {
        hash_input.extend_from_slice(&(input.len() as u64).to_le_bytes());
        hash_input.extend_from_slice(input);
    }
    let cache_root = std::env::temp_dir().join("vero-runtime-cache");
    let key = sha256_hex16(&hash_input);
    let cache_dir = cache_root.join(format!("v1-{key}"));
    let mut publisher = None;
    if crate::cache::enabled() {
        let mut cached = load_cached_runtime(&cache_dir, hot);
        if cached.is_none() {
            publisher = publisher_lock(&cache_root, &key);
            // A concurrent builder may have published while we were waiting.
            cached = load_cached_runtime(&cache_dir, hot);
        }
        if let Some((directory, triple, data_layout, native_libraries)) = cached {
            return Ok(Runtime {
                directory,
                tools: discover(false)?,
                sanitize,
                triple,
                data_layout,
                native_libraries,
            });
        }
        if publisher.is_some()
            && let Ok(file) = fs::File::open(&cache_dir)
            && file.lock().is_ok()
            && locked_cache_metadata(&cache_dir, &file).is_some()
        {
            let _ = fs::remove_dir_all(&cache_dir);
        }
    }
    let use_cache = publisher.is_some();
    let fallback_temp = std::env::temp_dir();
    let directory = TempDir::new(if use_cache && cache_root.is_dir() {
        &cache_root
    } else {
        &fallback_temp
    })
    .map_err(|error| format!("cannot create runtime staging directory: {error}"))?;
    let runtime_source = directory.path().join("runtime.rs");
    let runtime_ir = directory.path().join("vero_runtime.ll");
    for (path, contents) in sources {
        let path = directory.path().join(path);
        fs::create_dir_all(path.parent().unwrap())
            .map_err(|error| format!("cannot stage runtime sources: {error}"))?;
        write(&path, contents)?;
    }
    let mut rustc = Command::new(&compiler.bin);
    if gpu {
        rustc.args(["--cfg", "vero_gpu_runtime"]);
        if gpu_asan {
            rustc.args(["--cfg", "vero_gpu_asan"]);
        }
    }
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
        .arg(directory.path())
        .arg(&runtime_source)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| format!("cannot invoke runtime Rust compiler: {error}"))?;
    // Tool discovery does not depend on runtime artifacts. Always collect the
    // runtime child, even when discovery fails, before releasing staging.
    let tools = discover(hot);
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
    let native_libraries = if gpu && cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        format!("{native_libraries} -framework Metal -framework Foundation -lobjc")
    } else if gpu
        && cfg!(target_os = "linux")
        && !native_libraries.split_whitespace().any(|lib| lib == "-ldl")
    {
        format!("{native_libraries} -ldl")
    } else {
        native_libraries.to_owned()
    };
    let tools = tools?;
    if hot {
        // Module-level assembly (the scheduler's naked context switch) is
        // unconditionally imported even by --only-needed. Keep it exclusively
        // in the archive. Global DCE retains the selected roots and their full
        // private dependency graph, including constants used by Rust helpers.
        let ir: String = runtime_text
            .split_inclusive("\n\n")
            .filter(|block| !block.starts_with("module asm"))
            .collect();
        write(
            &directory.path().join(HOT_FLAGS),
            runtime_flags(&ir).as_deref().unwrap_or("link"),
        )?;
        write(&runtime_ir, &ir)?;
        execute(
            tools
                .command("opt")
                .args(HOT_PASSES)
                .arg(&runtime_ir)
                .arg("-o")
                .arg(directory.path().join(HOT_BC)),
            "hot runtime extraction",
        )?;
    }
    let _ = fs::remove_file(&runtime_ir);
    let publish = use_cache
        && fingerprints(directory.path(), hot).is_some_and(|records| {
            let meta = format!("{triple}\n{data_layout}\n{native_libraries}\n{records}");
            write(&directory.path().join("meta.txt"), &meta).is_ok()
        });
    let stored = if !publish {
        RuntimeDir::Temp(directory)
    } else if let Some(lease) = cache_lease(directory.path())
        && fs::rename(directory.path(), &cache_dir).is_ok()
    {
        let _ = lease.set_modified(SystemTime::now());
        prune_runtime_cache(&cache_root, &cache_dir);
        RuntimeDir::Cached {
            path: cache_dir,
            _lease: lease,
        }
    } else {
        RuntimeDir::Temp(directory)
    };
    Ok(Runtime {
        directory: stored,
        tools,
        sanitize,
        triple: triple.into(),
        data_layout: data_layout.into(),
        native_libraries,
    })
}

#[cfg(test)]
fn compile_mlir(
    runtime: &Runtime,
    mlir: &str,
    libraries: &[String],
    directory: &Path,
    library: bool,
) -> Result<PathBuf, String> {
    // Allocation-ledger probes interpose the allocator/free pair. Route raw
    // storage through the same refusal and ownership observer as zeroed storage.
    let mut mlir = mlir.to_owned();
    for (free, alloc) in [
        ("__test_dealloc", "__test_alloc_zeroed"),
        ("__probe_free", "__probe_alloc"),
    ] {
        if mlir.contains(free) {
            if mlir.contains(&format!("llvm.func @{alloc}(")) {
                mlir = mlir.replace("  llvm.func @__vero_alloc(i64, i64) -> !llvm.ptr\n", "");
            }
            mlir = mlir.replace("@__vero_alloc(", &format!("@{alloc}("));
        }
    }
    compile_with_ffi(runtime, &mlir, "", libraries, directory, library, 2)
}

/// Build in the caller's private staging directory; installation is its owner.
fn compile_with_ffi(
    runtime: &Runtime,
    mlir: &str,
    foreign_adapters: &str,
    libraries: &[String],
    directory: &Path,
    library: bool,
    program_opt: u8,
) -> Result<PathBuf, String> {
    let opt = format!("-O{program_opt}");
    let tools = &runtime.tools;
    // A static archive has no final Clang link; its external host owns that link.
    let sanitize = if library { "" } else { &runtime.sanitize };
    let address = sanitize.split(',').any(|name| name == "address");
    let clang = || {
        let mut command = tools.command("clang");
        command.arg(&opt).arg("-target").arg(&runtime.triple);
        if !sanitize.is_empty() {
            command
                .arg(format!("-fsanitize={sanitize}"))
                .arg("-fno-omit-frame-pointer");
        }
        command
    };
    let runtime_archive = runtime.directory.path().join(ARCHIVE);
    let source = directory.join("program.mlir");
    let translated = directory.join("program.ll");
    let executable = directory.join("program");
    write(&source, mlir)?;
    crate::util::time_phase("backend::mlir_translate", || {
        execute(
            tools
                .command("mlir-translate")
                .arg("--mlir-to-llvmir")
                .arg(&source)
                .arg("-o")
                .arg(&translated),
            "MLIR LLVM translator",
        )
    })?;
    let mut native = clang();
    let translated = if program_opt == 0 {
        if address {
            // Clang doesn't add ASan function attributes to IR inputs, and
            // -O0 skips LLVM's force-attribute pass. Mark the translated definitions.
            let ir =
                fs::read_to_string(&translated).map_err(|e| format!("cannot read LLVM IR: {e}"))?;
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
            write(&translated, &marked)?;
        }
        translated
    } else {
        if address {
            native.args(["-mllvm", "-force-attribute=sanitize_address"]);
        }
        let linked = directory.join("program.bc");
        // Keep public program/FFI symbols, never re-export archive definitions.
        crate::util::time_phase("backend::llvm_link", || {
            execute(
                tools
                    .command("llvm-link")
                    .args(["--internalize", "--only-needed"])
                    .arg(&translated)
                    .arg(runtime.directory.path().join(HOT_BC))
                    .arg("-o")
                    .arg(&linked),
                "hot runtime linker",
            )
        })?;
        linked
    };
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
        // Start with ordinary runtime archive members, then index the program object.
        let archive = directory.join("library.a");
        fs::copy(&runtime_archive, &archive)
            .map_err(|e| format!("cannot stage native runtime archive: {e}"))?;
        execute(
            tools
                .command("llvm-ar")
                .arg("rcs")
                .arg(&archive)
                .arg(&object)
                .args(adapters),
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
                .arg(&runtime_archive)
                .args(runtime.native_libraries.split_ascii_whitespace())
                .args(libraries.iter().map(|name| format!("-l{name}")))
                // Discard unreferenced runtime sections so compute/FFI-only
                // programs do not pull in hosted runtime objects they never use.
                .args(link_gc_args(&runtime.triple))
                .arg("-o")
                .arg(&executable),
            "native linker",
        )
    })?;
    Ok(executable)
}

// Preserve rustc's actual target settings (PIC, RtLibUseGOT, uwtable, ...)
// rather than guessing from the triple. LLVM concatenates repeated named
// metadata lists. Only transplant self-contained integer flags; leave more
// complex metadata or conflicting keys to the real linker.
fn runtime_flags(ir: &str) -> Option<String> {
    let (_, metadata) = ir.split_once("\n!llvm.module.flags = !{")?;
    let (ids, definitions) = metadata.split_once('}')?;
    let mut flags = String::new();
    for id in ids.split(", ") {
        let (_, value) = definitions.split_once(&format!("\n{id} = !{{i32 "))?;
        let value = value.lines().next()?;
        let (behavior, key_value) = value.split_once(", !\"")?;
        let (key, number) = key_value.split_once("\", i32 ")?;
        let number = number.strip_suffix('}')?.parse::<u32>().ok()?;
        if key.contains('"') {
            return None;
        }
        // LLVM's Min merge (notably PIC Level) treats an absent flag in
        // the destination as zero, not as the runtime's value.
        let merged = if behavior == "8" { 0 } else { number };
        flags.push_str(&format!("!{{i32 {behavior}, !\"{key}\", i32 {merged}}}\n"));
    }
    Some(flags)
}

fn standalone_ir(ir: &str, flags: &str) -> Option<String> {
    // Translation declares every primitive, even in CGUs with no uses.
    if flags == "link"
        || ir.lines().any(|line| {
            !line.starts_with("declare ")
                && line.split('@').skip(1).any(|reference| {
                    reference.starts_with("__vero_")
                        && HOT_ROOTS.split(',').any(|root| reference.starts_with(root))
                })
        })
    {
        return None;
    }
    let mut result = ir.to_owned();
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
    for (i, value) in flags.lines().enumerate() {
        let key = value.split('"').nth(1)?;
        if ir.contains(&format!("!\"{key}\"")) {
            return None;
        }
        let id = first + i;
        result.push_str(&format!(
            "\n!llvm.module.flags = !{{!{id}}}\n!{id} = {value}\n"
        ));
    }
    Some(result)
}

fn compile_cgu_object(
    runtime: &Runtime,
    stem: &str,
    mlir: &str,
    directory: &Path,
    program_opt: u8,
) -> Result<PathBuf, String> {
    let opt = format!("-O{program_opt}");
    let tools = &runtime.tools;
    let sanitize = &runtime.sanitize;
    let address = sanitize.split(',').any(|name| name == "address");
    let source = directory.join(format!("{stem}.mlir"));
    let translated = directory.join(format!("{stem}.ll"));
    let object = directory.join(format!("{stem}.o"));
    write(&source, mlir)?;
    execute(
        tools
            .command("mlir-translate")
            .arg("--mlir-to-llvmir")
            .arg(&source)
            .arg("-o")
            .arg(&translated),
        "MLIR LLVM translator",
    )?;
    let mut native = tools.command("clang");
    native.arg(&opt).arg("-target").arg(&runtime.triple);
    if !sanitize.is_empty() {
        native
            .arg(format!("-fsanitize={sanitize}"))
            .arg("-fno-omit-frame-pointer");
    }
    let translated = if program_opt == 0 {
        if address {
            let ir =
                fs::read_to_string(&translated).map_err(|e| format!("cannot read LLVM IR: {e}"))?;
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
            write(&translated, &marked)?;
        }
        translated
    } else {
        if address {
            native.args(["-mllvm", "-force-attribute=sanitize_address"]);
        }
        let ir =
            fs::read_to_string(&translated).map_err(|e| format!("cannot read LLVM IR: {e}"))?;
        let flags = fs::read_to_string(runtime.directory.path().join(HOT_FLAGS))
            .map_err(|e| format!("cannot read runtime flags: {e}"))?;
        if let Some(standalone) = standalone_ir(&ir, &flags) {
            write(&translated, &standalone)?;
            translated
        } else {
            let linked = directory.join(format!("{stem}.bc"));
            execute(
                tools
                    .command("llvm-link")
                    .args(["--internalize", "--only-needed"])
                    .arg(&translated)
                    .arg(runtime.directory.path().join(HOT_BC))
                    .arg("-o")
                    .arg(&linked),
                "hot runtime linker",
            )?;
            linked
        }
    };
    execute(
        native.arg("-c").arg(&translated).arg("-o").arg(&object),
        "native object compiler",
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
    cache: Option<&crate::cache::Native<'_>>,
) -> Result<PathBuf, String> {
    let tools = &runtime.tools;
    let sanitize = &runtime.sanitize;
    let runtime_archive = runtime.directory.path().join(ARCHIVE);
    let executable = directory.join("program");

    let mut objects = vec![PathBuf::new(); units.len()];
    let mut misses: Vec<(usize, &str, &str, Option<String>)> = Vec::new();
    let mut hits = 0usize;
    for (i, (stem, mlir, mlir_hash)) in units.iter().enumerate() {
        let dest = directory.join(format!("{stem}.o"));
        if let Some(cache) = cache {
            let key = cache.cgu_key(mlir_hash);
            if cache.cgu_lookup(&key, &dest) {
                objects[i] = dest;
                hits += 1;
                continue;
            }
            misses.push((i, stem.as_str(), mlir.as_str(), Some(key)));
        } else {
            misses.push((i, stem.as_str(), mlir.as_str(), None));
        }
    }

    if crate::util::timings_enabled() {
        eprintln!(
            "[vero-timing] {:<28} {} hits, {} misses (total {} CGUs)",
            "backend::cgu_cache",
            hits,
            misses.len(),
            units.len()
        );
    }

    let compiled: Vec<(usize, Result<PathBuf, String>, Option<String>)> =
        crate::util::time_phase("backend::cgu_compile", || {
            if misses.len() <= 1 {
                misses
                    .into_iter()
                    .map(|(i, stem, mlir, key)| {
                        let res = compile_cgu_object(runtime, stem, mlir, directory, program_opt);
                        (i, res, key)
                    })
                    .collect()
            } else {
                std::thread::scope(|scope| {
                    let handles: Vec<_> = misses
                        .into_iter()
                        .map(|(i, stem, mlir, key)| {
                            scope.spawn(move || {
                                let res =
                                    compile_cgu_object(runtime, stem, mlir, directory, program_opt);
                                (i, res, key)
                            })
                        })
                        .collect();
                    handles
                        .into_iter()
                        .map(|h| h.join().expect("CGU compiler thread panicked"))
                        .collect()
                })
            }
        });

    for (i, res, key) in compiled {
        let obj = res?;
        if let (Some(cache), Some(key)) = (cache, key) {
            cache.cgu_store(&key, &obj);
        }
        objects[i] = obj;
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
            .arg(&runtime.triple);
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
            &runtime.triple,
            sanitize,
            &objects,
            adapters.as_deref(),
            &runtime_archive,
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
    );
    let encoded = serde_json::to_vec(&key_material).ok()?;
    let hash = sha256_hex16(&encoded);
    let root = std::env::temp_dir().join("vero-runtime-cache");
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

fn can_direct_link(native_libraries: &str, libraries: &[String]) -> bool {
    let native_ok = native_libraries
        .split_ascii_whitespace()
        .all(|arg| !arg.starts_with("-Wl,"));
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
    runtime_archive: &Path,
    native_libraries: &str,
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
            .arg(runtime_archive);
        for arg in native_libraries.split_ascii_whitespace() {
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
            .arg(runtime_archive)
            .args(native_libraries.split_ascii_whitespace())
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
fn split_units(root: &Path, input: &Path, runtime: Option<&Runtime>) -> Vec<(String, String)> {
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
    let entry = mlir::Entry::Executable(native.checked.entry.unwrap());
    mlir::lower_cgus_with_ffi(
        &native,
        &sources,
        entry,
        runtime.map_or("", Runtime::triple),
        runtime.map_or("", Runtime::data_layout),
        runtime.is_some(),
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
    let has_import = |inline_leaves| {
        mlir::lower_cgus_with_ffi(
            &native,
            &sources,
            mlir::Entry::Executable(entry_id),
            "",
            "",
            inline_leaves,
        )
        .unwrap()
        .0
        .iter()
        .any(|(_, ir)| {
            ir.lines().any(|line| {
                line.contains("llvm.func available_externally")
                    && line.contains(": i8)")
                    && line.contains("-> i64")
            })
        })
    };
    assert!(!has_import(false));
    assert!(has_import(true));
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
            .filter(|line| line.contains("llvm.func available_externally"))
            .collect();
        imports
            .iter()
            .any(|line| line.contains(": i8)") && line.contains("-> i64"))
            && imports
                .iter()
                .any(|line| line.contains(": i64, %arg1: i64)") && line.contains("-> i64"))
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
        line.contains("llvm.func available_externally")
            && line.contains("alwaysinline")
            && line.contains("!llvm.array<32 x i1>")
    })));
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
    assert!(can_direct_link("-lSystem -liconv -lm", &["z".to_owned()]));
    assert!(!can_direct_link("-Wl,-rpath,/tmp -lm", &[]));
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

const LLVM_TOOLS: [&str; 5] = ["mlir-translate", "llvm-link", "opt", "clang", "llvm-ar"];

fn toolchain_error(reason: String) -> String {
    format!(
        "{reason}. Native builds require rustc and LLVM 23 ({}). Set LLVM_BIN_DIR=/path/to/llvm-23/bin and put rustc on PATH or set RUSTC.",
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
        Self::for_build(true, true, true)
    }

    fn for_build(library: bool, hot: bool, extract: bool) -> Result<Self, String> {
        let required = LLVM_TOOLS
            .into_iter()
            .filter(|name| match *name {
                "opt" => extract,
                "llvm-link" => hot,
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
    let root = std::env::temp_dir().join("vero-runtime-cache");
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
pub(crate) fn native_cache_inputs(compiler: &Rustc) -> Option<impl Serialize> {
    let rustc = (
        stamp(resolve(Path::new(&compiler.bin))?)?,
        compiler.version.as_ref()?,
    );
    let tools: Vec<_> = llvm_directories()
        .into_iter()
        .map(|directory| {
            let tools = Tools { directory };
            LLVM_TOOLS.map(|name| resolve(&tools.program(name)).and_then(stamp))
        })
        .collect();
    let env = [
        "PATH",
        "LLVM_BIN_DIR",
        "RUSTC",
        "RUSTUP_TOOLCHAIN",
        "SDKROOT",
        "DEVELOPER_DIR",
        "MACOSX_DEPLOYMENT_TARGET",
        "LIBRARY_PATH",
        "CPATH",
        "C_INCLUDE_PATH",
    ]
    .map(|name| std::env::var_os(name).map(|value| value.as_encoded_bytes().to_vec()));
    Some((
        rustc,
        tools,
        env,
        compiler.program_opt,
        compiler.sanitize.as_encoded_bytes(),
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
    entry: mlir::Entry<'_>,
    directory: &Path,
    compiler: &Rustc,
    cache: Option<&crate::cache::Native<'_>>,
) -> DiagnosticResult<PathBuf> {
    let library = matches!(entry, mlir::Entry::Library);
    let mono = crate::util::time_phase("lower::specialize", || {
        crate::lower::specialize_for_artifact(program, library)
    })?;
    let gpu = mono.checked.gpu.compute_runtime || !mono.checked.gpu.types.is_empty();
    let runtime = crate::util::time_phase("backend::prepare_runtime", || {
        prepare_runtime_for_target(
            include_str!("runtime.rs"),
            gpu,
            RuntimeTarget::Mlir { library },
            compiler,
        )
        .map_err(native_error)
    })?;
    let mono_entry = match entry {
        mlir::Entry::Executable(_) => {
            mlir::Entry::Executable(mono.checked.entry.expect("monomorphized entry point"))
        }
        mlir::Entry::Library => mlir::Entry::Library,
        mlir::Entry::Tests(tests) => mlir::Entry::Tests(tests),
    };
    let (units, foreign_adapters) = crate::util::time_phase("backend::mlir_emit", || {
        if compiler.program_opt >= 2 {
            let (text, c_source) = mlir::lower_with_ffi(
                &mono,
                sources,
                mono_entry,
                runtime.triple(),
                runtime.data_layout(),
            )?;
            Ok((vec![("program".into(), text)], c_source))
        } else {
            mlir::lower_cgus_with_ffi(
                &mono,
                sources,
                mono_entry,
                runtime.triple(),
                runtime.data_layout(),
                compiler.program_opt > 0,
            )
        }
    })?;
    let units_with_hashes: Vec<(String, String, String)> = units
        .into_iter()
        .map(|(stem, text)| {
            let hash = sha256_hex(text.as_bytes());
            (stem, text, hash)
        })
        .collect();
    let compile = || {
        if units_with_hashes.len() == 1 {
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
                cache,
            )
            .map_err(native_error)
        }
    };
    let Some(cache) = cache else { return compile() };
    // Compare the actual optimizer and linker inputs, not the checked API.
    // MLIR includes the target layout and any observable source locations.
    let unit_hashes: Vec<(&str, &str)> = units_with_hashes
        .iter()
        .map(|(stem, _, hash)| (stem.as_str(), hash.as_str()))
        .collect();
    let inputs = (
        gpu,
        &runtime.native_libraries,
        libraries,
        unit_hashes,
        sha256_hex(foreign_adapters.as_bytes()),
    );
    let staged = directory.join(if library { "library.a" } else { "program" });
    cache.reuse_or_compile(!library, &inputs, staged, compile)
}

pub fn emit_mlir(program: &CheckedProgram, sources: &SourceMap) -> DiagnosticResult<String> {
    let mono = crate::lower::specialize(program)?;
    let entry = mono
        .checked
        .entry
        .map_or(mlir::Entry::Library, mlir::Entry::Executable);
    mlir::lower(&mono, sources, entry, "", "")
}

pub fn build(
    program: &CheckedProgram,
    sources: &SourceMap,
    libraries: &[String],
    output: &Path,
) -> DiagnosticResult<()> {
    build_with_artifact(program, sources, libraries, output, &Rustc::probe(), None)
}

pub fn build_with_artifact(
    program: &CheckedProgram,
    sources: &SourceMap,
    libraries: &[String],
    output: &Path,
    compiler: &Rustc,
    cache: Option<&crate::cache::Native<'_>>,
) -> DiagnosticResult<()> {
    let parent = output
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    fs::create_dir_all(parent)
        .map_err(|error| native_error(format!("cannot create {}: {error}", parent.display())))?;
    let directory = staging(parent)?;
    let entry = program
        .entry
        .map_or(mlir::Entry::Library, mlir::Entry::Executable);
    let staged = native(
        program,
        sources,
        libraries,
        entry,
        directory.path(),
        compiler,
        cache,
    )?;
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
        &Rustc::probe(),
        None,
    )
}

pub fn run_with_artifact(
    program: &CheckedProgram,
    sources: &SourceMap,
    libraries: &[String],
    arguments: &[OsString],
    compiler: &Rustc,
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
        mlir::Entry::Executable(entry),
        directory.path(),
        compiler,
        cache,
    )?;
    run_artifact(&executable, arguments)
}

pub fn run_artifact(executable: &Path, arguments: &[OsString]) -> DiagnosticResult<u8> {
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
    compiler: &Rustc,
    cache: Option<&crate::cache::Native<'_>>,
) -> DiagnosticResult<PathBuf> {
    native(
        program,
        sources,
        libraries,
        mlir::Entry::Tests(tests),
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
    compiler: &Rustc,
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

#[cfg(all(test, unix))]
mod runtime_cache_tests {
    use super::*;
    use std::time::{Duration, UNIX_EPOCH};

    fn entry(root: &Path, name: &str, seconds: u64) -> PathBuf {
        let path = root.join(name);
        fs::create_dir(&path).unwrap();
        fs::write(path.join("libvero_runtime.a"), b"archive").unwrap();
        fs::File::open(&path)
            .unwrap()
            .set_modified(UNIX_EPOCH + Duration::from_secs(seconds))
            .unwrap();
        path
    }

    #[test]
    fn unchanged_tools_are_probed_once_and_replacements_are_revalidated() {
        use std::os::unix::fs::PermissionsExt;
        let temp = TempDir::new(&std::env::temp_dir()).unwrap();
        let tool = temp.path().join("mlir-translate");
        let install = |major, time| {
            fs::write(
                &tool,
                format!("#!/bin/sh\necho probe >> \"$0.log\"\necho 'LLVM version {major}.0'\n"),
            )
            .unwrap();
            fs::set_permissions(&tool, fs::Permissions::from_mode(0o755)).unwrap();
            fs::File::open(&tool)
                .unwrap()
                .set_modified(UNIX_EPOCH + Duration::from_secs(time))
                .unwrap();
        };
        let validate = || {
            Tools {
                directory: Some(temp.path().into()),
            }
            .validated(&["mlir-translate"])
        };
        install(23, 1);
        let (record, _) = version_record(&Command::new(&tool), "mlir-translate").unwrap();
        fs::create_dir_all(record.parent().unwrap()).unwrap();
        validate().unwrap();
        validate().unwrap();
        assert_eq!(
            fs::read_to_string(tool.with_extension("log")).unwrap(),
            "probe\n"
        );
        install(22, 2); // changed mtime, same size
        assert!(matches!(validate(), Err(message) if message.contains("22.0")));
        install(100, 1); // original mtime, changed size
        assert!(matches!(validate(), Err(message) if message.contains("100.0")));
        fs::remove_file(record).unwrap();
    }

    #[test]
    fn prunes_older_entries_but_keeps_the_active_entry_and_unrelated_paths() {
        let temp = TempDir::new(&std::env::temp_dir()).unwrap();
        let root = temp.path();
        let active = entry(root, "v1-active", 1);
        let old = entry(root, "v1-old", 2);
        let older = entry(root, "v1-older", 1);
        let newest = ["v1-d", "v1-b", "v1-c", "v1-a"]
            .map(|name| entry(root, name, 3 + u64::from(name.as_bytes()[3] - b'a')));
        let staging = entry(root, "vero-staging", 1);
        let other_version = entry(root, "v2-other", 1);
        let file = root.join("v1-file");
        fs::write(&file, b"unrelated").unwrap();

        prune_runtime_cache(root, &active);

        assert!(!old.exists());
        assert!(!older.exists());
        for path in newest.into_iter().chain([active, staging, other_version]) {
            assert_eq!(
                fs::read(path.join("libvero_runtime.a")).unwrap(),
                b"archive"
            );
        }
        assert_eq!(fs::read(file).unwrap(), b"unrelated");
    }

    #[test]
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    fn cache_hit_refreshes_directory_mtime() {
        let temp = TempDir::new(&std::env::temp_dir()).unwrap();
        let path = entry(temp.path(), "v1-hit", 1);
        let os = if cfg!(target_os = "macos") {
            "darwin"
        } else {
            "linux"
        };
        let triple = format!("{}-unknown-{os}", std::env::consts::ARCH);
        fs::write(path.join(HOT_BC), b"ir").unwrap();
        fs::write(path.join(HOT_FLAGS), b"link").unwrap();
        let records = fingerprints(&path, true).unwrap();
        fs::write(
            path.join("meta.txt"),
            format!("{triple}\nlayout\nlibs\n{records}"),
        )
        .unwrap();
        let before = UNIX_EPOCH + Duration::from_secs(1);
        fs::File::open(&path).unwrap().set_modified(before).unwrap();

        assert!(load_cached_runtime(&path, true).is_some());
        assert!(fs::metadata(path).unwrap().modified().unwrap() > before);
    }

    #[test]
    fn skips_entries_with_a_reader_lease() {
        let temp = TempDir::new(&std::env::temp_dir()).unwrap();
        let root = temp.path();
        let busy = entry(root, "v1-busy", 1);
        let lease = cache_lease(&busy).unwrap();
        for n in 2..=4 {
            entry(root, &format!("v1-{n}"), n);
        }
        let active = entry(root, "v1-active", 5);

        prune_runtime_cache(root, &active);
        assert!(busy.join("libvero_runtime.a").is_file());

        // Other tests can spawn children that briefly inherit the descriptor
        // between fork and exec. Explicitly release the test's shared lock.
        lease.unlock().unwrap();
        prune_runtime_cache(root, &active);
        assert!(!busy.exists());
    }
}
