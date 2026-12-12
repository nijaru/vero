//! Hosted filesystem, environment, and child-process operations.

mod atomic_write;
mod dir_entries;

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
    Sync = 11,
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
        let file = retry(|| fs::File::create(p)).map_err(|_| Error::Open)?;
        write_payload(file, unsafe { bytes(data, len) })
    })())
}

fn write_payload(mut file: fs::File, data: &[u8]) -> Result<(), Error> {
    file.write_all(data).map_err(|_| Error::Write)?;
    if !unsafe { close_fd(file.into_raw_fd()) } {
        return Err(Error::Close);
    }
    Ok(())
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

fn open_dir(bytes: &[u8]) -> Result<fs::ReadDir, Error> {
    let p = path(bytes)?;
    retry(|| fs::read_dir(p)).map_err(|_| Error::Open)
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
        let entries = open_dir(unsafe { bytes(p, n) })?;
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
unsafe extern "C" fn __vero_fs_sync_dir(p: *const u8, n: usize) -> i32 {
    status((|| {
        let path = path(unsafe { bytes(p, n) })?;
        let directory = retry(|| fs::File::open(path)).map_err(|_| Error::Open)?;
        if !retry(|| directory.metadata())
            .map_err(|_| Error::Read)?
            .is_dir()
        {
            return Err(Error::Read);
        }
        retry(|| directory.sync_all()).map_err(|_| Error::Sync)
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

// Retain validation failure until the command is run.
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

const PROCESS_CHUNK: usize = 8192;

struct OutputPipes {
    stdout: ChildStdout,
    stderr: ChildStderr,
    fds: [PollFd; 2],
}

impl OutputPipes {
    fn take(child: &mut Child) -> Self {
        const POLLIN: i16 = 1;
        let stdout = child.stdout.take().expect("configured stdout pipe");
        let stderr = child.stderr.take().expect("configured stderr pipe");
        let fds = [stdout.as_raw_fd(), stderr.as_raw_fd()].map(|fd| PollFd {
            fd,
            events: POLLIN,
            revents: 0,
        });
        Self {
            stdout,
            stderr,
            fds,
        }
    }

    fn next(
        &mut self,
        chunk: &mut [u8],
        deadline: &Deadline,
    ) -> Result<Option<(usize, usize)>, Error> {
        unsafe extern "C" {
            fn poll(fds: *mut PollFd, count: PollCount, timeout: i32) -> i32;
        }
        while self.fds.iter().any(|fd| fd.fd >= 0) {
            let remaining = deadline.remaining()?;
            // Consume both readiness events before polling again, so a busy
            // stdout cannot starve a ready stderr across visits.
            if let Some(i) = self.fds.iter().position(|fd| fd.revents != 0) {
                let fd = &mut self.fds[i];
                fd.revents = 0;
                // No other reader: readiness (including HUP) permits one read.
                let read = if i == 0 {
                    self.stdout.read(chunk)
                } else {
                    self.stderr.read(chunk)
                };
                match read {
                    Ok(0) => fd.fd = -1,
                    Ok(n) => return Ok(Some((i, n))),
                    Err(err) if err.kind() == io::ErrorKind::Interrupted => {}
                    Err(_) => return Err(Error::Read),
                }
                continue;
            }
            let timeout_ms = remaining.as_nanos().div_ceil(1_000_000);
            let timeout_ms = timeout_ms.min(i32::MAX as u128) as i32;
            match unsafe { poll(self.fds.as_mut_ptr(), 2, timeout_ms) } {
                -1 if io::Error::last_os_error().kind() == io::ErrorKind::Interrupted => {
                    for fd in &mut self.fds {
                        fd.revents = 0;
                    }
                }
                -1 => return Err(Error::Read),
                _ => {} // The poll interval can be shorter than the deadline.
            }
        }
        Ok(None)
    }
}

fn capture(
    mut pipes: OutputPipes,
    mut remaining_bytes: u64,
    deadline: &Deadline,
) -> Result<[Vec<u8>; 2], Error> {
    let mut buffers = [Vec::new(), Vec::new()];
    let mut chunk = [0; PROCESS_CHUNK];
    loop {
        let offered = (remaining_bytes + 1).min(PROCESS_CHUNK as u64) as usize;
        let Some((i, n)) = pipes.next(&mut chunk[..offered], deadline)? else {
            return Ok(buffers);
        };
        remaining_bytes = remaining_bytes
            .checked_sub(n as u64)
            .ok_or(Error::TooLarge)?;
        buffers[i].try_reserve(n).map_err(|_| Error::Read)?;
        buffers[i].extend_from_slice(&chunk[..n]);
    }
}

// Do not block in wait if the OS refused the kill and the child is still
// running. Do not signal a PID after a wait error (it may no longer be ours).
fn stop_child(child: &mut Child) -> Result<(), Error> {
    if retry(|| child.try_wait())
        .map_err(|_| Error::Close)?
        .is_some()
    {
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

/// Block until the child exits or `timeout` lapses, whichever comes first.
/// Linux polls a pidfd, which is readable exactly when the process exits;
/// macOS waits on a one-shot kqueue `NOTE_EXIT` in bounded slices (the cap
/// bounds any already-exited registration race, and the caller re-checks
/// with `try_wait` after every slice). Other Unix hosts keep a bounded
/// sleep poll. Returns normally on timeout or wakeup alike; the caller's
/// `try_wait`/`remaining` checks decide the outcome.
fn wait_ready(child: &Child, timeout: Duration) {
    #[cfg(target_os = "linux")]
    if linux_wait_ready(child, timeout) {
        return;
    }
    #[cfg(target_os = "macos")]
    if macos_wait_ready(child, timeout) {
        return;
    }
    std::thread::sleep(timeout.min(Duration::from_millis(10)));
}

#[cfg(target_os = "linux")]
fn linux_wait_ready(child: &Child, timeout: Duration) -> bool {
    #[repr(C)]
    struct PollFd {
        fd: i32,
        events: i16,
        revents: i16,
    }
    unsafe extern "C" {
        fn syscall(num: i64, ...) -> i64;
        fn poll(fds: *mut PollFd, count: u64, timeout: i32) -> i32;
        fn close(fd: i32) -> i32;
    }
    // pidfd_open(2) is syscall 434 on x86_64, aarch64, and riscv64.
    #[cfg(not(any(
        target_arch = "x86_64",
        target_arch = "aarch64",
        target_arch = "riscv64"
    )))]
    return false;
    #[cfg(any(
        target_arch = "x86_64",
        target_arch = "aarch64",
        target_arch = "riscv64"
    ))]
    let fd = unsafe { syscall(434, i64::from(child.id()), 0_i64) };
    #[cfg(any(
        target_arch = "x86_64",
        target_arch = "aarch64",
        target_arch = "riscv64"
    ))]
    if fd < 0 {
        return false;
    }
    #[cfg(any(
        target_arch = "x86_64",
        target_arch = "aarch64",
        target_arch = "riscv64"
    ))]
    let fd = fd as i32;
    #[cfg(any(
        target_arch = "x86_64",
        target_arch = "aarch64",
        target_arch = "riscv64"
    ))]
    {
        let timeout_ms = timeout
            .as_nanos()
            .div_ceil(1_000_000)
            .min(i32::MAX as u128) as i32;
        let mut pfd = PollFd {
            fd,
            events: 1, // POLLIN: a pidfd is readable once the process exits.
            revents: 0,
        };
        let ready = unsafe { poll(&mut pfd, 1, timeout_ms) };
        unsafe { close(fd) };
        // A failed poll (e.g. EINTR) is not readiness: report unhandled so
        // the caller takes the bounded-sleep fallback instead of spinning.
        ready >= 0
    }
    #[cfg(not(any(
        target_arch = "x86_64",
        target_arch = "aarch64",
        target_arch = "riscv64"
    )))]
    false
}

