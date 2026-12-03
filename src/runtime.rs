//! Standalone, internal hosted-64 CPU runtime. Embedded as source by the compiler;
//! this file is not a compiler-crate module and has no source-language entry point.
//!
//! LLVM sees only opaque pointers and signless 64-bit integers. Collection
//! counts/offsets, I/O limits, argument indexes, status, layout parameters and
//! Context.argc use signed native integers. Decimal output has distinct i64/u64
//! entry points. Context is stack-owned by
//! native main; argv and its C strings remain borrowed until main returns. Main
//! calls k_rt_init before source execution to establish the process signal policy. Bytes
//! unallocated empty handles are null; other handles own Box<Vec<u8>> or Box<RawList>.
//! First insertion initializes the opaque owner through its writable handle slot;
//! list layout/callback metadata comes from that insertion's checked element type.
//! Neither Rust representation is exposed to generated code. Affine list elements have a generated drop
//! callback; copyable elements need no callback or element cleanup loop.
//!
//! Generated code owns layout, initialization, access checking and cleanup:
//! records drop fields in declaration order, locals/parameters in reverse order.
//! Runtime calls must not unwind. Typed errors release their temporary resources;
//! traps and fatal allocation conveniences provide no cleanup guarantee.
//! Explicit fallible reservation reports refusal without changing contents.

#[cfg(not(all(unix, target_pointer_width = "64")))]
compile_error!("Vero's internal native runtime requires a 64-bit Unix host");

use std::alloc::{Layout, alloc, dealloc, realloc};
use std::ffi::{CStr, OsStr, c_char, c_void};
use std::io::{Read, Write};
use std::os::fd::AsFd;
use std::os::unix::ffi::OsStrExt;
use std::ptr::{self, NonNull};

/// The only shared data layout with native main; never owns argv.
#[repr(C)]
pub struct Context {
    pub argc: i64,
    pub argv: *const *const c_char,
}

#[repr(i64)]
#[derive(Clone, Copy)]
enum IoError {
    Argument = 0,
    Open = 1,
    Read = 2,
    TooLarge = 3,
    Write = 4,
    InvalidPath = 5,
}

impl IoError {
    fn status(self) -> i64 {
        self as i64 + 1
    }
}

// Internal ABI violations have no source operation; generated defined traps
// always provide an explicit static location, never ambient or mutable state.
fn trap(code: i64) -> ! {
    report_trap(code, &[])
}

/// Report a defined trap at its checked source location without unwinding.
///
/// # Safety
/// location/len lend readable static diagnostic bytes through termination.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn k_rt_trap(code: i64, location: *const c_void, len: i64) -> ! {
    // SAFETY: generated code supplies a static location literal.
    report_trap(code, unsafe { view(location, len) })
}

fn report_trap(code: i64, location: &[u8]) -> ! {
    let message = match code {
        1 => "integer arithmetic overflow or zero divisor",
        2 => "index out of bounds",
        3 => "slice bounds invalid",
        5 => "exit status outside 0..255",
        7 => "shift count outside the integer width",
        8 => "negative wrapping shift or rotation count",
        9 => "integer conversion outside the destination range",
        10 => "text slice boundary invalid",
        11 => "negative capacity request",
        12 => "precondition failed",
        13 => "out of memory",
        14 => "capacity overflow",
        _ => "invalid internal ABI",
    };
    if ignore_sigpipe().is_ok() {
        let mut stderr = std::io::stderr().lock();
        let _ = writeln!(stderr, "vero trap: {message}").and_then(|()| {
            if location.is_empty() {
                return Ok(());
            }
            stderr.write_all(b"  at ")?;
            stderr.write_all(location)?;
            stderr.write_all(b"\n")
        });
    }
    std::process::exit(70)
}

/// Report a checked, static entry-error label best-effort without formatting
/// payloads or allocating a message. Reporting failure does not select status.
///
/// # Safety
/// data/len lend a live readable byte slice through this call. Generated code
/// supplies a constant qualified type/variant label, not a runtime object.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn k_rt_entry_error(data: *const c_void, len: i64) {
    // SAFETY: the generated caller lends its static label through this call.
    let name = unsafe { view(data, len) };
    if ignore_sigpipe().is_ok() {
        let mut stderr = std::io::stderr().lock();
        let _ = stderr
            .write_all(name)
            .and_then(|()| stderr.write_all(b"\n"));
    }
}

fn length(len: usize) -> i64 {
    // Every source count, including zero-sized elements, must fit native int.
    i64::try_from(len).unwrap_or_else(|_| trap(6))
}

fn index(len: usize, value: i64, location: &[u8]) -> usize {
    let index = usize::try_from(value).unwrap_or_else(|_| report_trap(2, location));
    if index >= len {
        report_trap(2, location);
    }
    index
}

/// # Safety
/// For nonzero len, data points to that many readable bytes in one allocation,
/// alive and not mutated for the returned borrow. Zero-length views may be null.
unsafe fn view<'a>(data: *const c_void, len: i64) -> &'a [u8] {
    let len = usize::try_from(len).unwrap_or_else(|_| trap(6));
    if len > isize::MAX as usize {
        trap(6);
    }
    if len == 0 {
        return &[];
    }
    if data.is_null() {
        trap(6);
    }
    // SAFETY: the caller lends a live, readable allocation for this borrow;
    // non-nullness and the addressable slice length are checked above.
    unsafe { std::slice::from_raw_parts(data.cast::<u8>(), len) }
}

fn read_file(path: &[u8], limit: i64) -> Result<Vec<u8>, IoError> {
    let detection_size = detection_size(limit)?;
    if path.contains(&0) {
        return Err(IoError::InvalidPath);
    }
    let file = std::fs::File::open(std::path::Path::new(OsStr::from_bytes(path)))
        .map_err(|_| IoError::Open)?;
    read_bounded(file, detection_size)
}

fn detection_size(limit: i64) -> Result<usize, IoError> {
    usize::try_from(limit)
        .ok()
        .and_then(|limit| limit.checked_add(1))
        .filter(|&size| size <= isize::MAX as usize)
        .ok_or(IoError::TooLarge)
}

fn read_stdin(limit: i64) -> Result<Vec<u8>, IoError> {
    let detection_size = detection_size(limit)?;
    read_bounded(standard_input()?, detection_size)
}

fn standard_input() -> Result<std::fs::File, IoError> {
    // Read the descriptor directly: no buffered read-ahead, and Rust's
    // global stdin would mask EBADF as EOF.
    std::io::stdin()
        .as_fd()
        .try_clone_to_owned()
        .map(std::fs::File::from)
        .map_err(|_| IoError::Read)
}

fn read_into(mut reader: impl Read, buffer: &mut [u8]) -> Result<usize, IoError> {
    loop {
        match reader.read(buffer) {
            Ok(count) => return Ok(count),
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => return Err(IoError::Read),
        }
    }
}

fn read_bounded(reader: impl Read, detection_size: usize) -> Result<Vec<u8>, IoError> {
    let mut bytes = Vec::new();
    reader
        .take(detection_size as u64)
        .read_to_end(&mut bytes)
        .map_err(|_| IoError::Read)?;
    if bytes.len() == detection_size {
        return Err(IoError::TooLarge);
    }
    Ok(bytes)
}

fn ignore_sigpipe() -> Result<(), IoError> {
    // The former Rust main ignored SIGPIPE during std initialization. LLVM's C
    // main does not run that initialization: preserve the same process policy so
    // broken pipes are typed Write errors, and broken stderr cannot defeat exit70.
    // Native main initializes this once. Trap/entry diagnostics also call it
    // defensively so broken stderr cannot defeat termination. This private
    // runtime owns the process; it is not an embedding ABI.
    unsafe extern "C" {
        // Unix signal handlers are pointer-sized. Opaque pointers also represent
        // the special SIG_IGN (1) and SIG_ERR (-1) values, not callable Rust fns.
        fn signal(number: i32, handler: *const c_void) -> *const c_void;
    }
    // SAFETY: SIGPIPE is 13 on the hosted Unix targets, and SIG_IGN is the
    // documented sentinel 1. No Rust callback, allocation or borrowed data escapes.
    let previous = unsafe { signal(13, ptr::without_provenance(1)) };
    if previous.addr() == usize::MAX {
        Err(IoError::Write)
    } else {
        Ok(())
    }
}

/// Initialize the private hosted process before entering Vero functions.
#[unsafe(no_mangle)]
pub extern "C" fn k_rt_init() {
    if ignore_sigpipe().is_err() {
        trap(6);
    }
}

fn stdout() -> Result<std::fs::File, IoError> {
    standard_output(std::io::stdout().as_fd())
}

fn standard_output(fd: std::os::fd::BorrowedFd<'_>) -> Result<std::fs::File, IoError> {
    // Rust's global streams treat EBADF as a successful sink. Direct File I/O
    // on a duplicate preserves failures and closes the duplicate on every exit.
    fd.try_clone_to_owned()
        .map(std::fs::File::from)
        .map_err(|_| IoError::Write)
}

/// # Safety
/// ctx points to a live, initialized Context borrowed through this call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn k_rt_argument_count(ctx: *const c_void) -> i64 {
    if ctx.is_null() {
        trap(6);
    }
    // SAFETY: the caller lends an initialized context.
    let count = unsafe { (*ctx.cast::<Context>()).argc };
    if count < 0 {
        trap(6);
    }
    count
}

/// Copy only the selected Unix argument, including executable index zero.
///
/// # Safety
/// ctx points to an initialized Context. For each index below argc, argv points
/// to a live, non-null, NUL-terminated C string. out is aligned, writable pointer
/// storage, exclusive and disjoint from ctx/argv. The caller owns a successful
/// handle and must drop it exactly once; errors leave out null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn k_rt_argument(
    ctx: *const c_void,
    argument_index: i64,
    out: *mut *mut c_void,
) -> i64 {
    if out.is_null() || ctx.is_null() {
        trap(6);
    }
    // SAFETY: out is exclusive writable pointer storage supplied by the caller.
    unsafe { out.write(ptr::null_mut()) };
    // SAFETY: ctx is a live, properly aligned Context borrowed from native main.
    let ctx = unsafe { &*ctx.cast::<Context>() };
    if ctx.argc < 0 {
        trap(6);
    }
    if argument_index < 0 || argument_index >= ctx.argc {
        return IoError::Argument.status();
    }
    let argument_index = usize::try_from(argument_index).unwrap_or_else(|_| trap(6));
    if ctx.argv.is_null() {
        trap(6);
    }
    // SAFETY: the bounds above establish a valid argv slot, borrowed from main.
    let argument = unsafe { *ctx.argv.add(argument_index) };
    if argument.is_null() {
        trap(6);
    }
    // SAFETY: this selected argv entry is a live NUL-terminated C string.
    let bytes = unsafe { CStr::from_ptr(argument) }.to_bytes().to_vec();
    // SAFETY: same exclusive output slot; ownership passes to the caller.
    unsafe { out.write(bytes_owner(bytes)) };
    0
}

/// # Safety
/// data/len describe a live read-only byte view (null is allowed only for len 0).
/// out is exclusive aligned writable pointer storage, disjoint from the view.
/// Success transfers one Bytes owner to out; all typed errors leave out null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn k_rt_read_file(
    data: *const c_void,
    len: i64,
    limit: i64,
    out: *mut *mut c_void,
) -> i64 {
    if out.is_null() {
        trap(6);
    }
    // SAFETY: the caller lends its path view for the duration of this call.
    let path = unsafe { view(data, len) };
    // SAFETY: the caller supplies exclusive writable output storage.
    unsafe { read_result(out, read_file(path, limit)) }
}

/// # Safety
/// out is an exclusive writable pointer slot for the returned Bytes owner.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn k_rt_read_stdin(limit: i64, out: *mut *mut c_void) -> i64 {
    // SAFETY: the caller supplies the output slot specified above.
    unsafe { read_result(out, read_stdin(limit)) }
}

/// # Safety
/// For nonzero len, data lends that many initialized writable bytes in a
/// single live allocation for this call. out is a disjoint writable i64 slot.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn k_rt_stdin_read_into(data: *mut c_void, len: i64, out: *mut i64) -> i64 {
    let len = usize::try_from(len).unwrap_or_else(|_| trap(6));
    if len > isize::MAX as usize || (len != 0 && data.is_null()) || out.is_null() {
        trap(6);
    }
    // SAFETY: the caller supplies exclusive writable output storage.
    unsafe { out.write(0) };
    if len == 0 {
        return 0;
    }
    // SAFETY: the checked caller lends its initialized byte slice exclusively.
    let buffer = unsafe { std::slice::from_raw_parts_mut(data.cast::<u8>(), len) };
    match standard_input().and_then(|reader| read_into(reader, buffer)) {
        Ok(count) => {
            // SAFETY: the same output slot is still exclusively lent.
            unsafe { out.write(length(count)) };
            0
        }
        Err(error) => error.status(),
    }
}

/// # Safety
/// out is an exclusive writable pointer slot.
unsafe fn read_result(out: *mut *mut c_void, result: Result<Vec<u8>, IoError>) -> i64 {
    if out.is_null() {
        trap(6);
    }
    // SAFETY: the caller supplies exclusive writable output storage.
    unsafe { out.write(ptr::null_mut()) };
    match result {
        Ok(bytes) => {
            // SAFETY: same output slot; transfer the sole new owner.
            unsafe { out.write(bytes_owner(bytes)) };
            0
        }
        Err(error) => error.status(),
    }
}

/// # Safety
/// data/len describe a live read-only byte view, borrowed through this call.
/// Null is permitted only for len 0.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn k_rt_print_view(data: *const c_void, len: i64) -> i64 {
    // SAFETY: the caller lends the readable view through the write and flush.
    let bytes = unsafe { view(data, len) };
    let result = (|| {
        let mut stdout = stdout()?;
        stdout.write_all(bytes).map_err(|_| IoError::Write)?;
        stdout.flush().map_err(|_| IoError::Write)
    })();
    result.err().map_or(0, IoError::status)
}

