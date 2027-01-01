//! Reading a writable page through another module never grants a mutable result.

use std::fs;
use std::process::Command;
use vero::util::TempDir;

const PAGE: &str = r#"
pub enum PageError { WrongSize, BadTag, ShortPayload }

fn payload_end(page: [u8]) -> int ! PageError {
    if page.len() != 8 { fail .WrongSize }
    if page[0] != b'P' { fail .BadTag }
    let end = 3 + page.read_be.[u16](1).or_trap().widen.[int]()
    if end > page.len() { fail .ShortPayload }
    return end
}

pub fn payload(page: [u8]) -> view [u8] ! PageError from page {
    let end = payload_end(page)?
    return page[3..end]
}

pub fn payload_mut(mut page: [u8]) -> view mut [u8] ! PageError from page {
    let end = payload_end(page)?
    return mut page[3..end]
}

pub fn selected[T](first: bool, a: [T], b: [T]) -> view [T] from (a, b) {
    if first { return a }
    return b
}
"#;

const MAIN: &str = r#"import .page.{payload, payload_mut, selected}
fn length(bytes: [u8]) -> int { return bytes.len() }
fn identity[T: Copy](x: T) -> T { return x }
fn inferred[T]() -> T { return trap() }
fn index_hint(a: [u8]) -> u8 { return a[inferred()] }
fn advance(mut bytes: view mut [u8]) {
    bytes = mut bytes[1..]
    bytes[0] = b'G'
}
fn checked_tail(mut page: [u8], start: int) -> ! SliceError {
    var tail = mut page.try_slice(start..)?
    advance(mut tail)
}
fn bound(mut calls: int, n: int) -> int {
    assert(calls == n)
    calls += 1
    return n
}
fn counted(mut bytes: [u8], mut calls: int) -> view mut [u8] from bytes {
    calls += 1
    return mut bytes[..]
}
fn main() {
    var page: Array[u8, 8] = [b'P', 0, 2, b'A', b'B', 0, 0, 0]
    var bytes = mut page[..]
    let body = payload(bytes) catch _ => { assert(false); return }
    assert(body.len() == 2 and body[1] == b'B')
    var edit = payload_mut(mut bytes) catch _ => { assert(false); return }
    edit[0] = b'C'
    let chosen = selected(true, bytes, b"fallback")
    assert(chosen[3] == b'C')
    var calls = 0
    let f: fn([u8]) -> int = length
    assert(f(counted(mut bytes, mut calls)) == 8 and calls == 1)
    var (lo, hi) = mut counted(mut bytes, mut calls).split_at(4)
    assert(calls == 2)
    let kept = selected(true, lo, lo)
    hi[0] = 88
    assert(kept[3] == b'C' and hi[0] == 88)
    bytes[2] = 6
    let Err(.ShortPayload) = payload_mut(mut bytes) else { assert(false); return }
    assert(page[3] == b'C')
    var tail = (mut page.try_slice(4..)).or_trap()
    tail[0] = b'D'
    assert(page[4] == b'D')
    let r = 1..=3
    assert(page[(1..=3)].len() == 3)
    assert(page[identity(r)].len() == 3)
    assert(page[if true { 1..2 } else { 2..4 }].len() == 1)
    assert(page[r].len() == 3 and page[..2].len() == 2)
    assert(page[8..].is_empty() and page[2..2].is_empty())
    var suffix = mut page[2..]
    assert(suffix[..][1] == b'C')
    var nested = mut suffix[1..=2]
    nested[0] = b'E'
    assert(page[3] == b'E')
    var direct = counted(mut page[2..], mut calls)
    direct[1] = b'F'
    assert(page[3] == b'F' and calls == 3)
    var whole = mut page[..]
    var child = mut whole[2..]
    advance(mut child)
    assert(child.len() == 5)
    assert(whole.len() == 8 and whole[3] == b'G')
    let part = counted(mut whole, mut calls)[bound(mut calls, 4)..bound(mut calls, 5)]
    assert(part.len() == 1 and calls == 6)
    checked_tail(mut page, 4) catch _ => { assert(false); return }
    assert(page[5] == b'G')
    let Err(_) = checked_tail(mut page, 9) else { assert(false); return }
    var (a, b) = mut page.split_at(mid: 5)
    a[4] = b'A'
    b[0] = b'B'
    let shared = b.try_slice(..1).or_trap()
    assert(shared[0] == b'B' and a[4] == b'A')
}
"#;

