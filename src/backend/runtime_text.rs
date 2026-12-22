use std::alloc::{Layout, alloc};
use std::ffi::{CStr, c_char, c_int, c_void};
use std::io::{self, Write};
use std::mem::{ManuallyDrop, MaybeUninit};
use std::ptr;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicUsize, Ordering};

struct Args {
    count: usize,
    argv: *const *const c_char,
}

// The hosted entry receives immutable, process-long argv storage.
unsafe impl Send for Args {}
unsafe impl Sync for Args {}
static ARGS: OnceLock<Args> = OnceLock::new();

#[unsafe(no_mangle)]
extern "C" fn __vero_env_init(argc: c_int, argv: *const *const c_char) {
    unsafe extern "C" {
        fn signal(sig: c_int, handler: *mut c_void) -> *mut c_void;
    }
    // The generated C entry point does not run Rust's startup code. On
    // macOS and Linux use SIG_IGN for SIGPIPE so write can report EPIPE.
    const SIGPIPE: c_int = 13;
    let sig_ign = ptr::without_provenance_mut(1);
    if unsafe { signal(SIGPIPE, sig_ign) }.addr() == usize::MAX {
        std::process::abort();
    }
    let _ = ARGS.set(Args {
        count: argc.max(0) as usize,
        argv,
    });
}

