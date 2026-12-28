// Linked into native Vero output. Generated calls pass live buffers of the stated length.

use std::alloc::{Layout, alloc, alloc_zeroed, dealloc};
use std::io::Write;
use std::sync::OnceLock;
use std::sync::atomic::Ordering::{AcqRel, Acquire, Relaxed, Release, SeqCst};
use std::sync::atomic::{AtomicU8, AtomicU16, AtomicU32, AtomicU64, AtomicUsize, Ordering, fence};
use std::time::Instant;

#[cfg(vero_gpu_runtime)]
mod runtime_gpu;
mod runtime_hosted;
mod runtime_net;
mod runtime_sched;
mod runtime_sync;
mod runtime_text;

#[unsafe(no_mangle)]
extern "C" fn __vero_instant_now_ns() -> u64 {
    static EPOCH: OnceLock<Instant> = OnceLock::new();
    u64::try_from(EPOCH.get_or_init(Instant::now).elapsed().as_nanos()).unwrap_or(u64::MAX)
}

#[unsafe(no_mangle)]
extern "C" fn __vero_sleep_ns(nanos: u64) -> bool {
    __vero_sleep_until_ns(__vero_instant_now_ns().saturating_add(nanos))
}

#[unsafe(no_mangle)]
extern "C" fn __vero_sleep_until_ns(deadline: u64) -> bool {
    runtime_sched::sleep_until(deadline)
}

fn sync_trap(message: &str) -> ! {
    let file = b"<std.sync>";
    unsafe {
        __vero_trap(
            message.as_ptr(),
            message.len(),
            file.as_ptr(),
            file.len(),
            0,
            0,
        )
    }
}

fn atomic_order(tag: u32) -> Ordering {
    match tag {
        0 => Relaxed,
        1 => Acquire,
        2 => Release,
        3 => AcqRel,
        4 => SeqCst,
        _ => sync_trap("invalid atomic ordering"),
    }
}

// Width is the checked scalar's native storage size (including one byte
// for bool). Inputs/outputs are zero-extended bit patterns, not signed values.
#[unsafe(no_mangle)]
unsafe extern "C" fn __vero_atomic(
    ptr: *mut u8,
    width: u8,
    op: u8,
    value: u64,
    desired: u64,
    order: u32,
    failure: u32,
) -> u64 {
    let order = atomic_order(order);
    let failure = atomic_order(failure);
    let valid = match op {
        0 => matches!(order, Relaxed | Acquire | SeqCst),
        1 => matches!(order, Relaxed | Release | SeqCst),
        3 => match failure {
            Relaxed => true,
            Acquire => matches!(order, Acquire | AcqRel | SeqCst),
            SeqCst => order == SeqCst,
            _ => false,
        },
        _ => true,
    };
    if !valid {
        sync_trap("invalid atomic ordering for this operation");
    }
    macro_rules! operate {
        ($atomic:ty, $scalar:ty) => {{
            let atom = unsafe { <$atomic>::from_ptr(ptr.cast::<$scalar>()) };
            let value = value as $scalar;
            let old = match op {
                0 => atom.load(order),
                1 => {
                    atom.store(value, order);
                    0
                }
                2 => atom.swap(value, order),
                3 => match atom.compare_exchange(value, desired as $scalar, order, failure) {
                    Ok(old) | Err(old) => old,
                },
                4 => atom.fetch_add(value, order),
                5 => atom.fetch_sub(value, order),
                _ => unreachable!("checked atomic operation"),
            };
            u64::from(old)
        }};
    }
    match width {
        1 => operate!(AtomicU8, u8),
        2 => operate!(AtomicU16, u16),
        4 => operate!(AtomicU32, u32),
        8 => operate!(AtomicU64, u64),
        _ => unreachable!("checked atomic width"),
    }
}

#[repr(C)]
struct RcHeader {
    strong: AtomicUsize,
    // Includes an implicit weak reference until payload destruction finishes.
    weak: AtomicUsize,
}

fn rc_layout(size: usize, align: usize) -> Option<(Layout, usize)> {
    Layout::new::<RcHeader>()
        .extend(Layout::from_size_align(size, align).ok()?)
        .ok()
}

#[unsafe(no_mangle)]
extern "C" fn __vero_rc_new(size: usize, align: usize) -> *mut RcHeader {
    let Some((layout, _)) = rc_layout(size, align) else {
        return std::ptr::null_mut();
    };
    let header = __vero_alloc_zeroed(layout.size(), layout.align()).cast::<RcHeader>();
    if !header.is_null() {
        unsafe {
            header.write(RcHeader {
                strong: AtomicUsize::new(1),
                weak: AtomicUsize::new(1),
            })
        };
    }
    header
}

