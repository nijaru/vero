// In development a compiler can change without a Cargo version or schema bump.
// Invalidate semantic and native results from older compiler revisions.
#[allow(dead_code)]
#[path = "src/util.rs"]
mod util;

use std::fs;
use std::path::{Path, PathBuf};

fn files(path: &Path, out: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(path).unwrap() {
        let entry = entry.unwrap();
        if entry.file_type().unwrap().is_dir() {
            files(&entry.path(), out);
        } else {
            out.push(entry.path());
        }
    }
}

fn main() {
    println!(
        "cargo:rustc-env=VERO_TARGET={}",
        std::env::var("TARGET").unwrap()
    );
    println!("cargo:rustc-check-cfg=cfg(candidate_facts)");
    println!("cargo:rerun-if-changed=src");
    let mut inputs: Vec<PathBuf> =
        vec!["Cargo.toml".into(), "Cargo.lock".into(), "build.rs".into()];
    for path in &inputs {
        println!("cargo:rerun-if-changed={}", path.display());
    }
    files(Path::new("src"), &mut inputs);
    for entry in fs::read_dir("stdlib").unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_some_and(|ext| ext == "vro") {
            println!("cargo:rerun-if-changed={}", path.display());
            inputs.push(path);
        }
    }
    inputs.sort_unstable();
    let mut manifest = String::new();
    for path in inputs {
        use std::fmt::Write;
        writeln!(
            manifest,
            "{} {:?}",
            util::sha256_hex(&fs::read(&path).unwrap()),
            path
        )
        .unwrap();
    }
    println!(
        "cargo:rustc-env=VERO_COMPILER_FINGERPRINT={}",
        util::sha256_hex(manifest.as_bytes())
    );
}