pub(super) unsafe fn bytes<'a>(data: *const u8, len: usize) -> &'a [u8] {
    if len == 0 {
        &[]
    } else {
        unsafe { std::slice::from_raw_parts(data, len) }
    }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn __vero_standard_write(fd: c_int, data: *const u8, len: usize) -> i32 {
    unsafe extern "C" {
        fn write(fd: c_int, data: *const c_void, len: usize) -> isize;
    }
    let mut remaining = unsafe { bytes(data, len) };
    while !remaining.is_empty() {
        let n = unsafe { write(fd, remaining.as_ptr().cast(), remaining.len()) };
        if n > 0 {
            remaining = &remaining[n as usize..];
        } else if n == 0 || io::Error::last_os_error().kind() != io::ErrorKind::Interrupted {
            return 1;
        }
    }
    0
}

// Write backwards directly into the caller's scratch space. Return the first
// initialized offset, not a pointer that could outlive the caller's frame.
#[unsafe(no_mangle)]
extern "C" fn __vero_format_integer(
    out: &mut [MaybeUninit<u8>; 20],
    bits: u64,
    kind: i32,
) -> usize {
    if kind == 2 {
        let text: &[u8] = if bits == 0 { b"false" } else { b"true" };
        let start = out.len() - text.len();
        out[start..].write_copy_of_slice(text);
        return start;
    }
    let negative = kind == 1 && (bits as i64) < 0;
    let mut n = if negative { bits.wrapping_neg() } else { bits };
    let mut i = out.len();
    loop {
        i -= 1;
        out[i].write(b'0' + (n % 10) as u8);
        n /= 10;
        if n == 0 {
            break;
        }
    }
    if negative {
        i -= 1;
        out[i].write(b'-');
    }
    i
}

#[unsafe(no_mangle)]
unsafe extern "C" fn __vero_format_float(out: *mut u8, bits: u64, kind: i32) -> usize {
    // SAFETY: float callers reserve 512 bytes for fixed-point binary64.
    // Initialize the storage before forming a Rust slice for std::io::Write.
    let mut dst = unsafe {
        ptr::write_bytes(out, 0, 512);
        std::slice::from_raw_parts_mut(out, 512)
    };
    if kind == 3 {
        write!(dst, "{}", f32::from_bits(bits as u32))
    } else {
        write!(dst, "{}", f64::from_bits(bits))
    }
    .expect("bounded scalar display");
    512 - dst.len()
}

#[repr(C)]
pub(super) struct View {
    data: *const u8,
    len: usize,
}

impl View {
    pub(super) unsafe fn as_bytes(&self) -> &[u8] {
        unsafe { bytes(self.data, self.len) }
    }

    pub(super) fn of(bytes: &[u8]) -> Self {
        Self {
            data: bytes.as_ptr(),
            len: bytes.len(),
        }
    }
}

// Native List ABI. Rust Vec uses the same global system allocator as Vero.
// Only use this with nonzero-sized elements with Vero's layout and drop behavior.
#[repr(C)]
pub(super) struct NativeList<T> {
    data: *mut T,
    len: usize,
    cap: usize,
}

type ByteList = NativeList<u8>;

impl<T> From<Vec<T>> for NativeList<T> {
    fn from(v: Vec<T>) -> Self {
        let mut v = ManuallyDrop::new(v);
        let cap = v.capacity();
        // An unallocated Vero list uses null, not Vec's dangling sentinel.
        let data = if cap == 0 { ptr::null_mut() } else { v.as_mut_ptr() };
        Self { data, len: v.len(), cap }
    }
}

#[unsafe(no_mangle)]
extern "C" fn __vero_format_radix(bits: u64, radix: u64, signed: i32) -> *mut Buffer {
    let negative = signed != 0 && (bits as i64) < 0;
    let mut magnitude = if negative { bits.wrapping_neg() } else { bits };
    let mut digits = [0; 65];
    let alphabet = b"0123456789abcdefghijklmnopqrstuvwxyz";
    let mut start = digits.len();
    loop {
        start -= 1;
        digits[start] = alphabet[(magnitude % radix) as usize];
        magnitude /= radix;
        if magnitude == 0 { break; }
    }
    if negative {
        start -= 1;
        digits[start] = b'-';
    }
    let mut output = Vec::new();
    if output.try_reserve_exact(digits.len() - start).is_err() {
        return ptr::null_mut();
    }
    output.extend_from_slice(&digits[start..]);
    new_buffer(output)
}

#[unsafe(no_mangle)]
unsafe extern "C" fn __vero_utf8(data: *const u8, len: usize) -> i32 {
    i32::from(std::str::from_utf8(unsafe { bytes(data, len) }).is_err())
}

// Parse directly at the requested precision: going through f64 can double
// round a decimal just to one side of an f32 midpoint. Str is valid UTF-8.
macro_rules! parse_float {
    ($name:ident, $ty:ty) => {
        #[unsafe(no_mangle)]
        unsafe extern "C" fn $name(data: *const u8, len: usize, out: *mut $ty) -> i32 {
            if len == 0 {
                return 1;
            }
            let input = unsafe { std::str::from_utf8_unchecked(bytes(data, len)) };
            match input.parse::<$ty>() {
                Ok(value) if value.is_finite() => {
                    unsafe { out.write(value) };
                    0
                }
                _ => 2,
            }
        }
    };
}

parse_float!(__vero_parse_f32, f32);
parse_float!(__vero_parse_f64, f64);

#[unsafe(no_mangle)]
unsafe extern "C" fn __vero_parse_int(
    data: *const u8,
    len: usize,
    radix: u64,
    max: u64,
    signed: i32,
    out: *mut u64,
) -> i32 {
    let input = unsafe { bytes(data, len) };
    let (negative, digits) = match input {
        [] => return 1,
        [b'+', rest @ ..] => (false, rest),
        [b'-', rest @ ..] if signed != 0 => (true, rest),
        _ => (false, input),
    };
    if digits.is_empty() {
        return 2;
    }
    let limit = max + u64::from(negative);
    let mut value = Some(0u64);
    for &byte in digits {
        let digit = match byte {
            b'0'..=b'9' => byte - b'0',
            b'a'..=b'z' => byte - b'a' + 10,
            b'A'..=b'Z' => byte - b'A' + 10,
            _ => return 2,
        } as u64;
        if digit >= radix {
            return 2;
        }
        value = value
            .and_then(|x| x.checked_mul(radix)?.checked_add(digit))
            .filter(|&x| x <= limit);
    }
    let Some(value) = value else {
        return 3;
    };
    unsafe {
        out.write(if negative {
            value.wrapping_neg()
        } else {
            value
        });
    }
    0
}

pub(super) struct Buffer {
    refs: AtomicUsize,
    contents: Vec<u8>,
}

pub(super) fn new_buffer(contents: Vec<u8>) -> *mut Buffer {
    let layout = Layout::new::<Buffer>();
    let buffer = unsafe { alloc(layout) }.cast::<Buffer>();
    if !buffer.is_null() {
        unsafe {
            buffer.write(Buffer {
                refs: AtomicUsize::new(1),
                contents,
            });
        }
    }
    buffer
}

#[unsafe(no_mangle)]
unsafe extern "C" fn __vero_text_view(buffer: *const Buffer, out: *mut View) {
    let contents = unsafe { buffer.as_ref() }.map_or(&[][..], |b| b.contents.as_slice());
    unsafe {
        out.write(View::of(contents));
    }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn __vero_text_retain(buffer: *mut Buffer) -> *mut Buffer {
    if let Some(b) = unsafe { buffer.as_ref() } {
        if b.refs.fetch_add(1, Ordering::Relaxed) >= isize::MAX as usize {
            std::process::abort();
        }
    }
    buffer
}

#[unsafe(no_mangle)]
pub(super) unsafe extern "C" fn __vero_text_release(buffer: *mut Buffer) {
    if let Some(b) = unsafe { buffer.as_ref() } {
        if b.refs.fetch_sub(1, Ordering::Release) == 1 {
            std::sync::atomic::fence(Ordering::Acquire);
            unsafe {
                drop(Box::from_raw(buffer));
            }
        }
    }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn __vero_builder_capacity(buffer: *const Buffer) -> usize {
    unsafe { buffer.as_ref() }.map_or(0, |b| b.contents.capacity())
}

#[unsafe(no_mangle)]
unsafe extern "C" fn __vero_builder_clear(buffer: *mut Buffer) {
    if let Some(b) = unsafe { buffer.as_mut() } {
        b.contents.clear();
    }
}

// Only the affine builder calls this; it has never been retained. Publish a
// new buffer only after both the contents and the header have been allocated.
fn reserve_contents(slot: &mut *mut Buffer, additional: usize) -> bool {
    if additional == 0 {
        return true;
    }
    // Vec bypasses __vero_alloc. Keep the same headroom for allocator
    // metadata and page rounding, including when extending a live buffer.
    let buffer = unsafe { slot.as_mut() };
    let len = buffer.as_ref().map_or(0, |b| b.contents.len());
    if len.saturating_add(additional) > super::MAX_ALLOC_BYTES {
        return false;
    }
    if let Some(b) = buffer {
        return b.contents.try_reserve(additional).is_ok();
    }
    let mut contents = Vec::new();
    if contents.try_reserve_exact(additional).is_err() {
        return false;
    }
    *slot = new_buffer(contents);
    !slot.is_null()
}

#[unsafe(no_mangle)]
unsafe extern "C" fn __vero_builder_reserve(slot: &mut *mut Buffer, additional: usize) -> i32 {
    i32::from(!reserve_contents(slot, additional))
}

fn append_contents(slot: &mut *mut Buffer, data: &[u8]) -> bool {
    if !reserve_contents(slot, data.len()) {
        return false;
    }
    if !data.is_empty() {
        unsafe { (**slot).contents.extend_from_slice(data) };
    }
    true
}

#[unsafe(no_mangle)]
unsafe extern "C" fn __vero_builder_push(
    slot: &mut *mut Buffer,
    data: *const u8,
    len: usize,
) -> i32 {
    i32::from(!append_contents(slot, unsafe { bytes(data, len) }))
}

#[unsafe(no_mangle)]
unsafe extern "C" fn __vero_text_compact(buffer: *mut Buffer, out: *mut *mut Buffer) -> i32 {
    let compact = if let Some(b) = unsafe { buffer.as_ref() }
        && b.contents.capacity() != b.contents.len()
    {
        let mut contents = Vec::new();
        if contents.try_reserve_exact(b.contents.len()).is_err() {
            return 1;
        }
        contents.extend_from_slice(&b.contents);
        let new = new_buffer(contents);
        if new.is_null() {
            return 1;
        }
        unsafe {
            __vero_text_release(buffer);
        }
        new
    } else {
        buffer
    };
    unsafe {
        out.write(compact);
    }
    0
}

#[unsafe(no_mangle)]
unsafe extern "C" fn __vero_text_into_bytes(buffer: *mut Buffer, out: *mut ByteList) -> i32 {
    let contents = match unsafe { buffer.as_ref() } {
        None => Vec::new(),
        Some(b) if b.refs.load(Ordering::Acquire) == 1 => {
            // Uniqueness cannot be lost: the caller owns the sole reference.
            unsafe { Box::from_raw(buffer) }.contents
        }
        Some(b) => {
            let mut contents = Vec::new();
            if contents.try_reserve_exact(b.contents.len()).is_err() {
                return 1;
            }
            contents.extend_from_slice(&b.contents);
            unsafe {
                __vero_text_release(buffer);
            }
            contents
        }
    };
    unsafe {
        out.write(contents.into());
    }
    0
}

#[unsafe(no_mangle)]
extern "C" fn __vero_env_len() -> usize {
    // A C-hosted library has no Vero entry point. Do not initialize argv
    // (or change the host's SIGPIPE disposition) on a library call.
    ARGS.get().map_or(0, |args| args.count.saturating_sub(1))
}

#[unsafe(no_mangle)]
unsafe extern "C" fn __vero_env_get(
    index: i64,
    program: i32,
    validate: i32,
    out: *mut View,
) -> i32 {
    let Some(args) = ARGS.get() else { return 0 };
    let index = if program != 0 {
        0
    } else {
        let Ok(index) = usize::try_from(index) else {
            return 0;
        };
        index + 1
    };
    if index >= args.count {
        return 0;
    }
    let ptr = unsafe { *args.argv.add(index) };
    let bytes = unsafe { CStr::from_ptr(ptr) }.to_bytes();
    if validate != 0 && std::str::from_utf8(bytes).is_err() {
        return 2;
    }
    unsafe {
        out.write(View::of(bytes));
    }
    1
}

#[unsafe(no_mangle)]
unsafe extern "C" fn __vero_trim(ptr: *const u8, len: usize, mode: i32, out: *mut View) {
    let mut result = unsafe { std::str::from_utf8_unchecked(bytes(ptr, len)) };
    let start = (mode & 1) != 0;
    let end = (mode & 2) != 0;
    let ascii = (mode & 4) != 0;
    if ascii {
        const ASCII_WS: [char; 5] = [' ', '\t', '\n', '\r', '\x0c'];
        if start {
            result = result.trim_start_matches(ASCII_WS);
        }
        if end {
            result = result.trim_end_matches(ASCII_WS);
        }
    } else {
        if start {
            result = result.trim_start();
        }
        if end {
            result = result.trim_end();
        }
    }
    unsafe {
        out.write(View::of(result.as_bytes()));
    }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn __vero_split_next(
    data: *const u8,
    len: usize,
    sep: *const u8,
    n: usize,
    mode: i32,
    start: usize,
    out: *mut View,
) -> i64 {
    let text = unsafe { bytes(data, len) };
    if start > len || (mode != 0 && start == len) {
        return -2;
    }
    let rest = &text[start..];
    if mode == 2 {
        // Only the Str cursor selects this mode, and every next position is
        // a UTF-8 scalar boundary. Use the same White_Space set as trim.
        let rest = unsafe { std::str::from_utf8_unchecked(rest) };
        let word = rest.trim_start();
        if word.is_empty() {
            return -2;
        }
        let end = word.find(char::is_whitespace).unwrap_or(word.len());
        unsafe { out.write(View::of(&word.as_bytes()[..end])); }
        return if end == word.len() { -1 } else { (len - word.len() + end) as i64 };
    }
    // 0: exact separator, 1: LF, 2: Unicode whitespace, 3: CRLF normalization.
    let delimiter = if matches!(mode, 1 | 3) {
        &b"\n"[..]
    } else {
        unsafe { bytes(sep, n) }
    };
    let (part, next) = match find_subslice(rest, delimiter) {
        Some(end) => {
            let mut part = &rest[..end];
            if mode == 3 {
                part = part.strip_suffix(b"\r").unwrap_or(part);
            }
            (part, (start + end + delimiter.len()) as i64)
        }
        None => (rest, -1),
    };
    unsafe {
        out.write(View::of(part));
    }
    next
}

#[unsafe(no_mangle)]
unsafe extern "C" fn __vero_text_find(
    ptr: *const u8,
    len: usize,
    needle: *const u8,
    n: usize,
    mode: i32,
) -> i64 {
    let text = unsafe { bytes(ptr, len) };
    let needle = unsafe { bytes(needle, n) };
    match mode {
        0 => {
            if text.starts_with(needle) {
                0
            } else {
                -1
            }
        }
        1 => {
            if text.ends_with(needle) {
                (len - n) as i64
            } else {
                -1
            }
        }
        _ => search_subslice(text, needle, mode == 3).map_or(-1, |i| i as i64),
    }
}

pub(super) fn find_byte(text: &[u8], byte: u8) -> Option<usize> {
    let len = text.len();
    #[cfg(target_arch = "aarch64")]
    {
        use std::arch::aarch64::*;
        let ptr = text.as_ptr();
        let mut i = 0usize;
        if len >= 16 {
            unsafe {
                let needle = vdupq_n_u8(byte);
                let first_lane = |eq: uint8x16_t| -> usize {
                    let nibbles = vget_lane_u64(
                        vreinterpret_u64_u8(vshrn_n_u16(vreinterpretq_u16_u8(eq), 4)),
                        0,
                    );
                    ((nibbles & 0x1111_1111_1111_1111).trailing_zeros() >> 2) as usize
                };
                // Check the first 16 bytes immediately so dense/short hits avoid loop setup.
                let head = vceqq_u8(vld1q_u8(ptr), needle);
                if vmaxvq_u8(head) != 0 {
                    return Some(first_lane(head));
                }
                i = 16;
                while i + 64 <= len {
                    let eq0 = vceqq_u8(vld1q_u8(ptr.add(i)), needle);
                    let eq1 = vceqq_u8(vld1q_u8(ptr.add(i + 16)), needle);
                    let eq2 = vceqq_u8(vld1q_u8(ptr.add(i + 32)), needle);
                    let eq3 = vceqq_u8(vld1q_u8(ptr.add(i + 48)), needle);
                    let any = vorrq_u8(vorrq_u8(eq0, eq1), vorrq_u8(eq2, eq3));
                    if vmaxvq_u8(any) != 0 {
                        if vmaxvq_u8(eq0) != 0 {
                            return Some(i + first_lane(eq0));
                        }
                        if vmaxvq_u8(eq1) != 0 {
                            return Some(i + 16 + first_lane(eq1));
                        }
                        if vmaxvq_u8(eq2) != 0 {
                            return Some(i + 32 + first_lane(eq2));
                        }
                        return Some(i + 48 + first_lane(eq3));
                    }
                    i += 64;
                }
                while i + 16 <= len {
                    let eq = vceqq_u8(vld1q_u8(ptr.add(i)), needle);
                    if vmaxvq_u8(eq) != 0 {
                        return Some(i + first_lane(eq));
                    }
                    i += 16;
                }
            }
        }
        return text[i..].iter().position(|&b| b == byte).map(|j| i + j);
    }
    #[cfg(target_arch = "x86_64")]
    {
        use std::arch::x86_64::*;
        let ptr = text.as_ptr();
        let mut i = 0usize;
        if len >= 16 {
            unsafe {
                let needle = _mm_set1_epi8(byte as i8);
                let head = _mm_movemask_epi8(_mm_cmpeq_epi8(_mm_loadu_si128(ptr.cast()), needle))
                    as u32;
                if head != 0 {
                    return Some(head.trailing_zeros() as usize);
                }
                i = 16;
                while i + 64 <= len {
                    let m0 = _mm_movemask_epi8(_mm_cmpeq_epi8(
                        _mm_loadu_si128(ptr.add(i).cast()),
                        needle,
                    )) as u32;
                    let m1 = _mm_movemask_epi8(_mm_cmpeq_epi8(
                        _mm_loadu_si128(ptr.add(i + 16).cast()),
                        needle,
                    )) as u32;
                    let m2 = _mm_movemask_epi8(_mm_cmpeq_epi8(
                        _mm_loadu_si128(ptr.add(i + 32).cast()),
                        needle,
                    )) as u32;
                    let m3 = _mm_movemask_epi8(_mm_cmpeq_epi8(
                        _mm_loadu_si128(ptr.add(i + 48).cast()),
                        needle,
                    )) as u32;
                    if (m0 | m1 | m2 | m3) != 0 {
                        if m0 != 0 {
                            return Some(i + m0.trailing_zeros() as usize);
                        }
                        if m1 != 0 {
                            return Some(i + 16 + m1.trailing_zeros() as usize);
                        }
                        if m2 != 0 {
                            return Some(i + 32 + m2.trailing_zeros() as usize);
                        }
                        return Some(i + 48 + m3.trailing_zeros() as usize);
                    }
                    i += 64;
                }
                while i + 16 <= len {
                    let mask = _mm_movemask_epi8(_mm_cmpeq_epi8(
                        _mm_loadu_si128(ptr.add(i).cast()),
                        needle,
                    )) as u32;
                    if mask != 0 {
                        return Some(i + mask.trailing_zeros() as usize);
                    }
                    i += 16;
                }
            }
        }
        return text[i..].iter().position(|&b| b == byte).map(|j| i + j);
    }
    #[cfg(not(any(target_arch = "aarch64", target_arch = "x86_64")))]
    {
        if len < 32 {
            return text.iter().position(|&b| b == byte);
        }
        let mut rest = text;
        let n = std::io::BufRead::skip_until(&mut rest, byte).unwrap();
        n.checked_sub(1).filter(|&i| text[i] == byte)
    }
}

fn find_byte_rev(text: &[u8], byte: u8) -> Option<usize> {
    #[cfg(target_arch = "aarch64")]
    {
        use std::arch::aarch64::*;
        let mut pos = text.len();
        if pos >= 16 {
            unsafe {
                let needle = vdupq_n_u8(byte);
                while pos >= 16 {
                    pos -= 16;
                    let chunk = vld1q_u8(text.as_ptr().add(pos));
                    let eq = vceqq_u8(chunk, needle);
                    if vmaxvq_u8(eq) != 0 {
                        let nibbles = vget_lane_u64(
                            vreinterpret_u64_u8(vshrn_n_u16(vreinterpretq_u16_u8(eq), 4)),
                            0,
                        );
                        let mask = nibbles & 0x1111_1111_1111_1111;
                        let lane = 15 - (mask.leading_zeros() >> 2) as usize;
                        return Some(pos + lane);
                    }
                }
            }
        }
        return text[..pos].iter().rposition(|&b| b == byte);
    }
    #[cfg(target_arch = "x86_64")]
    {
        use std::arch::x86_64::*;
        let mut pos = text.len();
        if pos >= 16 {
            unsafe {
                let needle = _mm_set1_epi8(byte as i8);
                while pos >= 16 {
                    pos -= 16;
                    let chunk = _mm_loadu_si128(text.as_ptr().add(pos).cast());
                    let mask = _mm_movemask_epi8(_mm_cmpeq_epi8(chunk, needle)) as u32;
                    if mask != 0 {
                        let lane = 31 - mask.leading_zeros() as usize;
                        return Some(pos + lane);
                    }
                }
            }
        }
        return text[..pos].iter().rposition(|&b| b == byte);
    }
    #[cfg(not(any(target_arch = "aarch64", target_arch = "x86_64")))]
    {
        text.iter().rposition(|&b| b == byte)
    }
}

fn find_subslice(text: &[u8], needle: &[u8]) -> Option<usize> {
    search_subslice(text, needle, false)
}

fn search_subslice(text: &[u8], needle: &[u8], last: bool) -> Option<usize> {
    match needle {
        [] => return Some(if last { text.len() } else { 0 }),
        [byte] if last => return find_byte_rev(text, *byte),
        [byte] => return find_byte(text, *byte),
        _ if needle.len() > text.len() => return None,
        _ => {}
    }
    if last {
        return two_way(text, needle, true);
    }
    let max_start = text.len() - needle.len();
    // Pick two anchor positions, preferring a second byte distinct from the first.
    let first = needle[0];
    let mut offset = needle.len() - 1;
    while offset > 1 && needle[offset] == first {
        offset -= 1;
    }
    let other = needle[offset];

    #[cfg(any(target_arch = "aarch64", target_arch = "x86_64"))]
    if max_start >= 15 {
        return search_packed_pair(text, needle, max_start, first, offset, other);
    }

    // Short haystacks (or non-SIMD targets): cheap bounded single-byte filter
    // before falling back to linear-time Two-Way.
    if text[0] == first && text[1] == first {
        return two_way(text, needle, false);
    }
    let starts = &text[..=max_start];
    let mut from = 0;
    for _ in 0..2 {
        let at = from + find_byte(&starts[from..], first)?;
        if text[at + offset] == other && text[at..].starts_with(needle) {
            return Some(at);
        }
        from = at + 1;
    }
    if from == starts.len() {
        return None;
    }
    two_way(&text[from..], needle, false).map(|at| from + at)
}

#[cfg(any(target_arch = "aarch64", target_arch = "x86_64"))]
fn search_packed_pair(
    text: &[u8],
    needle: &[u8],
    max_start: usize,
    first: u8,
    offset: usize,
    other: u8,
) -> Option<usize> {
    let n = needle.len();
    let ptr = text.as_ptr();
    let mut i = 0usize;
    let mut verifications = 0usize;
    let mut checked_bytes = 0usize;

    // Verify a candidate bitmask (for 16 or 32 lanes). Returns Some(result)
    // when either a match is found or the linear-time budget switches to Two-Way.
    let mut check_candidates = |base: usize, mut mask: u32| -> Option<Option<usize>> {
        while mask != 0 {
            let lane = mask.trailing_zeros() as usize;
            let at = base + lane;
            if n == 2 || text[at..].starts_with(needle) {
                return Some(Some(at));
            }
            verifications += 1;
            checked_bytes += n;
            // Keep worst-case work O(text.len() + needle.len()) on repetitive inputs.
            if verifications >= 8 && checked_bytes > (base + 32) / 2 {
                let next = at + 1;
                return Some(if next <= max_start {
                    two_way(&text[next..], needle, false).map(|p| next + p)
                } else {
                    None
                });
            }
            mask &= mask - 1;
        }
        None
    };

    #[cfg(target_arch = "aarch64")]
    unsafe {
        use std::arch::aarch64::*;
        let vfirst = vdupq_n_u8(first);
        let vother = vdupq_n_u8(other);
        let to_u16_mask = |eq: uint8x16_t| -> u32 {
            let mut nibbles = vget_lane_u64(
                vreinterpret_u64_u8(vshrn_n_u16(vreinterpretq_u16_u8(eq), 4)),
                0,
            ) & 0x1111_1111_1111_1111;
            let mut out = 0u32;
            while nibbles != 0 {
                let lane = (nibbles.trailing_zeros() >> 2) as usize;
                out |= 1u32 << lane;
                nibbles &= nibbles - 1;
            }
            out
        };
        // Every load below satisfies base + 16 + offset <= max_start + 1 + offset <= text.len().
        while i + 31 <= max_start {
            let a0 = vld1q_u8(ptr.add(i));
            let b0 = vld1q_u8(ptr.add(i + offset));
            let m0 = vandq_u8(vceqq_u8(a0, vfirst), vceqq_u8(b0, vother));
            let a1 = vld1q_u8(ptr.add(i + 16));
            let b1 = vld1q_u8(ptr.add(i + 16 + offset));
            let m1 = vandq_u8(vceqq_u8(a1, vfirst), vceqq_u8(b1, vother));
            if vmaxvq_u8(vorrq_u8(m0, m1)) != 0 {
                let bits = to_u16_mask(m0) | (to_u16_mask(m1) << 16);
                if let Some(done) = check_candidates(i, bits) {
                    return done;
                }
            }
            i += 32;
        }
        // End the final load at the last valid start. Overlapping lanes
        // have already failed verification, so cannot change the first hit.
        while i <= max_start {
            let base = i.min(max_start - 15);
            let a0 = vld1q_u8(ptr.add(base));
            let b0 = vld1q_u8(ptr.add(base + offset));
            let m0 = vandq_u8(vceqq_u8(a0, vfirst), vceqq_u8(b0, vother));
            if vmaxvq_u8(m0) != 0 {
                if let Some(done) = check_candidates(base, to_u16_mask(m0)) {
                    return done;
                }
            }
            i += 16;
        }
    }

    #[cfg(target_arch = "x86_64")]
    unsafe {
        use std::arch::x86_64::*;
        let vfirst = _mm_set1_epi8(first as i8);
        let vother = _mm_set1_epi8(other as i8);
        while i + 31 <= max_start {
            let a0 = _mm_loadu_si128(ptr.add(i).cast());
            let b0 = _mm_loadu_si128(ptr.add(i + offset).cast());
            let m0 = _mm_movemask_epi8(_mm_and_si128(
                _mm_cmpeq_epi8(a0, vfirst),
                _mm_cmpeq_epi8(b0, vother),
            )) as u32;
            let a1 = _mm_loadu_si128(ptr.add(i + 16).cast());
            let b1 = _mm_loadu_si128(ptr.add(i + 16 + offset).cast());
            let m1 = _mm_movemask_epi8(_mm_and_si128(
                _mm_cmpeq_epi8(a1, vfirst),
                _mm_cmpeq_epi8(b1, vother),
            )) as u32;
            let bits = m0 | (m1 << 16);
            if bits != 0 {
                if let Some(done) = check_candidates(i, bits) {
                    return done;
                }
            }
            i += 32;
        }
        // End the final load at the last valid start. Overlapping lanes
        // have already failed verification, so cannot change the first hit.
        while i <= max_start {
            let base = i.min(max_start - 15);
            let a0 = _mm_loadu_si128(ptr.add(base).cast());
            let b0 = _mm_loadu_si128(ptr.add(base + offset).cast());
            let bits = _mm_movemask_epi8(_mm_and_si128(
                _mm_cmpeq_epi8(a0, vfirst),
                _mm_cmpeq_epi8(b0, vother),
            )) as u32;
            if bits != 0 {
                if let Some(done) = check_candidates(base, bits) {
                    return done;
                }
            }
            i += 16;
        }
    }

    None
}

// Crochemore–Perrin Two-Way search for needles of at least two bytes.
fn two_way<T: Ord + Copy>(text: &[T], needle: &[T], last: bool) -> Option<usize> {
    // Maximal suffix under each alphabet order; the later cut gives a
    // critical factorization. Offsets are zero-based (no -1 sentinel).
    fn suffix<T: Ord + Copy>(s: &[T], reverse: bool) -> (usize, usize) {
        let (mut best, mut candidate, mut offset, mut period) = (0, 1, 0, 1);
        while candidate + offset < s.len() {
            let a = s[best + offset];
            let b = s[candidate + offset];
            if a == b {
                offset += 1;
                if offset == period {
                    candidate += period;
                    offset = 0;
                }
            } else if (a < b) != reverse {
                best = candidate;
                candidate += 1;
                period = 1;
                offset = 0;
            } else {
                candidate += offset + 1;
                period = candidate - best;
                offset = 0;
            }
        }
        (best, period)
    }
    let (cut, period) = suffix(needle, false).max(suffix(needle, true));
    let n = needle.len();
    let (shift, overlap) = if needle[..cut] == needle[period..period + cut] {
        (period, n - period)
    } else {
        (cut.max(n - cut) + 1, 0)
    };
    let mut found = None;
    let (mut start, mut known) = (0, 0);
    while start <= text.len() - n {
        let mut i = cut.max(known);
        while i < n && needle[i] == text[start + i] {
            i += 1;
        }
        if i < n {
            start += i - cut + 1;
            known = 0;
        } else {
            // The right half matched. After a period shift the overlapping
            // prefix is already proven equal, even on a left-half mismatch.
            if (known..cut).rev().all(|i| needle[i] == text[start + i]) {
                if !last {
                    return Some(start);
                }
                // Keep the period proof even after a hit: overlapping matches
                // must not restart factorization or rescan the entire needle.
                found = Some(start);
            }
            start += shift;
            known = overlap;
        }
    }
    found
}

#[unsafe(no_mangle)]
unsafe extern "C" fn __vero_ascii_case(data: *const u8, len: usize, upper: i32) -> *mut Buffer {
    let mut out = Vec::new();
    if out.try_reserve_exact(len).is_err() {
        return ptr::null_mut();
    }
    out.extend_from_slice(unsafe { bytes(data, len) });
    if upper != 0 {
        out.make_ascii_uppercase();
    } else {
        out.make_ascii_lowercase();
    }
    new_buffer(out)
}

#[unsafe(no_mangle)]
unsafe extern "C" fn __vero_replace(
    data: *const u8, len: usize, from: *const u8, n: usize, to: *const u8, m: usize,
) -> *mut Buffer {
    // All inputs are checked Str views. str::match_indices includes exactly
    // the scalar boundaries for an empty pattern, and otherwise skips overlaps.
    let text = unsafe { std::str::from_utf8_unchecked(bytes(data, len)) };
    let pattern = unsafe { std::str::from_utf8_unchecked(bytes(from, n)) };
    let replacement = unsafe { bytes(to, m) };
    let mut out = Vec::new();
    let mut start = 0;
    for (at, _) in text.match_indices(pattern) {
        if out.try_reserve(at - start + m).is_err() {
            return ptr::null_mut();
        }
        out.extend_from_slice(&text.as_bytes()[start..at]);
        out.extend_from_slice(replacement);
        start = at + n;
    }
    if out.try_reserve(len - start).is_err() {
        return ptr::null_mut();
    }
    out.extend_from_slice(&text.as_bytes()[start..]);
    new_buffer(out)
}

#[cfg(test)]
#[test]
fn repeated_prefix_search_has_linear_comparison_cost() {
    // Count comparisons, including factorization, rather than timing the host.
    use std::cell::Cell;
    use std::cmp::Ordering;
    #[derive(Clone, Copy)]
    struct Symbol<'a>(u8, &'a Cell<usize>);
    impl Ord for Symbol<'_> {
        fn cmp(&self, other: &Self) -> Ordering {
            self.1.set(self.1.get() + 1);
            self.0.cmp(&other.0)
        }
    }
    impl PartialOrd for Symbol<'_> {
        fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
            Some(self.cmp(other))
        }
    }
    impl Eq for Symbol<'_> {}
    impl PartialEq for Symbol<'_> {
        fn eq(&self, other: &Self) -> bool {
            self.cmp(other).is_eq()
        }
    }
    for n in [1024, 8192, 65536] {
        let comparisons = Cell::new(0);
        let mut text = vec![Symbol(b'a', &comparisons); n];
        let mut needle = text[..n / 4].to_vec();
        needle.push(Symbol(b'b', &comparisons));
        assert_eq!(two_way(&text, &needle, false), None);
        assert!(comparisons.replace(0) <= 4 * (text.len() + needle.len()));
        text.push(Symbol(b'b', &comparisons));
        assert_eq!(two_way(&text, &needle, false), Some(n - n / 4));
        assert!(comparisons.replace(0) <= 4 * (text.len() + needle.len()));
        // Every position matches until the final byte. Repeatedly calling
        // find on overlapping suffixes would be quadratic here.
        needle.pop();
        assert_eq!(two_way(&text, &needle, true), Some(n - n / 4));
        assert!(comparisons.get() <= 4 * (text.len() + needle.len()));
    }
}