/// Write all bytes to a process stream without userspace buffering.
///
/// # Safety
/// data/len lend a live read-only byte view through this call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn k_rt_write_standard(stream: i64, data: *const c_void, len: i64) -> i64 {
    // SAFETY: the checked caller lends this byte view for the operation.
    let bytes = unsafe { view(data, len) };
    if bytes.is_empty() {
        return 0;
    }
    write_standard(stream, |output| output.write_all(bytes))
}

#[unsafe(no_mangle)]
pub extern "C" fn k_rt_write_standard_int(stream: i64, value: i64) -> i64 {
    write_standard(stream, |output| write!(output, "{value}"))
}

// A stream number is not an owned descriptor, and it may be closed. Go
// directly to the OS rather than hiding EBADF in Rust's global streams or
// requiring a free descriptor for dup(). No descriptor is retained or closed.
struct ProcessOutput(i32);

impl Write for ProcessOutput {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        unsafe extern "C" {
            fn write(fd: i32, buf: *const c_void, len: usize) -> isize;
        }
        // SAFETY: bytes are readable for len bytes through this call; write
        // neither retains the buffer nor requires an open fd for memory safety.
        let written = unsafe { write(self.0, bytes.as_ptr().cast(), bytes.len()) };
        if written < 0 {
            Err(std::io::Error::last_os_error())
        } else {
            Ok(written as usize)
        }
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(()) // No userspace buffer.
    }
}

fn write_standard(
    stream: i64,
    write: impl FnOnce(&mut ProcessOutput) -> std::io::Result<()>,
) -> i64 {
    let fd = match stream {
        0 => 1,
        1 => 2,
        _ => trap(6),
    };
    // Write's write_all/write_fmt retry interrupted and partial writes.
    write(&mut ProcessOutput(fd))
        .err()
        .map_or(0, |_| IoError::Write.status())
}

#[unsafe(no_mangle)]
pub extern "C" fn k_rt_print_i64(value: i64) -> i64 {
    print_decimal(value)
}

#[unsafe(no_mangle)]
pub extern "C" fn k_rt_print_u64(value: u64) -> i64 {
    print_decimal(value)
}

fn print_decimal(value: impl std::fmt::Display) -> i64 {
    let result = (|| {
        let mut stdout = stdout()?;
        writeln!(stdout, "{value}").map_err(|_| IoError::Write)?;
        stdout.flush().map_err(|_| IoError::Write)
    })();
    result.err().map_or(0, IoError::status)
}

#[unsafe(no_mangle)]
pub extern "C" fn k_rt_bytes_new() -> *mut c_void {
    ptr::null_mut()
}

fn bytes_owner(bytes: Vec<u8>) -> *mut c_void {
    if bytes.is_empty() {
        ptr::null_mut()
    } else {
        Box::into_raw(Box::new(bytes)).cast()
    }
}

/// # Safety
/// handle points to the exclusively borrowed writable slot of a live Bytes owner.
/// No view or other loan into its storage may remain live across this call.
/// Returns 0 on success, 1 on allocator refusal, or 2 on capacity overflow.
/// Failure preserves the owner and contents; success reserves additional bytes.
/// Negative additional counts trap; location/len lend static diagnostic bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn k_rt_bytes_try_reserve(
    handle: *mut *mut c_void,
    additional: i64,
    location: *const c_void,
    len: i64,
) -> i64 {
    if additional < 0 {
        // SAFETY: the checked caller supplies a static diagnostic literal.
        report_trap(11, unsafe { view(location, len) });
    }
    let Ok(additional) = usize::try_from(additional) else {
        return 2;
    };
    // SAFETY: the caller lends its initialized owner slot exclusively.
    unsafe { bytes_try_reserve(&mut *handle, additional) }
}

// SAFETY: slot is the exclusively borrowed initialized Bytes owner slot.
unsafe fn bytes_try_reserve(slot: &mut *mut c_void, additional: usize) -> i64 {
    if additional == 0 {
        return 0;
    }
    let len = if slot.is_null() {
        0
    } else {
        // SAFETY: the nonnull handle owns an initialized Vec<u8>.
        unsafe { (&*slot.cast::<Vec<u8>>()).len() }
    };
    if len
        .checked_add(additional)
        .is_none_or(|capacity| capacity > isize::MAX as usize)
    {
        return 2;
    }
    if !slot.is_null() {
        // SAFETY: the caller's exclusive loan covers the existing owner.
        let bytes = unsafe { &mut *slot.cast::<Vec<u8>>() };
        return if bytes.try_reserve(additional).is_ok() {
            0
        } else {
            1
        };
    }
    let mut bytes = Vec::<u8>::new();
    if bytes.try_reserve(additional).is_err() {
        return 1;
    }
    // A reservation on an empty buffer must retain capacity, unlike an empty
    // copy. Allocate the Box-compatible metadata fallibly, publishing the owner
    // only after both allocations succeed. On failure, bytes frees its payload.
    // SAFETY: Vec<u8> has a nonzero valid layout; null is handled before writing.
    let owner = unsafe { alloc(Layout::new::<Vec<u8>>()) }.cast::<Vec<u8>>();
    if owner.is_null() {
        return 1;
    }
    // SAFETY: the allocation is aligned and large enough for this Vec. Moving it
    // initializes unique ownership, later consumed by k_rt_bytes_drop's Box.
    unsafe { owner.write(bytes) };
    *slot = owner.cast();
    0
}

/// # Safety
/// handle lends an initialized Bytes owner slot exclusively. data/len lend a
/// readable ByteView disjoint from the destination slot and its byte allocation,
/// even if growth is unnecessary. Empty views may have null data.
/// Returns 0 on success, 1 on allocator refusal, or 2 on combined length overflow.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn k_rt_bytes_try_extend(
    handle: *mut *mut c_void,
    data: *const c_void,
    len: i64,
) -> i64 {
    // SAFETY: the checked source remains live and disjoint across reservation.
    let source = unsafe { view(data, len) };
    if source.is_empty() {
        return 0;
    }
    // SAFETY: the initialized slot is exclusively borrowed.
    let slot = unsafe { &mut *handle };
    // SAFETY: reserve uses that same exclusive loan.
    let status = unsafe { bytes_try_reserve(slot, source.len()) };
    if status == 0 {
        // SAFETY: the nonempty reservation established a live owner with room
        // for the entire disjoint source. This copy does not grow the buffer.
        let bytes = unsafe { &mut *slot.cast::<Vec<u8>>() };
        bytes.extend_from_slice(source);
    }
    status
}

/// # Safety
/// handle lends an initialized Bytes owner slot exclusively, with no live views.
/// The caller has checked 0 <= start <= end <= entry length without changing the
/// slot or its bytes since that check. Offsets refer to that same entry prefix.
/// Returns 0 on success, 1 on allocator refusal, or 2 on combined length overflow.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn k_rt_bytes_try_extend_within(
    handle: *mut *mut c_void,
    start: i64,
    end: i64,
) -> i64 {
    if start == end {
        return 0;
    }
    // The checked offsets are within the existing buffer and fit usize.
    let range = start as usize..end as usize;
    // SAFETY: the caller lends this slot exclusively with no views into it.
    let slot = unsafe { &mut *handle };
    // SAFETY: reserve uses the same exclusive loan. No pointer into the byte
    // allocation is kept across this potentially relocating call.
    let status = unsafe { bytes_try_reserve(slot, range.len()) };
    if status == 0 {
        // SAFETY: the nonempty reservation keeps the entry prefix and supplies
        // room for the full copy. Reuse the offsets on the new backing.
        let bytes = unsafe { &mut *slot.cast::<Vec<u8>>() };
        bytes.extend_from_within(range);
    }
    status
}

/// # Safety
/// handle is the sole live Bytes owner from this runtime. No loans remain;
/// ownership is consumed exactly once, including on typed-error cleanup paths.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn k_rt_bytes_drop(handle: *mut c_void) {
    if !handle.is_null() {
        // SAFETY: the caller transfers the unique allocated owner for destruction.
        unsafe { drop(Box::from_raw(handle.cast::<Vec<u8>>())) };
    }
}

// A backing owns the original Bytes metadata and allocation. Retaining it
// changes only the count, and unique recovery needs no allocation or byte copy.
// Managed owners are confined to the current execution context.
struct TextBacking {
    owners: std::cell::Cell<usize>,
    #[expect(
        clippy::box_collection,
        reason = "keep the original Bytes handle for allocation-free recovery"
    )]
    bytes: Box<Vec<u8>>,
}

/// # Safety
/// bytes is the sole live Bytes owner with validated UTF-8 and no live loans.
/// out is separate writable pointer storage. Zero transfers ownership to out;
/// one leaves bytes untouched and does not initialize out.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn k_rt_text_freeze(bytes: *mut c_void, out: *mut *mut c_void) -> i64 {
    if bytes.is_null() {
        // SAFETY: the caller provided the exclusive output slot.
        unsafe { out.write(ptr::null_mut()) };
        return 0;
    }
    // SAFETY: TextBacking has nonzero size. The layout is also used by Box.
    let backing = unsafe { alloc(Layout::new::<TextBacking>()) }.cast::<TextBacking>();
    if backing.is_null() {
        return 1;
    }
    // SAFETY: allocation succeeded. Transfer the original Vec owner and
    // publish the initialized backing without any further fallible work.
    unsafe {
        backing.write(TextBacking {
            owners: std::cell::Cell::new(1),
            bytes: Box::from_raw(bytes.cast::<Vec<u8>>()),
        });
        out.write(backing.cast());
    }
    0
}

/// # Safety
/// handle is a live Text backing borrowed within its execution context, or null.
/// The caller acquires one new owner of the returned handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn k_rt_text_share(handle: *mut c_void) -> *mut c_void {
    if !handle.is_null() {
        // SAFETY: a nonnull handle lends initialized backing in this context.
        let backing = unsafe { &*handle.cast::<TextBacking>() };
        backing.owners.set(
            backing
                .owners
                .get()
                .checked_add(1)
                .unwrap_or_else(|| trap(6)),
        );
    }
    handle
}

/// # Safety
/// handle is a live Text backing borrowed in its execution context, or null.
/// Neither this call nor the output pointer retains ownership.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn k_rt_text_data(handle: *const c_void) -> *const c_void {
    if handle.is_null() {
        return ptr::null();
    }
    // SAFETY: a nonnull handle lends initialized backing.
    unsafe { (*handle.cast::<TextBacking>()).bytes.as_ptr().cast() }
}

/// # Safety
/// handle is a live Text backing borrowed in its execution context, or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn k_rt_text_len(handle: *const c_void) -> i64 {
    if handle.is_null() {
        return 0;
    }
    // SAFETY: a nonnull handle lends initialized backing.
    length(unsafe { (*handle.cast::<TextBacking>()).bytes.len() })
}

/// # Safety
/// Transfers one live Text owner with no remaining loans through it, or null.
/// out is separate writable pointer storage. Zero transfers a Bytes owner to
/// out; one preserves the Text owner and does not initialize out.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn k_rt_text_recover_bytes(
    handle: *mut c_void,
    out: *mut *mut c_void,
) -> i64 {
    let bytes = if handle.is_null() {
        ptr::null_mut()
    } else {
        let backing = handle.cast::<TextBacking>();
        // SAFETY: nonnull is live; only the last owner can dismantle it.
        if unsafe { (*backing).owners.get() } != 1 {
            return 1;
        }
        // SAFETY: no other owners or loans remain. Moving out of the Box
        // releases only the backing metadata; Bytes recovers its original Box.
        let TextBacking { bytes, .. } = *unsafe { Box::from_raw(backing) };
        Box::into_raw(bytes).cast()
    };
    // SAFETY: the caller provided the exclusive output slot.
    unsafe { out.write(bytes) };
    0
}

/// # Safety
/// Consumes one live Text owner, or null, within the owning execution context.
/// No loans through this owner remain.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn k_rt_text_drop(handle: *mut c_void) {
    if handle.is_null() {
        return;
    }
    let backing = handle.cast::<TextBacking>();
    // SAFETY: a nonnull handle lends initialized backing with positive count.
    let owners = unsafe { &(*backing).owners };
    if owners.get() == 1 {
        // SAFETY: last owner; no loans remain. Drops both metadata and Bytes.
        unsafe { drop(Box::from_raw(backing)) };
    } else {
        owners.set(owners.get() - 1);
    }
}

/// # Safety
/// data/len describe a live, readable ByteView throughout this call.
/// A zero-length view may have a null data pointer.
/// Returns len on success or the first invalid sequence's starting byte offset.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn k_rt_text_validate(data: *const c_void, len: i64) -> i64 {
    // SAFETY: the caller lends the readable byte allocation. Validation creates
    // no owner; the compiler retains its loan when constructing the TextView.
    match std::str::from_utf8(unsafe { view(data, len) }) {
        Ok(_) => len,
        Err(error) => length(error.valid_up_to()),
    }
}

/// # Safety
/// data/len describe a live, readable, valid UTF-8 TextView throughout this call.
/// A zero-length view may have a null data pointer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn k_rt_text_count_scalars(data: *const c_void, len: i64) -> i64 {
    // SAFETY: the caller lends the byte allocation and its TextView invariant.
    // Only checked literals, successful validation, and validity-preserving operations produce it;
    // counting must not revalidate an already validated descriptor.
    let text = unsafe { std::str::from_utf8_unchecked(view(data, len)) };
    length(text.chars().count())
}

/// # Safety
/// handle is a live Bytes handle, shared-borrowed through this call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn k_rt_bytes_len(handle: *const c_void) -> i64 {
    if handle.is_null() {
        return 0;
    }
    // SAFETY: the nonempty handle lends a live, initialized Box<Vec<u8>>.
    let bytes = unsafe { &*handle.cast::<Vec<u8>>() };
    length(bytes.len())
}

