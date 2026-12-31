use std::fs;
use std::process::{Command, Output};
use vero::util::TempDir;

fn vero(action: &str, source: &str) -> Output {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    fs::write(dir.path().join("main.vro"), source).unwrap();
    Command::new(env!("CARGO_BIN_EXE_vero"))
        .current_dir(dir.path())
        .args([action, "main.vro"])
        .output()
        .unwrap()
}

fn run(source: &str) -> String {
    let out = vero("run", source);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap()
}

#[test]
fn pure_numeric_parsers_can_recover_or_propagate() {
    let source = r#"
pure fn page_size(s: Str) -> int { return int.parse(s) catch _ => 25 }
pure fn scale(s: Str) -> f64 ! ParseFloatError { return f64.parse(s)? }
fn apply(parse: pure (Str) -> int, input: Str) -> int { return parse(input) }
fn main() -> ! ParseFloatError {
    assert(apply(page_size, "50") == 50 and apply(page_size, "x") == 25)
    assert(scale("1.25")? == 1.25)
    let Err(.Invalid) = scale("x") else { trap() }
    let single: pure (Str) -> f32 = |s: Str| f32.parse(s) catch _ => 0.0f32
    assert(single("-0.5") == -0.5f32)
}
"#;
    assert_eq!(run(source), "");
}

#[test]
fn strict_float_parsing_rounds_once_at_the_destination_precision() {
    let source = r#"
import std.json
import std.text.ParseFloatError

fn traits[T: Copy + Clone + Equal + Debug](error: T) { assert(error == error.clone()) }
fn invalid(s: Str, expected: ParseFloatError) {
    let Err(a) = f32.parse(s) else { assert(false); return }
    let Err(b) = f64.parse(s) else { assert(false); return }
    assert(a == expected and b == expected)
}
fn main() -> ! ParseFloatError {
    traits(ParseFloatError.Invalid)
    invalid("", .Empty)
    for s in [" ", " 1", "1\t", "1\n", "1_2", "1,2", "0x1", "·", "-", "+", ".", "e0", ".e5", "1e", "2e+", "--2", "2..3", "1.1.2", "inf", "+Infinity", "-inf", "NaN", "-nan", "1e9999", "-1.8e308"] {
        invalid(s, .Invalid)
    }
    assert(f64.parse("+00123")? == 123.0)
    assert(f32.parse("-.25E+2")? == -25.0f32)
    assert(f64.parse("1.e-3")? == 0.001)
    assert(f32.parse("+4.")? == 4.0f32)
    assert(f64.parse(text("-0.00") catch _ => trap())?.to_bits() == 0x8000000000000000u64)
    assert(f32.parse("-0")?.to_bits() == 0x80000000u32)
    assert(f64.parse("5e-324")?.to_bits() == 1)
    assert(f32.parse("1.4e-45")?.to_bits() == 1)
    assert(f64.parse("-1e-9999")?.to_bits() == 0x8000000000000000u64)
    assert(f32.parse("1e-46")?.to_bits() == 0)
    assert(f64.parse("1.7976931348623157e308")?.to_bits() == 0x7fefffffffffffffu64)
    assert(f32.parse("3.4028235e38")?.to_bits() == 0x7f7fffffu32)
    let Err(.Invalid) = f32.parse("3.402824e38") else { assert(false); return }
    assert(f32.parse("1.000000059604644775390625")?.to_bits() == 0x3f800000u32)
    assert(f32.parse("1.000000059604644775390625000001")?.to_bits() == 0x3f800001u32)
    let Ok(doc) = json.parse("[-2.5e1,1e999]") else { assert(false); return }
    var items = doc.root().items() ?? fail .Invalid
    let x = items.next() ?? fail .Invalid
    assert(x.kind() == .Number and f32.parse(x.raw())? == -25.0f32)
    let y = items.next() ?? fail .Invalid
    let Err(.Invalid) = f64.parse(y.raw()) else { assert(false); return }
}
"#;
    assert_eq!(run(source), "");
}

#[test]
fn float_parse_requires_a_single_str_and_no_type_arguments() {
    for (call, reason) in [
        (
            "f32.parse()",
            "incorrect number of numeric parsing arguments",
        ),
        ("f64.parse(1)", "expected Str"),
        ("f64.parse.[int](\"1\")", "take no type arguments"),
    ] {
        let out = vero("check", &format!("fn main() {{ let _ = {call} }}\n"));
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(
            !out.status.success() && err.contains(reason) && err.contains(call),
            "{err}"
        );
    }
}

