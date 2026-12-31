//! Hosted filesystem, environment, and child-process operations.

mod atomic_write;
mod dir_entries;

use super::file_io::{close_fd, retry};
use super::runtime_text::{__vero_text_release, Buffer, NativeList, View, bytes, new_buffer};
use std::collections::HashMap;
use std::ffi::{CStr, OsStr, OsString, c_char};
use std::fs;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::mem::ManuallyDrop;
use std::os::fd::{AsRawFd, FromRawFd, IntoRawFd, RawFd};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::process::ExitStatusExt;
use std::process::{Child, ChildStderr, ChildStdin, ChildStdout, Command, ExitStatus, Stdio};
use std::ptr;
use std::time::{Duration, Instant};

// The lowering decodes nonzero statuses as IoErrorTag + 1.
#[derive(Clone, Copy)]
#[repr(i32)]
pub(super) enum Error {
    Argument = 1,
    Open = 2,
    Read = 3,
    TooLarge = 4,
    Write = 5,
    Cancelled = 6,
    InvalidPath = 7,
    Close = 8,
    InvalidUtf8 = 9,
    Timeout = 10,
    Sync = 11,
    NotFound = 12,
    PermissionDenied = 13,
    AlreadyExists = 14,
    BrokenPipe = 15,
    TimedOut = 16,
    InvalidInput = 17,
    UnexpectedEof = 18,
    Allocation = 19,
}

fn os_error(error: &io::Error) -> Option<Error> {
    use io::ErrorKind;
    Some(match error.kind() {
        ErrorKind::NotFound => Error::NotFound,
        ErrorKind::PermissionDenied => Error::PermissionDenied,
        ErrorKind::AlreadyExists => Error::AlreadyExists,
        ErrorKind::BrokenPipe => Error::BrokenPipe,
        ErrorKind::TimedOut => Error::TimedOut,
        ErrorKind::InvalidInput => Error::InvalidInput,
        ErrorKind::UnexpectedEof => Error::UnexpectedEof,
        ErrorKind::OutOfMemory => Error::Allocation,
        _ => return None,
    })
}

pub fn os_status(error: &io::Error) -> Option<i32> {
    os_error(error).map(|e| e as i32)
}

#[unsafe(no_mangle)]
extern "C" fn __vero_system_now_ns() -> i64 {
    use std::time::{SystemTime, UNIX_EPOCH};
    let nanos = match SystemTime::now().duration_since(UNIX_EPOCH) {
        Ok(d) => d.as_nanos() as i128,
        Err(e) => -(e.duration().as_nanos() as i128),
    };
    nanos.clamp(i64::MIN as i128, i64::MAX as i128) as i64
}

fn status(result: Result<(), Error>) -> i32 {
    result.err().map_or(0, |error| error as i32)
}

pub(super) fn status_blocking(f: impl FnOnce() -> Result<(), Error>) -> i32 {
    use crate::{BlockingError, BlockingMode};
    status(match crate::run_blocking(BlockingMode::Request, f) {
        Ok(result) => result,
        Err(BlockingError::Cancelled) => Err(Error::Cancelled),
        Err(BlockingError::Unavailable) => Err(Error::Allocation),
    })
}

fn probe(f: impl FnOnce() -> bool) -> bool {
    crate::run_blocking(crate::BlockingMode::Probe, f).unwrap_or(false)
}

fn path(bytes: &[u8]) -> Result<&OsStr, Error> {
    if bytes.is_empty() || bytes.contains(&0) {
        return Err(Error::InvalidPath);
    }
    Ok(OsStr::from_bytes(bytes))
}

#[unsafe(no_mangle)]
unsafe extern "C" fn __vero_fs_open(p: *const u8, n: usize, mode: i32, out: &mut i64) -> i32 {
    status_blocking(|| {
        let path = path(unsafe { bytes(p, n) })?;
        let mut options = fs::File::options();
        // FileOpenMode ABI. Append must be a descriptor flag, not a seek.
        match mode {
            0 => options.read(true),
            1 => options.write(true).create(true).truncate(true),
            2 => options.append(true).create(true),
            3 => options.write(true).create_new(true),
            _ => return Err(Error::InvalidInput),
        };
        let file = retry(|| options.open(path)).map_err(|e| os_error(&e).unwrap_or(Error::Open))?;
        // Match the signed fd + 1 representation owned by file_io.
        let handle = i64::from(file.into_raw_fd()) + 1;
        *out = if mode == 0 { handle } else { -handle };
        Ok(())
    })
}

