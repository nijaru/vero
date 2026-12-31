use std::{sync::OnceLock, time::Instant};
use vero_core::{__vero_alloc, text as runtime_text};
mod runtime_hosted;
pub use runtime_hosted::os_status;
mod args;
pub mod qualification;
pub static SLEEP: OnceLock<fn(u64) -> bool> = OnceLock::new();
pub type BlockingRun = fn(run: unsafe fn(*mut u8), data: *mut u8, flags: u8) -> bool;
pub static BLOCKING: OnceLock<BlockingRun> = OnceLock::new();

const BLOCKING_CANCELLABLE: u8 = 1;
const BLOCKING_RETIREMENT: u8 = 2;

pub(crate) fn run_blocking<R, F: FnOnce() -> R>(retirement: bool, f: F) -> R {
    let Some(runner) = BLOCKING.get() else {
        return f();
    };
    let flags = if retirement { BLOCKING_RETIREMENT } else { 0 };
    run_with_hook(*runner, flags, f).expect("non-cancellable blocking op must complete")
}

pub(crate) fn run_blocking_cancellable<R, F: FnOnce() -> R>(f: F) -> Option<R> {
    let Some(runner) = BLOCKING.get() else {
        return Some(f());
    };
    run_with_hook(*runner, BLOCKING_CANCELLABLE, f)
}

fn run_with_hook<R, F: FnOnce() -> R>(runner: BlockingRun, flags: u8, f: F) -> Option<R> {
    struct Slot<R, F> {
        f: Option<F>,
        out: Option<R>,
    }
    unsafe fn trampoline<R, F: FnOnce() -> R>(ptr: *mut u8) {
        let slot = unsafe { &mut *ptr.cast::<Slot<R, F>>() };
        if let Some(f) = slot.f.take() {
            slot.out = Some(f());
        }
    }
    let mut slot = Slot {
        f: Some(f),
        out: None,
    };
    let ran = runner(trampoline::<R, F>, (&raw mut slot).cast(), flags);
    if ran { slot.out } else { None }
}
#[unsafe(no_mangle)]
pub extern "C" fn __vero_instant_now_ns() -> u64 {
    static EPOCH: OnceLock<Instant> = OnceLock::new();
    u64::try_from(EPOCH.get_or_init(Instant::now).elapsed().as_nanos()).unwrap_or(u64::MAX)
}

#[unsafe(no_mangle)]
extern "C" fn __vero_sleep_ns(nanos: u64) -> bool {
    __vero_sleep_until_ns(__vero_instant_now_ns().saturating_add(nanos))
}

#[unsafe(no_mangle)]
extern "C" fn __vero_sleep_until_ns(deadline: u64) -> bool {
    if let Some(sleep) = SLEEP.get() {
        return sleep(deadline);
    }
    std::thread::sleep(std::time::Duration::from_nanos(
        deadline.saturating_sub(__vero_instant_now_ns()),
    ));
    true
}
mod file_io {
    use std::ffi::{c_int, c_void};
    use std::fs::File;
    use std::io::{self, Read, Write};
    use std::mem::ManuallyDrop;
    use std::os::fd::{FromRawFd, RawFd};
    use std::slice;

    unsafe extern "C" {
        fn close(fd: c_int) -> c_int;
        fn fsync(fd: c_int) -> c_int;
        fn read(fd: c_int, buf: *mut c_void, len: usize) -> isize;
    }

    pub(super) fn retry<T>(mut call: impl FnMut() -> io::Result<T>) -> io::Result<T> {
        loop {
            match call() {
                Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
                result => return result,
            }
        }
    }

    // A File slot owns a descriptor: 0 is closed, +(fd+1) is readable,
    // -(fd+1) is writable. Decode only open handles.
    fn fd(handle: i64) -> RawFd {
        (handle.abs() - 1) as RawFd
    }

    // SAFETY: the caller must keep the nonzero handle open for the operation.
    unsafe fn borrow_file(handle: i64) -> ManuallyDrop<File> {
        ManuallyDrop::new(unsafe { File::from_raw_fd(fd(handle)) })
    }

    #[derive(Clone, Copy)]
    enum Input {
        File(i64),
        Stdin,
    }

    impl Input {
        fn read(self, buf: &mut [u8]) -> io::Result<usize> {
            match self {
                Self::File(handle) if handle > 0 => {
                    // SAFETY: the exclusive checked loan keeps the handle live.
                    let mut file = unsafe { borrow_file(handle) };
                    retry(|| file.read(buf))
                }
                Self::File(_) => Err(io::ErrorKind::InvalidInput.into()),
                Self::Stdin => retry(|| {
                    // Use the raw process fd, not Rust's buffered stdin: direct
                    // reads and the explicit line cursor share one position.
                    let n = unsafe { read(0, buf.as_mut_ptr().cast(), buf.len()) };
                    usize::try_from(n).map_err(|_| io::Error::last_os_error())
                }),
            }
        }
    }

