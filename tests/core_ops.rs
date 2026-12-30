use std::fmt::Write;
use std::process::{Command, Output};
use vero::util::TempDir;

fn vero(action: &str, source: &str) -> Output {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    std::fs::write(dir.path().join("main.vro"), source).unwrap();
    Command::new(env!("CARGO_BIN_EXE_vero"))
        .current_dir(dir.path())
        .args([action, "main.vro"])
        .output()
        .unwrap()
}

fn run(source: &str) {
    let out = vero("run", source);
    assert!(
        out.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&out.stderr),
        String::from_utf8_lossy(&out.stdout)
    );
}

#[test]
fn recoverable_and_saturating_integer_endpoints() {
    let mut program = String::from("fn main() {\n");
    for ty in [
        "int", "uint", "i8", "i16", "i32", "i64", "u8", "u16", "u32", "u64",
    ] {
        writeln!(
            program,
            r#"
    {{
    let x: {ty} = 7
    let total: Result[{ty}, NumericError] = x.try_add(5)
    let Ok(12) = total else {{ assert(false); return }}
    let Ok(2) = x.try_sub(5) else {{ assert(false); return }}
    let Ok(35) = x.try_mul(5) else {{ assert(false); return }}
    assert({ty}.max.try_add(1).is_err())
    assert({ty}.min.try_sub(1).is_err())
    assert({ty}.max.try_mul(2).is_err())
    assert({ty}.max.saturating_add(1) == {ty}.max)
    assert({ty}.min.saturating_sub(1) == {ty}.min)
    assert({ty}.max.saturating_mul(2) == {ty}.max)
    assert(x.saturating_add(5) == 12 and x.saturating_sub(5) == 2)
    assert(x.saturating_mul(5) == 35 and {ty}.max.saturating_mul(0) == 0)
    }}"#
        )
        .unwrap();
        if ty.starts_with('i') {
            writeln!(
                program,
                r#"
    assert({ty}.min.try_mul(-1).is_err())
    assert({ty}.min.try_add(-1).is_err())
    assert({ty}.max.try_sub(-1).is_err())
    assert({ty}.min.saturating_mul(-1) == {ty}.max)
    assert({ty}.max.saturating_mul(-2) == {ty}.min)
    assert({ty}.min.saturating_mul(2) == {ty}.min)
    assert({ty}.min.saturating_add(-1) == {ty}.min)
    assert({ty}.max.saturating_sub(-1) == {ty}.max)"#
            )
            .unwrap();
        }
    }
    program.push_str("}\n");
    run(&program);
}

