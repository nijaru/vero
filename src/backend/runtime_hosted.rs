//! Hosted filesystem, POSIX path, environment, and child-process operations.

use super::file_io::{close_fd, retry};
use super::runtime_text::{__vero_text_release, Buffer, NativeList, View, bytes, new_buffer};
use std::alloc::{Layout, handle_alloc_error};
use std::ffi::OsStr;
use std::fs;
use std::io::{self, Read, Write};
use std::os::fd::{AsRawFd, IntoRawFd, RawFd};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::process::ExitStatusExt;
use std::process::{Child, ChildStderr, ChildStdout, Command, ExitStatus, Stdio};
use std::ptr;
use std::time::{Duration, Instant};

// The lowering decodes nonzero statuses as IoErrorTag + 1.
#[derive(Clone, Copy)]
#[repr(i32)]
enum Error {
    Argument = 1,
    Open = 2,
    Read = 3,
    TooLarge = 4,
    Write = 5,
    InvalidPath = 7,
    Close = 8,
    InvalidUtf8 = 9,
    Timeout = 10,
}

fn status(result: Result<(), Error>) -> i32 {
    result.err().map_or(0, |error| error as i32)
}

fn path(bytes: &[u8]) -> Result<&OsStr, Error> {
    if bytes.is_empty() || bytes.contains(&0) {
        return Err(Error::InvalidPath);
    }
    Ok(OsStr::from_bytes(bytes))
}

#[unsafe(no_mangle)]
unsafe extern "C" fn __vero_fs_write(p: *const u8, n: usize, data: *const u8, len: usize) -> i32 {
    status((|| {
        let p = path(unsafe { bytes(p, n) })?;
        let mut file = retry(|| fs::File::create(p)).map_err(|_| Error::Open)?;
        file.write_all(unsafe { bytes(data, len) })
            .map_err(|_| Error::Write)?;
        if !unsafe { close_fd(file.into_raw_fd()) } {
            return Err(Error::Close);
        }
        Ok(())
    })())
}

fn metadata(bytes: &[u8]) -> Result<fs::Metadata, Error> {
    let p = path(bytes)?;
    retry(|| fs::metadata(p)).map_err(|_| Error::Read)
}

#[unsafe(no_mangle)]
unsafe extern "C" fn __vero_fs_exists(p: *const u8, n: usize) -> bool {
    metadata(unsafe { bytes(p, n) }).is_ok()
}

#[unsafe(no_mangle)]
unsafe extern "C" fn __vero_fs_is_file(p: *const u8, n: usize) -> bool {
    metadata(unsafe { bytes(p, n) }).is_ok_and(|meta| meta.is_file())
}

#[unsafe(no_mangle)]
unsafe extern "C" fn __vero_fs_is_dir(p: *const u8, n: usize) -> bool {
    metadata(unsafe { bytes(p, n) }).is_ok_and(|meta| meta.is_dir())
}

macro_rules! fs_change {
    ($symbol:ident, $call:ident) => {
        #[unsafe(no_mangle)]
        unsafe extern "C" fn $symbol(p: *const u8, n: usize) -> i32 {
            status((|| {
                let p = path(unsafe { bytes(p, n) })?;
                retry(|| fs::$call(p)).map_err(|_| Error::Write)
            })())
        }
    };
}
fs_change!(__vero_fs_create_dir, create_dir);
fs_change!(__vero_fs_create_dir_all, create_dir_all);
fs_change!(__vero_fs_remove_file, remove_file);
fs_change!(__vero_fs_remove_dir, remove_dir);

#[unsafe(no_mangle)]
unsafe extern "C" fn __vero_fs_rename(p: *const u8, n: usize, q: *const u8, m: usize) -> i32 {
    status((|| {
        let old = path(unsafe { bytes(p, n) })?;
        let new = path(unsafe { bytes(q, m) })?;
        retry(|| fs::rename(old, new)).map_err(|_| Error::Write)
    })())
}

// A Text owner in a native List[Text], including cleanup of partially built
// results on error. The successful return hands that cleanup over to Vero.
#[repr(transparent)]
struct OwnedText(*mut Buffer);

impl Drop for OwnedText {
    fn drop(&mut self) {
        unsafe { __vero_text_release(self.0) };
    }
}

