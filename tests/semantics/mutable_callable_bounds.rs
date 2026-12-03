use crate::support::{Directory, expect};
use std::process::Command;
use vero::check_source;

fn run(source: &str, stdout: &[u8]) {
    let directory = Directory::new();
    let binary = directory.build(source, "mutable-callable");
    expect(&Command::new(binary).output().unwrap(), 0, stdout, b"");
}

fn reject(source: &str, code: &str, message: &str) {
    let error = check_source(source).err().expect("intended rejection");
    assert_eq!(error.code, code, "{error:?}\n{source}");
    assert!(error.message.contains(message), "{error:?}");
}

#[test]
fn one_mutable_contract_supports_local_state_nominal_targets_and_pointers() {
    let source = r#"
fn next[
    F: mut
        fn(i64) -> i64,
](callback: mut F, delta: i64) -> i64 {
    callback(delta)
}
fn twice[F](callback: mut F, delta: i64) -> i64 where F: mut fn(i64) -> i64 {
    next(callback, delta) + next(callback, delta)
}
pub struct Counter { total: i64 }
impl Counter {
    pub fn call(self: mut Self, delta: i64) -> i64 {
        self.total += delta
        self.total
    }
}
pub struct Scale { factor: i64 }
impl Scale {
    pub fn call(self: ref Self, value: i64) -> i64 { self.factor * value }
}
fn scaled(value: i64) -> i64 { value * 10 }
fn main() -> Result[void, IoError] {
    var count = fn[var state = 1i64](delta: i64) -> i64 { state += delta; state }
    var counter = Counter { total: 0 }
    var scaler = Scale { factor: 10 }
    var pointer: fnptr(i64) -> i64 = scaled
    print_i64(twice(mut count, 2))?
    print_i64(twice(mut counter, 2))?
    print_i64(counter.total)?
    print_i64(twice(mut scaler, 3))?
    print_i64(next(mut pointer, 3))
}
"#;
    let formatted = vero::format_source(source).unwrap();
    assert!(formatted.contains("F: mut fn(i64) -> i64"), "{formatted}");
    assert_eq!(vero::format_source(&formatted).unwrap(), formatted);
    run(&formatted, b"8\n6\n4\n60\n30\n");
    reject(
        &source.replace("pub fn call(self: mut", "fn call(self: mut"),
        "T001",
        "mutable callable requirement",
    );
    reject(
        &source.replace("callback: mut F", "callback: ref F"),
        "T010",
        "requires a mut F receiver",
    );
    let mut shared = source.replace(
        "    print_i64(twice(mut counter, 2))?",
        "    print_i64(read(ref counter))?",
    );
    shared.push_str("\nfn read[F: fn(i64) -> i64](callback: ref F) -> i64 { callback(2) }\n");
    reject(&shared, "T001", "shared callable requirement");
}

#[test]
fn cancellation_does_not_invoke_or_consume_the_prepared_receiver() {
    let source = r#"
fn mark(value: i64) -> i64 { print_i64(value).unwrap(); value }
fn cancel[F: mut fn(i64) -> i64](callback: mut F) -> i64 {
    callback({ let _ = mark(7); return 9 })
}
fn apply[F: mut fn(i64) -> i64](callback: mut F, delta: i64) -> i64 {
    callback(delta)
}
fn scale(value: i64) -> i64 { mark(value * 10) }
fn main() -> Result[void, IoError] {
    var counter = fn[var value = 1i64](delta: i64) -> i64 {
        let _ = mark(99)
        value += delta
        value
    }
    var pointer: fnptr(i64) -> i64 = scale
    print_i64(cancel(mut counter))?
    print_i64(cancel(mut pointer))?
    print_i64(apply(mut counter, 3))?
    print_i64(apply(mut pointer, 3))
}
"#;
    run(source, b"7\n9\n7\n9\n99\n4\n30\n30\n");
}