#[test]
fn search_views_boundaries_and_owned_transforms() {
    run(r#"
fn last_pair(input: Str, sep: Str) -> (Str, Str)? from input { return input.split_once(sep, reverse: true) }
fn main() {
    let s = text("é🙂é")?
    assert(s.find("é") == Some(0) and s.find("é", reverse: true) == Some(6))
    assert(s.find("🙂") == Some(2) and s.find("🙂", reverse: true) == Some(2))
    assert(s.find("") == Some(0) and s.find("", reverse: true) == Some(8))
    assert("".find("", reverse: true) == Some(0) and "".find("x").is_none())
    assert(s.find("éé", reverse: true).is_none() and s.split_once("éé", reverse: true).is_none())
    assert("aaaaa".find("aaa", reverse: true) == Some(2))
    let Some((a,b)) = last_pair(s, "é") else { assert(false); return }
    assert(a == "é🙂" and b == "")
    let Some((head,tail)) = s.split_once("", reverse: true) else { assert(false); return }
    assert(head == s.str() and tail == "")
    for i in -1..10 { assert(s.is_char_boundary(i) == (i == 0 or i == 2 or i == 6 or i == 8)) }
    assert("".is_char_boundary(0) and not "".is_char_boundary(int.max))
    let padded = "\u{2003}\tHi \u{00a0}"
    assert(padded.trim(end: false) == "Hi \u{00a0}")
    assert(padded.trim(start: false) == "\u{2003}\tHi")
    assert(padded.trim(end: false).trim(start: false) == padded.trim())
    assert(padded.trim(start: false, end: false) == padded)
    assert(" \u{2003}Hi \t".trim(end: false, ascii: true) == "\u{2003}Hi \t")
    let lower = "ÄBz!".to_ascii_lowercase()?
    let upper = lower.to_ascii_uppercase()?
    assert(lower.str() == "Äbz!" and upper.str() == "ÄBZ!")
    let replaced = s.replace("é", "hi")?
    let gaps = "é🙂".replace("", "-")?
    let overlap = "aaaaa".replace("aa", "x")?
    assert(replaced.str() == "hi🙂hi" and gaps.str() == "-é-🙂-" and overlap.str() == "xxa")
    assert("a".replace("a", "")?.is_empty())
}
"#);
}

#[test]
fn builder_growth_refusal_and_reuse() {
    run(r#"
fn main() -> ! AllocationError {
    let Err(.Refused) = TextBuilder.with_capacity(int.max) else { assert(false); return }
    var empty = TextBuilder.new()
    assert(empty.capacity() == 0 and empty.is_empty())
    empty.clear()
    assert(empty.reserve(0).is_ok())
    let zero = TextBuilder.with_capacity(0)?
    assert(zero.is_empty() and zero.capacity() == 0)
    empty.reserve(3)?
    assert(empty.capacity() >= 3 and empty.len() == 0)
    var b = TextBuilder.with_capacity(5)?
    assert(b.capacity() >= 5 and b.is_empty())
    b.append("café")?
    assert(b.len() == 5 and not b.is_empty())
    b.reserve(100)?
    let cap = b.capacity()
    assert(cap >= 105)
    let Err(.Refused) = b.reserve(int.max) else { assert(false); return }
    let remaining = int.max - b.len()
    let Err(.Refused) = b.reserve(remaining) else { assert(false); return }
    assert(b.str() == "café" and b.capacity() == cap)
    b.clear()
    assert(b.is_empty() and b.capacity() == cap)
    b.append("again")?
    let text = (take b).finish()
    assert(text.str() == "again")
}
"#);
}

#[test]
fn negative_builder_capacity_is_not_allocation_refusal() {
    for operation in [
        "let _ = TextBuilder.with_capacity(-1)",
        "let _ = b.reserve(-1)",
    ] {
        let source = format!("fn main() {{ var b = TextBuilder.new(); {operation} }}");
        let out = vero("run", &source);
        let reason = String::from_utf8_lossy(&out.stderr);
        assert!(
            !out.status.success() && reason.contains("negative text capacity"),
            "{reason}"
        );
    }
}

#[test]
fn portable_value_operations() {
    run(r#"
import std.simd.Mask
portable fn bits(a: Mask[4], b: Mask[4]) -> u64 {
    let flags = (~a & b) | (a ^ b)
    return if flags.any() and not flags.all() { flags.to_bits() } else { 0 }
}
portable fn times(x: i64, y: i64) -> i64 { return x.saturating_mul(y) }
fn main() {
    assert(bits(Mask.from([true, false, false, false]), Mask.from([true, false, true, false])) == 4)
    assert(times(i64.min, -1) == i64.max)
    let squared = 2.try_add(3).and_then(|x| x.try_mul(x))
    let Ok(25) = squared else { assert(false); return }
}
"#);
}

#[test]
fn mask_algebra_and_lane_order() {
    let mut source = String::from(
        "import std.simd.Mask\nfn flip[const N: int](a: Mask[N]) -> Mask[N] { return ~a }\nfn main() {\n",
    );
    for n in [1, 2, 3, 4, 8, 16, 64] {
        let lanes = (0..n)
            .map(|i| (i % 2 == 0).to_string())
            .collect::<Vec<_>>()
            .join(", ");
        let bits = (1u128 << n) - 1;
        let even = bits & 0x5555_5555_5555_5555;
        writeln!(
            source,
            r#"
    {{
    let a = Mask.from([{lanes}])
    let b = flip(a)
    assert(a.any() and (a | b).all())
    assert(not (a & b).any() and not b.all())
    assert(a.to_bits() == {even} and (a ^ b).to_bits() == {bits})
    assert(a.extract(Index.new(0).or_trap()) and not b.extract(Index.new(0).or_trap()))
    for i in 0..{n} {{ assert(a.extract(Index.new(i).or_trap()) == (i % 2 == 0)) }}
    }}"#
        )
        .unwrap();
    }
    source.push_str("}\n");
    run(&source);
}

#[test]
fn copy_combinators_infer_capturing_callbacks_and_skip_inactive_arms() {
    run(r#"
fn increment(take n: int) -> int { return n + 1 }
fn main() {
    var calls = 0
    let shift = 3
    let present: int? = Some(4)
    let none: int? = None
    assert(present.is_some() and not present.is_none() and none.is_none())
    assert(present.map(increment) == Some(5))
    let hit = present.map(|x| { calls += 1; return x + shift })
    let miss = none.map(|x| { calls += 1; return x + shift })
    assert(hit == Some(7) and miss.is_none() and calls == 1)
    let next = hit.and_then(|x| Some(x * 2))
    assert(next == Some(14) and present.is_some())
    let ok = next.ok_or(9)
    let err = none.ok_or(9)
    assert(ok.is_ok() and not ok.is_err() and err.is_err() and not err.is_ok())
    let doubled: Result[int, int] = ok.and_then(|x| Ok(x * 2))
    let Ok(28) = doubled else { assert(false); return }
    let mapped = ok.map(|x| x > shift)
    let Ok(true) = mapped else { assert(false); return }
    let failed = err.map_err(|x| { calls += 1; return x + shift })
    let Err(12) = failed else { assert(false); return }
    let skipped: Result[int, int] = err.and_then(|x| { calls += 1; return Ok(x) })
    let Err(9) = skipped else { assert(false); return }
    assert(calls == 2)
}
"#);
}

#[test]
fn invalidated_owners_and_mask_coordinates_are_rejected() {
    for (source, cause) in [
        (
            r#"fn bad() { let x = Some(text("hi") catch _ => trap()); let y = (take x).map(|s| s.len()); assert(x.is_some()) }"#,
            "moved",
        ),
        (
            r#"fn bad() { var b = TextBuilder.new(); let s = b.str(); b.clear(); print(s) catch _ => assert(false) }"#,
            "live loan",
        ),
        (
            r#"fn bad() { var b = TextBuilder.new(); let s = b.str(); b.reserve(1) catch _ => assert(false); print(s) catch _ => assert(false) }"#,
            "live loan",
        ),
        (
            "import std.simd.Mask\nfn bad(x: Mask[2]) { let _ = x.extract(Index.[3].new(1).or_trap()) }",
            "Index[2]",
        ),
        (
            "import std.simd.Mask\nfn bad(x: Mask[2], y: Mask[3]) { let _ = x & y }",
            "Mask[2]",
        ),
    ] {
        let out = vero("check", source);
        let reason = String::from_utf8_lossy(&out.stderr);
        assert!(!out.status.success() && reason.contains(cause), "{reason}");
    }
}

#[test]
fn constructor_values_preserve_payload_intent_and_result_context() {
    run(r#"
enum Failure { Input(Text), Output(Text) }
enum Row[T] { Pair(T, int) }
fn stage[T](wrap: (take T) -> Failure, take value: T) -> Failure { return wrap(take value) }
fn denied() -> int ! Text { fail text("closed") catch _ => trap() }
fn read() -> int ! Failure { return denied().map_err(Failure.Input)? }
fn main() {
    let .Input(note) = stage(.Input, text("early")?) else { trap() }
    assert(note.str() == "early")
    let Err(.Input(reason)) = read() else { trap() }
    assert(reason.str() == "closed")
    let saved: Result[int, Failure] = denied().map_err(.Output)
    let Err(.Output(message)) = take saved else { trap() }
    let pack = Row.[Text].Pair
    let .Pair(label, 3) = pack(take message, 3) else { trap() }
    assert(label.str() == "closed")
    let wrap: fn(take Text) -> Failure = .Input
    let .Input(s) = wrap(take label) else { trap() }
    assert(s.str() == "closed")
}
"#);
    for (body, message) in [
        ("let f: fn(Text) -> Failure = .Input", "found fn(take Text)"),
        (
            "let f = Failure.Input; let s = text(\"x\")?; let _ = f(s)",
            "requires take",
        ),
        ("let _ = Failure.Input()", "incorrect variant arity"),
        ("let _ = .Input", "contextual enum"),
        (
            "let r: Result[int, Text] = Ok(1); let _ = (take r).map_err(.Input)?",
            "Qualify the constructor",
        ),
    ] {
        let source = format!("enum Failure {{ Input(Text) }}\nfn main() {{ {body} }}");
        let out = vero("check", &source);
        let error = String::from_utf8_lossy(&out.stderr);
        assert!(!out.status.success() && error.contains(message), "{error}");
    }
}

#[test]
fn unit_values_and_zero_argument_constructors_have_distinct_shapes() {
    run(r#"
enum Stage { End, Ready() }
fn main() {
    let make = Stage.Ready
    let .Ready() = make() else { trap() }
    let .End = Stage.End else { trap() }
    let value: int? = None
    let None = value else { trap() }
}
"#);
    for body in [
        "let _ = Stage.End()",
        "let v: Stage = .End()",
        "let v: int? = None()",
        "let _ = Item.Empty()",
        "let .End() = Stage.End else { trap() }",
        "let .Ready = Stage.Ready() else { trap() }",
    ] {
        let source = format!(
            "enum Stage {{ End, Ready() }}\nenum Item[T] {{ Empty, Full(T) }}\nfn main() {{ {body} }}"
        );
        let out = vero("check", &source);
        let err = String::from_utf8_lossy(&out.stderr);
        let message = if body.contains("Ready") {
            "positional variant pattern requires parentheses"
        } else {
            "unit variant is a value"
        };
        assert!(
            !out.status.success() && err.contains(message),
            "{body}: {err}"
        );
    }
}

#[test]
fn inherited_view_dependencies_survive_consuming_methods() {
    run(r#"
fn trim(input: Str?) -> Str? from value input { return input.map(|s| s.trim()) }
fn main() {
    let owner = text(" café ")?
    let word = trim(Some(owner.str()))
    let result = word.ok_or("empty")
    let Ok(s) = result.map(|s| s.trim(start: false)) else { assert(false); return }
    assert(s == "café")
}
"#);
    for source in [
        r#"view enum Label { Name(Str) }
fn escape() -> Label? { let t = text("local") catch _ => trap(); return Some(t.str()).map(Label.Name) }"#,
        r#"fn escape() -> Str? { let t = text("local") catch _ => trap(); return Some(t.str()).map(|s| s.trim()) }"#,
        r#"fn escape() -> Result[int, Str] { let t = text("local") catch _ => trap(); let x: int? = None; return x.ok_or(t.str()) }"#,
        r#"fn escape() -> Result[Str, int] { let t = text("local") catch _ => trap(); let r: Result[Str, int] = Ok(t.str()); return r.map_err(|e| e + 1) }"#,
        r#"fn escape() -> (Str, Str)? { let t = text("a:b") catch _ => trap(); return t.split_once(":", reverse: true) }"#,
    ] {
        let out = vero("check", source);
        let reason = String::from_utf8_lossy(&out.stderr);
        assert!(
            !out.status.success() && (reason.contains("backing") || reason.contains("outlive")),
            "{reason}"
        );
    }
}

#[test]
fn affine_combinators_drop_each_owner_once() {
    run(r#"
struct Token { id: int, drops: Arc[Atomic[int]] }
impl Drop for Token {
    fn drop(mut self) { with count = self.drops.inspect() { count.fetch_add(1); } }
}
fn token(id: int, drops: Arc[Atomic[int]]) -> Token { return Token { id: id, drops: drops.share() } }
fn main() {
    let drops = Arc.new(Atomic.new(0))?
    var calls = 0
    let item = Some(token(1, drops))
    assert(item.is_some())
    let mapped = (take item).map(|take x| { calls += 1; return take x })
    let result = (take mapped).ok_or(token(2, drops))
    assert(result.is_ok())
    with count = drops.inspect() { assert(count.load() == 1) }
    let next: Result[Token, Token] = (take result).and_then(|take x| { calls += x.id; return Err(take x) })
    let error = (take next).map(|take x| { calls += 100; return take x })
    let converted = (take error).map_err(|take x| { calls += 1; return x.id })
    let Err(1) = converted else { assert(false); return }
    let empty: Token? = None
    let failure = (take empty).ok_or(token(3, drops))
    assert(failure.is_err())
    drop(take failure)
    let another: Token? = Some(token(4, drops))
    let done: Token? = (take another).and_then(|take x| { calls += x.id; return None })
    assert(done.is_none() and calls == 7)
    let source: Result[Token, Token] = Ok(token(5, drops))
    let kept = (take source).map_err(|take e| { calls += 100; return take e })
    let count = (take kept).map(|take x| x.id)
    let Ok(5) = count else { assert(false); return }
    let absent: Token? = None
    let missed = (take absent).map(|take x| { calls += 100; return take x })
    assert(missed.is_none() and calls == 7)
    with n = drops.inspect() { assert(n.load() == 5) }
}
"#);
}