#[unsafe(no_mangle)]
unsafe extern "C" fn __vero_file_seek(handle: i64, origin: i32, offset: i64, out: &mut i64) -> i32 {
    status_blocking(|| {
        if handle == 0 {
            return Err(Error::InvalidInput);
        }
        let pos = match origin {
            0 => SeekFrom::Start(u64::try_from(offset).map_err(|_| Error::InvalidInput)?),
            1 => SeekFrom::Current(offset),
            2 => SeekFrom::End(offset),
            _ => return Err(Error::InvalidInput),
        };
        // The exclusive File receiver owns this descriptor across the call.
        let fd = (handle.abs() - 1) as RawFd;
        let mut file = ManuallyDrop::new(unsafe { fs::File::from_raw_fd(fd) });
        let next = retry(|| file.seek(pos)).map_err(|e| os_error(&e).unwrap_or(Error::Read))?;
        *out = i64::try_from(next).map_err(|_| Error::TooLarge)?;
        Ok(())
    })
}

#[unsafe(no_mangle)]
unsafe extern "C" fn __vero_fs_read(
    p: *const u8,
    n: usize,
    max: i64,
    text: bool,
    out: *mut u8,
) -> i32 {
    status_blocking(|| {
        let path = path(unsafe { bytes(p, n) })?;
        let max = u64::try_from(max).map_err(|_| Error::Argument)?;
        let file =
            retry(|| fs::File::open(path)).map_err(|e| os_error(&e).unwrap_or(Error::Open))?;
        // A regular file's length is only a capacity hint: it can change,
        // and virtual files can report zero. Cap speculation at the default
        // read limit even when the caller allows a much larger input.
        let mut data = Vec::new();
        if let Ok(meta) = file.metadata()
            && meta.is_file()
            && meta.len() <= max.min(64 << 20)
        {
            let _ = data.try_reserve_exact(meta.len() as usize);
        }
        // Probe at most one byte past the bound, including for pipes.
        file.take(max + 1)
            .read_to_end(&mut data)
            .map_err(|e| os_error(&e).unwrap_or(Error::Read))?;
        if data.len() as u64 > max {
            return Err(Error::TooLarge);
        }
        // Lowering selects the output slot layout with the same text flag.
        if text {
            let buffer = utf8_buffer(data)?;
            unsafe { out.cast::<*mut Buffer>().write(buffer) };
        } else {
            unsafe { out.cast::<NativeList<u8>>().write(data.into()) };
        }
        Ok(())
    })
}

#[unsafe(no_mangle)]
unsafe extern "C" fn __vero_fs_write(p: *const u8, n: usize, data: *const u8, len: usize) -> i32 {
    status_blocking(|| {
        let p = path(unsafe { bytes(p, n) })?;
        let file =
            retry(|| fs::File::create(p)).map_err(|e| os_error(&e).unwrap_or(Error::Open))?;
        write_payload(file, unsafe { bytes(data, len) })
    })
}

fn write_payload(mut file: fs::File, data: &[u8]) -> Result<(), Error> {
    file.write_all(data)
        .map_err(|e| os_error(&e).unwrap_or(Error::Write))?;
    if !unsafe { close_fd(file.into_raw_fd()) } {
        return Err(Error::Close);
    }
    Ok(())
}

fn metadata(bytes: &[u8]) -> Result<fs::Metadata, Error> {
    let p = path(bytes)?;
    retry(|| fs::metadata(p)).map_err(|e| os_error(&e).unwrap_or(Error::Read))
}

#[unsafe(no_mangle)]
unsafe extern "C" fn __vero_fs_exists(p: *const u8, n: usize) -> bool {
    probe(|| metadata(unsafe { bytes(p, n) }).is_ok())
}

#[unsafe(no_mangle)]
unsafe extern "C" fn __vero_fs_is_file(p: *const u8, n: usize) -> bool {
    probe(|| metadata(unsafe { bytes(p, n) }).is_ok_and(|meta| meta.is_file()))
}

#[unsafe(no_mangle)]
unsafe extern "C" fn __vero_fs_is_dir(p: *const u8, n: usize) -> bool {
    probe(|| metadata(unsafe { bytes(p, n) }).is_ok_and(|meta| meta.is_dir()))
}

