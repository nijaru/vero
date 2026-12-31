//! The producer owns the target layout, export index and archive dependency graph.
use super::{Tools, validate_native_target};
use crate::util::sha256_hex;
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};
use std::env;
use std::fs;
use std::path::{Path, PathBuf};

pub struct NativeOptions {
    pub program_opt: u8,
    pub(super) o2_mode: super::O2Mode,
    sysroot: std::sync::OnceLock<Result<Sysroot, String>>,
    ordinary: std::sync::OnceLock<Result<Sysroot, String>>,
}

impl NativeOptions {
    pub fn new(program_opt: u8) -> Self {
        Self {
            program_opt,
            o2_mode: super::O2Mode::requested(program_opt),
            sysroot: Default::default(),
            ordinary: Default::default(),
        }
    }

    pub(super) fn target(&self, library: bool) -> Result<&Sysroot, String> {
        // External C consumers do not supply a sanitizer runtime.
        let result = if library {
            self.ordinary.get_or_init(|| Sysroot::for_sanitizer(""))
        } else {
            self.sysroot.get_or_init(Sysroot::discover)
        };
        result.as_ref().map_err(Clone::clone)
    }

    pub(crate) fn verify_artifacts(&self, library: bool, files: &[String]) -> Result<(), String> {
        self.target(library)?.verify_artifacts(files)
    }
}

#[derive(Deserialize)]
struct Manifest {
    format: u32,
    runtime_abi: String,
    compiler_contract: String,
    target: String,
    llvm_triple: String,
    data_layout: String,
    llvm_version: u32,
    sanitize: String,
    producer_key: String,
    features: Vec<String>,
    components: BTreeMap<String, Component>,
    hot: Hot,
}

#[derive(Deserialize)]
struct Artifact {
    artifact: String,
    checksum: String,
    exports: Vec<String>,
}

#[derive(Deserialize)]
struct Component {
    #[serde(flatten)]
    file: Artifact,
    requires: Vec<String>,
    native_libraries: Vec<String>,
}

#[derive(Deserialize)]
// Native archives own all public definitions. Optimized units import only
// the referenced closure; even unoptimized units need the target flags.
struct Hot {
    #[serde(flatten)]
    file: Artifact,
    module_flags: Vec<String>,
}

pub(super) struct Sysroot {
    directory: PathBuf,
    manifest: Manifest,
    pub identity: String,
}

pub(super) struct Runtime<'a> {
    pub tools: Tools,
    pub triple: &'a str,
    pub sanitize: &'a str,
    pub archives: Vec<PathBuf>,
    pub native_libraries: Vec<String>,
    pub hot: Option<PathBuf>,
    pub flags: &'a [String],
    hot_exports: &'a [String],
}

impl Runtime<'_> {
    pub fn is_hot_export(&self, name: &str) -> bool {
        self.hot_exports.iter().any(|e| e == name)
    }

    pub fn imports_hot(&self, ir: &str) -> bool {
        self.hot.is_some() && references(ir).any(|s| self.is_hot_export(s))
    }
}

// Only uses (including address-taken
// functions) count. Ignore string literals, e.g. diagnostic and shader data.
pub(super) fn references(ir: &str) -> impl Iterator<Item = &str> {
    ir.lines()
        .map(str::trim_start)
        .filter(|line| !line.starts_with("declare "))
        .flat_map(|line| line.split('"').next().unwrap().split('@').skip(1))
        // C adapters and cross-unit Vero functions are program symbols.
        .filter(|s| {
            s.starts_with("__vero_") && !s.starts_with("__vero_c_") && !s.starts_with("__vero_f_")
        })
        .map(|s| {
            s.split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
                .next()
                .unwrap()
        })
}

fn root() -> Result<PathBuf, String> {
    if let Some(path) = env::var_os("VERO_SYSROOT") {
        return Ok(path.into());
    }
    let exe = env::current_exe().map_err(|e| e.to_string())?;
    let bin = exe
        .parent()
        .ok_or("cannot locate Vero executable directory")?;
    let installed = bin.join("../lib/vero");
    if installed.exists() {
        return Ok(installed);
    }
    // Never fall back from an installed bin/vero, even inside the checkout.
    // Canonicalize both sides: target/ may be a symlink to a shared build cache.
    let target = Path::new(env!("CARGO_MANIFEST_DIR")).join("target");
    let dev = env::var_os("CARGO_TARGET_DIR").map_or_else(|| target.clone(), PathBuf::from);
    if !bin.ends_with("bin")
        && (cfg!(test)
            || dev
                .canonicalize()
                .is_ok_and(|dir| bin.canonicalize().is_ok_and(|bin| bin.starts_with(dir))))
    {
        return Ok(target.join("vero-sysroot"));
    }
    Ok(installed)
}