#[test]
fn alignment_and_radix_compose_without_truncating_utf8_or_signed_minima() {
    let source = r#"
import std.fmt
fn main() {
    print(fmt.align("é", 3, .Left), fmt.align(-21, 5, .Right, fill: b'.'), fmt.align("long", 2, .Left, fill: b'_'), sep: "|")?
    let field = fmt.align(fmt.radix(255u8, 16), 4, .Left, fill: b'_')
    print(fmt.align(field, 6, .Right, fill: b'='), fmt.radix(0, 2), fmt.radix(64, 8), fmt.radix(35, 36))?
    print(fmt.radix(i64.min, 10), fmt.radix(u64.max, 16), fmt.radix(i64.min, 2))?
    print(fmt.align(i8.min, 5, .Right), fmt.align(i16.min, 6, .Left), fmt.radix(i32.min, 16), fmt.radix(uint.max, 16))?
    print(fmt.radix(7u16, 7), fmt.radix(12u32, 12), fmt.align(0u64, 0, .Left))?
    let s = f"[{fmt.align(fmt.fixed(-0.125, 2), 7, .Right)}]"
    print(s)?
    print(fmt.align(fmt.fixed(9.999, 2), 7, .Right, fill: b'_'), fmt.align(fmt.fixed(-0.0, 3), 8, .Left, fill: b'.'))?
    print(fmt.align(fmt.align(fmt.fixed(1.375, 2), 5, .Left, fill: b'_'), 7, .Right))?
}
"#;
    assert_eq!(
        run(source),
        concat!(
            "é |..-21|long\n",
            "==ff__ 0 100 z\n",
            "-9223372036854775808 ffffffffffffffff -1000000000000000000000000000000000000000000000000000000000000000\n",
            " -128 -32768 -80000000 ffffffffffffffff\n",
            "10 10 0\n",
            "[  -0.12]\n",
            "__10.00 -0.000..\n",
            "  1.38_\n",
        )
    );
}

#[test]
fn fixed_rounds_the_binary_value_ties_to_even_and_streams_exact_tails() {
    let source = r#"
import std.fmt
fn main() {
    print(fmt.fixed(2.5, 0), fmt.fixed(3.5, 0), fmt.fixed(-0.0, 3), fmt.fixed(-0.001, 2), fmt.fixed(9.999, 2))?
    print(fmt.fixed(1.25f32, 1), fmt.fixed(1.375f32, 2), fmt.fixed(0.1f32, 10), fmt.fixed(2.675, 2))?
    print(fmt.fixed(f64.from_bits(0xfff8000000000001u64), 5), fmt.fixed(f32.from_bits(0x7f800000u32), 3), fmt.fixed(f64.from_bits(0xfff0000000000000u64), 0))?
    for bits in [1u64, 0x000fffffffffffffu64, 0x0010000000000000u64, 0x3fefffffffffffffu64, 0x7fefffffffffffffu64] {
        for precision in [0, 17, 325, 1080] {
            let field = fmt.fixed(f64.from_bits(bits), precision)
            print(field)?
            print(fmt.align(field, 27, .Right))?
        }
    }
}
"#;
    let mut expected =
        String::from("2 4 -0.000 -0.00 10.00\n1.2 1.38 0.1000000015 2.67\nNaN inf -inf\n");
    for bits in [
        1,
        0x000fffffffffffff,
        0x0010000000000000,
        0x3fefffffffffffff,
        0x7fefffffffffffff,
    ] {
        for precision in [0, 17, 325, 1080] {
            let field = format!("{:.precision$}", f64::from_bits(bits));
            expected.push_str(&format!("{field}\n{field:>27}\n"));
        }
    }
    assert_eq!(run(source), expected);
}

#[test]
fn refusing_a_fragment_stops_the_field_and_later_rendering() {
    let source = r#"
import std.fmt
@derive(Copy)
struct Never {}
impl fmt.Width for Never { fn display_width(self) -> int { return 1 } }
impl Display for Never {
    fn display[S: TextSink](self, mut sink: S) -> ! S.Error { assert(false) }
}
struct Refuse { remaining: int }
impl TextSink for Refuse {
    type Error = int
    fn write_str(mut self, s: Str) -> ! int {
        assert(self.remaining >= 0)
        self.remaining -= 1
        if self.remaining < 0 { fail s.len() }
    }
}
fn stopped[T: Display](item: T, accepted: int, size: int) {
    var sink = Refuse { remaining: accepted }
    let Err(n) = item.display(mut sink) else { assert(false); return }
    assert(n == size and sink.remaining == -1)
}
fn main() {
    stopped(fmt.align(Never {}, int.max, .Right, fill: b'_'), 1, 32)
    stopped(fmt.align("ok", int.max, .Left, fill: b'_'), 0, 2)
    stopped(fmt.align("ok", int.max, .Left, fill: b'_'), 1, 32)
    stopped(fmt.fixed(1.0, int.max), 0, 2)
    stopped(fmt.fixed(1.0, int.max), 2, 32)
    stopped(fmt.align(fmt.fixed(1.0, 2), int.max, .Right), 0, 32)
    stopped(fmt.align(fmt.fixed(1.0, int.max), int.max, .Right), 0, 2)
    stopped(fmt.align(fmt.fixed(1.0, int.max), int.max, .Left), 1, 32)
    stopped(fmt.align(fmt.fixed(1.0, 2), 7, .Left), 2, 3)
    stopped(fmt.radix(255, 16), 0, 2)
}
"#;
    assert_eq!(run(source), "");
}

#[test]
fn adapter_preconditions_trap_even_before_display() {
    for call in [
        "radix(1, 1)",
        "radix(1, 37)",
        "fixed(1.0, -1)",
        "align(0, -1, .Right)",
        "align(0, 1, .Left, fill: 128)",
    ] {
        let out = vero(
            "run",
            &format!("import std.fmt\nfn main() {{ let _ = fmt.{call} }}\n"),
        );
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(
            !out.status.success() && err.contains("assertion failed"),
            "{call}: {err}"
        );
    }
}

#[test]
fn aligned_str_keeps_the_original_loan() {
    let out = vero(
        "check",
        r#"
import std.fmt
fn main() {
    var s = text("before")?
    let field = fmt.align(s.str(), 8, .Right)
    s = text("after")?
    print(field) catch _ => assert(false)
}
"#,
    );
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success() && err.contains("V1004"), "{err}");
}
