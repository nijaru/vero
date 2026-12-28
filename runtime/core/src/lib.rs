#![no_std]
extern crate alloc;
use alloc::{boxed::Box, vec::Vec};
use core::{alloc::Layout, fmt::Write};
mod platform;
pub mod text;
use core::sync::atomic::Ordering::{AcqRel, Acquire, Relaxed, Release, SeqCst};
use core::sync::atomic::{AtomicU8, AtomicU16, AtomicU32, AtomicU64, AtomicUsize, Ordering, fence};
use platform::*;
pub use platform::{Posix, set_confirmation};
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
        return core::ptr::null_mut();
    };
    #[cfg(feature = "qualification")]
    let header =
        unsafe { __vero_probe_sync_alloc(layout.size(), layout.align()) }.cast::<RcHeader>();
    #[cfg(not(feature = "qualification"))]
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
    #[cfg(feature = "qualification")]
    unsafe {
        __vero_probe_sync_free(header.cast(), layout.size(), layout.align())
    };
    #[cfg(not(feature = "qualification"))]
    unsafe {
        __vero_dealloc(header.cast(), layout.size(), layout.align())
    };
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
        return core::ptr::null_mut();
    }
    Layout::from_size_align(size, align).map_or(core::ptr::null_mut(), |layout| {
        // SAFETY: the nonzero layout was validated; callers initialize live slots.
        unsafe { alloc(layout) }
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn __vero_alloc_zeroed(size: usize, align: usize) -> *mut u8 {
    if size == 0 || size > MAX_ALLOC_BYTES {
        return core::ptr::null_mut();
    }
    Layout::from_size_align(size, align).map_or(core::ptr::null_mut(), |layout| {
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

#[cfg(feature = "qualification")]
unsafe extern "C" {
    fn __vero_probe_sync_alloc(size: usize, align: usize) -> *mut u8;
    fn __vero_probe_sync_free(ptr: *mut u8, size: usize, align: usize);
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
        return core::ptr::null_mut();
    };
    let Some((layout, _)) = arena_layout(capacity) else {
        return core::ptr::null_mut();
    };
    #[cfg(feature = "qualification")]
    {
        static FIRST: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(true);
        if FIRST.swap(false, Relaxed) {
            return core::ptr::null_mut();
        }
    }
    let header = __vero_alloc(layout.size(), layout.align()).cast::<ArenaHeader>();
    if header.is_null() {
        return core::ptr::null_mut();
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
        return core::ptr::null_mut();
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

pub unsafe fn bytes<'a>(ptr: *const u8, len: usize) -> &'a [u8] {
    if len == 0 {
        &[]
    } else {
        unsafe { core::slice::from_raw_parts(ptr, len) }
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
    unsafe {
        __vero_write_stderr(file_ptr, file_len);
        let _ = write!(Stderr, ":{line}:{col}: trap: ");
        __vero_write_stderr(msg_ptr, msg_len);
        __vero_write_stderr(b"\n".as_ptr(), 1);
        abort()
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn __vero_write_stderr(ptr: *const u8, len: usize) {
    unsafe {
        __vero_standard_write(2, ptr, len);
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn __vero_compare_bytes(
    a: *const u8,
    n: usize,
    b: *const u8,
    m: usize,
) -> i32 {
    use core::cmp::Ordering;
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

static REPORTED: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);

#[unsafe(no_mangle)]
pub unsafe extern "C" fn __vero_report_append(
    out: *mut u8,
    used: usize,
    limit: usize,
    ptr: *const u8,
    len: usize,
) -> usize {
    // Each fragment is a compiler-supplied UTF-8 name, punctuation or number.
    let text = unsafe { core::str::from_utf8_unchecked(bytes(ptr, len)) };
    let n = text.floor_char_boundary(limit - used);
    unsafe { core::ptr::copy_nonoverlapping(text.as_ptr(), out.add(used), n) };
    used + n
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn __vero_report_finish(out: *mut u8, used: usize) {
    REPORTED.store(true, core::sync::atomic::Ordering::Relaxed);
    unsafe {
        out.add(used).write(b'\n');
        __vero_write_stderr(out, used + 1);
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn __vero_report_status() -> i32 {
    i32::from(REPORTED.load(core::sync::atomic::Ordering::Relaxed))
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
    let value = unsafe { core::str::from_utf8_unchecked(bytes(ptr, len)) };
    let _ = write!(DebugWriter(unsafe { &mut *out }), "{value:?}");
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn __vero_debug_u64(out: *mut Vec<u8>, value: u64, signed: i32) {
    let mut out = DebugWriter(unsafe { &mut *out });
    if signed != 0 {
        let _ = write!(out, "{}", value as i64);
    } else {
        let _ = write!(out, "{value}");
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn __vero_debug_f64(out: *mut Vec<u8>, value: f64, narrow: i32) {
    let mut out = DebugWriter(unsafe { &mut *out });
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
        confirm_failure(&out);
    } else {
        out.push(b'\n');
        unsafe { __vero_write_stderr(out.as_ptr(), out.len()) };
    }
}