#[unsafe(no_mangle)]
unsafe extern "C" fn __vero_rc_payload(header: *mut RcHeader, align: usize) -> *mut u8 {
    let (_, offset) = rc_layout(0, align).unwrap();
    unsafe { header.cast::<u8>().add(offset) }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn __vero_rc_free(header: *mut RcHeader, size: usize, align: usize) {
    let (layout, _) = rc_layout(size, align).unwrap();
    unsafe { __vero_dealloc(header.cast(), layout.size(), layout.align()) };
}

#[unsafe(no_mangle)]
unsafe extern "C" fn __vero_rc_update(header: *mut RcHeader, atomic: bool, op: u8) -> bool {
    let h = unsafe { &*header };
    let count = match op {
        0 | 2 | 3 => &h.strong,
        1 | 4 => &h.weak,
        _ => unreachable!("checked refcount operation"),
    };
    if op >= 3 {
        if atomic {
            let last = count.fetch_sub(1, Release) == 1;
            if last {
                fence(Acquire);
            }
            last
        } else {
            let ptr = count.as_ptr();
            let next = unsafe { ptr.read() } - 1;
            unsafe { ptr.write(next) };
            next == 0
        }
    } else {
        let increment = |n: usize| {
            if n == 0 && op == 2 {
                return None;
            }
            Some(
                n.checked_add(1)
                    .unwrap_or_else(|| sync_trap("reference count overflow")),
            )
        };
        if atomic {
            // Upgrade competes with the last strong release on this same
            // counter. A zero count is permanent, even during destruction.
            let ordering = if op == 2 { Acquire } else { Relaxed };
            count.try_update(ordering, Relaxed, increment).is_ok()
        } else {
            let ptr = count.as_ptr();
            let Some(next) = increment(unsafe { ptr.read() }) else {
                return false;
            };
            unsafe { ptr.write(next) };
            true
        }
    }
}

// A free identity holds its next safe generation; zero means live or retired.
// Relaxed suffices: only the generation is shared, never the pool's storage.
static POOL_GENERATIONS: [AtomicU8; 1023] = [const { AtomicU8::new(1) }; 1023];

#[unsafe(no_mangle)]
pub extern "C" fn __vero_pool_next_id() -> u32 {
    static CURSOR: AtomicUsize = AtomicUsize::new(0);
    let start = CURSOR.fetch_add(1, Relaxed) % POOL_GENERATIONS.len();
    for offset in 0..POOL_GENERATIONS.len() {
        let index = (start + offset) % POOL_GENERATIONS.len();
        let floor = u32::from(POOL_GENERATIONS[index].swap(0, Relaxed));
        if floor != 0 {
            // Descriptor: identity | first generation | highest issued.
            // An empty pool consumes no generations on release.
            return ((index as u32 + 1) << 16) | (floor << 8) | (floor - 1);
        }
    }
    0
}

#[unsafe(no_mangle)]
pub extern "C" fn __vero_pool_release_id(lease: u32) {
    if lease != 0
        && let Some(next) = (lease as u8).checked_add(1)
    {
        POOL_GENERATIONS[(lease >> 16) as usize - 1].store(next, Relaxed);
    }
}

// Leave headroom for allocator headers and page rounding so impossible
// isize::MAX requests refuse cleanly without overflowing libc mmap sizes.
const MAX_ALLOC_BYTES: usize = (isize::MAX as usize) - 65_536;

#[unsafe(no_mangle)]
pub extern "C" fn __vero_alloc(size: usize, align: usize) -> *mut u8 {
    if size == 0 || size > MAX_ALLOC_BYTES {
        return std::ptr::null_mut();
    }
    Layout::from_size_align(size, align).map_or(std::ptr::null_mut(), |layout| {
        // SAFETY: the nonzero layout was validated; callers initialize live slots.
        unsafe { alloc(layout) }
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn __vero_alloc_zeroed(size: usize, align: usize) -> *mut u8 {
    if size == 0 || size > MAX_ALLOC_BYTES {
        return std::ptr::null_mut();
    }
    Layout::from_size_align(size, align).map_or(std::ptr::null_mut(), |layout| {
        // Use the fallible allocation primitive, not the OOM handler.
        unsafe { alloc_zeroed(layout) }
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn __vero_dealloc(ptr: *mut u8, size: usize, align: usize) {
    if !ptr.is_null() {
        unsafe { dealloc(ptr, Layout::from_size_align_unchecked(size, align)) };
    }
}

struct ArenaHeader {
    capacity: usize,
    pos: usize,
}

fn arena_layout(capacity: usize) -> Option<(Layout, usize)> {
    let region = Layout::from_size_align(capacity, 8).ok()?;
    Layout::new::<ArenaHeader>().extend(region).ok()
}

#[unsafe(no_mangle)]
extern "C" fn __vero_arena_new(capacity: i64) -> *mut ArenaHeader {
    let Ok(capacity) = usize::try_from(capacity) else {
        return std::ptr::null_mut();
    };
    let Some((layout, _)) = arena_layout(capacity) else {
        return std::ptr::null_mut();
    };
    let header = __vero_alloc(layout.size(), layout.align()).cast::<ArenaHeader>();
    if header.is_null() {
        return std::ptr::null_mut();
    }
    unsafe { header.write(ArenaHeader { capacity, pos: 0 }) };
    header
}

#[unsafe(no_mangle)]
unsafe extern "C" fn __vero_arena_alloc(
    header: *mut ArenaHeader,
    size: usize,
    align: usize,
) -> *mut u8 {
    let h = unsafe { &mut *header };
    let offset = arena_layout(h.capacity).unwrap().1;
    let base = unsafe { header.cast::<u8>().add(offset) };
    let attempt = || {
        if !align.is_power_of_two() {
            return None;
        }
        let address = (base.addr()).checked_add(h.pos)?;
        let padding = address.wrapping_neg() & (align - 1);
        let start = h.pos.checked_add(padding)?;
        let end = start.checked_add(size)?;
        (end <= h.capacity).then_some((start, end))
    };
    let Some((start, end)) = attempt() else {
        return std::ptr::null_mut();
    };
    h.pos = end;
    unsafe { base.add(start) }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn __vero_arena_reset(header: *mut ArenaHeader) {
    unsafe { (*header).pos = 0 };
}

#[unsafe(no_mangle)]
unsafe extern "C" fn __vero_arena_free(header: *mut ArenaHeader) {
    let capacity = unsafe { (*header).capacity };
    let (layout, _) = arena_layout(capacity).unwrap();
    unsafe { dealloc(header.cast(), layout) };
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn __vero_hash_write(state: *mut u64, ptr: *const u8, len: usize) {
    let state = unsafe { &mut *state };
    for &byte in unsafe { bytes(ptr, len) } {
        *state = (*state ^ u64::from(byte)).wrapping_mul(0x100000001b3);
    }
}

unsafe fn bytes<'a>(ptr: *const u8, len: usize) -> &'a [u8] {
    if len == 0 {
        &[]
    } else {
        unsafe { std::slice::from_raw_parts(ptr, len) }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn __vero_trap(
    msg_ptr: *const u8,
    msg_len: usize,
    file_ptr: *const u8,
    file_len: usize,
    line: u64,
    col: u64,
) -> ! {
    let mut stderr = std::io::stderr().lock();
    let _ = stderr.write_all(unsafe { bytes(file_ptr, file_len) });
    let _ = write!(stderr, ":{line}:{col}: trap: ");
    let _ = stderr.write_all(unsafe { bytes(msg_ptr, msg_len) });
    let _ = stderr.write_all(b"\n");
    let _ = stderr.flush();
    std::process::abort()
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn __vero_write_stderr(ptr: *const u8, len: usize) {
    let _ = std::io::stderr()
        .lock()
        .write_all(unsafe { bytes(ptr, len) });
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn __vero_test_confirm(status: i32, err_ptr: *const u8, err_len: usize) {
    #[cfg(vero_gpu_runtime)]
    runtime_gpu::finish_probe();
    if let Some(path) = std::env::var_os("VERO_TEST_CONFIRM_PATH") {
        // The runner supplies a fresh path. A complete, length-framed record is required.
        let Ok(mut file) = std::fs::File::create(path) else {
            return;
        };
        let _ = file
            .write_all(b"VERO\x01")
            .and_then(|()| file.write_all(&status.to_le_bytes()))
            .and_then(|()| file.write_all(&(err_len as u64).to_le_bytes()))
            .and_then(|()| file.write_all(unsafe { bytes(err_ptr, err_len) }));
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn __vero_test_index() -> u64 {
    std::env::var("VERO_TEST_INDEX")
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(u64::MAX)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn __vero_compare_bytes(
    a: *const u8,
    n: usize,
    b: *const u8,
    m: usize,
) -> i32 {
    use std::cmp::Ordering;
    match unsafe { bytes(a, n).cmp(bytes(b, m)) } {
        Ordering::Less => -1,
        Ordering::Equal => 0,
        Ordering::Greater => 1,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn __vero_str_boundary(ptr: *const u8, len: usize, index: usize) -> i32 {
    i32::from(index == len || (unsafe { *ptr.add(index) } & 0xc0) != 0x80)
}

static REPORTED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

#[unsafe(no_mangle)]
pub unsafe extern "C" fn __vero_report_append(
    out: *mut u8,
    used: usize,
    limit: usize,
    ptr: *const u8,
    len: usize,
) -> usize {
    // Each fragment is a compiler-supplied UTF-8 name, punctuation or number.
    let text = unsafe { std::str::from_utf8_unchecked(bytes(ptr, len)) };
    let n = text.floor_char_boundary(limit - used);
    unsafe { std::ptr::copy_nonoverlapping(text.as_ptr(), out.add(used), n) };
    used + n
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn __vero_report_finish(out: *mut u8, used: usize) {
    REPORTED.store(true, std::sync::atomic::Ordering::Relaxed);
    unsafe {
        out.add(used).write(b'\n');
        __vero_write_stderr(out, used + 1);
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn __vero_report_status() -> i32 {
    i32::from(REPORTED.load(std::sync::atomic::Ordering::Relaxed))
}

#[unsafe(no_mangle)]
pub extern "C" fn __vero_debug_new() -> *mut Vec<u8> {
    Box::into_raw(Box::default())
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn __vero_debug_append(out: *mut Vec<u8>, ptr: *const u8, len: usize) {
    unsafe { &mut *out }.extend_from_slice(unsafe { bytes(ptr, len) });
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn __vero_debug_str(out: *mut Vec<u8>, ptr: *const u8, len: usize) {
    let value = unsafe { std::str::from_utf8_unchecked(bytes(ptr, len)) };
    let _ = write!(unsafe { &mut *out }, "{value:?}");
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn __vero_debug_u64(out: *mut Vec<u8>, value: u64, signed: i32) {
    let out = unsafe { &mut *out };
    if signed != 0 {
        let _ = write!(out, "{}", value as i64);
    } else {
        let _ = write!(out, "{value}");
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn __vero_debug_f64(out: *mut Vec<u8>, value: f64, narrow: i32) {
    let out = unsafe { &mut *out };
    if narrow != 0 {
        let _ = write!(out, "{:?}", value as f32);
    } else {
        let _ = write!(out, "{value:?}");
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn __vero_debug_finish(out: *mut Vec<u8>, test: i32) {
    let mut out = unsafe { Box::from_raw(out) };
    if test != 0 {
        unsafe { __vero_test_confirm(1, out.as_ptr(), out.len()) };
    } else {
        out.push(b'\n');
        unsafe { __vero_write_stderr(out.as_ptr(), out.len()) };
    }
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

    // A File slot owns a descriptor: 0 is closed, +(fd+1) is readable,
    // -(fd+1) is writable. C helpers return 0 on success, 1 on I/O failure
    // and only initialize out parameters on success.
    pub(super) fn retry<T>(mut call: impl FnMut() -> io::Result<T>) -> io::Result<T> {
        loop {
            match call() {
                Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
                result => return result,
            }
        }
    }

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

    unsafe fn read_into(input: Input, buf: *mut u8, len: usize, out: &mut i64) -> i32 {
        if len == 0 {
            *out = 0;
            return 0;
        }
        let buf = unsafe { slice::from_raw_parts_mut(buf, len) };
        match input.read(buf) {
            Ok(n) => {
                *out = n as i64;
                0
            }
            Err(_) => 1,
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
        let mut file = unsafe { borrow_file(handle) };
        let buf = unsafe { slice::from_raw_parts(buf, len) };
        // Write::write_all retries EINTR and advances past each accepted prefix.
        i32::from(file.write_all(buf).is_err())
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
        let result = retry(|| {
            // SAFETY: the checked receiver keeps this writable descriptor live.
            if unsafe { fsync(fd(handle)) } == 0 {
                Ok(())
            } else {
                Err(io::Error::last_os_error())
            }
        });
        i32::from(result.is_err())
    }

    #[unsafe(no_mangle)]
    unsafe extern "C" fn __vero_file_close(handle: &mut i64) -> i32 {
        let handle = std::mem::take(handle);
        i32::from(handle != 0 && !unsafe { close_fd(fd(handle)) })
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
            let Some(limit) = self.limit else { return Ok(None) };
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

    #[unsafe(no_mangle)]
    unsafe extern "C" fn __vero_lines_next(
        cursor: &mut LineCursor,
        ptr: &mut *const u8,
        len: &mut i64,
    ) -> i32 {
        match cursor.next_line() {
            Ok(Some(line)) => {
                *ptr = line.as_ptr();
                *len = line.len() as i64;
                0
            }
            Ok(None) => {
                *len = -1;
                0
            }
            Err(error) => error as i32,
        }
    }

    #[unsafe(no_mangle)]
    unsafe extern "C" fn __vero_lines_drop(cursor: *mut LineCursor) {
        drop(unsafe { Box::from_raw(cursor) });
    }
}