/// # Safety
/// handle is a live Bytes handle. The returned read-only data pointer remains
/// valid only while its owner is live and neither mutated nor transferred.
/// The compiler must preserve that loan; this call does not extend its lifetime.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn k_rt_bytes_data(handle: *const c_void) -> *const c_void {
    if handle.is_null() {
        return ptr::null();
    }
    // SAFETY: the nonempty handle lends the live Vec without changing ownership.
    let bytes = unsafe { &*handle.cast::<Vec<u8>>() };
    bytes.as_ptr().cast()
}

/// # Safety
/// handle points to the exclusively borrowed writable slot of a live Bytes owner.
/// No view or other loan into its storage may remain live across mutation.
/// Returns 0 on success, 1 on allocator refusal, or 2 on count overflow.
/// Refusal preserves the owner, data pointer, length, capacity, and prefix.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn k_rt_bytes_try_push(handle: *mut *mut c_void, value: u8) -> i64 {
    // SAFETY: the initialized slot is exclusively borrowed.
    let slot = unsafe { &mut *handle };
    // SAFETY: reserve uses that same exclusive loan.
    let status = unsafe { bytes_try_reserve(slot, 1) };
    if status == 0 {
        // SAFETY: reserving one byte established a live owner with spare capacity.
        let bytes = unsafe { &mut *slot.cast::<Vec<u8>>() };
        bytes.push(value);
    }
    status
}

/// # Safety
/// handle is a live Bytes handle, exclusively borrowed through this call.
/// No view or other loan into its storage may overlap the mutation.
/// location/len lend static diagnostic bytes through this call or a trap.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn k_rt_bytes_set(
    handle: *mut c_void,
    at: i64,
    value: u8,
    location: *const c_void,
    len: i64,
) {
    // SAFETY: the checked caller supplies a static diagnostic literal.
    let location = unsafe { view(location, len) };
    // The empty sentinel has no indexed element; check before dereferencing it.
    // SAFETY: the caller lends the initialized owner, including the empty sentinel.
    let at = index(unsafe { k_rt_bytes_len(handle) } as usize, at, location);
    // SAFETY: a valid index proves this is a live nonempty Vec, lent exclusively.
    let bytes = unsafe { &mut *handle.cast::<Vec<u8>>() };
    bytes[at] = value;
}

/// Internal slice status: 0 success, 1 invalid bounds.
#[unsafe(no_mangle)]
pub extern "C" fn k_rt_slice_status(len: i64, start: i64, end: i64) -> i64 {
    i64::from(start < 0 || end < start || end > len)
}

/// # Safety
/// data/len lend a live valid UTF-8 TextView; empty views may have null data.
/// Returns 0 on success, 1 for bounds, 2/3 for start/end boundary failure.
/// Bounds are checked before reading either endpoint; start takes precedence.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn k_rt_text_slice_status(
    data: *const c_void,
    len: i64,
    start: i64,
    end: i64,
) -> i64 {
    if k_rt_slice_status(len, start, end) != 0 {
        return 1;
    }
    // SAFETY: the caller lends readable valid text. Valid UTF-8 starts a scalar
    // at every non-continuation byte. Bounds above prove each indexed offset is
    // within the allocation (the end-of-view endpoint needs no byte access).
    let bytes = unsafe { view(data, len) };
    let boundary = |offset| offset == len || bytes[offset as usize] & 0xc0 != 0x80;
    if !boundary(start) {
        2
    } else if !boundary(end) {
        3
    } else {
        0
    }
}

/// The callback receives (context, slot), destroys the value in place, and
/// does not deallocate its slot.
/// It must not unwind or access/reenter the enclosing list. Copyable elements
/// use a null callback, so destruction does not visit each element.
type DropElement = unsafe extern "C" fn(*mut c_void, *mut c_void);

struct RawList {
    data: NonNull<u8>,
    // Non-ZST owners initialize [head, head + len) in the allocation.
    // ZSTs use a logical count with head == 0 and no allocation.
    head: usize,
    len: usize,
    capacity: usize,
    element: Layout,
    drop_element: Option<DropElement>,
    context: *mut c_void,
}

impl RawList {
    fn new(context: *mut c_void, size: i64, align: i64, drop_element: Option<DropElement>) -> Self {
        let size = usize::try_from(size).unwrap_or_else(|_| trap(6));
        let align = usize::try_from(align).unwrap_or_else(|_| trap(6));
        let element = Layout::from_size_align(size, align).unwrap_or_else(|_| trap(6));
        // Generated layouts are allocation sizes, not unpadded field extents.
        if !size.is_multiple_of(align) {
            trap(6);
        }
        // Non-null, aligned sentinel: never read/allocated for non-ZSTs, and
        // usable as a zero-sized slot even before any allocation is needed.
        let data = NonNull::new(ptr::without_provenance_mut(align)).unwrap_or_else(|| trap(6));
        Self {
            data,
            head: 0,
            len: 0,
            capacity: 0,
            element,
            drop_element,
            context,
        }
    }

    fn allocation(&self, capacity: usize, location: &[u8]) -> Layout {
        let size = self
            .element
            .size()
            .checked_mul(capacity)
            .unwrap_or_else(|| report_trap(1, location));
        Layout::from_size_align(size, self.element.align())
            .unwrap_or_else(|_| report_trap(1, location))
    }

    // Err(None) is count/layout overflow; Err(Some(layout)) is allocation refusal.
    fn try_reserve(&mut self, additional: usize) -> Result<(), Option<Layout>> {
        let size = self.element.size();
        let maximum = (isize::MAX as usize) / size.max(1);
        let required = self
            .len
            .checked_add(additional)
            .filter(|&n| n <= maximum)
            .ok_or(None)?;
        if size == 0 || required <= self.capacity - self.head {
            return Ok(());
        }
        if required <= self.capacity {
            self.reclaim_prefix();
            return Ok(());
        }
        let capacity = self
            .capacity
            .saturating_mul(2)
            .max(4)
            .max(required)
            .min(maximum);
        // Element size is a multiple of its alignment, so no layout rounding
        // can push this product above isize::MAX.
        let layout = self.allocation(capacity, &[]);
        let data = if self.capacity == 0 {
            // SAFETY: layout has nonzero size and a valid, checked alignment.
            unsafe { alloc(layout) }
        } else {
            let old_layout = self.allocation(self.capacity, &[]);
            // SAFETY: data owns the old allocation with exactly old_layout;
            // the new size is checked and alignment is unchanged. No loans live.
            unsafe { realloc(self.data.as_ptr(), old_layout, layout.size()) }
        };
        self.data = NonNull::new(data).ok_or(Some(layout))?;
        self.capacity = capacity;
        self.reclaim_prefix();
        Ok(())
    }

    fn reclaim_prefix(&mut self) {
        if self.head == 0 {
            return;
        }
        // SAFETY: the live range and its destination prefix are in the same
        // allocation and may overlap. Rebase without reading any uninit slots
        // or padding as values; the old range ceases to own any elements.
        unsafe {
            ptr::copy(
                self.slot(0),
                self.data.as_ptr(),
                self.len * self.element.size(),
            );
        }
        self.head = 0;
    }

    fn slot(&self, at: usize) -> *mut u8 {
        if self.element.size() == 0 {
            return self.data.as_ptr();
        }
        // SAFETY: callers name a logical index in the continuing range or
        // the reserved next push slot. The allocation bounds the displacement.
        unsafe {
            self.data
                .as_ptr()
                .add((self.head + at) * self.element.size())
        }
    }

    /// # Safety
    /// The value is initialized, readable (except padding), and disjoint from
    /// the list's allocation; it may be null for a ZST. No element loans remain.
    /// Space for one element has already been reserved with no intervening list
    /// changes. This transfers ownership; the caller must disarm its source.
    unsafe fn append_reserved(&mut self, value: *const c_void) {
        if self.element.size() != 0 {
            // SAFETY: reservation provides aligned destination storage, and the
            // caller provides a disjoint valid source representation. Raw copying
            // preserves padding and ownership without reading fields or cloning.
            unsafe {
                ptr::copy_nonoverlapping(
                    value.cast::<u8>(),
                    self.slot(self.len),
                    self.element.size(),
                )
            };
        }
        self.len += 1;
    }
    fn clear(&mut self) {
        let len = core::mem::take(&mut self.len);
        if let Some(drop_element) = self.drop_element {
            for at in 0..len {
                // SAFETY: these were the initialized slots. The callback consumes
                // each element exactly once, including ZSTs. The list has
                // exclusive access and its destruction context stays valid.
                unsafe { drop_element(self.context, self.slot(at).cast()) };
            }
        }
        self.head = 0;
    }

    fn retire_empty_prefix(&mut self) {
        if self.len == 0 {
            self.head = 0;
        }
    }
}

impl Drop for RawList {
    fn drop(&mut self) {
        self.clear();
        if self.capacity != 0 {
            let layout = self.allocation(self.capacity, &[]);
            // SAFETY: all elements have been dropped and data still owns this
            // exact allocation/layout. ZST payloads never allocate or deallocate.
            unsafe { dealloc(self.data.as_ptr(), layout) };
        }
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn k_rt_list_new() -> *mut c_void {
    ptr::null_mut()
}

/// # Safety
/// The handle points to the exclusive writable slot of a live list or empty
/// sentinel. No element loans remain. The layout and callback describe the
/// checked element type and must agree with any existing list. The callback
/// obeys DropElement and its context lives through destruction. None requires
/// trivial cleanup. Location/len lend static diagnostic bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn k_rt_list_try_reserve(
    handle: *mut *mut c_void,
    context: *mut c_void,
    size: i64,
    align: i64,
    drop_element: Option<DropElement>,
    additional: i64,
    location: *const c_void,
    len: i64,
) -> i64 {
    if additional < 0 {
        // SAFETY: the checked caller lends a static diagnostic literal.
        report_trap(11, unsafe { view(location, len) });
    }
    if additional == 0 {
        return 0;
    }
    let status = |error: Option<Layout>| if error.is_some() { 1 } else { 2 };
    // SAFETY: the caller lends exclusive initialized handle storage.
    let slot = unsafe { &mut *handle };
    if !slot.is_null() {
        // SAFETY: this initialized owner remains exclusively borrowed.
        let list = unsafe { &mut *slot.cast::<RawList>() };
        return list
            .try_reserve(additional as usize)
            .err()
            .map_or(0, status);
    }
    let mut list = RawList::new(context, size, align, drop_element);
    if let Err(error) = list.try_reserve(additional as usize) {
        return status(error);
    }
    // SAFETY: the nonzero layout is suitable for a Box-compatible RawList.
    let owner = unsafe { alloc(Layout::new::<RawList>()) }.cast::<RawList>();
    if owner.is_null() {
        return 1; // The unpublished list frees any reserved payload here.
    }
    // SAFETY: initialize the exclusive owner before publishing its address.
    unsafe { owner.write(list) };
    *slot = owner.cast();
    0
}

/// # Safety
/// The slot, layout, callback, context, and location obey the reservation
/// contract. Value points to one disjoint initialized element (null for a ZST
/// is allowed). A zero return transfers it; on nonzero return the source still
/// owns it and the list is unchanged.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn k_rt_list_try_push(
    handle: *mut *mut c_void,
    context: *mut c_void,
    size: i64,
    align: i64,
    drop_element: Option<DropElement>,
    value: *const c_void,
    location: *const c_void,
    len: i64,
) -> i64 {
    if size != 0 && value.is_null() {
        trap(6);
    }
    // SAFETY: reserve uses the same exclusive slot, checked layout and context.
    let status = unsafe {
        k_rt_list_try_reserve(handle, context, size, align, drop_element, 1, location, len)
    };
    if status == 0 {
        // SAFETY: successful reservation for one publishes a live list with
        // room for that element. The source remains initialized and disjoint.
        unsafe { (&mut *(*handle).cast::<RawList>()).append_reserved(value) };
    }
    status
}

/// # Safety
/// `handle` lends exclusive access to a live list (or is the null empty
/// sentinel). No element loans may remain. If a nonzero-sized element is
/// present, `out` is writable for its checked layout and disjoint from the
/// list's metadata and backing allocation. Otherwise `out` is unused.
/// Returns 0 after transferring the last element (logically for a ZST),
/// or 1 if empty. Capacity and handle identity are unchanged.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn k_rt_list_pop(handle: *mut c_void, out: *mut c_void) -> i64 {
    // SAFETY: both entry points supply the same exclusive transfer contract.
    unsafe { list_pop_end(handle, out, false) }
}

/// # Safety
/// Same as k_rt_list_pop, but takes the first element. The remaining elements
/// retain their order and backing allocation without any shifting.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn k_rt_list_pop_front(handle: *mut c_void, out: *mut c_void) -> i64 {
    // SAFETY: both entry points supply the same exclusive transfer contract.
    unsafe { list_pop_end(handle, out, true) }
}

unsafe fn list_pop_end(handle: *mut c_void, out: *mut c_void, front: bool) -> i64 {
    if handle.is_null() {
        return 1;
    }
    // SAFETY: the caller exclusively lends this live owner.
    let list = unsafe { &mut *handle.cast::<RawList>() };
    let Some(last) = list.len.checked_sub(1) else {
        return 1;
    };
    let size = list.element.size();
    if size != 0 {
        let at = if front { 0 } else { last };
        // SAFETY: at selects an initialized slot, and out is disjoint writable
        // storage. Shrinking the live range disarms the original element.
        unsafe { ptr::copy_nonoverlapping(list.slot(at), out.cast::<u8>(), size) };
        if front {
            list.head += 1;
        }
    }
    list.len = last;
    list.retire_empty_prefix();
    0
}

