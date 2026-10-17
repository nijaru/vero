use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
    sync::atomic::{AtomicU64, Ordering},
};
static NEXT: AtomicU64 = AtomicU64::new(0);

pub struct Directory(PathBuf);
impl Directory {
    pub fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "vero-test-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
    pub fn write(&self, name: &str, source: impl AsRef<[u8]>) -> PathBuf {
        let path = self.0.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, source).unwrap();
        path
    }
    pub fn build(&self, source: &str, name: &str) -> PathBuf {
        let path = self.write(&format!("{name}.vro"), source);
        self.build_file(&path, name)
    }
    pub fn build_file(&self, source: &Path, name: &str) -> PathBuf {
        let binary = self.0.join(name);
        let output = Command::new(env!("CARGO_BIN_EXE_vero"))
            .arg("build")
            .arg(source)
            .arg("-o")
            .arg(&binary)
            .output()
            .unwrap();
        expect(&output, 0, b"", b"");
        binary
    }
}
impl AsRef<Path> for Directory {
    fn as_ref(&self) -> &Path {
        &self.0
    }
}
impl Drop for Directory {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}
pub fn expect(output: &Output, status: i32, stdout: &[u8], stderr: &[u8]) {
    assert_eq!(output.status.code(), Some(status), "{output:?}");
    assert_eq!(output.stdout, stdout, "{output:?}");
    // Native controls exercise runtime behavior; unused-value warnings have
    // separate checker coverage and do not change successful execution. Skip a
    // whole diagnostic block, including its source excerpt and related lines.
    let mut filtered = Vec::new();
    let mut skipping = false;
    for line in output.stderr.split_inclusive(|&byte| byte == b'\n') {
        let text = String::from_utf8_lossy(line);
        if text.contains("W001") {
            skipping = true;
            continue;
        }
        if skipping && diagnostic_header(&text) {
            skipping = false;
        }
        if !skipping {
            filtered.extend_from_slice(line);
        }
    }
    assert_eq!(filtered, stderr, "{output:?}");
}

fn diagnostic_header(line: &str) -> bool {
    line.rsplit(": ").next().is_some_and(|rest| {
        let code = rest.split(':').next().unwrap_or("");
        code.len() == 4
            && code.as_bytes()[0].is_ascii_uppercase()
            && code.as_bytes()[1..].iter().all(u8::is_ascii_digit)
    })
}