    #[unsafe(no_mangle)]
    unsafe extern "C" fn __vero_file_read(
        handle: i64,
        buf: *mut u8,
        len: usize,
        out: &mut i64,
    ) -> i32 {
        if handle <= 0 {
            return 1;
        }
        unsafe { read_into(Input::File(handle), buf, len, out) }
    }

    #[unsafe(no_mangle)]
    unsafe extern "C" fn __vero_stdin_read(buf: *mut u8, len: usize, out: &mut i64) -> i32 {
        unsafe { read_into(Input::Stdin, buf, len, out) }
    }

    const CANCELLED_STATUS: i32 = 6;

    // Reads return 0 with a byte count on success, 1 with `out` untouched on error,
    // or 6 if cancelled while queued on a saturated blocking pool.
    unsafe fn read_into(input: Input, buf: *mut u8, len: usize, out: &mut i64) -> i32 {
        if len == 0 {
            *out = 0;
            return 0;
        }
        let buf = unsafe { slice::from_raw_parts_mut(buf, len) };
        match crate::run_blocking_cancellable(|| input.read(buf)) {
            Some(Ok(n)) => {
                *out = n as i64;
                0
            }
            Some(Err(_)) => 1,
            None => CANCELLED_STATUS,
        }
    }

    #[unsafe(no_mangle)]
    unsafe extern "C" fn __vero_file_write(handle: i64, buf: *const u8, len: usize) -> i32 {
        if handle >= 0 {
            return 1;
        }
        if len == 0 {
            return 0;
        }
        let buf = unsafe { slice::from_raw_parts(buf, len) };
        match crate::run_blocking_cancellable(|| {
            let mut file = unsafe { borrow_file(handle) };
            // Write::write_all retries EINTR and advances past each accepted prefix.
            file.write_all(buf)
        }) {
            Some(Ok(())) => 0,
            Some(Err(_)) => 1,
            None => CANCELLED_STATUS,
        }
    }

    #[unsafe(no_mangle)]
    extern "C" fn __vero_file_flush(handle: i64) -> i32 {
        // Unbuffered output, no durability guarantee.
        i32::from(handle >= 0)
    }

    #[unsafe(no_mangle)]
    extern "C" fn __vero_file_sync_all(handle: i64) -> i32 {
        if handle >= 0 {
            return 1;
        }
        match crate::run_blocking_cancellable(|| {
            retry(|| {
                // SAFETY: the checked receiver keeps this writable descriptor live.
                if unsafe { fsync(fd(handle)) } == 0 {
                    Ok(())
                } else {
                    Err(io::Error::last_os_error())
                }
            })
        }) {
            Some(Ok(())) => 0,
            Some(Err(_)) => 1,
            None => CANCELLED_STATUS,
        }
    }

    #[unsafe(no_mangle)]
    unsafe extern "C" fn __vero_file_close(handle: &mut i64) -> i32 {
        let handle = std::mem::take(handle);
        if handle == 0 {
            return 0;
        }
        let closed = crate::run_blocking(true, || unsafe { close_fd(fd(handle)) });
        i32::from(!closed)
    }

    // Takes ownership. Never retry close: the kernel may already have released
    // the fd, and a retry could close another operation's descriptor.
    pub(super) unsafe fn close_fd(fd: RawFd) -> bool {
        unsafe { close(fd) == 0 }
    }

    #[unsafe(no_mangle)]
    unsafe extern "C" fn __vero_file_drop(handle: &mut i64) {
        let _ = unsafe { __vero_file_close(handle) };
    }

    #[derive(Clone, Copy)]
    #[repr(i32)]
    enum LineError {
        Read = 1,
        TooLarge = 2,
        InvalidUtf8 = 3,
        Cancelled = 4,
    }

    const REFILL: usize = 4096;

    struct LineCursor {
        // For files, `from self` prevents closing the borrowed descriptor.
        input: Input,
        // A fatal framing error produces one Err item, then exhausts the cursor.
        limit: Option<usize>,
        crlf: bool,
        bytes: Vec<u8>,
        start: usize,
        valid_until: usize,
        eof: bool,
    }