#[cfg(test)]
#[test]
fn delimiter_scan_distinguishes_a_final_match_from_exhaustion() {
    for len in [0, 1, 15, 16, 17, 31, 32, 33, 64, 4096] {
        let mut data = vec![0xff; len];
        assert_eq!(find_byte(&data, 0), None);
        assert_eq!(find_byte_rev(&data, 0), None);
        for i in (0..len).rev() {
            data[i] = 0;
            assert_eq!(find_byte(&data, 0), Some(i));
            assert_eq!(find_byte_rev(&data, 0), Some(len - 1));
        }
        let mut rev = vec![0xff; len];
        for i in 0..len {
            rev[i] = 0;
            assert_eq!(find_byte_rev(&rev, 0), Some(i));
        }
    }
}

#[cfg(test)]
#[test]
fn packed_pair_covers_every_lane_and_adversarial_candidates() {
    // Exercise every overlap of the final vector with the preceding 16/32-byte step.
    for needle in [b"ab".as_slice(), b"fn ".as_slice(), b"aaa".as_slice(), b"abcde".as_slice()] {
        for len in needle.len()..=96 {
            let base = vec![b'x'; len];
            assert_eq!(find_subslice(&base, needle), None);
            for at in 0..=len - needle.len() {
                let mut text = base.clone();
                // Sprinkle false first-byte and false second-byte decoys before `at`.
                if at >= 2 {
                    text[0] = needle[0];
                }
                if at >= needle.len() + 2 {
                    text[at - 1] = needle[needle.len() - 1];
                }
                text[at..at + needle.len()].copy_from_slice(needle);
                let expected = (0..=len - needle.len()).find(|&j| text[j..].starts_with(needle));
                assert_eq!(find_subslice(&text, needle), expected, "len={len} at={at}");
            }
        }
    }
    // Adversarial repetitive input matching both anchor bytes everywhere before the end:
    // triggers the linear-time Two-Way fallback and must still find the exact match.
    let mut text = vec![b'a'; 8192];
    for j in (1..text.len()).step_by(2) {
        text[j] = b'b';
    }
    let mut needle = vec![b'a'; 256];
    for j in (1..needle.len()).step_by(2) {
        needle[j] = b'b';
    }
    needle[128] = b'z';
    assert_eq!(find_subslice(&text, &needle), None);
    let pos = text.len() - needle.len();
    text[pos + 128] = b'z';
    assert_eq!(find_subslice(&text, &needle), Some(pos));
}

#[cfg(test)]
#[test]
fn two_way_matches_exhaustive_binary_search() {
    for bits in 1u32..2048 {
        let text: Vec<_> = (0..bits.ilog2()).map(|i| ((bits >> i) & 1) as u8).collect();
        for pattern in 2u32..256 {
            let needle: Vec<_> = (0..pattern.ilog2())
                .map(|i| ((pattern >> i) & 1) as u8)
                .collect();
            let expected = (0..=text.len()).find(|&i| text[i..].starts_with(&needle));
            assert_eq!(find_subslice(&text, &needle), expected, "{text:?} {needle:?}");
            let last = (0..=text.len()).rfind(|&i| text[i..].starts_with(&needle));
            assert_eq!(search_subslice(&text, &needle, true), last, "{text:?} {needle:?}");
        }
    }
}