macro_rules! fs_change {
    ($symbol:ident, $call:ident) => {
        #[unsafe(no_mangle)]
        unsafe extern "C" fn $symbol(p: *const u8, n: usize) -> i32 {
            status_blocking(|| {
                let p = path(unsafe { bytes(p, n) })?;
                retry(|| fs::$call(p)).map_err(|e| os_error(&e).unwrap_or(Error::Write))
            })
        }
    };
}
fs_change!(__vero_fs_create_dir, create_dir);
fs_change!(__vero_fs_create_dir_all, create_dir_all);
fs_change!(__vero_fs_remove_file, remove_file);
fs_change!(__vero_fs_remove_dir, remove_dir);

#[unsafe(no_mangle)]
unsafe extern "C" fn __vero_fs_rename(p: *const u8, n: usize, q: *const u8, m: usize) -> i32 {
    status_blocking(|| {
        let old = path(unsafe { bytes(p, n) })?;
        let new = path(unsafe { bytes(q, m) })?;
        retry(|| fs::rename(old, new)).map_err(|e| os_error(&e).unwrap_or(Error::Write))
    })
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
        Err(Error::Allocation)
    } else {
        Ok(text)
    }
}

fn open_dir(bytes: &[u8]) -> Result<fs::ReadDir, Error> {
    let p = path(bytes)?;
    retry(|| fs::read_dir(p)).map_err(|e| os_error(&e).unwrap_or(Error::Open))
}

#[unsafe(no_mangle)]
unsafe extern "C" fn __vero_fs_read_dir(
    p: *const u8,
    n: usize,
    max_entries: i64,
    out: *mut NativeList<OwnedText>,
) -> i32 {
    status_blocking(|| {
        let max_entries = u64::try_from(max_entries).map_err(|_| Error::Argument)?;
        let entries = open_dir(unsafe { bytes(p, n) })?;
        let mut names = Vec::new();
        for entry in entries {
            let entry = entry.map_err(|e| os_error(&e).unwrap_or(Error::Read))?;
            if names.len() as u64 == max_entries {
                return Err(Error::TooLarge);
            }
            names.try_reserve(1).map_err(|_| Error::Allocation)?;
            let name = utf8_buffer(entry.file_name().into_encoded_bytes())?;
            names.push(OwnedText(name));
        }
        unsafe { out.write(names.into()) };
        Ok(())
    })
}

#[cfg(target_os = "macos")]
const DIR_OPEN_FLAGS: i32 = 0x0010_0000 | 0x0004; // O_DIRECTORY | O_NONBLOCK
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
const DIR_OPEN_FLAGS: i32 = 0x0001_0000 | 0x0800; // O_DIRECTORY | O_NONBLOCK
#[cfg(all(target_os = "linux", target_arch = "aarch64"))]
const DIR_OPEN_FLAGS: i32 = 0x0000_4000 | 0x0800; // O_DIRECTORY | O_NONBLOCK

#[unsafe(no_mangle)]
unsafe extern "C" fn __vero_fs_sync_dir(p: *const u8, n: usize) -> i32 {
    status_blocking(|| {
        let path = path(unsafe { bytes(p, n) })?;
        #[cfg(any(
            target_os = "macos",
            all(
                target_os = "linux",
                any(target_arch = "x86_64", target_arch = "aarch64")
            )
        ))]
        let directory = {
            use std::os::unix::fs::OpenOptionsExt;
            retry(|| {
                fs::OpenOptions::new()
                    .read(true)
                    .custom_flags(DIR_OPEN_FLAGS)
                    .open(path)
            })
            .map_err(|e| {
                if e.kind() == io::ErrorKind::NotADirectory {
                    Error::Read
                } else {
                    os_error(&e).unwrap_or(Error::Open)
                }
            })?
        };
        #[cfg(not(any(
            target_os = "macos",
            all(
                target_os = "linux",
                any(target_arch = "x86_64", target_arch = "aarch64")
            )
        )))]
        let directory =
            retry(|| fs::File::open(path)).map_err(|e| os_error(&e).unwrap_or(Error::Open))?;
        if !retry(|| directory.metadata())
            .map_err(|_| Error::Read)?
            .is_dir()
        {
            return Err(Error::Read);
        }
        retry(|| directory.sync_all()).map_err(|_| Error::Sync)
    })
}