#[cfg(target_os = "macos")]
fn macos_wait_ready(child: &Child, timeout: Duration) -> bool {
    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct Event {
        ident: u64,
        filter: i16,
        flags: u16,
        fflags: u32,
        data: i64,
        udata: u64,
        ext: [u64; 2],
    }
    #[repr(C)]
    struct Timespec {
        sec: i64,
        nsec: i64,
    }
    unsafe extern "C" {
        fn kqueue() -> i32;
        fn kevent64(
            kq: i32,
            changelist: *const Event,
            nchanges: i32,
            eventlist: *mut Event,
            nevents: i32,
            flags: u32,
            timeout: *const Timespec,
        ) -> i32;
        fn close(fd: i32) -> i32;
    }
    const EV_ADD: u16 = 1;
    const EV_ONESHOT: u16 = 0x10;
    const EVFILT_PROC: i16 = -5;
    const NOTE_EXIT: u32 = 0x8000_0000;
    let kq = unsafe { kqueue() };
    if kq < 0 {
        return false;
    }
    let slice = timeout.min(Duration::from_millis(50));
    let change = Event {
        ident: u64::from(child.id()),
        filter: EVFILT_PROC,
        flags: EV_ADD | EV_ONESHOT,
        fflags: NOTE_EXIT,
        ..Event::default()
    };
    let registered = unsafe { kevent64(kq, &change, 1, ptr::null_mut(), 0, 0, ptr::null()) } >= 0;
    let mut handled = false;
    if registered {
        let timespec = Timespec {
            sec: slice.as_secs() as i64,
            nsec: i64::from(slice.subsec_nanos()),
        };
        let mut event = Event::default();
        // An interrupted wait is not readiness; unhandled selects the
        // bounded-sleep fallback in the caller.
        handled = unsafe { kevent64(kq, ptr::null(), 0, &mut event, 1, 0, &timespec) } >= 0;
    }
    unsafe { close(kq) };
    handled
}

fn wait_until(child: &mut Child, deadline: &Deadline) -> Result<ExitStatus, Error> {
    loop {
        match child.try_wait() {
            Ok(Some(exit)) => {
                deadline.remaining()?;
                return Ok(exit);
            }
            Ok(None) => wait_ready(child, deadline.remaining()?),
            Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => return Err(Error::Read),
        }
    }
}