// LLVM 23's supported host layouts. Address spaces 270/271 are deliberately
// 32-bit; the default address space is 64-bit even when p0 is omitted.
fn compatible_layout(layout: &str) -> bool {
    let expected = match env!("VERO_TARGET") {
        "aarch64-apple-darwin" => {
            "e-m:o-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-n32:64-S128-Fn32"
        }
        "x86_64-apple-darwin" => {
            "e-m:o-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128"
        }
        "x86_64-unknown-linux-gnu" | "x86_64-pc-linux-gnu" => {
            "e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128"
        }
        "aarch64-unknown-linux-gnu" => {
            "e-m:e-p270:32:32-p271:32:32-p272:64:64-i8:8:32-i16:16:32-i64:64-i128:128-n32:64-S128-Fn32"
        }
        _ => return false,
    };
    let mut explicit = false;
    layout
        .split('-')
        .filter(|part| {
            if !explicit && matches!(*part, "p:64:64" | "p0:64:64") {
                explicit = true;
                false
            } else {
                true
            }
        })
        .eq(expected.split('-'))
}

fn repair(reason: impl std::fmt::Display) -> String {
    format!(
        "Vero sysroot: {reason}. Reinstall Vero or run python3 scripts/build_sysroot.py --out target/vero-sysroot (use --sanitize for sanitizer builds). Check VERO_SYSROOT."
    )
}

impl Sysroot {
    #[cfg(test)]
    pub(super) fn qualification() -> Result<Self, String> {
        Self::load(
            root()?
                .join("targets")
                .join(env!("VERO_TARGET"))
                .join("qualification"),
            "",
            true,
        )
    }

    pub(super) fn discover() -> Result<Self, String> {
        Self::for_sanitizer(&env::var("VERO_SANITIZE").unwrap_or_default())
    }

