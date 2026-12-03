use crate::support::{Directory, expect};
use std::process::Command;
use vero::check_source;

const REFUSAL: &str = include_str!("../fixtures/traits/display_refusal.vro");

#[test]
fn hex_displays_significant_digits_and_pads_to_the_full_u8_width() {
    let directory = Directory::new();
    let binary = directory.build(
        r#"
import std.bytes
import std.fmt.{Display, hex}
import std.text.TextBuilder

fn main() {
    var ordinary = TextBuilder.new()
    Display.display(hex(0), mut ordinary).unwrap()
    Display.display(hex(0, min_digits: 0), mut ordinary).unwrap()
    Display.display(hex(10, min_digits: 2), mut ordinary).unwrap()
    Display.display(hex(0x1abu64, min_digits: 1), mut ordinary).unwrap()
    assert(bytes.equal(ordinary.as_bytes(), b"000a1ab"))

    var wide = TextBuilder.new()
    Display.display(hex(u64.MAX, min_digits: 255), mut wide).unwrap()
    let actual = wide.freeze()
    let output = actual.as_bytes()
    assert(output.len() == 255)
    var i = 0
    while i < 239 {
        assert(output.at(i) == b'0')
        i += 1
    }
    assert(bytes.equal(output.slice(239, 255), b"ffffffffffffffff"))
}
"#,
        "hex-widths",
    );
    expect(&Command::new(binary).output().unwrap(), 0, b"", b"");
}

#[test]
fn display_stops_after_a_partial_offer_and_keeps_only_the_actual_error_backing() {
    let directory = Directory::new();
    let binary = directory.build(REFUSAL, "display-refusal");
    expect(&Command::new(binary).output().unwrap(), 0, b"", b"");

    let change = "    advice[0] = b'.'\n";
    let early = REFUSAL.replace(change, "").replace(
        "    assert(refusal.token",
        &format!("{change}    assert(refusal.token"),
    );
    let error = check_source(&early)
        .err()
        .expect("the advice is still lent");
    assert_eq!(error.code, "B002", "{error:?}");
    assert_eq!(&early[error.span.start..error.span.end], "advice[0]");
}

#[test]
fn a_text_sink_cannot_publish_a_fresh_request_loan() {
    for source in [
        REFUSAL.replace("Fault {advice: self.advice", "Fault {advice: text"),
        REFUSAL.replace(
            "            self.refused = true",
            "            self.advice = text\n            self.refused = true",
        ),
    ] {
        let error = check_source(&source).err().expect("the request escaped");
        assert_eq!(error.code, "B003", "{error:?}");
        assert_eq!(&source[error.span.start..error.span.end], "text");
    }
}

#[test]
fn the_text_route_preserves_an_existing_byte_port_on_the_same_trait() {
    check_source(
        r#"
trait Output {
    type Error
    fn send_bytes(self: mut Self, input: ByteView) -> Result[void, Self.Error]
    fn send_text(self: mut Self, input: TextView) -> Result[void, Self.Error]
}

fn send[S: Output](output: mut S) -> Result[void, S.Error] {
    output.send_bytes(b"raw")
}
"#,
    )
    .expect("the pre-existing byte port is still supported");
}

#[test]
fn the_page_diagnostic_renders_the_saved_byte_after_repair() {
    let directory = Directory::new();
    directory.write(
        "header.vro",
        include_str!("../../examples/fixed-page/header.vro"),
    );
    let path = directory.write(
        "diagnostic.vro",
        include_str!("../../examples/fixed-page/diagnostic.vro"),
    );
    let binary = directory.build_file(&path, "page-diagnostic");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"invalid page at 0x0c: expected 0x50, found 0x0a\n",
        b"",
    );
}
