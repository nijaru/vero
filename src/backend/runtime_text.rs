use std::alloc::{Layout, alloc};
use std::ffi::{CStr, OsStr, c_char, c_int, c_void};
use std::fs::File;
use std::io::{self, Read, Write};
use std::mem::{ManuallyDrop, MaybeUninit};
use std::os::unix::ffi::OsStrExt;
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
unsafe extern "C" fn __vero_print_bytes(data: *const u8, len: usize) -> i32 {
    unsafe { __vero_standard_write(1, data, len) }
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
unsafe extern "C" fn __vero_read_file(
    path: *const u8,
    len: usize,
    max: i64,
    out: *mut ByteList,
) -> i32 {
    match read_bounded(unsafe { bytes(path, len) }, max) {
        Ok(output) => {
            unsafe { out.write(output.into()) };
            0
        }
        Err(status) => status,
    }
}

fn read_bounded(path: &[u8], max: i64) -> Result<Vec<u8>, i32> {
    if path.is_empty() || path.contains(&0) {
        return Err(7); // InvalidPath + 1
    }
    let max = usize::try_from(max).map_err(|_| 1)?; // Argument + 1
    let mut file = loop {
        match File::open(OsStr::from_bytes(path)) {
            Ok(file) => break file,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => return Err(2),
        }
    };
    let mut output = Vec::new();
    let mut chunk = [0; 8192];
    loop {
        let remaining = max - output.len();
        let offered = chunk.len().min(remaining.saturating_add(1));
        match file.read(&mut chunk[..offered]) {
            Ok(0) => return Ok(output),
            Ok(n) if n > remaining => return Err(4),
            Ok(n) => {
                output.try_reserve(n).map_err(|_| 3)?;
                output.extend_from_slice(&chunk[..n]);
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => return Err(3),
        }
    }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn __vero_read_text(
    path: *const u8, len: usize, max: i64, out: *mut *mut Buffer,
) -> i32 {
    let output = match read_bounded(unsafe { bytes(path, len) }, max) {
        Ok(output) => output,
        Err(status) => return status,
    };
    if std::str::from_utf8(&output).is_err() {
        return 9; // InvalidUtf8 + 1
    }
    let buffer = new_buffer(output);
    if buffer.is_null() {
        return 3;
    }
    unsafe { out.write(buffer) };
    0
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
    if let Some(b) = unsafe { slot.as_mut() } {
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
    let text = unsafe { std::str::from_utf8_unchecked(bytes(ptr, len)) };
    let result = match mode {
        1 => text.trim_matches([' ', '\t', '\n', '\r', '\x0c']),
        2 => text.trim_start(),
        3 => text.trim_end(),
        _ => text.trim(),
    };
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
    let delimiter = if mode == 1 {
        &b"\n"[..]
    } else {
        unsafe { bytes(sep, n) }
    };
    let (part, next) = match find_subslice(rest, delimiter) {
        Some(end) => {
            let mut part = &rest[..end];
            if mode == 1 {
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

// Crochemore–Perrin Two-Way search. Both Str and arbitrary byte views use
// the same byte offsets, with linear worst-case work and no scratch allocation.
fn find_subslice<T: Ord + Copy>(text: &[T], needle: &[T]) -> Option<usize> {
    search_subslice(text, needle, false)
}

fn search_subslice<T: Ord + Copy>(text: &[T], needle: &[T], last: bool) -> Option<usize> {
    match needle {
        [] => return Some(if last { text.len() } else { 0 }),
        [byte] if last => return text.iter().rposition(|b| b == byte),
        [byte] => return text.iter().position(|b| b == byte),
        _ if needle.len() > text.len() => return None,
        _ => {}
    }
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
        assert_eq!(find_subslice(&text, &needle), None);
        assert!(comparisons.replace(0) <= 4 * (text.len() + needle.len()));
        text.push(Symbol(b'b', &comparisons));
        assert_eq!(find_subslice(&text, &needle), Some(n - n / 4));
        assert!(comparisons.replace(0) <= 4 * (text.len() + needle.len()));
        // Every position matches until the final byte. Repeatedly calling
        // find on overlapping suffixes would be quadratic here.
        needle.pop();
        assert_eq!(search_subslice(&text, &needle, true), Some(n - n / 4));
        assert!(comparisons.get() <= 4 * (text.len() + needle.len()));
    }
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
