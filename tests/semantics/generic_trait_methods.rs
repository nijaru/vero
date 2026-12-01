use crate::support::{Directory, expect};
use std::process::Command;
use vero::check_source;

const DEBUG_ROW: &str = include_str!("../../examples/basics/debug_row.vro");
const DEBUG_SUMMARY: &str = include_str!("../../examples/basics/debug_summary.vro");
const DEBUG_BYTES: &str = include_str!("../../examples/basics/debug_bytes.vro");
const REFUSAL: &str = include_str!("../fixtures/traits/generic_debug_refusal.vro");
const DERIVED: &str = include_str!("../../examples/basics/derived_debug.vro");

fn run(source: &str, stdout: &[u8]) {
    let directory = Directory::new();
    let binary = directory.build(source, "generic-trait-method");
    expect(&Command::new(binary).output().unwrap(), 0, stdout, b"");
}

#[test]
fn concrete_trait_calls_keep_implementation_and_method_binders_distinct() {
    run(
        r#"
pub trait WithSource {
    fn attach[T](self: ref Self, payload: T, line: int = 1) -> (int, T, int)
}

pub struct Source[Tag] { id: int, tag: Tag }

impl [Tag] WithSource for Source[Tag] {
    fn attach(self, payload, line) { (self.id, payload, line) }
}

fn main() -> Result[void, IoError] {
    let log = Source {id: 7, tag: true}
    var owned = Bytes.new()
    owned.push(b'A').unwrap()
    let (id, item, line) = log.attach(owned)
    print_int(id)?
    print_int(line)?
    print_view(item.view())?;
    let (id, item, line) = WithSource.attach[int](ref log, 9, line: 10)
    print_int(id)?
    print_int(item)?
    print_int(line)
}
"#,
        b"7\n1\nA7\n9\n10\n",
    );
}

#[test]
fn an_inherited_generic_debug_method_can_use_a_closed_nominal_receiver() {
    run(DEBUG_ROW, b"Row { code: 13, bytes: 1 }\n");
    run(
        &DEBUG_ROW.replace(
            "row.debug(mut output)?",
            "Debug.debug(ref row, mut output)?",
        ),
        b"Row { code: 13, bytes: 1 }\n",
    );
    for (method, message) in [
        (
            "fn debug[W: Write](self, writer) where W: Copy {",
            "adds an input requirement",
        ),
        (
            "fn debug(self, writer) -> Result[void, IoError] {",
            "does not match the trait signature",
        ),
    ] {
        let source = DEBUG_ROW.replace("fn debug(self, writer) {", method);
        let error = check_source(&source)
            .err()
            .expect("trait contract mismatch");
        assert_eq!(error.code, "T001", "{error:?}");
        assert!(error.message.contains(message), "{error:?}");
    }
}

#[test]
fn generic_debug_preserves_the_sinks_projected_refusal_not_the_input() {
    preserves_refusal(REFUSAL);
}