    impl LineCursor {
        fn next_line(&mut self) -> Result<Option<&[u8]>, LineError> {
            // Framing errors stop the stream. Decode only after consuming
            // the record so malformed UTF-8 does not poison the next one.
            let Some(limit) = self.limit else {
                return Ok(None);
            };
            let record = self.next_record(limit).inspect_err(|_| self.limit = None)?;
            let Some(range) = record else { return Ok(None) };
            // Validate buffered records together. LF and CR are ASCII, so
            // stripping them cannot split a scalar. A partial scalar at the
            // refill boundary or an invalid later line stops the proof, not
            // delivery of earlier records. Retry from the next record after
            // an error, without reading ahead from the source.
            if range.end > self.valid_until {
                self.valid_until = match std::str::from_utf8(&self.bytes[range.start..]) {
                    Ok(_) => self.bytes.len(),
                    Err(err) => range.start + err.valid_up_to(),
                };
                if range.end > self.valid_until {
                    return Err(LineError::InvalidUtf8);
                }
            }
            Ok(Some(&self.bytes[range]))
        }

        fn next_record(
            &mut self,
            limit: usize,
        ) -> Result<Option<std::ops::Range<usize>>, LineError> {
            let mut scan = self.start;
            loop {
                if let Some(i) = super::runtime_text::find_byte(&self.bytes[scan..], b'\n') {
                    let newline = scan + i;
                    let start = self.start;
                    self.start = newline + 1;
                    // The byte budget counts raw bytes. Normalize only a
                    // complete CRLF pair, never a bare CR at EOF.
                    let end = if self.crlf && newline > start && self.bytes[newline - 1] == b'\r' {
                        newline - 1
                    } else {
                        newline
                    };
                    return Ok(Some(start..end));
                }
                let pending = self.bytes.len() - self.start;
                if pending > limit {
                    return Err(LineError::TooLarge);
                }
                if self.eof {
                    if self.start == self.bytes.len() {
                        return Ok(None);
                    }
                    let start = self.start;
                    self.start = self.bytes.len();
                    return Ok(Some(start..self.start));
                }

                // Only compact when refilling, and only scan newly read bytes
                // afterwards. A long line grows geometrically without rescanning.
                if self.start != 0 {
                    self.valid_until = 0;
                    self.bytes.copy_within(self.start.., 0);
                    self.bytes.truncate(self.bytes.len() - self.start);
                    self.start = 0;
                }
                scan = self.bytes.len();
                let refill = (limit - pending).saturating_add(1).min(REFILL);
                self.bytes
                    .try_reserve(refill)
                    .map_err(|_| LineError::Read)?;
                self.bytes.resize(scan + refill, 0);
                let read = self
                    .input
                    .read(&mut self.bytes[scan..])
                    .map_err(|_| LineError::Read)?;
                self.bytes.truncate(scan + read);
                self.eof = read == 0;
            }
        }
    }

    #[unsafe(no_mangle)]
    unsafe extern "C" fn __vero_file_lines(handle: i64, limit: u64, crlf: i32) -> *mut LineCursor {
        lines(Input::File(handle), limit, crlf != 0)
    }

    #[unsafe(no_mangle)]
    extern "C" fn __vero_stdin_lines(limit: u64, crlf: i32) -> *mut LineCursor {
        lines(Input::Stdin, limit, crlf != 0)
    }

    fn lines(input: Input, limit: u64, crlf: bool) -> *mut LineCursor {
        Box::into_raw(Box::new(LineCursor {
            input,
            crlf,
            limit: Some(usize::try_from(limit).unwrap_or(usize::MAX)),
            bytes: Vec::new(),
            start: 0,
            valid_until: 0,
            eof: false,
        }))
    }

    // EOF succeeds with len = -1. Only a nonnegative length on success
    // supplies a pointer, borrowed until the next advance or cursor drop.
    #[unsafe(no_mangle)]
    unsafe extern "C" fn __vero_lines_next(
        cursor: &mut LineCursor,
        ptr: &mut *const u8,
        len: &mut i64,
    ) -> i32 {
        match crate::run_blocking_cancellable(|| match cursor.next_line() {
            Ok(Some(line)) => Ok(Some((line.as_ptr(), line.len() as i64))),
            Ok(None) => Ok(None),
            Err(error) => Err(error),
        }) {
            Some(Ok(Some((p, n)))) => {
                *ptr = p;
                *len = n;
                0
            }
            Some(Ok(None)) => {
                *len = -1;
                0
            }
            Some(Err(error)) => error as i32,
            None => LineError::Cancelled as i32,
        }
    }

    #[unsafe(no_mangle)]
    unsafe extern "C" fn __vero_lines_drop(cursor: *mut LineCursor) {
        drop(unsafe { Box::from_raw(cursor) });
    }
}