#[test]
fn extracting_a_conditional_page_projection_preserves_repair_and_loans() {
    let tmp = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = tmp.path();
    fs::create_dir_all(root.join("src/page")).unwrap();
    fs::write(
        root.join("vero.toml"),
        "[package]\nname='repair'\nentry='src'\n",
    )
    .unwrap();
    fs::write(root.join("src/page/lib.vro"), PAGE).unwrap();
    let main = root.join("src/main.vro");
    let template = r#"import .page.{payload, PageError}
fn recover(mut page: [u8], fix: bool) -> view [u8] ! PageError from page {
    READ_OR_RETURN
    if not fix { fail .ShortPayload }
    page[1] = 0
    page[2] = 1
    return READ_REPAIRED
}
fn main() {
    var bytes: Array[u8, 8] = [b'P', 0, 2, b'A', b'B', 0, 0, 0]
    let first = recover(mut bytes, true) catch _ => { assert(false); return }
    assert(first.len() == 2 and first[1] == b'B')
    bytes[2] = 9
    let Err(.ShortPayload) = recover(mut bytes, false) else { assert(false); return }
    assert(bytes[2] == 9)
    let kept = recover(mut bytes, true) catch _ => { assert(false); return }
    assert(kept.len() == 1 and kept[0] == b'A')
    bytes[0] = 0
    let Err(.BadTag) = recover(mut bytes, true) else { assert(false); return }
}
"#;
    let inline = "if page.len() != 8 { fail .WrongSize }\n    if page[0] != b'P' { fail .BadTag }\n    let end = 3 + page.read_be.[u16](1).or_trap().widen.[int]()\n    if end <= page.len() { return page[3..end] }";
    let extracted = "match payload(page) {\n        .Ok(body) => return body,\n        .Err(.ShortPayload) => {},\n        .Err(other) => fail other,\n    }";
    for (probe, recovered) in [(inline, "page[3..4]"), (extracted, "payload(page)?")] {
        let source = template
            .replace("READ_OR_RETURN", probe)
            .replace("READ_REPAIRED", recovered);
        fs::write(&main, &source).unwrap();
        let vero = |args: &[&str]| {
            Command::new(env!("CARGO_BIN_EXE_vero"))
                .current_dir(root)
                .args(args)
                .output()
                .unwrap()
        };
        let out = vero(&["run"]);
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        let invalid = source.replace(
            "    assert(kept.len()",
            "    bytes[3] = 0\n    assert(kept.len()",
        );
        fs::write(&main, &invalid).unwrap();
        let out = vero(&["check", "--message-format", "json"]);
        assert!(!out.status.success());
        let diag: serde_json::Value = serde_json::from_slice(&out.stderr).unwrap();
        let line = |needle: &str| invalid.lines().position(|l| l.contains(needle)).unwrap() + 1;
        assert_eq!(diag["code"], "V1004", "{diag}");
        assert_eq!(diag["primary"]["line"], line("bytes[3] = 0"));
        assert_eq!(diag["related"][0]["line"], line("let kept = recover"));
    }
}