/// # Safety
/// `handle` lends exclusive access to a live list (or the null empty sentinel);
/// no element loans remain. On success, `out` holds the transferred owner, so
/// it must lend disjoint writable storage for one element (unused for ZSTs).
/// `location` and `len` lend static diagnostic bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn k_rt_list_remove(
    handle: *mut c_void,
    at: i64,
    out: *mut c_void,
    swap: i64,
    location: *const c_void,
    len: i64,
) {
    // SAFETY: validated diagnostic bytes, and shared inspection of a live list
    // or its empty sentinel. Bounds failure traps without acquiring an element.
    let location = unsafe { view(location, len) };
    let at = index(unsafe { k_rt_list_len(handle) } as usize, at, location);
    // SAFETY: a valid index proves a live list with initialized elements.
    let list = unsafe { &mut *handle.cast::<RawList>() };
    let last = list.len - 1;
    let size = list.element.size();
    if size != 0 {
        // SAFETY: out is disjoint from the live initialized slot. Shift or
        // replace that slot with live representation bytes, carrying padding
        // without reading or dropping an element. Shrinking disarms the tail.
        unsafe {
            let selected = list.slot(at);
            ptr::copy_nonoverlapping(selected, out.cast::<u8>(), size);
            if at != last {
                if swap != 0 {
                    ptr::copy_nonoverlapping(list.slot(last), selected, size);
                } else {
                    ptr::copy(list.slot(at + 1), selected, (last - at) * size);
                }
            }
        }
    }
    list.len = last;
    list.retire_empty_prefix();
}

/// # Safety
/// handle is a live list shared-borrowed through this call. The returned slot is
/// read-only and borrowed from that owner; it may not outlive it or remain live
/// across push/pop/drop. Affine elements may not be moved out of this address.
/// location/len lend static diagnostic bytes through this call or a trap.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn k_rt_list_at(
    handle: *const c_void,
    at: i64,
    location: *const c_void,
    len: i64,
) -> *const c_void {
    // SAFETY: the checked caller supplies a static diagnostic literal.
    let location = unsafe { view(location, len) };
    // SAFETY: the caller lends the initialized owner, including the empty sentinel.
    let at = index(unsafe { k_rt_list_len(handle) } as usize, at, location);
    // SAFETY: a valid index proves this is a live nonempty list, lent without mutation.
    let list = unsafe { &*handle.cast::<RawList>() };
    list.slot(at).cast()
}

/// # Safety
/// handle is a live list handle, shared-borrowed through this call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn k_rt_list_len(handle: *const c_void) -> i64 {
    if handle.is_null() {
        return 0;
    }
    // SAFETY: the nonempty handle lends a live initialized list without mutation.
    let list = unsafe { &*handle.cast::<RawList>() };
    length(list.len)
}

/// # Safety
/// handle is a live list borrowed for the returned data's entire lifetime;
/// push/pop/drop must not overlap that borrow. align is the checked element alignment
/// (a positive power of two), including for a never-initialized empty owner.
/// An empty view returns an aligned non-null sentinel, not element permission.
/// Nonempty ZST views likewise carry a logical count but require no allocation.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn k_rt_list_data(handle: *const c_void, align: i64) -> *mut c_void {
    if handle.is_null() {
        return ptr::without_provenance_mut(align as usize);
    }
    // SAFETY: the caller lends a live initialized list without conflicting access.
    let list = unsafe { &*handle.cast::<RawList>() };
    debug_assert_eq!(list.element.align(), align as usize);
    if list.head == 0 {
        list.data.as_ptr().cast()
    } else {
        list.slot(0).cast()
    }
}

/// # Safety
/// handle exclusively lends a live list for destruction of its elements, or
/// is the null empty sentinel. No element loans may remain. The handle and
/// its reserved storage remain live.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn k_rt_list_clear(handle: *mut c_void) {
    if !handle.is_null() {
        // SAFETY: the caller exclusively lends the list and its initialized slots.
        unsafe { &mut *handle.cast::<RawList>() }.clear();
    }
}