#[repr(C)]
struct Metadata {
    size: i64,
    is_file: bool,
    is_dir: bool,
}

#[unsafe(no_mangle)]
unsafe extern "C" fn __vero_fs_metadata(p: *const u8, n: usize, out: *mut Metadata) -> i32 {
    status_blocking(|| {
        let meta = metadata(unsafe { bytes(p, n) })?;
        let size = i64::try_from(meta.len()).map_err(|_| Error::TooLarge)?;
        unsafe {
            out.write(Metadata {
                size,
                is_file: meta.is_file(),
                is_dir: meta.is_dir(),
            })
        };
        Ok(())
    })
}

#[unsafe(no_mangle)]
unsafe extern "C" fn __vero_fs_file_size(p: *const u8, n: usize, out: *mut i64) -> i32 {
    status_blocking(|| {
        let meta = metadata(unsafe { bytes(p, n) })?;
        if !meta.is_file() {
            return Err(Error::Read);
        }
        let size = i64::try_from(meta.len()).map_err(|_| Error::TooLarge)?;
        unsafe { out.write(size) };
        Ok(())
    })
}

fn check_env_name(name: &[u8]) -> Result<(), Error> {
    if name.is_empty() || name.contains(&b'=') || name.contains(&0) {
        Err(Error::InvalidInput)
    } else {
        Ok(())
    }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn __vero_env_get_var(p: *const u8, n: usize, out: *mut *mut Buffer) -> i32 {
    status((|| {
        let name = unsafe { bytes(p, n) };
        check_env_name(name)?;
        unsafe extern "C" {
            fn getenv(name: *const c_char) -> *const c_char;
        }
        // var_os allocates the value infallibly. Keep short keys on the stack
        // and reserve both longer keys and the result before copying.
        let mut short = [0u8; 256];
        let mut long = Vec::new();
        let key = if name.len() < short.len() {
            short[..name.len()].copy_from_slice(name);
            short.as_ptr()
        } else {
            long.try_reserve_exact(name.len() + 1)
                .map_err(|_| Error::Allocation)?;
            long.extend_from_slice(name);
            long.push(0);
            long.as_ptr()
        };
        // SAFETY: the key is NUL-terminated. On Darwin and Linux getenv
        // supports concurrent readers. Vero never mutates the process
        // environment (Command.set_env only configures the child). Copy before
        // leaving this call; foreign code must not race environment mutation.
        let value = unsafe { getenv(key.cast()) };
        let text = if value.is_null() {
            ptr::null_mut()
        } else {
            let bytes = unsafe { CStr::from_ptr(value) }.to_bytes();
            utf8_buffer(copy_bytes(bytes)?)?
        };
        unsafe { out.write(text) };
        Ok(())
    })())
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
unsafe extern "C" fn __vero_env_temp_dir(out: *mut *mut Buffer) -> i32 {
    status((|| {
        let mut path = std::env::temp_dir().into_os_string().into_encoded_bytes();
        // Never return a lossy spelling of a different directory.
        if path.is_empty() || std::str::from_utf8(&path).is_err() {
            path.clear();
            path.try_reserve(4).map_err(|_| Error::Allocation)?;
            path.extend_from_slice(b"/tmp");
        }
        let text = utf8_buffer(path)?;
        unsafe { out.write(text) };
        Ok(())
    })())
}

#[repr(C)]
struct ProcessOutput {
    status: i32,
    stdout: NativeList<u8>,
    stderr: NativeList<u8>,
}

struct CommandBuilder {
    program: OsString,
    args: Vec<OsString>,
    env: HashMap<OsString, OsString>,
    cwd: Option<OsString>,
    input: Option<Vec<u8>>,
}

fn host_storage<T>() -> Result<Box<std::mem::MaybeUninit<T>>, Error> {
    const { assert!(size_of::<T>() > 0) };
    #[cfg(feature = "qualification")]
    if std::env::var("VERO_LEDGER_FAULTS").as_deref() == Ok("hosted") {
        static COUNT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        if matches!(
            COUNT.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
            0..=2 | 4
        ) {
            return Err(Error::Allocation);
        }
    }
    let ptr = super::__vero_alloc(size_of::<T>(), align_of::<T>());
    if ptr.is_null() {
        return Err(Error::Allocation);
    }
    // __vero_alloc uses the global allocator and the exact Box layout.
    Ok(unsafe { Box::from_raw(ptr.cast()) })
}

fn copy_bytes(value: &[u8]) -> Result<Vec<u8>, Error> {
    #[cfg(feature = "qualification")]
    if value == b"refuse" && std::env::var("VERO_LEDGER_FAULTS").as_deref() == Ok("hosted") {
        return Err(Error::Allocation);
    }
    let mut owned = Vec::new();
    owned
        .try_reserve_exact(value.len())
        .map_err(|_| Error::Allocation)?;
    owned.extend_from_slice(value);
    Ok(owned)
}

fn copy_os(value: &[u8]) -> Result<OsString, Error> {
    copy_bytes(value).map(OsString::from_vec)
}

fn copy_arg(value: &[u8]) -> Result<OsString, Error> {
    if value.contains(&0) {
        return Err(Error::Argument);
    }
    copy_os(value)
}

#[unsafe(no_mangle)]
unsafe extern "C" fn __vero_command_new(
    p: *const u8,
    n: usize,
    views: *const View,
    count: usize,
    out: *mut *mut CommandBuilder,
) -> i32 {
    status((|| {
        let program = path(unsafe { bytes(p, n) })?;
        let program = copy_os(program.as_bytes())?;
        let mut args = Vec::new();
        args.try_reserve_exact(count)
            .map_err(|_| Error::Allocation)?;
        for i in 0..count {
            // The checked view [Str] and all its backing bytes live through this call.
            args.push(copy_arg(unsafe { (*views.add(i)).as_bytes() })?);
        }
        let builder = Box::write(
            host_storage()?,
            CommandBuilder {
                program,
                args,
                env: HashMap::new(),
                cwd: None,
                input: None,
            },
        );
        unsafe { out.write(Box::into_raw(builder)) };
        Ok(())
    })())
}

#[unsafe(no_mangle)]
unsafe extern "C" fn __vero_command_arg(
    cmd: &mut CommandBuilder,
    p: *const u8,
    n: usize,
    cwd: bool,
) -> i32 {
    status((|| {
        let value = unsafe { bytes(p, n) };
        if cwd {
            cmd.cwd = Some(copy_os(path(value)?.as_bytes())?);
        } else {
            let arg = copy_arg(value)?;
            cmd.args.try_reserve(1).map_err(|_| Error::Allocation)?;
            cmd.args.push(arg);
        }
        Ok(())
    })())
}

#[unsafe(no_mangle)]
unsafe extern "C" fn __vero_command_env(
    cmd: &mut CommandBuilder,
    key: *const u8,
    n: usize,
    val: *const u8,
    m: usize,
) -> i32 {
    status((|| {
        let key = unsafe { bytes(key, n) };
        let val = unsafe { bytes(val, m) };
        check_env_name(key)?;
        if val.contains(&0) {
            return Err(Error::Argument);
        }
        let value = copy_os(val)?;
        if let Some(slot) = cmd.env.get_mut(OsStr::from_bytes(key)) {
            *slot = value;
        } else {
            let key = copy_os(key)?;
            cmd.env.try_reserve(1).map_err(|_| Error::Allocation)?;
            cmd.env.insert(key, value);
        }
        Ok(())
    })())
}

#[unsafe(no_mangle)]
unsafe extern "C" fn __vero_command_stdin(cmd: &mut CommandBuilder, p: *const u8, n: usize) -> i32 {
    status(copy_bytes(unsafe { bytes(p, n) }).map(|input| cmd.input = Some(input)))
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

struct ChildPipes<'a> {
    stdout: Option<ChildStdout>,
    stderr: Option<ChildStderr>,
    stdin: Option<InputPipe<'a>>,
    fds: [PollFd; 3],
}

struct InputPipe<'a> {
    pipe: ChildStdin,
    bytes: &'a [u8],
    written: usize,
}

impl InputPipe<'_> {
    // A single nonblocking write per readiness round gives the output pipes
    // and deadline checks a turn even when the child is constantly reading.
    fn pump(&mut self) -> Result<bool, Error> {
        match self.pipe.write(&self.bytes[self.written..]) {
            Ok(0) => return Err(Error::Write),
            Ok(n) => self.written += n,
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted
                ) => {}
            Err(e) => return Err(os_error(&e).unwrap_or(Error::Write)),
        }
        Ok(self.written == self.bytes.len())
    }
}