fn spawn(cmd: &mut CommandBuilder, timeout_ms: i64) -> Result<(Child, Deadline), Error> {
    let timeout_ms = u64::try_from(timeout_ms).map_err(|_| Error::Argument)?;
    let builder = cmd.0.as_mut().map_err(|error| *error)?;
    let deadline = Deadline {
        start: Instant::now(),
        budget: Duration::from_millis(timeout_ms),
    };
    loop {
        deadline.remaining()?;
        match builder.spawn() {
            Ok(child) => return Ok((child, deadline)),
            Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => {
                deadline.remaining()?;
                return Err(Error::Open);
            }
        }
    }
}

fn exit_code(exit: ExitStatus) -> i32 {
    exit.code()
        .unwrap_or_else(|| 128 + exit.signal().expect("wait returned a terminal status"))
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
        let (mut child, deadline) = spawn(cmd, timeout_ms)?;
        let result = capture(OutputPipes::take(&mut child), max_bytes, &deadline)
            .and_then(|streams| Ok((streams, wait_until(&mut child, &deadline)?)));
        let ([stdout, stderr], exit) = match result {
            Ok(output) => output,
            Err(error) => {
                // Capture has already closed both pipes.
                stop_child(&mut child)?;
                return Err(error);
            }
        };
        unsafe {
            out.write(ProcessOutput {
                status: exit_code(exit),
                stdout: stdout.into(),
                stderr: stderr.into(),
            });
        }
        Ok(())
    })())
}

// Only the private checked stream wrapper can use this owner. `next` lends
// its scratch buffer from an exclusive receiver until the end of a visit.
struct ProcessStream {
    pipes: Option<OutputPipes>,
    child: Option<Child>,
    deadline: Deadline,
    chunk: [u8; PROCESS_CHUNK],
}

impl ProcessStream {
    fn stop(&mut self) -> Result<(), Error> {
        drop(self.pipes.take());
        match self.child.take() {
            Some(mut child) => stop_child(&mut child),
            None => Ok(()),
        }
    }
}

impl Drop for ProcessStream {
    fn drop(&mut self) {
        // Normal exits close explicitly so any cleanup error is reported.
        let _ = self.stop();
    }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn __vero_command_stream_start(
    cmd: &mut CommandBuilder,
    timeout_ms: i64,
    out: *mut *mut ProcessStream,
) -> i32 {
    status((|| {
        // Set aside the fixed chunk buffer before starting an external child.
        let storage = Box::<ProcessStream>::new_uninit();
        let (mut child, deadline) = spawn(cmd, timeout_ms)?;
        let pipes = OutputPipes::take(&mut child);
        let stream = Box::write(storage, ProcessStream {
            pipes: Some(pipes),
            child: Some(child),
            deadline,
            chunk: [0; PROCESS_CHUNK],
        });
        unsafe { out.write(Box::into_raw(stream)) };
        Ok(())
    })())
}

#[unsafe(no_mangle)]
unsafe extern "C" fn __vero_command_stream_next(
    stream: &mut ProcessStream,
    channel: *mut i32,
    view: *mut View,
) -> i32 {
    status((|| {
        let pipes = stream.pipes.as_mut().expect("active stream");
        let next = pipes
            .next(&mut stream.chunk, &stream.deadline)
            .and_then(|next| {
                stream.deadline.remaining()?;
                Ok(next)
            });
        match next {
            Ok(Some((i, n))) => unsafe {
                channel.write(i as i32);
                view.write(View::of(&stream.chunk[..n]));
            },
            Ok(None) => unsafe { channel.write(-1) },
            Err(error) => {
                stream.stop()?;
                return Err(error);
            }
        }
        Ok(())
    })())
}

#[unsafe(no_mangle)]
unsafe extern "C" fn __vero_command_stream_finish(
    stream: &mut ProcessStream,
    out: *mut i32,
) -> i32 {
    status((|| {
        drop(stream.pipes.take());
        let child = stream.child.as_mut().expect("active stream");
        match wait_until(child, &stream.deadline) {
            Ok(exit) => {
                stream.child = None;
                unsafe { out.write(exit_code(exit)) };
                Ok(())
            }
            Err(error) => {
                stream.stop()?;
                Err(error)
            }
        }
    })())
}

#[unsafe(no_mangle)]
extern "C" fn __vero_command_stream_stop(stream: &mut ProcessStream) -> i32 {
    status(stream.stop())
}

#[unsafe(no_mangle)]
unsafe extern "C" fn __vero_command_stream_drop(stream: *mut ProcessStream) {
    drop(unsafe { Box::from_raw(stream) });
}

#[unsafe(no_mangle)]
unsafe extern "C" fn __vero_command_drop(cmd: *mut CommandBuilder) {
    drop(unsafe { Box::from_raw(cmd) });
}

#[unsafe(no_mangle)]
extern "C" fn __vero_process_exit(status: i32) -> ! {
    std::process::exit(status)
}