/// # Safety
/// handle is the sole live list owner. No list/element loans remain. Ownership
/// is consumed exactly once; callbacks destroy each element before deallocation.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn k_rt_list_drop(handle: *mut c_void) {
    if !handle.is_null() {
        // SAFETY: the caller transfers this unique initialized owner for destruction.
        unsafe { drop(Box::from_raw(handle.cast::<RawList>())) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};
    use std::ffi::{CString, OsString};
    use std::mem::{align_of, size_of};
    use std::os::unix::ffi::OsStringExt;
    use std::process::{Command, Output};

    struct CountingAllocator;
    #[global_allocator]
    static ALLOCATOR: CountingAllocator = CountingAllocator;
    thread_local! {
        static ALLOCATIONS: Cell<usize> = const { Cell::new(0) };
        static DEALLOCATIONS: Cell<usize> = const { Cell::new(0) };
        static REJECT_AFTER: Cell<Option<usize>> = const { Cell::new(None) };
    }

    fn allocation_allowed() -> bool {
        ALLOCATIONS.with(|count| count.set(count.get() + 1));
        REJECT_AFTER.with(|remaining| match remaining.get() {
            None => true,
            Some(0) => {
                remaining.set(None);
                false
            }
            Some(count) => {
                remaining.set(Some(count - 1));
                true
            }
        })
    }

    fn refuse_allocation<T>(after: usize, operation: impl FnOnce() -> T) -> T {
        struct Reset;
        impl Drop for Reset {
            fn drop(&mut self) {
                REJECT_AFTER.with(|remaining| remaining.set(None));
            }
        }
        REJECT_AFTER.with(|remaining| remaining.set(Some(after)));
        let reset = Reset;
        let result = operation();
        drop(reset);
        result
    }

    #[test]
    fn text_freeze_refusal_preserves_bytes_and_unique_recovery() {
        // SAFETY: all operations use live runtime-owned handles and exclusive
        // output slots. No descriptor crosses an ownership transfer.
        unsafe {
            let mut empty = ptr::without_provenance_mut(1);
            let before = ALLOCATIONS.with(Cell::get);
            assert_eq!(k_rt_text_freeze(ptr::null_mut(), &mut empty), 0);
            assert!(empty.is_null());
            assert!(k_rt_text_share(empty).is_null());
            assert_eq!(k_rt_text_recover_bytes(empty, &mut empty), 0);
            assert!(empty.is_null());
            k_rt_text_drop(empty);
            assert_eq!(ALLOCATIONS.with(Cell::get), before);

            let mut bytes = k_rt_bytes_new();
            assert_eq!(k_rt_bytes_try_reserve(&mut bytes, 128, ptr::null(), 0), 0);
            let input = "one=é".as_bytes();
            assert_eq!(
                k_rt_bytes_try_extend(&mut bytes, input.as_ptr().cast(), length(input.len())),
                0
            );
            let data = k_rt_bytes_data(bytes);
            let capacity = (&*bytes.cast::<Vec<u8>>()).capacity();
            let sentinel = ptr::without_provenance_mut(1);
            let mut frozen = sentinel;
            let freed = DEALLOCATIONS.with(Cell::get);
            assert_eq!(
                refuse_allocation(0, || k_rt_text_freeze(bytes, &mut frozen)),
                1
            );
            assert_eq!(frozen, sentinel);
            assert_eq!(DEALLOCATIONS.with(Cell::get), freed);
            assert_eq!(k_rt_bytes_data(bytes), data);
            assert_eq!((&*bytes.cast::<Vec<u8>>()).capacity(), capacity);
            assert_eq!(view(k_rt_bytes_data(bytes), k_rt_bytes_len(bytes)), input);

            let before = ALLOCATIONS.with(Cell::get);
            assert_eq!(k_rt_text_freeze(bytes, &mut frozen), 0);
            assert_eq!(ALLOCATIONS.with(Cell::get), before + 1);
            assert_eq!(k_rt_text_data(frozen), data);
            assert_eq!(view(k_rt_text_data(frozen), k_rt_text_len(frozen)), input);

            let before = ALLOCATIONS.with(Cell::get);
            let alias = k_rt_text_share(frozen);
            let mut recovered = sentinel;
            assert_eq!(k_rt_text_recover_bytes(frozen, &mut recovered), 1);
            assert_eq!(recovered, sentinel);
            k_rt_text_drop(alias);
            assert_eq!(DEALLOCATIONS.with(Cell::get), freed);
            assert_eq!(k_rt_text_recover_bytes(frozen, &mut recovered), 0);
            assert_eq!(ALLOCATIONS.with(Cell::get), before);
            assert_eq!(DEALLOCATIONS.with(Cell::get), freed + 1);
            assert_eq!(recovered, bytes);
            assert_eq!(k_rt_bytes_data(recovered), data);
            assert_eq!((&*recovered.cast::<Vec<u8>>()).capacity(), capacity);

            assert_eq!(k_rt_text_freeze(recovered, &mut frozen), 0);
            let alias = k_rt_text_share(frozen);
            k_rt_text_drop(frozen);
            assert_eq!(view(k_rt_text_data(alias), k_rt_text_len(alias)), input);
            k_rt_text_drop(alias);
            assert_eq!(DEALLOCATIONS.with(Cell::get), freed + 4);
        }
    }

    // SAFETY: successful operations delegate the same pointer/layout to System;
    // rejection returns null without freeing the old allocation. Thread-local
    // scalar counting and fault injection do not allocate or change ownership.
    unsafe impl std::alloc::GlobalAlloc for CountingAllocator {
        unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
            if !allocation_allowed() {
                return ptr::null_mut();
            }
            // SAFETY: the allocator caller supplies a valid allocation layout.
            unsafe { std::alloc::GlobalAlloc::alloc(&std::alloc::System, layout) }
        }
        unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
            DEALLOCATIONS.with(|count| count.set(count.get() + 1));
            // SAFETY: the caller transfers the matching System allocation/layout.
            unsafe { std::alloc::GlobalAlloc::dealloc(&std::alloc::System, pointer, layout) };
        }
        unsafe fn realloc(&self, pointer: *mut u8, layout: Layout, size: usize) -> *mut u8 {
            if !allocation_allowed() {
                return ptr::null_mut();
            }
            // SAFETY: the caller supplies the original allocation and valid new size.
            unsafe { std::alloc::GlobalAlloc::realloc(&std::alloc::System, pointer, layout, size) }
        }
    }

    #[test]
    fn list_pop_transfers_a_padded_owner_and_preserves_allocation() {
        use std::mem::{ManuallyDrop, MaybeUninit};

        #[repr(C, align(32))]
        struct Item {
            id: u8,
            value: Box<i64>,
        }

        unsafe extern "C" fn dropped(context: *mut c_void, slot: *mut c_void) {
            // SAFETY: the test lends a live trace and transfers one Item.
            let trace = unsafe { &*context.cast::<Cell<u32>>() };
            let item = unsafe { slot.cast::<Item>().read() };
            trace.set(trace.get() * 10 + u32::from(item.id));
        }

        let trace = Cell::new(0_u32);
        let context = (&raw const trace).cast_mut().cast();
        let size = size_of::<Item>() as i64;
        let align = align_of::<Item>() as i64;
        let mut handle = k_rt_list_new();
        let mut untouched = 99_i64;
        let empty_out = (&raw mut untouched).cast();
        // SAFETY: all handles are unique; both raw outputs are disjoint from
        // the list. Successful appends move the actual Item out of ManuallyDrop.
        unsafe {
            assert_eq!(k_rt_list_pop(handle, empty_out), 1);
            assert_eq!(untouched, 99);
            assert_eq!(
                k_rt_list_try_reserve(
                    &mut handle,
                    context,
                    size,
                    align,
                    Some(dropped),
                    4,
                    ptr::null(),
                    0
                ),
                0
            );
            let data = k_rt_list_data(handle, align);
            let capacity = (*handle.cast::<RawList>()).capacity;
            assert_eq!(k_rt_list_pop(handle, empty_out), 1);
            assert_eq!(untouched, 99);
            let push = |handle: &mut *mut c_void, id| {
                let item = ManuallyDrop::new(Item {
                    id,
                    value: Box::new(i64::from(id) + 40),
                });
                let address = ptr::from_ref(item.value.as_ref());
                assert_eq!(
                    k_rt_list_try_push(
                        handle,
                        context,
                        size,
                        align,
                        Some(dropped),
                        (&raw const item).cast(),
                        ptr::null(),
                        0
                    ),
                    0
                );
                address
            };
            push(&mut handle, 1);
            push(&mut handle, 2);
            let original = push(&mut handle, 3);
            let mut out = MaybeUninit::<Item>::uninit();
            let before = (ALLOCATIONS.with(Cell::get), DEALLOCATIONS.with(Cell::get));
            assert_eq!(
                refuse_allocation(0, || k_rt_list_pop(handle, out.as_mut_ptr().cast())),
                0
            );
            assert_eq!(
                (ALLOCATIONS.with(Cell::get), DEALLOCATIONS.with(Cell::get)),
                before
            );
            assert_eq!(trace.get(), 0);
            assert_eq!(k_rt_list_len(handle), 2);
            assert_eq!(k_rt_list_data(handle, align), data);
            assert_eq!((*handle.cast::<RawList>()).capacity, capacity);
            let item = out.assume_init_ref();
            assert_eq!((item.id, *item.value), (3, 43));
            assert_eq!(ptr::from_ref(item.value.as_ref()), original);
            push(&mut handle, 4);
            k_rt_list_drop(handle);
            assert_eq!(trace.get(), 124);
            dropped(context, out.as_mut_ptr().cast());
            assert_eq!(trace.get(), 1243);
        }
    }

    #[test]
    fn list_pop_front_reuses_storage_and_drops_only_the_remaining_range() {
        use std::mem::{ManuallyDrop, MaybeUninit};

        #[repr(C, align(32))]
        struct Owner {
            id: u8,
            bytes: Box<[u8; 8]>,
        }

        unsafe extern "C" fn dropped(context: *mut c_void, slot: *mut c_void) {
            // SAFETY: the test lends the trace and transfers one initialized owner.
            let trace = unsafe { &*context.cast::<Cell<u32>>() };
            let owner = unsafe { slot.cast::<Owner>().read() };
            trace.set(trace.get() * 10 + u32::from(owner.id));
        }

        let trace = Cell::new(0_u32);
        let context = (&raw const trace).cast_mut().cast();
        let size = size_of::<Owner>() as i64;
        let align = align_of::<Owner>() as i64;
        let mut handle = k_rt_list_new();
        let mut out = MaybeUninit::<Owner>::uninit();
        // SAFETY: the owner and each transfer slot are unique and disjoint.
        unsafe {
            assert_eq!(k_rt_list_pop_front(handle, out.as_mut_ptr().cast()), 1);
            let push = |handle: &mut *mut c_void, id| {
                let owner = ManuallyDrop::new(Owner {
                    id,
                    bytes: Box::new([id; 8]),
                });
                let address = ptr::from_ref(owner.bytes.as_ref()).addr();
                assert_eq!(
                    k_rt_list_try_push(
                        handle,
                        context,
                        size,
                        align,
                        Some(dropped),
                        (&raw const owner).cast(),
                        ptr::null(),
                        0,
                    ),
                    0
                );
                address
            };
            let first = push(&mut handle, 1);
            for id in 2..=4 {
                push(&mut handle, id);
            }
            let data = k_rt_list_data(handle, align).addr();
            let allocations = ALLOCATIONS.with(Cell::get);
            assert_eq!(
                refuse_allocation(0, || k_rt_list_pop_front(handle, out.as_mut_ptr().cast())),
                0
            );
            assert_eq!(ALLOCATIONS.with(Cell::get), allocations);
            assert_eq!(k_rt_list_data(handle, align).addr(), data + size as usize);
            assert_eq!(k_rt_list_len(handle), 3);
            assert_eq!(trace.get(), 0);
            let item = out.assume_init_ref();
            assert_eq!((item.id, *item.bytes), (1, [1; 8]));
            assert_eq!(ptr::from_ref(item.bytes.as_ref()).addr(), first);
            assert_eq!(
                refuse_allocation(0, || k_rt_list_try_reserve(
                    &mut handle,
                    context,
                    size,
                    align,
                    Some(dropped),
                    2,
                    ptr::null(),
                    0,
                )),
                1
            );
            assert_eq!(k_rt_list_data(handle, align).addr(), data + size as usize);
            assert_eq!(k_rt_list_len(handle), 3);
            dropped(context, out.as_mut_ptr().cast());
            // A successful append compacts the prefix without growing.
            push(&mut handle, 5);
            assert_eq!(k_rt_list_data(handle, align).addr(), data);
            assert_eq!(k_rt_list_len(handle), 4);
            assert_eq!(k_rt_list_pop_front(handle, out.as_mut_ptr().cast()), 0);
            dropped(context, out.as_mut_ptr().cast());
            assert_eq!(trace.get(), 12);
            // Growing an offset range also preserves its order and ownership.
            assert_eq!(
                k_rt_list_try_reserve(
                    &mut handle,
                    context,
                    size,
                    align,
                    Some(dropped),
                    6,
                    ptr::null(),
                    0,
                ),
                0
            );
            assert_eq!((*handle.cast::<RawList>()).head, 0);
            assert_eq!(k_rt_list_pop_front(handle, out.as_mut_ptr().cast()), 0);
            dropped(context, out.as_mut_ptr().cast());
            k_rt_list_drop(handle);
            assert_eq!(trace.get(), 12345);
        }
    }

    #[test]
    fn list_pop_front_moves_a_logical_zst_without_forming_an_address() {
        let count = Cell::new(0_usize);
        unsafe extern "C" fn dropped(context: *mut c_void, slot: *mut c_void) {
            assert_eq!(slot.addr(), 128);
            // SAFETY: the test trace lives through each logical destruction.
            let count = unsafe { &*context.cast::<Cell<usize>>() };
            count.set(count.get() + 1);
        }
        let context = (&raw const count).cast_mut().cast();
        let mut handle = k_rt_list_new();
        // SAFETY: the handle is unique, with no storage to copy for a ZST.
        unsafe {
            for _ in 0..3 {
                assert_eq!(
                    k_rt_list_try_push(
                        &mut handle,
                        context,
                        0,
                        128,
                        Some(dropped),
                        ptr::null(),
                        ptr::null(),
                        0,
                    ),
                    0
                );
            }
            assert_eq!(k_rt_list_pop_front(handle, ptr::null_mut()), 0);
            assert_eq!(k_rt_list_pop_front(handle, ptr::null_mut()), 0);
            assert_eq!(k_rt_list_len(handle), 1);
            assert_eq!(k_rt_list_data(handle, 128).addr(), 128);
            assert_eq!(count.get(), 0);
            k_rt_list_drop(handle);
            assert_eq!(count.get(), 1);
            dropped(context, ptr::without_provenance_mut(128));
            dropped(context, ptr::without_provenance_mut(128));
            assert_eq!(count.get(), 3);
        }
    }

    #[test]
    fn list_pop_moves_a_logical_zst_without_touching_sentinel_storage() {
        unsafe extern "C" fn dropped(context: *mut c_void, slot: *mut c_void) {
            assert_eq!(slot.addr() % 128, 0);
            // SAFETY: the test trace lives through all callbacks.
            let count = unsafe { &*context.cast::<Cell<usize>>() };
            count.set(count.get() + 1);
        }
        let count = Cell::new(0_usize);
        let context = (&raw const count).cast_mut().cast();
        let mut handle = k_rt_list_new();
        // SAFETY: the owner is unique and a ZST can be transferred with null
        // source or output; no pointer arithmetic or byte accesses are needed.
        unsafe {
            for _ in 0..3 {
                assert_eq!(
                    k_rt_list_try_push(
                        &mut handle,
                        context,
                        0,
                        128,
                        Some(dropped),
                        ptr::null(),
                        ptr::null(),
                        0
                    ),
                    0
                );
            }
            let before = (ALLOCATIONS.with(Cell::get), DEALLOCATIONS.with(Cell::get));
            let data = k_rt_list_data(handle, 128);
            assert_eq!(k_rt_list_pop(handle, ptr::null_mut()), 0);
            assert_eq!(
                (ALLOCATIONS.with(Cell::get), DEALLOCATIONS.with(Cell::get)),
                before
            );
            assert_eq!(k_rt_list_len(handle), 2);
            assert_eq!(k_rt_list_data(handle, 128), data);
            assert_eq!(count.get(), 0);
            k_rt_list_drop(handle);
            assert_eq!(count.get(), 2);
            dropped(context, ptr::without_provenance_mut(128));
            assert_eq!(count.get(), 3);
        }
    }

    #[test]
    fn list_removal_transfers_a_padded_owner_without_allocating() {
        use std::mem::{ManuallyDrop, MaybeUninit};

        #[repr(C, align(32))]
        struct Item {
            id: u8,
            payload: Box<u64>,
        }

        unsafe extern "C" fn dropped(context: *mut c_void, slot: *mut c_void) {
            // SAFETY: the test lends its trace and transfers one initialized Item.
            let trace = unsafe { &*context.cast::<Cell<u32>>() };
            let item = unsafe { slot.cast::<Item>().read() };
            trace.set(trace.get() * 10 + u32::from(item.id));
        }

        for (swap, cleanup) in [(0, 2134), (1, 2143)] {
            let trace = Cell::new(0_u32);
            let context = (&raw const trace).cast_mut().cast();
            let size = size_of::<Item>() as i64;
            let align = align_of::<Item>() as i64;
            let mut handle = k_rt_list_new();
            let mut addresses = [ptr::null(); 4];
            // SAFETY: the handle is unique, elements originate in disjoint
            // storage and are transferred only once, and context outlives it.
            unsafe {
                for id in 1..=4 {
                    let item = ManuallyDrop::new(Item {
                        id,
                        payload: Box::new(u64::from(id)),
                    });
                    addresses[usize::from(id - 1)] = ptr::from_ref(item.payload.as_ref());
                    assert_eq!(
                        k_rt_list_try_push(
                            &mut handle,
                            context,
                            size,
                            align,
                            Some(dropped),
                            (&raw const item).cast(),
                            ptr::null(),
                            0
                        ),
                        0
                    );
                }
                let data = k_rt_list_data(handle, align);
                let mut out = MaybeUninit::<Item>::uninit();
                refuse_allocation(0, || {
                    k_rt_list_remove(handle, 1, out.as_mut_ptr().cast(), swap, ptr::null(), 0);
                });
                assert_eq!(k_rt_list_data(handle, align), data);
                assert_eq!(k_rt_list_len(handle), 3);
                assert_eq!(trace.get(), 0);
                assert_eq!(
                    ptr::from_ref((*out.as_ptr()).payload.as_ref()),
                    addresses[1]
                );
                dropped(context, out.as_mut_ptr().cast());
                k_rt_list_drop(handle);
                assert_eq!(trace.get(), cleanup);
            }
        }
    }

    #[test]
    fn list_clear_keeps_the_handle_and_reservation_for_sized_and_zero_sized_items() {
        unsafe extern "C" fn dropped(context: *mut c_void, slot: *mut c_void) {
            // SAFETY: the test lends the live trace and transfers one item
            // with the registered layout. A ZST has no bytes to read.
            let (sized, trace) = unsafe { &*context.cast::<(bool, Cell<i64>)>() };
            let digit = if *sized {
                unsafe { slot.cast::<i64>().read() }
            } else {
                assert_eq!(slot.addr() % 128, 0);
                1
            };
            trace.set(trace.get() * 10 + digit);
        }

        for (size, align, cleared, refilled) in [(8, 8, 23, 234), (0, 128, 11, 111)] {
            let trace = (size != 0, Cell::new(0_i64));
            let context = (&raw const trace).cast_mut().cast();
            let mut handle = k_rt_list_new();
            // SAFETY: each handle and item slot is unique, the trace outlives
            // the list, and every insertion supplies a disjoint scalar or ZST.
            unsafe {
                k_rt_list_clear(handle);
                assert!(handle.is_null());
                assert_eq!(
                    k_rt_list_try_reserve(
                        &mut handle,
                        context,
                        size,
                        align,
                        Some(dropped),
                        3,
                        ptr::null(),
                        0
                    ),
                    0
                );
                let owner = handle;
                let data = k_rt_list_data(handle, align);
                let push = |handle: &mut *mut c_void, digit: i64| {
                    assert_eq!(
                        k_rt_list_try_push(
                            handle,
                            context,
                            size,
                            align,
                            Some(dropped),
                            (&raw const digit).cast(),
                            ptr::null(),
                            0
                        ),
                        0
                    );
                };
                refuse_allocation(0, || {
                    push(&mut handle, 2);
                    push(&mut handle, 3);
                    k_rt_list_clear(handle);
                    k_rt_list_clear(handle);
                    assert_eq!(trace.1.get(), cleared);
                    assert_eq!(k_rt_list_len(handle), 0);
                    assert_eq!(k_rt_list_data(handle, align), data);
                    push(&mut handle, 4);
                    assert_eq!(handle, owner);
                });
                k_rt_list_drop(handle);
                assert_eq!(trace.1.get(), refilled);
            }
        }
    }

    #[test]
    fn list_reservation_preserves_the_owner_on_each_allocation_failure() {
        unsafe extern "C" fn dropped(context: *mut c_void, element: *mut c_void) {
            // SAFETY: the test's callback context outlives the list. The live
            // element has the i64 layout registered on insertion.
            let trace = unsafe { &*context.cast::<Cell<(usize, i64)>>() };
            let (count, sum) = trace.get();
            trace.set((count + 1, sum + unsafe { *element.cast::<i64>() }));
        }
        let trace = Cell::new((0_usize, 0_i64));
        let context = (&raw const trace).cast_mut().cast();
        let mut handle = ptr::null_mut();
        // SAFETY: handle is an exclusive, initially empty List[i64] owner with
        // no loans. The callback context lives through disposal; the scalar is disjoint.
        unsafe {
            let reserve = |handle: &mut *mut c_void, count| {
                k_rt_list_try_reserve(handle, context, 8, 8, Some(dropped), count, ptr::null(), 0)
            };
            for after in [0, 1] {
                assert_eq!(refuse_allocation(after, || reserve(&mut handle, 8)), 1);
                assert!(handle.is_null());
            }
            assert_eq!(reserve(&mut handle, i64::MAX), 2);
            assert!(handle.is_null());
            assert_eq!(reserve(&mut handle, 8), 0);
            let value = 77_i64;
            let before = ALLOCATIONS.with(Cell::get);
            assert_eq!(
                k_rt_list_try_push(
                    &mut handle,
                    context,
                    8,
                    8,
                    Some(dropped),
                    (&raw const value).cast(),
                    ptr::null(),
                    0,
                ),
                0
            );
            assert_eq!(ALLOCATIONS.with(Cell::get), before);
            let owner = handle;
            let data = k_rt_list_data(handle, 8);
            assert_eq!(refuse_allocation(0, || reserve(&mut handle, 16)), 1);
            assert_eq!(handle, owner);
            assert_eq!(k_rt_list_data(handle, 8), data);
            assert_eq!(k_rt_list_len(handle), 1);
            assert_eq!(*data.cast::<i64>(), value);
            assert_eq!(trace.get(), (0, 0));
            assert_eq!(reserve(&mut handle, 16), 0);
            assert_eq!(k_rt_list_len(handle), 1);
            assert_eq!(*k_rt_list_data(handle, 8).cast::<i64>(), value);
            assert_eq!(trace.get(), (0, 0));
            k_rt_list_drop(handle);
            assert_eq!(trace.get(), (1, value));

            let mut zst = ptr::null_mut();
            let reserve_zst = |slot: &mut *mut c_void| {
                k_rt_list_try_reserve(slot, ptr::null_mut(), 0, 1, None, 1, ptr::null(), 0)
            };
            assert_eq!(refuse_allocation(0, || reserve_zst(&mut zst)), 1);
            assert!(zst.is_null());
            assert_eq!(reserve_zst(&mut zst), 0);
            let before = ALLOCATIONS.with(Cell::get);
            assert_eq!(
                k_rt_list_try_push(
                    &mut zst,
                    ptr::null_mut(),
                    0,
                    1,
                    None,
                    ptr::null(),
                    ptr::null(),
                    0,
                ),
                0
            );
            assert_eq!(ALLOCATIONS.with(Cell::get), before);
            assert_eq!(k_rt_list_len(zst), 1);
            k_rt_list_drop(zst);
        }
    }

    #[test]
    fn append_reports_logical_count_overflow_without_changing_a_full_zst_list() {
        let mut list = Box::new(RawList::new(ptr::null_mut(), 0, 1, None));
        list.len = isize::MAX as usize;
        let owner = Box::into_raw(list).cast();
        let mut handle = owner;
        // SAFETY: the slot owns a live ZST list with no element destructor or
        // loans. Every logical element is initialized; the source has no bits.
        unsafe {
            assert_eq!(
                k_rt_list_try_push(
                    &mut handle,
                    ptr::null_mut(),
                    0,
                    1,
                    None,
                    ptr::null(),
                    ptr::null(),
                    0
                ),
                2
            );
            assert_eq!(handle, owner);
            assert_eq!(k_rt_list_len(handle), isize::MAX as i64);
            k_rt_list_drop(handle);
        }
    }

    #[test]
    fn fallible_append_preserves_source_and_prefix_on_every_allocation_failure() {
        unsafe extern "C" fn dropped(context: *mut c_void, element: *mut c_void) {
            // SAFETY: the callback sees the registered live context and element layout.
            let trace = unsafe { &*context.cast::<Cell<(usize, i64)>>() };
            let (count, sum) = trace.get();
            trace.set((count + 1, sum + unsafe { *element.cast::<i64>() }));
        }
        let trace = Cell::new((0_usize, 0_i64));
        let context = (&raw const trace).cast_mut().cast();
        let mut handle = k_rt_list_new();
        let push = |owner: &mut *mut c_void, value: &i64| {
            // SAFETY: this test owns the exclusive slot and lends initialized,
            // disjoint input bits. Its drop observation outlives the list.
            unsafe {
                k_rt_list_try_push(
                    owner,
                    context,
                    8,
                    8,
                    Some(dropped),
                    (value as *const i64).cast(),
                    ptr::null(),
                    0,
                )
            }
        };
        let first = 10_i64;
        for after in [0, 1] {
            assert_eq!(refuse_allocation(after, || push(&mut handle, &first)), 1);
            assert!(handle.is_null());
            assert_eq!(first, 10);
            assert_eq!(trace.get(), (0, 0));
        }
        assert_eq!(push(&mut handle, &first), 0);
        for value in [11, 12, 13] {
            assert_eq!(push(&mut handle, &value), 0);
        }
        let owner = handle;
        let input = 99_i64;
        // SAFETY: handle is a live uniquely owned list with the i64 layout.
        unsafe {
            let data = k_rt_list_data(handle, 8);
            let capacity = (*handle.cast::<RawList>()).capacity;
            assert_eq!(refuse_allocation(0, || push(&mut handle, &input)), 1);
            assert_eq!(handle, owner);
            assert_eq!(k_rt_list_data(handle, 8), data);
            assert_eq!((*handle.cast::<RawList>()).capacity, capacity);
            assert_eq!(k_rt_list_len(handle), 4);
            assert_eq!(
                std::slice::from_raw_parts(data.cast::<i64>(), 4),
                &[10, 11, 12, 13]
            );
            assert_eq!(input, 99);
            assert_eq!(trace.get(), (0, 0));
            assert_eq!(push(&mut handle, &input), 0);
            assert_eq!(k_rt_list_len(handle), 5);
            assert_eq!(
                std::slice::from_raw_parts(k_rt_list_data(handle, 8).cast::<i64>(), 5),
                &[10, 11, 12, 13, 99]
            );
            assert_eq!(trace.get(), (0, 0));
            k_rt_list_drop(handle);
        }
        assert_eq!(trace.get(), (5, 145));
    }

    #[test]
    fn empty_owner_construction_and_drop_do_not_allocate() {
        let before = ALLOCATIONS.with(Cell::get);
        let bytes = std::hint::black_box(k_rt_bytes_new());
        let list = std::hint::black_box(k_rt_list_new());
        // SAFETY: both handles are unique, live empty owners.
        unsafe {
            assert_eq!(k_rt_bytes_len(bytes), 0);
            assert_eq!(k_rt_list_len(list), 0);
            assert_eq!(view(k_rt_bytes_data(bytes), 0), &[]);
            k_rt_bytes_drop(bytes);
            k_rt_list_drop(list);
        }
        assert_eq!(ALLOCATIONS.with(Cell::get), before);
    }

    #[test]
    fn bytes_reservation_covers_payload_metadata_and_capacity_failures() {
        let mut empty = k_rt_bytes_new();
        let before = ALLOCATIONS.with(Cell::get);
        // SAFETY: empty is a unique initialized owner slot with no live views.
        unsafe {
            assert_eq!(k_rt_bytes_try_reserve(&mut empty, 0, ptr::null(), 0), 0);
        }
        assert_eq!(ALLOCATIONS.with(Cell::get), before);
        // int.MAX is a valid empty byte capacity, not a count overflow. Refuse
        // its payload allocation deliberately instead of asking the OS for it.
        // SAFETY: the empty owner slot is still exclusive and has no live views.
        unsafe {
            assert_eq!(
                refuse_allocation(0, || k_rt_bytes_try_reserve(
                    &mut empty,
                    i64::MAX,
                    ptr::null(),
                    0
                )),
                1
            );
        }
        assert_eq!(ALLOCATIONS.with(Cell::get), before + 1);
        assert!(empty.is_null());
        // Fail each allocation independently: payload first, owner metadata next.
        for after in [0, 1] {
            let releases = DEALLOCATIONS.with(Cell::get);
            // SAFETY: the exclusive empty owner slot remains live on failure.
            let status = refuse_allocation(after, || unsafe {
                k_rt_bytes_try_reserve(&mut empty, 8, ptr::null(), 0)
            });
            assert_eq!(status, 1);
            assert!(empty.is_null());
            assert_eq!(DEALLOCATIONS.with(Cell::get) - releases, after);
        }
        let mut bytes = k_rt_bytes_new();
        // SAFETY: the owner slot is exclusive and the input literal is disjoint.
        assert_eq!(
            unsafe { k_rt_bytes_try_extend(&mut bytes, b"abc".as_ptr().cast(), 3) },
            0
        );
        let owner = bytes;
        // SAFETY: no view is retained across reservation. These raw pointers are
        // compared only after failure, when the original allocation must survive.
        unsafe {
            let data = k_rt_bytes_data(bytes);
            let capacity = (&*bytes.cast::<Vec<u8>>()).capacity();
            let status = refuse_allocation(0, || {
                k_rt_bytes_try_reserve(&mut bytes, 4096, ptr::null(), 0)
            });
            assert_eq!(status, 1);
            assert_eq!(
                k_rt_bytes_try_reserve(&mut bytes, i64::MAX, ptr::null(), 0),
                2
            );
            assert_eq!(bytes, owner);
            assert_eq!(k_rt_bytes_data(bytes), data);
            assert_eq!((&*bytes.cast::<Vec<u8>>()).capacity(), capacity);
            assert_eq!(view(data, k_rt_bytes_len(bytes)), b"abc");
            k_rt_bytes_drop(bytes);
            k_rt_bytes_drop(empty);
        }
    }

    #[test]
    fn byte_bulk_append_preflights_before_copying() {
        let mut empty = k_rt_bytes_new();
        let before = ALLOCATIONS.with(Cell::get);
        // SAFETY: an exclusive empty slot and a valid (empty) source.
        unsafe {
            assert_eq!(k_rt_bytes_try_extend(&mut empty, ptr::null(), 0), 0);
        }
        assert!(empty.is_null());
        assert_eq!(ALLOCATIONS.with(Cell::get), before);
        for after in [0, 1] {
            let releases = DEALLOCATIONS.with(Cell::get);
            let status = refuse_allocation(after, || {
                // SAFETY: the slot is exclusive and the literal is disjoint.
                unsafe { k_rt_bytes_try_extend(&mut empty, b"abc".as_ptr().cast(), 3) }
            });
            assert_eq!(status, 1);
            assert!(empty.is_null());
            assert_eq!(DEALLOCATIONS.with(Cell::get) - releases, after);
        }
        let copy = [0xff_u8; 4096];
        // SAFETY: each input is disjoint, and no destination view spans an
        // operation that may grow the unique initialized owner.
        unsafe {
            assert_eq!(
                k_rt_bytes_try_extend(&mut empty, b"abc".as_ptr().cast(), 3),
                0
            );
            let owner = empty;
            let data = k_rt_bytes_data(empty);
            let capacity = (&*empty.cast::<Vec<u8>>()).capacity();
            let status = refuse_allocation(0, || {
                k_rt_bytes_try_extend(&mut empty, copy.as_ptr().cast(), copy.len() as i64)
            });
            assert_eq!(status, 1);
            assert_eq!(empty, owner);
            assert_eq!(k_rt_bytes_data(empty), data);
            assert_eq!((&*empty.cast::<Vec<u8>>()).capacity(), capacity);
            assert_eq!(view(data, k_rt_bytes_len(empty)), b"abc");

            let len = copy.len() as i64;
            assert_eq!(k_rt_bytes_try_reserve(&mut empty, len, ptr::null(), 0), 0);
            let before = ALLOCATIONS.with(Cell::get);
            assert_eq!(
                k_rt_bytes_try_extend(&mut empty, copy.as_ptr().cast(), len),
                0
            );
            assert_eq!(ALLOCATIONS.with(Cell::get), before);
            assert_eq!(empty, owner);
            let bytes = view(k_rt_bytes_data(empty), k_rt_bytes_len(empty));
            assert_eq!(&bytes[..3], b"abc");
            assert_eq!(&bytes[3..], &copy);
            k_rt_bytes_drop(empty);
        }
    }

    #[test]
    fn byte_append_within_reserves_before_copying_entry_offsets() {
        let mut owner = k_rt_bytes_new();
        // SAFETY: exclusive slot throughout; each internal range is in bounds,
        // and no data pointer is read after a successful growing operation.
        unsafe {
            let before = ALLOCATIONS.with(Cell::get);
            assert_eq!(k_rt_bytes_try_extend_within(&mut owner, 0, 0), 0);
            assert!(owner.is_null());
            assert_eq!(ALLOCATIONS.with(Cell::get), before);

            let input = b"A\xc3\xa9\0";
            assert_eq!(
                k_rt_bytes_try_extend(&mut owner, input.as_ptr().cast(), length(input.len())),
                0
            );
            let handle = owner;
            let data = k_rt_bytes_data(owner);
            let capacity = (&*owner.cast::<Vec<u8>>()).capacity();
            for _ in input.len()..capacity {
                assert_eq!(k_rt_bytes_try_push(&mut owner, b'X'), 0);
            }
            let prefix = view(data, length(capacity)).to_vec();

            let status = refuse_allocation(0, || {
                k_rt_bytes_try_extend_within(&mut owner, 1, length(input.len()))
            });
            assert_eq!(status, 1);
            assert_eq!(owner, handle);
            assert_eq!(k_rt_bytes_data(owner), data);
            assert_eq!((&*owner.cast::<Vec<u8>>()).capacity(), capacity);
            assert_eq!(k_rt_bytes_len(owner), length(capacity));
            assert_eq!(view(data, length(capacity)), prefix);

            assert_eq!(
                k_rt_bytes_try_extend_within(&mut owner, 1, length(input.len())),
                0
            );
            let after = view(k_rt_bytes_data(owner), k_rt_bytes_len(owner));
            assert_eq!(&after[..capacity], prefix);
            assert_eq!(&after[capacity..], &input[1..]);

            assert_eq!(k_rt_bytes_try_reserve(&mut owner, 64, ptr::null(), 0), 0);
            let before = ALLOCATIONS.with(Cell::get);
            let end = k_rt_bytes_len(owner);
            assert_eq!(k_rt_bytes_try_extend_within(&mut owner, end, end), 0);
            assert_eq!(k_rt_bytes_try_extend_within(&mut owner, 1, 3), 0);
            assert_eq!(ALLOCATIONS.with(Cell::get), before);
            let after = view(k_rt_bytes_data(owner), k_rt_bytes_len(owner));
            assert_eq!(&after[end as usize..], &input[1..3]);
            k_rt_bytes_drop(owner);
        }
    }

    #[test]
    fn byte_single_push_refuses_cleanly_and_uses_reserved_capacity() {
        let mut empty = k_rt_bytes_new();
        for after in [0, 1] {
            let releases = DEALLOCATIONS.with(Cell::get);
            let status = refuse_allocation(after, || {
                // SAFETY: the slot is exclusive and live.
                unsafe { k_rt_bytes_try_push(&mut empty, 65) }
            });
            assert_eq!(status, 1);
            assert!(empty.is_null());
            assert_eq!(DEALLOCATIONS.with(Cell::get) - releases, after);
        }
        // SAFETY: no view spans mutation, and the owner is dropped once.
        unsafe {
            assert_eq!(k_rt_bytes_try_push(&mut empty, 65), 0);
            let owner = empty;
            let data = k_rt_bytes_data(empty);
            let capacity = (&*empty.cast::<Vec<u8>>()).capacity();
            let remaining = capacity - 1;
            let before = ALLOCATIONS.with(Cell::get);
            for offset in 0..remaining {
                assert_eq!(k_rt_bytes_try_push(&mut empty, (66 + offset) as u8), 0);
            }
            assert_eq!(ALLOCATIONS.with(Cell::get), before);
            assert_eq!(empty, owner);
            assert_eq!(k_rt_bytes_data(empty), data);
            assert_eq!(k_rt_bytes_len(empty), capacity as i64);

            // Buffer is now full; the next push must reallocate. Refusal leaves
            // the owner, data pointer, capacity, length, and prefix intact.
            let status = refuse_allocation(0, || k_rt_bytes_try_push(&mut empty, 90));
            assert_eq!(status, 1);
            assert_eq!(empty, owner);
            assert_eq!(k_rt_bytes_data(empty), data);
            assert_eq!((&*empty.cast::<Vec<u8>>()).capacity(), capacity);
            assert_eq!(k_rt_bytes_len(empty), capacity as i64);
            assert_eq!(view(data, 1), &[65]);

            // Retry succeeds and preserves the prefix.
            assert_eq!(k_rt_bytes_try_push(&mut empty, 90), 0);
            assert_eq!(k_rt_bytes_len(empty), (capacity + 1) as i64);
            assert_eq!(
                view(k_rt_bytes_data(empty), k_rt_bytes_len(empty))[capacity],
                90
            );
            k_rt_bytes_drop(empty);
        }
    }

    #[test]
    fn incremental_fallible_byte_growth_is_amortized() {
        let mut bytes = k_rt_bytes_new();
        let before = ALLOCATIONS.with(Cell::get);
        // Match std.alloc's Bytes.push route. A loose logarithmic bound protects
        // amortization without specifying an exact capacity or growth factor.
        let count = 8192_usize;
        // SAFETY: bytes is the unique initialized owner slot. No views remain
        // live across push, and destruction consumes the owner once.
        unsafe {
            for _ in 0..count {
                assert_eq!(k_rt_bytes_try_push(&mut bytes, 65), 0);
            }
            assert_eq!(k_rt_bytes_len(bytes), count as i64);
            assert!(
                view(k_rt_bytes_data(bytes), count as i64)
                    .iter()
                    .all(|byte| *byte == 65)
            );
            k_rt_bytes_drop(bytes);
        }
        assert!(ALLOCATIONS.with(Cell::get) - before <= 4 * count.ilog2() as usize);
    }

    #[test]
    fn bytes_reservation_retains_empty_capacity_and_guarantees_insertions() {
        let mut bytes = k_rt_bytes_new();
        // SAFETY: bytes is an exclusively owned slot, with no outstanding views.
        unsafe {
            assert_eq!(k_rt_bytes_try_reserve(&mut bytes, 8, ptr::null(), 0), 0);
            assert_eq!(k_rt_bytes_len(bytes), 0);
            assert!(!bytes.is_null());
            let owner = bytes;
            let before = ALLOCATIONS.with(Cell::get);
            assert_eq!(k_rt_bytes_try_reserve(&mut bytes, 8, ptr::null(), 0), 0);
            for byte in 0..8 {
                assert_eq!(k_rt_bytes_try_push(&mut bytes, byte), 0);
            }
            assert_eq!(ALLOCATIONS.with(Cell::get), before);
            assert_eq!(bytes, owner);
            assert_eq!(k_rt_bytes_len(bytes), 8);
            assert_eq!(view(k_rt_bytes_data(bytes), 8), &[0, 1, 2, 3, 4, 5, 6, 7]);
            assert_eq!(k_rt_bytes_try_reserve(&mut bytes, 32, ptr::null(), 0), 0);
            let before = ALLOCATIONS.with(Cell::get);
            for byte in 8..40 {
                assert_eq!(k_rt_bytes_try_push(&mut bytes, byte), 0);
            }
            assert_eq!(ALLOCATIONS.with(Cell::get), before);
            assert_eq!(bytes, owner);
            assert_eq!(k_rt_bytes_len(bytes), 40);
            k_rt_bytes_drop(bytes);
        }
    }

    // SAFETY comments on test blocks describe the fixture's actual ownership,
    // rather than assuming all unsafe runtime calls are automatically sound.
    #[repr(C, align(64))]
    struct Item {
        bytes: *mut c_void,
        ordinal: i64,
        drops: *const RefCell<Vec<i64>>,
    }

    impl Drop for Item {
        fn drop(&mut self) {
            // SAFETY: each fixture Item owns one Bytes handle and borrows a log
            // that outlives the list. No other owner drops this transferred value.
            unsafe {
                k_rt_bytes_drop(self.bytes);
                (&*self.drops).borrow_mut().push(self.ordinal);
            }
        }
    }

    unsafe extern "C" fn drop_item(context: *mut c_void, slot: *mut c_void) {
        // SAFETY: the list registers Item's exact layout and initializes every
        // slot. Its callback context and every Item borrow the same live log.
        unsafe {
            assert_eq!(context.cast_const(), (*slot.cast::<Item>()).drops.cast());
            ptr::drop_in_place(slot.cast::<Item>());
        }
    }

    #[test]
    fn aligned_growth_transfers_and_drops_in_order() {
        let drops = RefCell::new(Vec::new());
        // SAFETY: exact Item layout/callback; the log outlives all transferred Items.
        unsafe {
            let mut list = k_rt_list_new();
            for ordinal in 0..37 {
                let mut bytes = k_rt_bytes_new();
                assert_eq!(k_rt_bytes_try_push(&mut bytes, ordinal as u8), 0);
                let item = Item {
                    bytes,
                    ordinal,
                    drops: &drops,
                };
                assert_eq!(
                    k_rt_list_try_push(
                        &mut list,
                        ptr::from_ref(&drops).cast_mut().cast(),
                        size_of::<Item>() as i64,
                        align_of::<Item>() as i64,
                        Some(drop_item),
                        ptr::from_ref(&item).cast(),
                        ptr::null(),
                        0,
                    ),
                    0
                );
                // Disarm only after push; no hidden clone or second destruction.
                std::mem::forget(item);
            }
            assert_eq!(k_rt_list_len(list), 37);
            for ordinal in 0..37 {
                let slot = k_rt_list_at(list, ordinal, ptr::null(), 0);
                assert_eq!(slot.addr() % align_of::<Item>(), 0);
                let item = &*slot.cast::<Item>();
                assert_eq!(item.ordinal, ordinal);
                assert_eq!(
                    view(k_rt_bytes_data(item.bytes), k_rt_bytes_len(item.bytes)),
                    &[ordinal as u8]
                );
                if ordinal > 0 {
                    let previous = k_rt_list_at(list, ordinal - 1, ptr::null(), 0);
                    assert_eq!(slot.addr() - previous.addr(), size_of::<Item>());
                }
            }
            assert!(drops.borrow().is_empty());
            k_rt_list_drop(list);
        }
        assert_eq!(*drops.borrow(), (0..37).collect::<Vec<_>>());
    }

    unsafe extern "C" fn drop_list_owner(_context: *mut c_void, slot: *mut c_void) {
        // SAFETY: this slot contains one initialized inner-list handle whose
        // ownership was transferred into the outer list, not a Box of the slot.
        unsafe { k_rt_list_drop(slot.cast::<*mut c_void>().read()) };
    }

    #[test]
    fn nested_opaque_owners_keep_identity_through_growth() {
        let drops = RefCell::new(Vec::new());
        // SAFETY: each inner list owns its Item; each outer slot owns its inner
        // list. All accesses borrow only between pushes and end before drops.
        unsafe {
            let mut outer = k_rt_list_new();
            for ordinal in 0..19 {
                let mut inner = k_rt_list_new();
                let mut bytes = k_rt_bytes_new();
                assert_eq!(k_rt_bytes_try_push(&mut bytes, ordinal as u8), 0);
                let item = Item {
                    bytes,
                    ordinal,
                    drops: &drops,
                };
                assert_eq!(
                    k_rt_list_try_push(
                        &mut inner,
                        ptr::from_ref(&drops).cast_mut().cast(),
                        size_of::<Item>() as i64,
                        align_of::<Item>() as i64,
                        Some(drop_item),
                        ptr::from_ref(&item).cast(),
                        ptr::null(),
                        0,
                    ),
                    0
                );
                std::mem::forget(item);
                assert_eq!(
                    k_rt_list_try_push(
                        &mut outer,
                        ptr::null_mut(),
                        8,
                        8,
                        Some(drop_list_owner),
                        ptr::from_ref(&inner).cast(),
                        ptr::null(),
                        0,
                    ),
                    0
                );
                let stored_inner = k_rt_list_at(outer, ordinal, ptr::null(), 0)
                    .cast::<*mut c_void>()
                    .read();
                assert_eq!(stored_inner, inner);
                let stored_item = &*k_rt_list_at(stored_inner, 0, ptr::null(), 0).cast::<Item>();
                assert_eq!(stored_item.bytes, bytes);
            }
            for ordinal in 0..19 {
                let inner = k_rt_list_at(outer, ordinal, ptr::null(), 0)
                    .cast::<*mut c_void>()
                    .read();
                let item = &*k_rt_list_at(inner, 0, ptr::null(), 0).cast::<Item>();
                assert_eq!(
                    view(k_rt_bytes_data(item.bytes), k_rt_bytes_len(item.bytes)),
                    &[ordinal as u8]
                );
            }
            k_rt_list_drop(outer);
        }
        assert_eq!(*drops.borrow(), (0..19).collect::<Vec<_>>());
    }

    #[test]
    fn copyable_list_uses_contiguous_slots() {
        // SAFETY: the registered I64 layout matches every initialized source.
        // Values are copyable, and slot borrows end before mutation or drop.
        unsafe {
            let mut list = k_rt_list_new();
            for value in -9_i64..9 {
                assert_eq!(
                    k_rt_list_try_push(
                        &mut list,
                        ptr::null_mut(),
                        8,
                        8,
                        None,
                        ptr::from_ref(&value).cast(),
                        ptr::null(),
                        0,
                    ),
                    0
                );
            }
            assert_eq!(k_rt_list_len(list), 18);
            for at in 0..18 {
                assert_eq!(
                    k_rt_list_at(list, at, ptr::null(), 0).cast::<i64>().read(),
                    at - 9
                );
            }
            k_rt_list_drop(list);
        }
    }

    #[test]
    fn list_data_lends_aligned_empty_and_nonempty_storage() {
        // SAFETY: data is inspected only while each owner is alive and stable.
        // Empty sentinels are never dereferenced; all layouts match push/data.
        unsafe {
            for alignment in [1, 8, 128] {
                let empty = k_rt_list_new();
                assert!(empty.is_null());
                let data = k_rt_list_data(empty, alignment);
                assert!(!data.is_null());
                assert_eq!(data.addr(), alignment as usize);
                assert_eq!(k_rt_list_len(empty), 0);
                k_rt_list_drop(empty);
            }
            let mut list = k_rt_list_new();
            for value in [17_i64, 23] {
                assert_eq!(
                    k_rt_list_try_push(
                        &mut list,
                        ptr::null_mut(),
                        8,
                        8,
                        None,
                        ptr::from_ref(&value).cast(),
                        ptr::null(),
                        0,
                    ),
                    0
                );
            }
            let data = k_rt_list_data(list, 8).cast::<i64>();
            assert_eq!(k_rt_list_len(list), 2);
            assert_eq!(data.read(), 17);
            assert_eq!(data.add(1).read(), 23);
            k_rt_list_drop(list);
        }
    }

    #[test]
    fn zero_sized_elements_preserve_alignment_and_callback_count() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static DROPS: AtomicUsize = AtomicUsize::new(0);
        #[repr(align(128))]
        struct Token;
        impl Drop for Token {
            fn drop(&mut self) {
                DROPS.fetch_add(1, Ordering::Relaxed);
            }
        }
        unsafe extern "C" fn drop_token(_context: *mut c_void, slot: *mut c_void) {
            // SAFETY: the registered zero-sized Token layout is aligned to 128;
            // each logical slot owns a transferred Token, even without storage.
            unsafe { ptr::drop_in_place(slot.cast::<Token>()) };
        }
        // SAFETY: matching Token layout/callback; transfers are disarmed after
        // push, slot loans end before destruction, and each owner drops once.
        unsafe {
            let mut list = k_rt_list_new();
            for at in 0..65 {
                let token = Token;
                assert_eq!(
                    k_rt_list_try_push(
                        &mut list,
                        ptr::null_mut(),
                        0,
                        128,
                        Some(drop_token),
                        ptr::from_ref(&token).cast(),
                        ptr::null(),
                        0,
                    ),
                    0
                );
                std::mem::forget(token);
                assert_eq!(k_rt_list_len(list), at + 1);
                assert_eq!(k_rt_list_at(list, at, ptr::null(), 0).addr() % 128, 0);
                assert_eq!(k_rt_list_data(list, 128).addr(), 128);
            }
            assert_eq!(DROPS.load(Ordering::Relaxed), 0);
            k_rt_list_drop(list);
            k_rt_list_drop(k_rt_list_new());
        }
        assert_eq!(DROPS.load(Ordering::Relaxed), 65);

        // Unit has no bytes or destructor. Populate a valid logical count
        // directly to exercise the native boundary without int.MAX pushes.
        // SAFETY: every zero-byte Unit slot is initialized, alignment is 128,
        // and no loans or callback effects exist across this final push/drop.
        unsafe {
            let mut list = k_rt_list_new();
            assert_eq!(
                k_rt_list_try_push(
                    &mut list,
                    ptr::null_mut(),
                    0,
                    128,
                    None,
                    ptr::null(),
                    ptr::null(),
                    0,
                ),
                0
            );
            let high = i64::MAX - 1;
            (*list.cast::<RawList>()).len = high as usize;
            assert_eq!(k_rt_list_len(list), high);
            assert_eq!(k_rt_list_at(list, high - 1, ptr::null(), 0).addr() % 128, 0);
            assert_eq!(
                k_rt_list_try_push(
                    &mut list,
                    ptr::null_mut(),
                    0,
                    128,
                    None,
                    ptr::null(),
                    ptr::null(),
                    0,
                ),
                0
            );
            assert_eq!(k_rt_list_len(list), high + 1);
            assert_eq!(k_rt_list_data(list, 128).addr(), 128);
            assert_eq!(k_rt_list_at(list, high, ptr::null(), 0).addr() % 128, 0);
            k_rt_list_drop(list);
        }
    }

    #[test]
    fn bytes_mutation_and_borrowed_views() {
        // SAFETY: owners are distinct; each short view loan ends before the
        // next conflicting mutation. Each owner is dropped exactly once.
        unsafe {
            let mut bytes = k_rt_bytes_new();
            assert_eq!(k_rt_bytes_len(bytes), 0);
            for value in [0, 127, 255] {
                assert_eq!(k_rt_bytes_try_push(&mut bytes, value), 0);
            }
            k_rt_bytes_set(bytes, 1, 128, ptr::null(), 0);
            let data = k_rt_bytes_data(bytes);
            assert_eq!(view(data, 3), &[0, 128, 255]);
            assert_eq!(view(data, 3)[2], 255);
            let mut copy = k_rt_bytes_new();
            assert_eq!(k_rt_bytes_try_extend(&mut copy, data, 3), 0);
            k_rt_bytes_set(bytes, 0, 7, ptr::null(), 0);
            assert_eq!(view(k_rt_bytes_data(copy), 3), &[0, 128, 255]);
            assert_eq!(
                k_rt_bytes_try_extend(&mut copy, k_rt_bytes_data(bytes), 3),
                0
            );
            assert_eq!(k_rt_bytes_len(copy), 6);
            assert_eq!(view(k_rt_bytes_data(copy), 6), &[0, 128, 255, 7, 128, 255]);
            k_rt_bytes_drop(copy);
            k_rt_bytes_drop(bytes);
            assert_eq!(view(ptr::null(), 0), &[]);
        }
    }

    #[test]
    fn slice_status_checks_bounds_before_text_endpoints() {
        for (len, start, end, expected) in [
            (0, 0, 0, 0),
            (3, 1, 3, 0),
            (3, 3, 3, 0),
            (3, 2, 1, 1),
            (3, 0, 4, 1),
            (3, -1, -1, 1),
            (3, 0, -1, 1),
            (3, i64::MIN, i64::MIN, 1),
        ] {
            assert_eq!(k_rt_slice_status(len, start, end), expected);
        }
        let text = "Aé🌍";
        for (start, end, expected) in [
            (0, 7, 0),
            (1, 3, 0),
            (3, 7, 0),
            (7, 7, 0),
            (2, 3, 2),
            (1, 2, 3),
            (2, 2, 2),
            (4, 6, 2),
            (2, 8, 1),
            (4, 2, 1),
            (-1, -1, 1),
            (0, -1, 1),
            (i64::MIN, i64::MIN, 1),
        ] {
            // SAFETY: the static string lends its live valid UTF-8 allocation.
            assert_eq!(
                unsafe { k_rt_text_slice_status(text.as_ptr().cast(), 7, start, end) },
                expected,
            );
        }
    }

    #[test]
    fn argument_copies_only_selected_unix_bytes() {
        let args = [
            CString::new("vero-executable").unwrap(),
            CString::new(b"\xffarg").unwrap(),
        ];
        let argv = args.each_ref().map(|arg| arg.as_ptr());
        let ctx = Context {
            argc: 2,
            argv: argv.as_ptr(),
        };
        // SAFETY: ctx/argv/strings outlive the calls, and out is disjoint writable
        // storage. Each returned owner is dropped exactly once before proceeding.
        unsafe {
            for (index, expected) in args.iter().enumerate() {
                let mut out = ptr::null_mut();
                assert_eq!(
                    k_rt_argument(ptr::from_ref(&ctx).cast(), length(index), &mut out),
                    0
                );
                let copied = view(k_rt_bytes_data(out), k_rt_bytes_len(out));
                assert_eq!(copied, expected.as_bytes());
                assert_ne!(copied.as_ptr(), expected.as_ptr().cast::<u8>());
                k_rt_bytes_drop(out);
            }
            for index in [2, i64::MAX, -1, i64::MIN] {
                let mut out = ptr::dangling_mut::<c_void>();
                assert_eq!(
                    k_rt_argument(ptr::from_ref(&ctx).cast(), index, &mut out),
                    1
                );
                assert!(out.is_null());
            }
            let empty = Context {
                argc: 0,
                argv: ptr::null(),
            };
            let mut out = ptr::dangling_mut::<c_void>();
            assert_eq!(k_rt_argument(ptr::from_ref(&empty).cast(), 0, &mut out), 1);
            assert!(out.is_null());
        }
        assert_eq!(size_of::<Context>(), 16);
        assert_eq!(align_of::<Context>(), 8);
    }

    struct TestDir(std::path::PathBuf);

    impl TestDir {
        fn new() -> Self {
            let nonce = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let path =
                std::env::temp_dir().join(format!("vero-runtime-{}-{nonce}", std::process::id()));
            std::fs::create_dir(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for TestDir {
        fn drop(&mut self) {
            std::fs::remove_dir_all(&self.0).unwrap();
        }
    }

    #[test]
    fn read_into_retries_interrupts_but_not_short_success_or_errors() {
        struct Reader(u8);
        impl Read for Reader {
            fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
                self.0 += 1;
                match self.0 {
                    1 => Err(std::io::ErrorKind::Interrupted.into()),
                    2 => {
                        buffer[0] = b'!';
                        Ok(1)
                    }
                    3 => Err(std::io::ErrorKind::PermissionDenied.into()),
                    _ => Ok(0),
                }
            }
        }
        let mut reader = Reader(0);
        let mut buffer = [b'?'; 4];
        assert!(matches!(read_into(&mut reader, &mut buffer), Ok(1)));
        assert_eq!(buffer, *b"!???");
        assert!(matches!(
            read_into(&mut reader, &mut buffer),
            Err(IoError::Read)
        ));
        assert!(matches!(read_into(&mut reader, &mut buffer), Ok(0)));
    }

    #[test]
    fn bounded_file_reads_preserve_unix_paths_and_null_error_outputs() {
        let dir = TestDir::new();
        // APFS rejects non-UTF-8 filenames even though Unix argv allows them.
        // Use non-ASCII path bytes that the exercised filesystem can create.
        let path = dir.0.join(OsString::from_vec(b"raw-\xc3\xa9".to_vec()));
        std::fs::write(&path, [0, 255, 10]).unwrap();
        let path_bytes = path.as_os_str().as_bytes();
        // SAFETY: path view is live and readable; each exclusive output slot is
        // disjoint. Successful Bytes ownership is consumed before the next call.
        unsafe {
            let mut out = ptr::null_mut();
            // The largest addressable detection bound still permits a small
            // read; accepting a cap does not allocate the cap's size upfront.
            for limit in [3, i64::MAX - 1] {
                assert_eq!(
                    k_rt_read_file(
                        path_bytes.as_ptr().cast(),
                        length(path_bytes.len()),
                        limit,
                        &mut out
                    ),
                    0
                );
                assert_eq!(
                    view(k_rt_bytes_data(out), k_rt_bytes_len(out)),
                    &[0, 255, 10]
                );
                k_rt_bytes_drop(out);
            }
            for limit in [0, 2, i64::MAX, -1, i64::MIN] {
                out = ptr::dangling_mut::<c_void>();
                assert_eq!(
                    k_rt_read_file(
                        path_bytes.as_ptr().cast(),
                        length(path_bytes.len()),
                        limit,
                        &mut out
                    ),
                    4
                );
                assert!(out.is_null());
            }
            std::fs::write(&path, []).unwrap();
            assert_eq!(
                k_rt_read_file(
                    path_bytes.as_ptr().cast(),
                    length(path_bytes.len()),
                    0,
                    &mut out
                ),
                0
            );
            assert_eq!(k_rt_bytes_len(out), 0);
            k_rt_bytes_drop(out);
            std::fs::remove_file(&path).unwrap();
            for (path, limit, status) in [
                (path_bytes, 10, 2),
                (b"invalid\0path".as_slice(), 10, 6),
                (path_bytes, i64::MAX, 4),
                (path_bytes, -1, 4),
                (path_bytes, i64::MIN, 4),
                (dir.0.as_os_str().as_bytes(), 10, 3),
            ] {
                out = ptr::dangling_mut::<c_void>();
                assert_eq!(
                    k_rt_read_file(path.as_ptr().cast(), length(path.len()), limit, &mut out),
                    status
                );
                assert!(out.is_null());
            }
        }
    }

    fn probe(mode: &str) -> Output {
        Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "tests::process_probe", "--nocapture", "--quiet"])
            .env("VERO_RUNTIME_TEST_PROBE", mode)
            .output()
            .unwrap()
    }

    /// # Safety
    /// Called only in an isolated child whose open stdout/stderr descriptor is fd.
    unsafe fn break_pipe(fd: i32) {
        unsafe extern "C" {
            fn pipe(fds: *mut i32) -> i32;
            fn dup2(old: i32, new: i32) -> i32;
            fn close(fd: i32) -> i32;
            fn signal(number: i32, handler: *const c_void) -> *const c_void;
        }
        let mut fds = [0; 2];
        // SAFETY: fds has two writable C ints. Owned pipe descriptors close once;
        // dup2 replaces the child's output only. Null denotes SIG_DFL, undoing
        // Rust test-main's policy so the probe exercises the actual C-main risk.
        unsafe {
            assert_ne!(signal(13, ptr::null()).addr(), usize::MAX);
            assert_eq!(pipe(fds.as_mut_ptr()), 0);
            assert_eq!(close(fds[0]), 0);
            assert_eq!(dup2(fds[1], fd), fd);
            assert_eq!(close(fds[1]), 0);
        }
    }

    #[test]
    fn process_probe() {
        let Ok(mode) = std::env::var("VERO_RUNTIME_TEST_PROBE") else {
            return;
        };
        // SAFETY: each mode builds live owners and matching layouts. Deliberately
        // invalid numeric bounds/layouts trap before memory access, not bad pointers.
        unsafe {
            match mode.as_str() {
                "index" => {
                    k_rt_bytes_set(k_rt_bytes_new(), -1, 0, ptr::null(), 0);
                }
                "list_index" => {
                    k_rt_list_at(k_rt_list_new(), 0, ptr::null(), 0);
                }
                "layout" => {
                    RawList::new(ptr::null_mut(), 9, 8, None);
                }
                "alignment" => {
                    RawList::new(ptr::null_mut(), 8, 3, None);
                }
                "negative_capacity" => {
                    let mut bytes = k_rt_bytes_new();
                    let location = b"negative.vro:2:5";
                    k_rt_bytes_try_reserve(
                        &mut bytes,
                        -1,
                        location.as_ptr().cast(),
                        length(location.len()),
                    );
                }
                "entry_trap" => trap(5),
                "entry_error" => {
                    k_rt_entry_error(b"IoError.TooLarge".as_ptr().cast(), 16);
                    std::process::exit(1);
                }
                "print" => {
                    assert_eq!(k_rt_print_view(b"raw\0\xff".as_ptr().cast(), 5), 0);
                    assert_eq!(k_rt_print_i64(i64::MIN), 0);
                    assert_eq!(k_rt_print_i64(i64::MAX), 0);
                    assert_eq!(k_rt_print_u64(0), 0);
                    assert_eq!(k_rt_print_u64(1 << 63), 0);
                    assert_eq!(k_rt_print_u64(u64::MAX), 0);
                }
                "stdout_closed" => {
                    unsafe extern "C" {
                        fn close(fd: i32) -> i32;
                    }
                    assert_eq!(close(1), 0);
                    assert_eq!(k_rt_print_view(b"x".as_ptr().cast(), 1), 5);
                    assert_eq!(k_rt_print_i64(42), 5);
                    assert_eq!(k_rt_print_u64(u64::MAX), 5);
                    assert_eq!(k_rt_write_standard(0, ptr::null(), 0), 0);
                    assert_eq!(k_rt_write_standard(0, b"x".as_ptr().cast(), 1), 5);
                    assert_eq!(k_rt_write_standard_int(0, 42), 5);
                }
                "stdout_broken_pipe" => {
                    break_pipe(1);
                    k_rt_init();
                    // Native main establishes SIGPIPE policy before source I/O.
                    assert_eq!(k_rt_print_view(b"x".as_ptr().cast(), 1), 5);
                    assert_eq!(k_rt_print_i64(42), 5);
                    assert_eq!(k_rt_print_u64(u64::MAX), 5);
                }
                "stderr_broken_pipe_write" => {
                    break_pipe(2);
                    k_rt_init();
                    assert_eq!(k_rt_write_standard(1, b"x".as_ptr().cast(), 1), 5);
                    assert_eq!(k_rt_write_standard_int(1, i64::MIN), 5);
                }
                "stderr_broken_pipe_trap" => {
                    break_pipe(2);
                    trap(2);
                }
                "stderr_broken_pipe_entry" => {
                    break_pipe(2);
                    k_rt_entry_error(b"IoError.Write".as_ptr().cast(), 13);
                }
                _ => panic!("unknown probe"),
            }
        }
        std::process::exit(0);
    }

    #[test]
    fn traps_report_and_exit_70_instead_of_unwinding() {
        for (mode, message) in [
            ("index", "index out of bounds"),
            ("list_index", "index out of bounds"),
            ("layout", "invalid internal ABI"),
            ("alignment", "invalid internal ABI"),
            ("entry_trap", "exit status outside 0..255"),
            ("negative_capacity", "negative capacity request"),
        ] {
            let result = probe(mode);
            assert_eq!(result.status.code(), Some(70), "{mode}: {result:?}");
            let site = match mode {
                "negative_capacity" => "  at negative.vro:2:5\n",
                _ => "",
            };
            assert_eq!(
                result.stderr,
                format!("vero trap: {message}\n{site}").as_bytes()
            );
        }
    }

    #[test]
    fn stdout_errors_and_entry_reporting() {
        let printed = probe("print");
        assert!(printed.status.success(), "{printed:?}");
        assert!(
            printed
                .stdout
                .ends_with(b"raw\0\xff-9223372036854775808\n9223372036854775807\n0\n9223372036854775808\n18446744073709551615\n")
        );
        let closed = probe("stdout_closed");
        assert!(closed.status.success(), "{closed:?}");
        let broken_pipe = probe("stdout_broken_pipe");
        assert!(broken_pipe.status.success(), "{broken_pipe:?}");
        let broken_stderr_write = probe("stderr_broken_pipe_write");
        assert!(
            broken_stderr_write.status.success(),
            "{broken_stderr_write:?}"
        );
        let broken_stderr_trap = probe("stderr_broken_pipe_trap");
        assert_eq!(broken_stderr_trap.status.code(), Some(70));
        let broken_stderr_entry = probe("stderr_broken_pipe_entry");
        assert!(
            broken_stderr_entry.status.success(),
            "{broken_stderr_entry:?}"
        );
        let entry = probe("entry_error");
        assert_eq!(entry.status.code(), Some(1));
        assert_eq!(entry.stderr, b"IoError.TooLarge\n");
    }
}