fn utf8_buffer(bytes: Vec<u8>) -> Result<*mut Buffer, Error> {
    std::str::from_utf8(&bytes).map_err(|_| Error::InvalidUtf8)?;
    let text = new_buffer(bytes);
    if text.is_null() {
        Err(Error::Read)
    } else {
        Ok(text)
    }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn __vero_fs_read_dir(
    p: *const u8,
    n: usize,
    max_entries: i64,
    out: *mut NativeList<OwnedText>,
) -> i32 {
    status((|| {
        let max_entries = u64::try_from(max_entries).map_err(|_| Error::Argument)?;
        let p = path(unsafe { bytes(p, n) })?;
        let entries = retry(|| fs::read_dir(p)).map_err(|_| Error::Open)?;
        let mut names = Vec::new();
        for entry in entries {
            let entry = entry.map_err(|_| Error::Read)?;
            if names.len() as u64 == max_entries {
                return Err(Error::TooLarge);
            }
            names.try_reserve(1).map_err(|_| Error::Read)?;
            let name = utf8_buffer(entry.file_name().into_encoded_bytes())?;
            names.push(OwnedText(name));
        }
        unsafe { out.write(names.into()) };
        Ok(())
    })())
}

#[unsafe(no_mangle)]
unsafe extern "C" fn __vero_fs_file_size(p: *const u8, n: usize, out: *mut i64) -> i32 {
    status((|| {
        let meta = metadata(unsafe { bytes(p, n) })?;
        if !meta.is_file() {
            return Err(Error::Read);
        }
        let size = i64::try_from(meta.len()).map_err(|_| Error::TooLarge)?;
        unsafe { out.write(size) };
        Ok(())
    })())
}

fn absolute(path: &[u8]) -> bool {
    path.starts_with(b"/")
}

#[unsafe(no_mangle)]
unsafe extern "C" fn __vero_path_join(
    a: *const u8,
    n: usize,
    b: *const u8,
    m: usize,
) -> *mut Buffer {
    let right = unsafe { bytes(b, m) };
    let left = if absolute(right) {
        &[]
    } else {
        unsafe { bytes(a, n) }
    };
    let slash = !left.is_empty() && !right.is_empty() && !left.ends_with(b"/");
    let mut joined = Vec::new();
    if joined
        .try_reserve_exact(left.len() + usize::from(slash) + right.len())
        .is_err()
    {
        return ptr::null_mut();
    }
    joined.extend_from_slice(left);
    if slash {
        joined.push(b'/');
    }
    joined.extend_from_slice(right);
    new_buffer(joined)
}

#[unsafe(no_mangle)]
unsafe extern "C" fn __vero_path_is_absolute(p: *const u8, n: usize) -> bool {
    absolute(unsafe { bytes(p, n) })
}

fn path_component(path: &[u8], part: i32) -> Option<&[u8]> {
    // Searching only for ASCII delimiters keeps every slice on UTF-8 scalar
    // boundaries. Trailing separators do not create a final empty component.
    let end = path.iter().rposition(|&c| c != b'/')? + 1;
    let start = path[..end]
        .iter()
        .rposition(|&c| c == b'/')
        .map_or(0, |i| i + 1);
    let name = &path[start..end];
    let dot = || {
        (name != b"..")
            .then(|| name.iter().rposition(|&c| c == b'.'))
            .flatten()
            .filter(|&i| i != 0)
    };
    match part {
        0 if start == 0 => None,
        0 => {
            let parent = path[..start]
                .iter()
                .rposition(|&c| c != b'/')
                .map_or(1, |i| i + 1);
            Some(&path[..parent])
        }
        1 => Some(name),
        2 => dot().map(|i| &name[i + 1..]),
        3 => Some(&name[..dot().unwrap_or(name.len())]),
        _ => unreachable!("checked path component"),
    }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn __vero_path_component(
    p: *const u8,
    n: usize,
    part: i32,
    out: *mut View,
) -> bool {
    if let Some(component) = path_component(unsafe { bytes(p, n) }, part) {
        unsafe { out.write(View::of(component)) };
        true
    } else {
        false
    }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn __vero_env_get_var(p: *const u8, n: usize) -> *mut Buffer {
    let name = unsafe { bytes(p, n) };
    if name.is_empty() || name.contains(&b'=') || name.contains(&0) {
        return ptr::null_mut();
    }
    let Ok(value) = std::env::var(OsStr::from_bytes(name)) else {
        return ptr::null_mut();
    };
    let text = new_buffer(value.into_bytes());
    if text.is_null() {
        handle_alloc_error(Layout::new::<Buffer>());
    }
    text
}

#[unsafe(no_mangle)]
unsafe extern "C" fn __vero_env_current_dir(out: *mut *mut Buffer) -> i32 {
    status((|| {
        let dir = retry(std::env::current_dir).map_err(|_| Error::Read)?;
        let text = utf8_buffer(dir.into_os_string().into_encoded_bytes())?;
        unsafe { out.write(text) };
        Ok(())
    })())
}

#[unsafe(no_mangle)]
extern "C" fn __vero_env_temp_dir() -> *mut Buffer {
    let dir = std::env::temp_dir();
    let contents = match dir.into_os_string().into_string() {
        Ok(dir) if !dir.is_empty() => dir.into_bytes(),
        // Never return a lossy spelling of a different directory.
        _ => b"/tmp".to_vec(),
    };
    new_buffer(contents)
}

#[repr(C)]
struct ProcessOutput {
    status: i32,
    stdout: NativeList<u8>,
    stderr: NativeList<u8>,
}

// Retain validation failure until output(), the first fallible operation.
struct CommandBuilder(Result<Command, Error>);

#[unsafe(no_mangle)]
unsafe extern "C" fn __vero_command_new(p: *const u8, n: usize) -> *mut CommandBuilder {
    let cmd = path(unsafe { bytes(p, n) }).map(|program| {
        let mut cmd = Command::new(program);
        cmd.stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        cmd
    });
    Box::into_raw(Box::new(CommandBuilder(cmd)))
}

#[unsafe(no_mangle)]
unsafe extern "C" fn __vero_command_arg(cmd: &mut CommandBuilder, p: *const u8, n: usize) {
    if let Ok(builder) = &mut cmd.0 {
        let value = unsafe { bytes(p, n) };
        if value.contains(&0) {
            cmd.0 = Err(Error::Argument);
        } else {
            builder.arg(OsStr::from_bytes(value));
        }
    }
}

#[repr(C)]
struct PollFd {
    fd: RawFd,
    events: i16,
    revents: i16,
}

#[cfg(target_os = "macos")]
type PollCount = std::ffi::c_uint;
#[cfg(target_os = "linux")]
type PollCount = std::ffi::c_ulong;

struct Deadline {
    start: Instant,
    budget: Duration,
}

impl Deadline {
    fn remaining(&self) -> Result<Duration, Error> {
        // Subtract elapsed time instead of adding the budget to an Instant:
        // even the largest Vero int timeout need not fit in an Instant.
        let remaining = self.budget.saturating_sub(self.start.elapsed());
        if remaining.is_zero() {
            Err(Error::Timeout)
        } else {
            Ok(remaining)
        }
    }
}

fn capture(
    mut stdout: ChildStdout,
    mut stderr: ChildStderr,
    mut remaining_bytes: u64,
    deadline: &Deadline,
) -> Result<[Vec<u8>; 2], Error> {
    unsafe extern "C" {
        fn poll(fds: *mut PollFd, count: PollCount, timeout: i32) -> i32;
    }
    const POLLIN: i16 = 1;
    let mut fds = [stdout.as_raw_fd(), stderr.as_raw_fd()].map(|fd| PollFd {
        fd,
        events: POLLIN,
        revents: 0,
    });
    let mut pipes: [&mut dyn Read; 2] = [&mut stdout, &mut stderr];
    let mut buffers = [Vec::new(), Vec::new()];
    let mut chunk = [0; 8192];
    let mut open = pipes.len();
    while open != 0 {
        let timeout_ms = deadline.remaining()?.as_nanos().div_ceil(1_000_000);
        let timeout_ms = timeout_ms.min(i32::MAX as u128) as i32;
        match unsafe { poll(fds.as_mut_ptr(), 2, timeout_ms) } {
            0 => continue, // The poll interval can be shorter than the deadline.
            -1 if io::Error::last_os_error().kind() == io::ErrorKind::Interrupted => continue,
            -1 => return Err(Error::Read),
            _ => {}
        }
        // These pipes have no other readers, so readiness (including HUP)
        // makes one read safe even without setting nonblocking mode.
        for (i, fd) in fds.iter_mut().enumerate() {
            if fd.fd < 0 || fd.revents == 0 {
                continue;
            }
            deadline.remaining()?;
            let offered = (remaining_bytes + 1).min(chunk.len() as u64) as usize;
            let n = match pipes[i].read(&mut chunk[..offered]) {
                Ok(n) => n,
                // Return to poll so the retry checks the same deadline.
                Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
                Err(_) => return Err(Error::Read),
            };
            if n == 0 {
                fd.fd = -1;
                open -= 1;
            } else {
                remaining_bytes = remaining_bytes.checked_sub(n as u64).ok_or(Error::TooLarge)?;
                buffers[i].try_reserve(n).map_err(|_| Error::Read)?;
                buffers[i].extend_from_slice(&chunk[..n]);
            }
        }
    }
    Ok(buffers)
}

// Do not block in wait if the OS refused the kill and the child is still
// running. Do not signal a PID after a wait error (it may no longer be ours).
fn stop_child(child: &mut Child) -> Result<(), Error> {
    if retry(|| child.try_wait()).map_err(|_| Error::Close)?.is_some() {
        return Ok(());
    }
    if retry(|| child.kill()).is_err() {
        return match retry(|| child.try_wait()) {
            Ok(Some(_)) => Ok(()),
            _ => Err(Error::Close),
        };
    }
    retry(|| child.wait()).map(drop).map_err(|_| Error::Close)
}

fn wait_until(child: &mut Child, deadline: &Deadline) -> Result<ExitStatus, Error> {
    loop {
        deadline.remaining()?;
        match child.try_wait() {
            Ok(Some(exit)) => {
                deadline.remaining()?;
                return Ok(exit);
            }
            Ok(None) => std::thread::sleep(deadline.remaining()?.min(Duration::from_millis(10))),
            Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => return Err(Error::Read),
        }
    }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn __vero_command_output(
    cmd: &mut CommandBuilder,
    max_bytes: i64,
    timeout_ms: i64,
    out: *mut ProcessOutput,
) -> i32 {
    status((|| {
        let max_bytes = u64::try_from(max_bytes).map_err(|_| Error::Argument)?;
        let timeout_ms = u64::try_from(timeout_ms).map_err(|_| Error::Argument)?;
        let builder = cmd.0.as_mut().map_err(|error| *error)?;
        let deadline = Deadline {
            start: Instant::now(),
            budget: Duration::from_millis(timeout_ms),
        };
        let mut child = loop {
            deadline.remaining()?;
            match builder.spawn() {
                Ok(child) => break child,
                Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
                Err(_) => {
                    deadline.remaining()?;
                    return Err(Error::Open);
                }
            }
        };
        let stdout = child.stdout.take().expect("configured stdout pipe");
        let stderr = child.stderr.take().expect("configured stderr pipe");
        let result = capture(stdout, stderr, max_bytes, &deadline)
            .and_then(|streams| Ok((streams, wait_until(&mut child, &deadline)?)));
        let ([stdout, stderr], exit) = match result {
            Ok(output) => output,
            Err(error) => {
                // Capture has already closed both pipes.
                stop_child(&mut child)?;
                return Err(error);
            }
        };
        let code = exit
            .code()
            .unwrap_or_else(|| 128 + exit.signal().expect("wait returned a terminal status"));
        unsafe {
            out.write(ProcessOutput {
                status: code,
                stdout: stdout.into(),
                stderr: stderr.into(),
            });
        }
        Ok(())
    })())
}

#[unsafe(no_mangle)]
unsafe extern "C" fn __vero_command_drop(cmd: *mut CommandBuilder) {
    drop(unsafe { Box::from_raw(cmd) });
}

#[unsafe(no_mangle)]
extern "C" fn __vero_process_exit(status: i32) -> ! {
    std::process::exit(status)
}