fn nonblocking(fd: RawFd) -> io::Result<()> {
    unsafe extern "C" {
        fn fcntl(fd: RawFd, cmd: i32, ...) -> i32;
    }
    #[cfg(target_os = "macos")]
    const NONBLOCK: i32 = 4;
    #[cfg(target_os = "linux")]
    const NONBLOCK: i32 = 0o4000;
    let check = |n| {
        if n < 0 {
            Err(io::Error::last_os_error())
        } else {
            Ok(n)
        }
    };
    // F_GETFL, F_SETFL. A large write can block even after POLLOUT.
    let flags = retry(|| check(unsafe { fcntl(fd, 3) }))?;
    retry(|| check(unsafe { fcntl(fd, 4, flags | NONBLOCK) })).map(drop)
}

impl<'a> ChildPipes<'a> {
    fn take(child: &mut Child, input: Option<&'a [u8]>) -> Result<Self, Error> {
        const POLLIN: i16 = 1;
        const POLLOUT: i16 = 4;
        let stdout = child.stdout.take();
        let stderr = child.stderr.take();
        // Closing an explicitly empty pipe here delivers EOF immediately.
        let stdin = match child.stdin.take().zip(input) {
            Some((pipe, bytes)) if !bytes.is_empty() => {
                nonblocking(pipe.as_raw_fd()).map_err(|_| Error::Write)?;
                Some(InputPipe {
                    pipe,
                    bytes,
                    written: 0,
                })
            }
            _ => None,
        };
        let poll = |fd, events| PollFd {
            fd,
            events,
            revents: 0,
        };
        let fds = [
            poll(stdout.as_ref().map_or(-1, AsRawFd::as_raw_fd), POLLIN),
            poll(stderr.as_ref().map_or(-1, AsRawFd::as_raw_fd), POLLIN),
            poll(stdin.as_ref().map_or(-1, |s| s.pipe.as_raw_fd()), POLLOUT),
        ];
        Ok(Self {
            stdout,
            stderr,
            stdin,
            fds,
        })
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
            // Consume every readiness event before polling again, so a busy
            // stdout cannot starve stderr or stdin across visits.
            if let Some(i) = self.fds.iter().position(|fd| fd.revents != 0) {
                let fd = &mut self.fds[i];
                fd.revents = 0;
                if i == 2 {
                    if self.stdin.as_mut().expect("active stdin").pump()? {
                        fd.fd = -1;
                        self.stdin = None;
                    }
                    continue;
                }
                // No other reader: readiness (including HUP) permits one read.
                let read = if i == 0 {
                    self.stdout.as_mut().unwrap().read(chunk)
                } else {
                    self.stderr.as_mut().unwrap().read(chunk)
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
            match unsafe {
                poll(
                    self.fds.as_mut_ptr(),
                    self.fds.len() as PollCount,
                    timeout_ms,
                )
            } {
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
    mut pipes: ChildPipes<'_>,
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
        buffers[i].try_reserve(n).map_err(|_| Error::Allocation)?;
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
        let timeout_ms = timeout.as_nanos().div_ceil(1_000_000).min(i32::MAX as u128) as i32;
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

fn spawn(
    spec: &CommandBuilder,
    timeout_ms: i64,
    inherit: bool,
) -> Result<(Child, ChildPipes<'_>, Deadline), Error> {
    let timeout_ms = u64::try_from(timeout_ms).map_err(|_| Error::Argument)?;
    let mut builder = Command::new(&spec.program);
    builder.args(&spec.args).envs(&spec.env);
    if let Some(dir) = &spec.cwd {
        builder.current_dir(dir);
    }
    if !inherit {
        builder
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .stdin(Stdio::null());
    }
    if spec.input.is_some() {
        builder.stdin(Stdio::piped());
    }
    let deadline = Deadline {
        start: Instant::now(),
        budget: Duration::from_millis(timeout_ms),
    };
    loop {
        deadline.remaining()?;
        match builder.spawn() {
            Ok(mut child) => match ChildPipes::take(&mut child, spec.input.as_deref()) {
                Ok(pipes) => return Ok((child, pipes, deadline)),
                Err(e) => {
                    stop_child(&mut child)?;
                    return Err(e);
                }
            },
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
extern "C" fn __vero_command_status(cmd: &CommandBuilder, timeout_ms: i64, out: &mut i32) -> i32 {
    status_blocking(|| {
        let (mut child, mut pipes, deadline) = spawn(cmd, timeout_ms, true)?;
        // Output is inherited, so this only pumps a configured stdin.
        let result = pipes.next(&mut [], &deadline);
        drop(pipes);
        match result.and_then(|_| wait_until(&mut child, &deadline)) {
            Ok(exit) => {
                *out = exit_code(exit);
                Ok(())
            }
            Err(e) => {
                stop_child(&mut child)?;
                Err(e)
            }
        }
    })
}

#[unsafe(no_mangle)]
unsafe extern "C" fn __vero_command_output(
    cmd: &CommandBuilder,
    max_bytes: i64,
    timeout_ms: i64,
    out: *mut ProcessOutput,
) -> i32 {
    status_blocking(|| {
        let max_bytes = u64::try_from(max_bytes).map_err(|_| Error::Argument)?;
        let (mut child, pipes, deadline) = spawn(cmd, timeout_ms, false)?;
        let result = capture(pipes, max_bytes, &deadline)
            .and_then(|streams| Ok((streams, wait_until(&mut child, &deadline)?)));
        let ([stdout, stderr], exit) = match result {
            Ok(output) => output,
            Err(error) => {
                // Capture has already closed all configured pipes.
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
    })
}

// Only the private checked stream wrapper can use this owner. `next` lends
// its scratch buffer from an exclusive receiver until the end of a visit.
// The private stream cannot outlive the shared command loan. Replay
// borrows the configured bytes instead of copying or refcounting them.
struct ProcessStream<'a> {
    pipes: Option<ChildPipes<'a>>,
    child: Option<Child>,
    deadline: Deadline,
    chunk: [u8; PROCESS_CHUNK],
}

impl ProcessStream<'_> {
    fn stop(&mut self) -> Result<(), Error> {
        drop(self.pipes.take());
        match self.child.take() {
            Some(mut child) => stop_child(&mut child),
            None => Ok(()),
        }
    }
}

impl Drop for ProcessStream<'_> {
    fn drop(&mut self) {
        // Normal exits close explicitly so any cleanup error is reported.
        let _ = self.stop();
    }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn __vero_command_stream_start<'a>(
    cmd: &'a CommandBuilder,
    timeout_ms: i64,
    out: *mut *mut ProcessStream<'a>,
) -> i32 {
    status_blocking(|| {
        // Set aside the fixed chunk buffer before starting an external child.
        let storage = host_storage()?;
        let (child, pipes, deadline) = spawn(cmd, timeout_ms, false)?;
        let stream = Box::write(
            storage,
            ProcessStream {
                pipes: Some(pipes),
                child: Some(child),
                deadline,
                chunk: [0; PROCESS_CHUNK],
            },
        );
        unsafe { out.write(Box::into_raw(stream)) };
        Ok(())
    })
}

#[unsafe(no_mangle)]
unsafe extern "C" fn __vero_command_stream_next(
    stream: &mut ProcessStream<'_>,
    channel: *mut i32,
    view: *mut View,
) -> i32 {
    status_blocking(|| {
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
    })
}

#[unsafe(no_mangle)]
unsafe extern "C" fn __vero_command_stream_finish(
    stream: &mut ProcessStream<'_>,
    out: *mut i32,
) -> i32 {
    status_blocking(|| {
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
    })
}

#[unsafe(no_mangle)]
extern "C" fn __vero_command_stream_stop(stream: &mut ProcessStream<'_>) -> i32 {
    status(crate::retire(|| stream.stop()))
}

#[unsafe(no_mangle)]
unsafe extern "C" fn __vero_command_stream_drop(stream: *mut ProcessStream<'_>) {
    crate::retire(|| drop(unsafe { Box::from_raw(stream) }));
}

#[unsafe(no_mangle)]
unsafe extern "C" fn __vero_command_drop(cmd: *mut CommandBuilder) {
    drop(unsafe { Box::from_raw(cmd) });
}

#[unsafe(no_mangle)]
extern "C" fn __vero_process_exit(status: i32) -> ! {
    std::process::exit(status)
}