#[test]
fn inferred_column_and_dispatch_paths_share_the_selected_span() {
    let tmp = TempDir::new(&std::env::temp_dir()).unwrap();
    let src = tmp.path().join("dispatch.vro");
    fs::write(&src, r#"struct Row { x: int }
struct Counter {}
trait Measure[Input] { fn size(self, input: Input) -> int }
impl Measure[view [int]] for Counter { fn size(self, input: view [int]) -> int { return input.len() } }
fn direct[R: Measure[view [int]]](r: R, xs: view mut [int]) -> int { return r.size(xs[..]) }
fn qualified[R: Measure[view [int]]](r: R, xs: view mut [int]) -> int { return Measure.[view [int]].size(r, xs[..]) }
fn erased(r: dyn Measure[view [int]], xs: view mut [int]) -> int { return r.size(xs[..]) }
fn both[T](a: [T], b: [T]) -> int { return a.len() + b.len() }
fn columns(mut rows: MutTableSpan[Row]) -> int { return both(rows.x, rows.x) }
fn copy_count[T: Copy](x: T) -> int { return 1 }
fn main() {
    var vals: Array[int, 3] = [1, 2, 3]
    var xs = mut vals[..]
    let r = Counter {}
    assert(direct(r, xs) == 3 and erased(r, xs) == 3 and qualified(r, xs) == 3)
    assert(copy_count.[view [int]](xs[..]) == 1)
    var rows = Table.[Row].new()
    rows.push(Row { x: 5 })?
    var grid = mut rows.span()
    assert(columns(mut grid) == 2)
}
"#).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_vero"))
        .args(["run"])
        .arg(src)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn page_projections_share_validation_not_write_access() {
    let tmp = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = tmp.path();
    fs::create_dir_all(root.join("src/page")).unwrap();
    fs::write(
        root.join("vero.toml"),
        "[package]\nname='page-probe'\nentry='src'\n",
    )
    .unwrap();
    fs::write(root.join("src/page/lib.vro"), PAGE).unwrap();
    let main = root.join("src/main.vro");
    fs::write(&main, MAIN).unwrap();
    let vero = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_vero"))
            .current_dir(root)
            .args(args)
            .output()
            .unwrap()
    };
    let out = vero(&["run"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );

    let reject = |source: String, code: &str, at: &str| {
        fs::write(&main, &source).unwrap();
        let out = vero(&["check", "--message-format", "json"]);
        assert!(!out.status.success(), "accepted: {source}");
        let diag: serde_json::Value = serde_json::from_slice(&out.stderr).unwrap();
        assert_eq!(diag["code"], code, "{diag}");
        let line = source.lines().position(|s| s.contains(at)).unwrap() + 1;
        assert_eq!(diag["primary"]["line"], line, "{diag}");
    };
    for (valid, invalid) in [
        ("advance(mut child)", "advance(mut whole[2..])"),
        ("advance(mut tail)", "advance(mut page.try_slice(start..)?)"),
    ] {
        let source = MAIN.replace(valid, invalid);
        reject(source, "V1003", invalid);
    }
    reject(
        MAIN.replace(
            "    assert(body.len()",
            "    bytes[0] = 0\n    assert(body.len()",
        ),
        "V1004",
        "bytes[0] = 0",
    );
    reject(
        MAIN.replace(
            "    assert(chosen[3]",
            "    page[0] = 0\n    assert(chosen[3]",
        ),
        "V1004",
        "page[0] = 0",
    );
    reject("import .page.selected\nfn bad(mut a: [u8], b: [u8]) -> view [u8] from a {\n    return selected(true, a, b)\n}\nfn main() {}\n".into(), "V1005", "selected(true");
    reject(
        MAIN.replace("let chosen =", "var chosen =").replace(
            "    assert(chosen[3]",
            "    chosen[0] = 0\n    assert(chosen[3]",
        ),
        "V1003",
        "chosen[0] = 0",
    );
    reject(
        "fn write(mut dst: [int]) {}\nfn main() { var a = [0]; write(a[..]) }".into(),
        "V1010",
        "write(a[..])",
    );
    reject(
        "fn write(mut dst: [int]) {}\nfn main() { var a = [0]; write(mut (mut a[..])) }".into(),
        "V1010",
        "write(mut (mut",
    );
    for (statement, code, at) in [
        ("var t = mut mut a[..]", "V1010", "mut mut"),
        ("let n = mut a.len()", "V1010", "mut a.len"),
        ("var (l, r) = a.split_at(1)\n    l[0] = 2", "V1003", "l[0]"),
        (
            "var s = mut a[..]\n    var t = s.try_slice(..).or_trap()\n    t[0] = 2",
            "V1003",
            "t[0]",
        ),
        (
            "var s = a[..]\n    let t = mut s.try_slice(..)",
            "V1003",
            "mut s.try_slice",
        ),
        ("let a2 = a.span()", "V1010", "a.span()"),
        ("let a2 = a.span_mut()", "V1010", "a.span_mut()"),
        ("let a2 = a.slice(..)", "V1010", "a.slice(..)"),
        (
            "var s = mut a[1..]\n    a[1] = 0\n    s[0] = 2",
            "V1004",
            "a[1] = 0",
        ),
        ("var s = mut a[a[0]..]", "V1004", "mut a[a[0]"),
        (
            "var s = mut a[..]\n    var t = s[..]\n    t[0] = 1",
            "V1003",
            "t[0]",
        ),
        ("let s = a[..]\n    var t = mut s[..]", "V1003", "mut s[..]"),
        ("var t = mut [1, 2][..]", "V1003", "mut [1"),
        (
            "let t = [1, 2][..]\n    assert(t.len() == 2)",
            "V1005",
            "let t",
        ),
        (
            "var s = mut a[1..]\n    var t = mut a[1..]\n    s[0] = t[0]",
            "V1004",
            "var t",
        ),
        (
            "var s = mut a[..]\n    var t = mut s[s[0]..]",
            "V1004",
            "mut s[s[0]",
        ),
        (
            "let s = mut a[..]\n    var t = mut s[1..]",
            "V1003",
            "mut s[",
        ),
        ("var s = mut [1, 2][1..]", "V1003", "mut [1, 2][1.."),
    ] {
        reject(
            format!("fn main() {{\n    var a = [1, 2]\n    {statement}\n}}"),
            code,
            at,
        );
    }
    // Inferring T from a sibling argument does not turn a bare T into
    // a request to borrow an array, in either argument order.
    for call in ["both([1, 2], borrowed)", "both(borrowed, bytes)"] {
        reject(
            format!(
                "fn both[T](a: T, b: T) {{}}\nfn main() {{\n    let bytes = [1, 2]\n    let borrowed = bytes[..]\n    {call}\n}}"
            ),
            "V1010",
            call,
        );
    }
    for (statement, code) in [
        ("let v: view [u8] = m", "V1010"),
        ("let v: view [u8] = echo(m)", "V1010"),
        ("consume(take m)", "V1010"),
        ("length(mut m)", "V1003"),
    ] {
        reject(
            format!(
                "fn echo[T: Copy](x: T) -> T {{ return x }}\nfn consume(take x: view [u8]) {{}}\nfn length(x: [u8]) -> int {{ return x.len() }}\nfn main() {{\n    var a: Array[u8, 2] = [0; 2]\n    var m = mut a[..]\n    {statement}\n}}"
            ),
            code,
            statement,
        );
    }
    reject("import .page.payload\nfn bad(fallback: [u8]) -> view [u8] from fallback {\n    var local: Array[u8, 8] = [0; 8]\n    let m = mut local[..]\n    return payload(m) catch _ => fallback\n}\nfn main() {}\n".into(), "V1005", "payload(m)");
}