#[test]
fn a_callable_relay_with_closed_context_preserves_the_actual_receiver_backings() {
    let source = r#"
pub struct Pair[origin source] { first: ByteView[origin source], other: ByteView[origin source] }
impl[origin source] Pair[origin source] {
    pub fn call(self: mut Self, value: u64) -> bool {
        swap(mut self.first, mut self.other)
        value == u64.from(self.first.at(0))
    }
}
struct Counter { accepted: int }
fn step[F: mut fn(u64) -> bool](state: mut Counter, input: ByteView, keep: mut F)
    -> Result[void, IoError] {
    if keep(u64.from(input.at(0))) { state.accepted += 1 }
    Ok(())
}
fn relay[F: mut fn(u64) -> bool](input: ByteView, keep: mut F, state: mut Counter)
    -> Result[void, IoError] {
    step(state, input, keep)
}
fn main() -> Result[void, IoError] {
    var a = Bytes.new()
    a.push(b'A').unwrap()
    var b = Bytes.new()
    b.push(b'B').unwrap()
    var pair = Pair { first: a.view(), other: b.view() }
    var state = Counter { accepted: 0 }
    var request = Bytes.new()
    request.push(b'B').unwrap()
    relay(request.view(), mut pair, mut state)?
    assert(state.accepted == 1)
    request.push(b'!').unwrap()
    let Pair {first, other} = pair
    print_view(first)?
    print_view(other)?
    b.push(b'b').unwrap()
    print_view(b.view())
}
"#;
    run(source, b"BABb");
    for grow in ["a.push(b'a')", "b.push(b'b')"] {
        let early = source.replace("    b.push(b'b').unwrap()\n", "").replace(
            "    print_view(first)?",
            &format!("    {grow}.unwrap()\n    print_view(first)?"),
        );
        let error = check_source(&early).err().expect("intended rejection");
        assert_eq!(error.code, "B002", "{error:?}");
        assert!(grow.starts_with(&early[error.span.start..error.span.end]));
    }
}

#[test]
fn closed_context_does_not_enable_a_second_opaque_slot_or_a_borrowing_result() {
    for source in [
        r#"
fn relay[F: mut fn(u64) -> bool](value: u64, other: mut F, keep: mut F) -> bool {
    keep(value)
}
"#,
        r#"
fn relay[origin data, F: mut fn(u64) -> bool](input: ByteView[origin data], keep: mut F)
    -> ByteView[origin data] {
    let _ = keep(1)
    input
}
"#,
        r#"
struct Slot[origin data] { value: ByteView[origin data] }
fn relay[origin data, F: mut fn(u64) -> bool](slot: mut Slot[origin data], keep: mut F) -> bool {
    keep(1)
}
"#,
        r#"
fn relay[F: mut fn(u64) -> bool](input: ByteView, keep: mut F) -> bool where F: Copy {
    var local = deref keep
    let different = mut local
    different(u64.from(input.at(0)))
}
"#,
        r#"
fn relay[F: mut fn(u64) -> bool](peer: fnptr(ref F) -> bool, keep: mut F) -> bool {
    keep(1)
}
"#,
    ] {
        reject(source, "T010", "original opaque receiver slot");
    }
}

#[test]
fn a_mutable_bound_preserves_actual_reordered_backings() {
    let source = r#"
pub struct Pair[origin source] { first: ByteView[origin source], other: ByteView[origin source] }
impl[origin source] Pair[origin source] {
    pub fn call(self: mut Self) -> i64 {
        swap(mut self.first, mut self.other)
        i64.from(self.first.at(0))
    }
}
fn tick[F: mut fn() -> i64](callback: mut F) -> i64 { callback() }
fn main() -> Result[void, IoError] {
    var a = Bytes.new()
    a.push(b'A').unwrap()
    var b = Bytes.new()
    b.push(b'B').unwrap()
    var pair = Pair { first: a.view(), other: b.view() }
    print_i64(tick(mut pair))?
    let first = pair.first
    print_view(first)?
    print_view(pair.other)?
    a.push(b'a').unwrap()
    b.push(b'b').unwrap()
    print_view(a.view())?
    print_view(b.view())
}
"#;
    run(source, b"66\nBAAaBb");
    for grow in ["    a.push(b'a').unwrap()\n", "    b.push(b'b').unwrap()\n"] {
        let early = source.replace(grow, "").replace(
            "    print_view(first)?",
            &format!("{grow}    print_view(first)?"),
        );
        assert_ne!(early, source);
        reject(&early, "B002", "conflicting storage access");
    }
    reject(
        r#"
fn tick[F: mut fn() -> i64](callback: mut F) -> i64 { callback() }
fn probe() -> i64 {
    var n = 0i64
    var callback = fn[mut n]() -> i64 { n += 1; n }
    tick(mut callback)
}
"#,
        "T010",
        "finite shared-descriptor receiver layout",
    );
}
