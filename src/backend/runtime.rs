// Linked into native Vero output. Generated calls pass live buffers of the stated length.

use std::alloc::{Layout, alloc, alloc_zeroed, dealloc};
use std::io::Write;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

// Id's high 10 bits identify the pool. Zero is reserved for a pool that
// could not obtain an identity; even dropping a pool cannot recycle one.
#[unsafe(no_mangle)]
pub extern "C" fn __vero_pool_next_id() -> u32 {
    static LAST: AtomicU32 = AtomicU32::new(0);
    const MAX: u32 = (1 << 10) - 1;
    LAST.fetch_update(Relaxed, Relaxed, |last| (last < MAX).then_some(last + 1))
        .map_or(0, |last| last + 1)
}

#[unsafe(no_mangle)]
pub extern "C" fn __vero_alloc_zeroed(size: usize, align: usize) -> *mut u8 {
    if size == 0 {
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

fn arena_trap(message: &str) -> ! {
    let file = b"<arena>";
    unsafe { __vero_trap(message.as_ptr(), message.len(), file.as_ptr(), file.len(), 0, 0) }
}

#[unsafe(no_mangle)]
extern "C" fn __vero_arena_new(capacity: i64) -> *mut ArenaHeader {
    let Ok(capacity) = usize::try_from(capacity) else {
        arena_trap("negative arena capacity");
    };
    let Some((layout, _)) = arena_layout(capacity) else {
        arena_trap("Arena allocation refused");
    };
    let header = unsafe { alloc(layout).cast::<ArenaHeader>() };
    if header.is_null() {
        arena_trap("Arena allocation refused");
    }
    unsafe { header.write(ArenaHeader { capacity, pos: 0 }) };
    header
}

#[unsafe(no_mangle)]
unsafe extern "C" fn __vero_arena_alloc(header: *mut ArenaHeader, size: usize, align: usize) -> *mut u8 {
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
    let _ = std::io::stderr().lock().write_all(unsafe { bytes(ptr, len) });
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn __vero_test_confirm(status: i32, err_ptr: *const u8, err_len: usize) {
    if let Some(path) = std::env::var_os("VERO_TEST_CONFIRM_PATH") {
        // The runner supplies a fresh path. A complete, length-framed record is required.
        let Ok(mut file) = std::fs::File::create(path) else { return };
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
pub unsafe extern "C" fn __vero_compare_bytes(a: *const u8, n: usize, b: *const u8, m: usize) -> i32 {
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
