// Standalone runtime embedded by the native backend, not linked into the compiler.
use std::ffi::OsStr;
use std::io::{Read, Write};
use std::os::fd::AsFd;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::process::ExitCode;

#[derive(Debug, PartialEq, Eq)]
struct KrBytes(Vec<u8>);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum KrIoError {
    Argument,
    Open,
    Read,
    TooLarge,
    Write,
}

fn kr_trap(message: &str) -> ! {
    // Traps terminate without a cleanup guarantee. Reporting must not panic if
    // stderr itself is broken.
    let _ = writeln!(std::io::stderr().lock(), "kero trap: {message}");
    std::process::exit(70)
}

fn kr_add(a: i64, b: i64) -> i64 {
    a.checked_add(b)
        .unwrap_or_else(|| kr_trap("I64 addition overflow"))
}
fn kr_sub(a: i64, b: i64) -> i64 {
    a.checked_sub(b)
        .unwrap_or_else(|| kr_trap("I64 subtraction overflow"))
}
fn kr_mul(a: i64, b: i64) -> i64 {
    a.checked_mul(b)
        .unwrap_or_else(|| kr_trap("I64 multiplication overflow"))
}
fn kr_div(a: i64, b: i64) -> i64 {
    a.checked_div(b)
        .unwrap_or_else(|| kr_trap("I64 division overflow or zero divisor"))
}
fn kr_rem(a: i64, b: i64) -> i64 {
    a.checked_rem(b)
        .unwrap_or_else(|| kr_trap("I64 remainder overflow or zero divisor"))
}
fn kr_neg(a: i64) -> i64 {
    a.checked_neg()
        .unwrap_or_else(|| kr_trap("I64 negation overflow"))
}

fn kr_argument(index: i64) -> Result<KrBytes, KrIoError> {
    let index = usize::try_from(index).map_err(|_| KrIoError::Argument)?;
    let arg = std::env::args_os().nth(index).ok_or(KrIoError::Argument)?;
    Ok(KrBytes(arg.into_vec()))
}

fn kr_read_file(path: &[u8], limit: i64) -> Result<KrBytes, KrIoError> {
    // Validate both the detection byte and addressable buffer size before I/O.
    let detection_limit = limit.checked_add(1).ok_or(KrIoError::TooLarge)?;
    let limit = usize::try_from(limit).map_err(|_| KrIoError::TooLarge)?;
    let detection_limit = u64::try_from(detection_limit).map_err(|_| KrIoError::TooLarge)?;
    usize::try_from(detection_limit).map_err(|_| KrIoError::TooLarge)?;
    let file = std::fs::File::open(std::path::Path::new(OsStr::from_bytes(path)))
        .map_err(|_| KrIoError::Open)?;
    let mut bytes = Vec::new();
    file.take(detection_limit)
        .read_to_end(&mut bytes)
        .map_err(|_| KrIoError::Read)?;
    if bytes.len() > limit {
        return Err(KrIoError::TooLarge);
    }
    Ok(KrBytes(bytes))
}

fn kr_stdout() -> Result<std::fs::File, KrIoError> {
    // Rust's global Stdout treats EBADF as a successful sink. A direct File
    // preserves write failures; the duplicated descriptor closes on return.
    std::io::stdout()
        .as_fd()
        .try_clone_to_owned()
        .map(std::fs::File::from)
        .map_err(|_| KrIoError::Write)
}

fn kr_print_view(view: &[u8]) -> Result<(), KrIoError> {
    let mut stdout = kr_stdout()?;
    stdout.write_all(view).map_err(|_| KrIoError::Write)?;
    stdout.flush().map_err(|_| KrIoError::Write)
}

fn kr_print_i64(value: i64) -> Result<(), KrIoError> {
    let mut stdout = kr_stdout()?;
    writeln!(stdout, "{value}").map_err(|_| KrIoError::Write)?;
    stdout.flush().map_err(|_| KrIoError::Write)
}

fn kr_bytes() -> KrBytes {
    KrBytes(Vec::new())
}
fn kr_view(bytes: &KrBytes) -> &[u8] {
    &bytes.0
}
fn kr_len<T>(items: &[T]) -> i64 {
    i64::try_from(items.len()).unwrap_or_else(|_| kr_trap("length exceeds I64"))
}
fn kr_bytes_len(bytes: &KrBytes) -> i64 {
    kr_len(&bytes.0)
}
fn kr_index(index: i64) -> usize {
    usize::try_from(index).unwrap_or_else(|_| kr_trap("invalid index"))
}
fn kr_at<T>(items: &[T], index: i64) -> &T {
    items
        .get(kr_index(index))
        .unwrap_or_else(|| kr_trap("index out of bounds"))
}
fn kr_view_at(view: &[u8], index: i64) -> i64 {
    i64::from(*kr_at(view, index))
}
fn kr_bytes_at(bytes: &KrBytes, index: i64) -> i64 {
    kr_view_at(&bytes.0, index)
}
fn kr_slice(view: &[u8], start: i64, end: i64) -> &[u8] {
    view.get(kr_index(start)..kr_index(end))
        .unwrap_or_else(|| kr_trap("slice bounds invalid"))
}
fn kr_bytes_slice(bytes: &KrBytes, start: i64, end: i64) -> &[u8] {
    kr_slice(&bytes.0, start, end)
}
fn kr_byte(value: i64) -> u8 {
    u8::try_from(value).unwrap_or_else(|_| kr_trap("byte value outside 0..255"))
}
fn kr_push<T>(items: &mut Vec<T>, item: T) {
    items.push(item);
}
fn kr_bytes_push(bytes: &mut KrBytes, value: i64) {
    bytes.0.push(kr_byte(value));
}
fn kr_bytes_set(bytes: &mut KrBytes, index: i64, value: i64) {
    let value = kr_byte(value);
    let slot = bytes
        .0
        .get_mut(kr_index(index))
        .unwrap_or_else(|| kr_trap("index out of bounds"));
    *slot = value;
}

fn kr_exit(value: i64) -> ExitCode {
    ExitCode::from(u8::try_from(value).unwrap_or_else(|_| kr_trap("exit status outside 0..255")))
}
fn kr_error_exit(error: KrIoError) -> ExitCode {
    let _ = writeln!(std::io::stderr().lock(), "{error:?}");
    ExitCode::FAILURE
}