#[test]
fn bound_debug_selects_each_head_and_cancels_before_invocation() {
    let expected = b"[ level=13 ]\n[ revision=7 ]\n[ 42 ]\n[ true ]\n";
    run(DEBUG_SUMMARY, expected);
    let through_pointer = DEBUG_SUMMARY.replace("stdout, Write", "stdout, Stdout, Write").replace(
        "    summarize(gauge, mut writer)?",
        "    let selected: fnptr(ref Gauge, mut Stdout) -> Result[void, IoError] = summarize[Gauge, Stdout]\n    selected(ref gauge, mut writer)?",
    );
    run(&through_pointer, expected);
    let source = DEBUG_SUMMARY
        .replace(
            "struct Gauge {",
            r#"
fn cancel[T: Debug, W: Write](value: ref T, writer: mut W) -> Result[void, W.Error] {
    value.debug({ return writer.write_all(b"cancelled\n") })
}

struct Gauge {"#,
        )
        .replace(
            "    summarize(gauge",
            "    cancel(gauge, mut writer)?\n    summarize(gauge",
        );
    run(&source, &[b"cancelled\n", expected.as_slice()].concat());
}

#[test]
fn bound_debug_refusal_survives_a_reordered_generic_relay() {
    let source = REFUSAL
        .replace(
            "struct Duplex",
            r#"
fn format[T: Debug, W: Write](value: ref T, writer: mut W) -> Result[void, W.Error] {
    writer.write_all(b"[")?
    value.debug(writer)?
    writer.write_all(b"]")
}

fn relay[W: Write, T: Debug](value: ref T, writer: mut W) -> Result[void, W.Error] {
    format(value, writer)
}

struct Duplex"#,
        )
        .replace("row.debug(mut writer)", "relay(ref row, mut writer)");
    preserves_refusal(&source);
}

#[test]
fn generic_nominal_debug_formats_affine_elements_and_preserves_writer_refusal() {
    let example = include_str!("../../examples/basics/debug_list.vro");
    run(example, b"[7, 8]\n");
    let report = &example[example.find("struct Report").unwrap()..example.find("fn main").unwrap()];
    let source = REFUSAL
        .replace("struct Row {", &format!("{report}struct Row {{"))
        .replace(
            "    var row = Row {code: 13, payload: request}",
            r#"    var rows = List[Row].new()
    rows.push(Row {code: 13, payload: request})
    var unused = Bytes.new()
    unused.push(b'S').unwrap()
    rows.push(Row {code: 19, payload: unused})
    var report = Report {rows}"#,
        )
        .replace("row.debug(mut writer)", "report.debug(mut writer)")
        .replace(
            "    row.payload.push(90).unwrap()",
            r#"    let second = report.rows.pop().unwrap()
    assert(second.code == 19 and second.payload.at(0) == b'S')
    var row = report.rows.pop().unwrap()
    row.payload.push(90).unwrap()"#,
        );
    preserves_refusal(&source);
}

#[test]
fn generic_nominal_debug_keeps_borrowed_rows_separate_from_writer_refusal() {
    let source = include_str!("../fixtures/traits/generic_debug_borrowed_report.vro");
    preserves_borrowed_report_refusal(source);
}

#[test]
fn borrowed_report_refusal_survives_reordered_free_helpers() {
    let source = include_str!("../fixtures/traits/generic_debug_borrowed_report.vro")
        .replace(
            "fn main() -> Result[void, IoError] {",
            r#"
fn emit[T: Debug, W: Write](value: ref T, writer: mut W) -> Result[void, W.Error] {
    value.debug(writer)
}

fn relay[W: Write, T: Debug](value: ref T, writer: mut W) -> Result[void, W.Error] {
    emit(value, writer)
}

fn main() -> Result[void, IoError] {"#,
        )
        .replace("report.debug(mut writer)", "relay(report, mut writer)");
    preserves_borrowed_report_refusal(&source);

    let coupled = source.replace(
        "fn relay[W: Write, T: Debug](value: ref T, writer: mut W)",
        "fn relay[origin visit, W: Write, T: Debug](value: ref[visit] T, writer: mut[visit] W)",
    );
    let error = check_source(&coupled)
        .err()
        .expect("the proof requires independent declared origins");
    assert_eq!(error.code, "T010", "{error:?}");
    assert!(
        error.message.contains("independent byte/text views"),
        "{error:?}"
    );
}

fn preserves_borrowed_report_refusal(source: &str) {
    run(source, b"3\n4\nL!\nA\nAaBb");
    retains_both_writer_backings(source);
    let grow = "    backing.push(b'!').unwrap()\n";
    let early = source
        .replace(grow, "")
        .replace("    assert(row.code", &format!("{grow}    assert(row.code"));
    let shared = source.replace("first: a.view()", "first: backing.view()");
    for code in [early, shared.clone()] {
        let error = check_source(&code).err().expect("live row or writer view");
        assert_eq!(error.code, "B002", "{error:?}");
        assert!(error.message.contains("live loan"), "{error:?}");
    }
    let reuse = format!("{grow}    print_view(backing.view())?\n    print_view(b\"\\n\")?\n");
    assert!(shared.contains(&reuse));
    let shared = shared.replace(&reuse, "").replace(
        "    a.push(97).unwrap()",
        &format!("{reuse}    a.push(97).unwrap()"),
    );
    run(&shared, b"3\n4\nL\nL!\nAaBb");
}

#[test]
fn borrowed_affine_debug_preserves_drop_and_writer_refusal() {
    let source = include_str!("../fixtures/traits/generic_debug_affine_row.vro");
    run(source, b"3\n4\nXYZ\nL\nL!\nA\nAaBb");
    retains_both_writer_backings(source);
    let early = source.replace(
        "    drop(row)\n    backing.push(b'!').unwrap()",
        "    backing.push(b'!').unwrap()\n    drop(row)",
    );
    let error = check_source(&early)
        .err()
        .expect("the destructor still uses the view");
    assert_eq!(error.code, "B002", "{error:?}");
    assert!(error.message.contains("live loan"), "{error:?}");
}

#[test]
fn generic_nominal_debug_does_not_open_exclusive_input_descriptors() {
    let source = include_str!("../../examples/basics/debug_list.vro").replace(
        "fn main() -> Result[void, IoError] {",
        r#"
struct Borrowed[origin data] { bytes: mut[data] Bytes }
impl [origin data] Debug for Borrowed[origin data] {
    fn debug(self, writer) { .Ok }
}

fn main() -> Result[void, IoError] {"#,
    ).replace(
        "    var rows = List[int].new()\n    rows.push(7)\n    rows.push(8)",
        "    var input = Bytes.new()\n    var rows = List.new()\n    rows.push(Borrowed {bytes: mut input})",
    );
    let error = check_source(&source)
        .err()
        .expect("unsupported report with an exclusive descriptor");
    assert_eq!(error.code, "T010", "{error:?}");
    assert!(
        error.message.contains("loan-free shared value"),
        "{error:?}"
    );
}

#[test]
fn projected_bound_debug_keeps_exclusive_and_pointer_input_limits() {
    let source = DEBUG_SUMMARY.replace("fn main() -> Result[void, IoError] {", r#"
struct Borrowed[origin data] { payload: ByteView[origin data] }
impl [origin data] Debug for Borrowed[origin data] {
    fn debug(self, writer) { .Ok }
}

fn main() -> Result[void, IoError] {"#).replace(
        "    summarize(saved, mut writer)?",
        "    let item = Borrowed {payload: saved.payload.view()}\n    summarize(item, mut writer)?",
    );
    let exclusive = source
        .replace("payload: ByteView[origin data]", "payload: mut[data] Bytes")
        .replace(
            "    let item = Borrowed {payload: saved.payload.view()}",
            "    var bytes = Bytes.new()\n    let item = Borrowed {payload: mut bytes}",
        );
    let error = check_source(&exclusive)
        .err()
        .expect("a shared wrapper cannot open exclusive descriptors");
    assert_eq!(error.code, "T010", "{error:?}");
    assert!(
        error.message.contains("loan-free shared value"),
        "{error:?}"
    );

    let pointer = source.replace("stdout, Write", "stdout, Stdout, Write").replace(
        "    let item = Borrowed {payload: saved.payload.view()}\n    summarize(item, mut writer)",
        r#"    let item: Borrowed[origin static] = Borrowed {payload: b"A"}
    let selected: fnptr(ref Borrowed[origin static], mut Stdout) -> Result[void, IoError] = summarize[Borrowed[origin static], Stdout]
    selected(ref item, mut writer)"#,
    );
    let error = check_source(&pointer)
        .err()
        .expect("function value aperture");
    assert_eq!(error.code, "T010", "{error:?}");
    assert!(
        error
            .message
            .contains("function value needs a loan-free shared value"),
        "{error:?}"
    );
}

#[test]
fn standard_debug_formats_booleans_and_integer_extrema() {
    run(
        include_str!("../fixtures/traits/scalar_debug.vro"),
        b"-128\n-32768\n-2147483648\n-9223372036854775808\n-9223372036854775808\n255\n65535\n4294967295\n18446744073709551615\n18446744073709551615\ntrue\nfalse\n",
    );
}

#[test]
fn scalar_implementation_heads_keep_coherence_and_native_integer_identity() {
    let source = r#"
trait Measure { fn measure(self: ref Self) -> int }
impl Measure for int { fn measure(self) { 7 } }
impl Measure for i64 { fn measure(self) { 8 } }
fn read[T: Measure](value: ref T) -> int { value.measure() }
fn main() -> Result[void, IoError] {
    let native: int = 1
    let fixed: i64 = 1
    print_int(read(native))?
    print_int(Measure.measure(ref fixed))
}
"#;
    run(source, b"7\n8\n");
    let overlap = format!(
        "{source}\ntype Alias = int\nimpl Measure for Alias {{ fn measure(self) {{ 9 }} }}"
    );
    let error = check_source(&overlap).err().expect("aliased overlap");
    assert_eq!(error.code, "T001", "{error:?}");
    assert!(
        error.message.contains("overlapping trait implementation"),
        "{error:?}"
    );
    let error =
        check_source("import std.fmt.Debug\nimpl Debug for i64 { fn debug(self, writer) { .Ok } }")
            .err()
            .expect("scalar implementations belong to the trait's module");
    assert_eq!(error.code, "N003", "{error:?}");
}

#[test]
fn scalar_debug_refusal_returns_the_actual_writer_error_without_retry() {
    let source = REFUSAL
        .replace(
            "self.attempts == 4",
            "self.attempts == 1 and input.at(0) == b'-'",
        )
        .replace(
            "struct Duplex",
            r#"
fn emit[T: Debug, W: Write](value: ref T, writer: mut W) -> Result[void, W.Error] {
    value.debug(writer)?
    writer.write_all(b"should not run")
}

struct Duplex"#,
        )
        .replace("row.debug(mut writer)", "emit(i64.MIN, mut writer)");
    // A single refused write swapped the views once, so it returned B.
    run(&source, b"0\n1\nXYZ\nB\nAaBb");
    retains_both_writer_backings(&source);
}

#[test]
fn byte_debug_escapes_raw_octets_and_keeps_the_actual_input_loan() {
    run(DEBUG_BYTES, b"b\"A\\xff\\\"\\\\\\x0a\"\n6\n");
    let grow = "    input.push(b'Z').unwrap()\n";
    let source = DEBUG_BYTES
        .replace(grow, "")
        .replace("    escaped.debug", &format!("{grow}    escaped.debug"));
    let error = check_source(&source).err().expect("live view backing");
    assert_eq!(error.code, "B002", "{error:?}");
    assert!(error.message.contains("live loan"), "{error:?}");

    run(
        &DEBUG_BYTES.replace("fmt.bytes(input.view())", "fmt.bytes(b\"\")"),
        b"b\"\"\n6\n",
    );
    let error = check_source(
        r#"import std.fmt
fn recover() -> ByteView[origin static] { fmt.bytes(b"A").view }
"#,
    )
    .err()
    .expect("the adapter does not expose its representation");
    assert_eq!(error.code, "N003", "{error:?}");
    assert!(error.message.contains("is private"), "{error:?}");
}

#[test]
fn byte_debug_requires_independent_shared_view_fields() {
    for source in [
        r#"
import std.fmt.Debug
import std.io.Write
struct Exclusive[origin data] { item: mut[data] int }
impl [origin data] Debug for Exclusive[origin data] {
    fn debug(self, writer) { writer.write_all(b"unavailable") }
}
"#,
        r#"
import std.io.Write
trait Coupled {
    fn report[origin visit, W: Write](self: ref[visit] Self, writer: mut[visit] W) -> Result[void, W.Error]
}
@derive(Copy)
struct Borrowed[origin data] { view: ByteView[origin data] }
impl [origin data] Coupled for Borrowed[origin data] {
    fn report(self, writer) { writer.write_all(b"unavailable") }
}
"#,
    ] {
        let error = check_source(source)
            .err()
            .expect("not isolated shared-view input");
        assert_eq!(error.code, "T010", "{error:?}");
        assert!(
            error.message.contains("original opaque receiver slot"),
            "{error:?}"
        );
    }
}

#[test]
fn byte_debug_releases_the_request_but_not_a_refused_writes_backing() {
    let source = REFUSAL
        .replace(
            "import std.fmt.Debug",
            "import std.fmt\nimport std.fmt.Debug",
        )
        .replace("self.attempts == 4", "self.attempts == 3")
        .replace(
            "row.debug(mut writer)",
            "fmt.bytes(row.payload.view()).debug(mut writer)",
        );
    // The prefix and one ASCII span succeed; the closing quote is refused.
    let expected = b"2\n3\nXYZ\nB\nAaBb";
    run(&source, expected);
    retains_both_writer_backings(&source);

    // If the writer already retains the view, using it as the request does
    // not remove that source from the writer's possible result backings.
    let same_backing = source.replace("fmt.bytes(row.payload.view())", "fmt.bytes(a.view())");
    run(&same_backing, expected);
    retains_both_writer_backings(&same_backing);
}

#[test]
fn derived_debug_formats_nested_private_fields_in_declaration_order() {
    const OUTPUT: &[u8] = b"Report { reading: Reading { code: 42, ready: true }, total: -7 }\n";
    run(DERIVED, OUTPUT);

    let source = DERIVED
        .replace(
            "import std.fmt.Debug",
            "import std.fmt as library\ntrait Debug {}",
        )
        .replace(
            "report.debug(mut output)",
            "library.Debug.debug(report, mut output)",
        );
    run(&source, OUTPUT);

    let empty = r#"
import std.fmt.Debug
import std.io.{stdout, Write}
@derive(Debug)
struct Empty {}
fn main() -> Result[void, IoError] {
    var out = stdout()
    Debug.debug(Empty {}, mut out)?
    out.write_all(b"\n")
}
"#;
    run(empty, b"Empty {}\n");
}

#[test]
fn derived_debug_reports_written_fields_and_coherence() {
    let source = "struct Missing {}\n@derive(Debug)\nstruct Report { code: Missing }";
    let error = check_source(source).err().expect("missing field Debug");
    assert_eq!(error.code, "T001", "{error:?}");
    assert!(
        error
            .message
            .contains("no applicable implementation of Debug.debug")
    );
    assert_eq!(&source[error.span.start..error.span.end], "code: Missing");

    let source = r#"
import std.fmt.Debug
@derive(Debug)
struct Report {}
impl Debug for Report { fn debug(self, writer) { .Ok } }
"#;
    let error = check_source(source)
        .err()
        .expect("derive overlaps manual implementation");
    assert_eq!(error.code, "T001", "{error:?}");
    assert!(error.message.contains("overlapping trait implementation"));
    assert_eq!(&source[error.span.start..error.span.end], "Debug");
    assert_eq!(error.related.len(), 1);
    assert!(source[error.related[0].span.start..].starts_with("impl Debug for Report"));

    for source in [
        ("@derive(Debug) struct Report[T] { value: T }", "value: T"),
        ("@derive(Debug) enum Report[T] { Done(T) }", "T"),
    ] {
        let (source, highlighted) = source;
        let error = check_source(source).err().expect("unproved field Debug");
        assert_eq!(error.code, "T001", "{error:?}");
        assert!(
            error
                .message
                .contains("no applicable implementation of Debug.debug")
        );
        assert_eq!(&source[error.span.start..error.span.end], highlighted);
    }
}

#[test]
fn derived_debug_preserves_a_field_write_refusal() {
    let source = REFUSAL
        .replace(
            "struct Duplex",
            "@derive(Debug)\nstruct Report { code: i64, ready: bool }\n\nstruct Duplex",
        )
        .replace(
            "self.attempts == 4",
            "self.attempts == 4 and input.len() == 4 and input.at(0) == b't'",
        )
        .replace(
            "let result = row.debug(mut writer)",
            "let result = Report {code: row.code, ready: true}.debug(mut writer)",
        );
    // Prefix, code, and the second field label succeed; writing true refuses.
    preserves_refusal(&source);
}

#[test]
fn derived_enum_debug_checks_payloads_and_only_formats_the_active_case() {
    run(
        include_str!("../../examples/basics/derived_error.vro"),
        b"7\nDigitError.Empty\nDigitError.Invalid(65)\n",
    );
    run(
        r#"
import std.fmt.Debug
import std.io.{stdout, Write}
@derive(Debug)
struct Position { offset: int }
impl Drop for Position {
    fn drop(self) { let _ = print_int(self.offset + 100) }
}
@derive(Debug)
enum ParseError { End, Invalid(Position) }
fn main() -> Result[void, IoError] {
    let fault: ParseError = .Invalid(Position {offset: 7})
    var out = stdout()
    fault.debug(mut out)?
    out.write_all(b"\n")?
    print_int(17)?;
    drop(fault)
    print_int(27)
}
"#,
        b"ParseError.Invalid(Position { offset: 7 })\n17\n107\n27\n",
    );
    check_source("@derive(Debug) enum Uninhabited {}").unwrap();
    let source = "struct Missing {}\n@derive(Debug) enum Payload { Unit, Value(Missing) }";
    let error = check_source(source).err().expect("missing payload Debug");
    assert_eq!(error.code, "T001", "{error:?}");
    assert!(
        error
            .message
            .contains("no applicable implementation of Debug.debug")
    );
    assert_eq!(&source[error.span.start..error.span.end], "Missing");
}

#[test]
fn derived_enum_debug_propagates_the_first_active_payload_refusal() {
    let source = REFUSAL
        .replace("struct Duplex", "@derive(Debug)\nenum ParseError { End, Invalid(i64) }\n\nstruct Duplex")
        .replace("self.attempts == 4", "self.attempts == 2 and input.len() == 2 and input.at(0) == b'1'")
        .replace("let result = row.debug(mut writer)", "let fault: ParseError = .Invalid(row.code)\n        let result = fault.debug(mut writer)");
    run(&source, b"1\n2\nXYZ\nA\nAaBb");
    retains_both_writer_backings(&source);
}

#[test]
fn derived_debug_returns_the_refusing_sink_owned_value() {
    run(
        include_str!("../fixtures/traits/derived_owned_refusal.vro"),
        b"2\nR!",
    );
}

#[test]
fn derived_debug_streams_active_named_fields_in_declaration_order() {
    run(
        include_str!("../../examples/basics/derived_diagnostic.vro"),
        b"3\nRowError.Empty\nRowError.WrongWidth { row: 4, expected: 3, found: 2 }\n",
    );

    let source =
        "struct Missing {}\n@derive(Debug) enum Report { Done, Fault { at: int, cause: Missing } }";
    let error = check_source(source)
        .err()
        .expect("missing named payload Debug");
    assert_eq!(error.code, "T001", "{error:?}");
    assert!(
        error
            .message
            .contains("no applicable implementation of Debug.debug")
    );
    assert_eq!(&source[error.span.start..error.span.end], "cause: Missing");

    run(
        r#"
import std.fmt.Debug
import std.io.{stdout, Write}

@derive(Debug)
struct Position { offset: int }
impl Drop for Position {
    fn drop(self) { let _ = print_int(self.offset + 100) }
}

@derive(Debug)
enum ParseError { Empty {}, Invalid { position: Position, code: u8 } }

fn main() -> Result[void, IoError] {
    let empty: ParseError = .Empty {}
    let failure: ParseError = .Invalid {code: 65, position: Position {offset: 7}}
    var output = stdout()
    empty.debug(mut output)?
    output.write_all(b"\n")?
    failure.debug(mut output)?
    output.write_all(b"\n")?
    let .Invalid {position, code: _} = failure else { return Ok(()) }
    print_int(position.offset)?
    drop(position)
    print_int(27)
}
"#,
        b"ParseError.Empty {}\nParseError.Invalid { position: Position { offset: 7 }, code: 65 }\n7\n107\n27\n",
    );
}

#[test]
fn derived_named_debug_preserves_the_actual_writer_refusal() {
    let source = REFUSAL
        .replace(
            "struct Duplex",
            "@derive(Debug)\nenum ParseError { Empty, Invalid { code: i64, ready: bool } }\n\nstruct Duplex",
        )
        .replace(
            "self.attempts == 4",
            "self.attempts == 4 and input.len() == 4 and input.at(0) == b't'",
        )
        .replace(
            "let result = row.debug(mut writer)",
            "let fault: ParseError = .Invalid {ready: true, code: row.code}\n        let result = fault.debug(mut writer)",
        );
    run(&source, b"3\n4\nXYZ\nA\nAaBb");
    retains_both_writer_backings(&source);
}

#[test]
fn derived_debug_needs_no_requirement_for_unused_type_parameters() {
    let generic = include_str!("../fixtures/traits/derived_phantom_debug.vro");
    let expected = b"Status.Complete(Count { value: 7 })\nStatus.Incomplete { seen: Count { value: 4 }, missing: 2 }\n";
    run(generic, expected);
    let closed = generic.replace("[W]", "").replace("[Csv]", "");
    run(&closed, expected);
}

fn preserves_refusal(source: &str) {
    run(source, b"3\n4\nXYZ\nA\nAaBb");
    retains_both_writer_backings(source);
}

fn retains_both_writer_backings(source: &str) {
    for (backing, byte) in [("a", 97), ("b", 98)] {
        let grow = format!("    {backing}.push({byte}).unwrap()\n");
        let source = source.replace(&grow, "").replace(
            "    print_view(message)?",
            &format!("{grow}    print_view(message)?"),
        );
        let error = check_source(&source)
            .err()
            .expect("the returned refusal keeps its backing");
        assert_eq!(error.code, "B002", "{error:?}");
        assert!(error.message.contains("live loan"), "{error:?}");
    }
}