    fn for_sanitizer(sanitize: &str) -> Result<Self, String> {
        let mut directory = root()
            .map_err(repair)?
            .join("targets")
            .join(env!("VERO_TARGET"));
        if !sanitize.is_empty() {
            if !sanitize
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b',' | b'-'))
            {
                return Err(repair("invalid sanitizer name"));
            }
            directory = directory.join("sanitizers").join(sanitize);
        }
        Self::load(directory, sanitize, false)
    }

    fn load(directory: PathBuf, sanitize: &str, qualification: bool) -> Result<Self, String> {
        let path = directory.join("manifest.json");
        let bytes = fs::read(&path).map_err(|e| repair(format!("{}: {e}", path.display())))?;
        let mut manifest: Manifest = serde_json::from_slice(&bytes)
            .map_err(|e| repair(format!("{}: {e}", path.display())))?;
        let m = &manifest;
        for (field, valid) in [
            ("format", m.format == 1),
            ("runtime_abi", m.runtime_abi == "1"),
            // Earlier runtimes lack cooperative checkpoints and allow only
            // one readiness registration per socket, not one per direction.
            ("compiler_contract", m.compiler_contract == "3"),
            ("target", m.target == env!("VERO_TARGET")),
            ("llvm_version", m.llvm_version == 23),
            ("sanitize", m.sanitize == sanitize),
            (
                "features",
                if qualification {
                    m.features == ["qualification"]
                } else {
                    m.features.is_empty()
                },
            ),
            ("data_layout", compatible_layout(&m.data_layout)),
            (
                "producer_key",
                m.producer_key.len() == 64
                    && m.producer_key
                        .bytes()
                        .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')),
            ),
        ] {
            if !valid {
                return Err(repair(format!(
                    "incompatible {field} in {}",
                    path.display()
                )));
            }
        }
        validate_native_target(&m.llvm_triple, env::consts::OS, env::consts::ARCH)
            .map_err(repair)?;
        // A versioned -target overrides Clang's deployment environment. Keep
        // the archive's ABI but let callers target a newer macOS deployment.
        if let Some((arch, _)) = m.llvm_triple.split_once("-apple-macosx")
            && let Ok(version) = env::var("MACOSX_DEPLOYMENT_TARGET")
            && !version.is_empty()
        {
            if !version.split('.').all(|part| part.parse::<u32>().is_ok()) {
                return Err("invalid MACOSX_DEPLOYMENT_TARGET".into());
            }
            manifest.llvm_triple = format!("{arch}-apple-macosx{version}");
        }
        Ok(Self {
            directory,
            manifest,
            identity: sha256_hex(&bytes),
        })
    }

    pub fn triple(&self) -> &str {
        &self.manifest.llvm_triple
    }
    pub fn data_layout(&self) -> &str {
        &self.manifest.data_layout
    }

    fn verify(&self, file: &Artifact, expected: &str) -> Result<PathBuf, String> {
        if file.artifact != expected {
            return Err(repair(format!("invalid artifact for {expected}")));
        }
        let path = self.directory.join(expected);
        let (_, digest) = fs::File::open(&path)
            .and_then(|f| crate::util::sha256_reader(std::io::BufReader::new(f)))
            .map_err(|e| repair(format!("{}: {e}", path.display())))?;
        if digest != file.checksum {
            return Err(repair(format!("checksum mismatch for {}", path.display())));
        }
        Ok(path)
    }

    fn verify_artifacts(&self, files: &[String]) -> Result<(), String> {
        if !files.iter().any(|name| name == "core.a") {
            return Err(repair("missing cached core archive"));
        }
        for name in files {
            let file = if name == "hot.bc" {
                &self.manifest.hot.file
            } else {
                &name
                    .strip_suffix(".a")
                    .and_then(|key| self.manifest.components.get(key))
                    .ok_or_else(|| repair(format!("unknown cached artifact {name}")))?
                    .file
            };
            self.verify(file, name)?;
        }
        Ok(())
    }

    pub fn select<'i>(
        &self,
        units: impl IntoIterator<Item = &'i str>,
        opt: u8,
        library: bool,
    ) -> Result<Runtime<'_>, String> {
        let m = &self.manifest;
        let symbols: BTreeSet<_> = units.into_iter().flat_map(references).collect();
        let mut roots = BTreeSet::from(["core"]);
        let mut owners = BTreeMap::new();
        for (name, component) in &m.components {
            for symbol in &component.file.exports {
                if owners.insert(symbol.as_str(), name.as_str()).is_some() {
                    return Err(repair(format!("duplicate export {symbol}")));
                }
            }
        }
        for symbol in &symbols {
            roots.insert(
                *owners
                    .get(symbol)
                    .ok_or_else(|| repair(format!("no component exports {symbol}")))?,
            );
        }
        let mut order = Vec::new();
        for name in roots {
            self.visit(name, &mut Vec::new(), &mut order)?;
        }
        let std = order
            .iter()
            .any(|n| matches!(*n, "hosted" | "tasks" | "gpu" | "net" | "test"));
        if order.contains(&"rust-support") != std {
            return Err(repair("invalid rust-support dependency"));
        }
        let mut archives = Vec::new();
        let mut native_libraries = Vec::new();
        let mut seen = BTreeSet::new();
        for name in order.into_iter().rev() {
            let component = &m.components[name];
            archives.push(self.verify(&component.file, &format!("{name}.a"))?);
            let mut args = component.native_libraries.iter();
            while let Some(arg) = args.next() {
                let value = if arg == "-framework" {
                    Some(
                        args.next()
                            .ok_or_else(|| repair("missing framework name"))?,
                    )
                } else {
                    None
                };
                if seen.insert((arg, value)) {
                    native_libraries.push(arg.clone());
                    native_libraries.extend(value.cloned());
                }
            }
        }
        // LLVM can lower math intrinsics to libcalls even in a core-only program.
        if self.triple().contains("linux") && !native_libraries.iter().any(|arg| arg == "-lm") {
            native_libraries.push("-lm".into());
        }
        let hot = (opt > 0
            && m.hot
                .file
                .exports
                .iter()
                .any(|s| symbols.contains(s.as_str())))
        .then(|| self.verify(&m.hot.file, "hot.bc"))
        .transpose()?;
        crate::util::timing(|t| {
            t.sysroot_components = archives
                .iter()
                .chain(&hot)
                .map(|path| path.file_name().unwrap().to_string_lossy().into_owned())
                .collect();
        });
        let tools = Tools::for_build(library, hot.as_ref().map(|_| opt))?;
        Ok(Runtime {
            tools,
            triple: self.triple(),
            sanitize: &m.sanitize,
            archives,
            native_libraries,
            hot,
            flags: &m.hot.module_flags,
            hot_exports: &m.hot.file.exports,
        })
    }

    // Reverse postorder places each consumer before its dependencies on ELF.
    fn visit<'a>(
        &'a self,
        name: &'a str,
        stack: &mut Vec<&'a str>,
        order: &mut Vec<&'a str>,
    ) -> Result<(), String> {
        if order.contains(&name) {
            return Ok(());
        }
        if stack.contains(&name) {
            return Err(repair("cyclic runtime dependencies"));
        }
        let component = self
            .manifest
            .components
            .get(name)
            .ok_or_else(|| repair(format!("missing component {name}")))?;
        stack.push(name);
        for dep in &component.requires {
            self.visit(dep, stack, order)?;
        }
        stack.pop();
        order.push(name);
        Ok(())
    }
}
