use serde_json::Value;
use std::fmt::Write;
use std::fs;
use std::path::Path;
use std::process::{Command, Output};
use vero::util::TempDir;

fn vero(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_vero"))
        .current_dir(dir)
        .args(args)
        .output()
        .unwrap()
}

#[test]
fn entry_failure_outlives_cleanup_and_cannot_borrow_local_storage() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = dir.path();
    let file = root.join("main.vro");
    fs::write(
        &file,
        r#"import std.io.{stderr, Write}
fn cleanup() {
    var out = stderr()
    out.write_all("cleanup\n".bytes()) catch _ => trap()
}
fn bad() -> ! int { fail 42 }
fn main() { defer cleanup(); bad()? }
"#,
    )
    .unwrap();
    let out = vero(root, &["run", "main.vro"]);
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    assert_eq!(out.stderr, b"cleanup\n42\n", "{out:?}");

    for (header, body) in [
        ("", "bad(local.str())?"),
        ("", "for n in [1] { bad(local.str())? }"),
        (" -> ! Str", "fail local.str()"),
    ] {
        fs::write(
            &file,
            format!(
                r#"fn bad(s: Str) -> ! Str from s {{ fail s }}
fn main(){header} {{ let local = text("local") catch _ => trap(); {body} }}
"#
            ),
        )
        .unwrap();
        let out = vero(root, &["check", "main.vro"]);
        assert!(
            !out.status.success() && String::from_utf8_lossy(&out.stderr).contains("V1005"),
            "{out:?}"
        );
    }
}

fn success(output: Output) {
    assert!(output.status.success(), "{output:?}");
    assert!(output.stderr.is_empty(), "{output:?}");
}

const COUNTS: &str = r#"
view struct Counter { cell: view mut [int] }
impl Drop for Counter { fn drop(mut self) { self.cell[0] += 1 } }
fn counter(mut cell: Array[int, 1]) -> Counter from cell {
    return Counter { cell: mut cell[..] }
}
fn consume[T](take value: T) {}
fn count_of(c: Counter) -> int { return c.cell[0] }
view struct Holder { item: Counter }
fn conditional(cond: bool, mut cell: Array[int, 1]) {
    let x = counter(mut cell)
    if cond { consume(take x) }
}
fn counts() {
    var a = [0]
    conditional(true, mut a)
    assert(a[0] == 1)
    conditional(false, mut a)
    assert(a[0] == 2)
    counter(mut a)
    assert(a[0] == 3)
    let _ = counter(mut a)
    assert(a[0] == 4)
    {
        let x = counter(mut a)
        drop(take x)
        assert(a[0] == 5)
    }
    assert(a[0] == 5)
    var b = [0]
    {
        var x = counter(mut a)
        x = counter(mut b)
        assert(a[0] == 6)
    }
    assert(b[0] == 1)
    {
        var x = counter(mut a)
        consume(take x)
        x = counter(mut b)
        assert(a[0] == 7)
    }
    assert(b[0] == 2)
    let (_, number) = (counter(mut a), 42)
    assert(a[0] == 8)
    assert(number == 42)
    match Some(counter(mut a)) {
        Some(c) if false => consume(take c),
        Some(c) => consume(take c),
        None => assert(false),
    }
    assert(a[0] == 9)
    let _ = [counter(mut a); 0]
    assert(a[0] == 10)
    {
        var h = Holder { item: counter(mut a) }
        h.item = counter(mut b)
        assert(a[0] == 11)
    }
    assert(b[0] == 3)
    mismatch(mut a)
    assert(a[0] == 12)
    assert(count_of(counter(mut a)) == 12)
    assert(a[0] == 13)
}
fn mismatch(mut a: Array[int, 1]) {
    let None = Some(counter(mut a)) else {
        assert(a[0] == 12)
        return
    }
    assert(false)
}
"#;

#[test]
fn native_drop_counts_on_run_and_built_executable() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    let dir = dir.path();
    fs::write(
        dir.join("main.vro"),
        format!("{COUNTS}\nfn main() {{ counts() }}\n"),
    )
    .unwrap();
    success(vero(dir, &["check", "main.vro"]));
    success(vero(dir, &["run", "main.vro"]));
    success(vero(dir, &["build", "main.vro", "-o", "drop-bin"]));
    success(Command::new(dir.join("drop-bin")).output().unwrap());
}

#[test]
fn match_guards_leave_ownership_with_the_input_until_success() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    fs::write(
        dir.path().join("main.vro"),
        r#"
import std.sync.{Arc, Mutex}
struct Token { id: int, log: Arc[Mutex[TextBuilder]] }
impl Drop for Token {
    fn drop(mut self) {
        with m = self.log.inspect() {
            if let Some(lk) = m.try_lock() {
                var guard = take lk
                with mut out = guard.access() { print(self.id, to: mut out) catch _ => trap() }
            }
        }
    }
}
fn early(take input: Option[Token]) -> int {
    match take input {
        Some(x) if { assert(x.id == 1); return 7 } => (),
        None => return 8,
        _ => trap(),
    }
    return 0
}
fn main() {
    let log = Arc.new(Mutex.new(TextBuilder.new()) catch _ => trap()) catch _ => trap()
    {
        assert(early(Some(Token { id: 1, log: log.share() })) == 7)
        assert(early(None) == 8)
        for i in 2..5 {
            match Some(Token { id: i, log: log.share() }) {
                Some(x) if x.id == 4 => assert(x.id == 4),
                Some(y) if y.id == 0 => trap(),
                Some(z) => assert(z.id == i),
                None => trap(),
            }
        }
    }
    with m = log.inspect() {
        if let Some(lk) = m.try_lock() {
            var guard = take lk
            with out = guard.inspect() { print(out.str(), end: "") catch _ => trap() }
        }
    }
}
"#,
    )
    .unwrap();
    let out = vero(dir.path(), &["run", "main.vro"]);
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        "1\n2\n3\n4\n",
        "{out:?}"
    );
    success(out);
}

#[test]
fn scoped_mutable_arguments_drop_the_current_owner_once_on_every_exit() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    fs::write(
        dir.path().join("main.vro"),
        r#"
import std.sync.{Arc, Mutex}
struct Token { id: int, log: Arc[Mutex[TextBuilder]] }
impl Drop for Token {
    fn drop(mut self) {
        with m = self.log.inspect() {
            if let Some(lk) = m.try_lock() {
                var guard = take lk
                with mut out = guard.access() { print(self.id, to: mut out) catch _ => assert(false) }
            }
        }
    }
}
fn log_str(log: Arc[Mutex[TextBuilder]], s: Str) {
    with m = log.inspect() {
        if let Some(lk) = m.try_lock() {
            var guard = take lk
            with mut out = guard.access() { print(s, to: mut out) catch _ => assert(false) }
        }
    }
}
fn make(log: Arc[Mutex[TextBuilder]]) -> Token { log_str(log, "make"); return Token { id: 1, log: log.share() } }
fn later(log: Arc[Mutex[TextBuilder]]) -> int ! int { log_str(log, "later"); fail 7 }
fn replace(mut t: Token, n: int) -> ! int {
    let log = t.log.share()
    t = Token { id: 2, log: take log }
    if n == 0 { fail 8 }
}
fn interrupted(log: Arc[Mutex[TextBuilder]]) -> ! int {
    var t = make(log)
    replace(mut t, later(log)?)?
}
fn main() {
    let log = Arc.new(Mutex.new(TextBuilder.new()) catch _ => trap()) catch _ => { assert(false); return }
    {
        {
            var t = make(log)
            let Ok(_) = replace(mut t, 1) else { assert(false); return }
        }
        {
            var t = make(log)
            replace(mut t, 0) catch e => { assert(e == 8); log_str(log, "caught") }
        }
        let Err(7) = interrupted(log) else { assert(false); return }
        log_str(log, "done")
    }
    with m = log.inspect() {
        if let Some(lk) = m.try_lock() {
            var guard = take lk
            with out = guard.inspect() { print(out.str(), end: "") catch _ => assert(false) }
        }
    }
}
"#,
    )
    .unwrap();
    let out = vero(dir.path(), &["run", "main.vro"]);
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        "make\n1\n2\nmake\n1\ncaught\n2\nmake\nlater\n1\ndone\n",
        "{out:?}"
    );
    success(out);
}

const ORDER: &str = r#"
struct Token { mask: int, id: int }
impl Drop for Token { fn drop(mut self) { mark(self.mask, self.id) } }
fn token(mask: int, id: int) -> Token { return Token { mask: mask, id: id } }
fn touch(t: Token) {}
impl Equal for Token { fn eq(self, other: Self) -> bool { return self.id == other.id } }
@derive(Equal)
enum Compared { Full(Token), Empty }
fn compare(mask: int) {
    let first = Compared.Full(token(mask, 0))
    let second = Compared.Empty
    assert(first != second)
    mark(mask, 1)
}
fn failer() -> ! int { fail 7 }
fn discard(take x: Token, y: int) {}
fn exits(mask: int, route: int) -> ! int {
    defer mark(mask, 0)
    let x = token(mask, 1)
    defer mark(mask, 2)
    let y = token(mask, 3)
    if route == 1 { return }
    if route == 2 { failer()? }
    if route == 3 { fail 9 }
}
fn loop_exit(mask: int, continuing: bool) {
    var go = true
    for go {
        let x = token(mask, 0)
        defer mark(mask, 1)
        let y = token(mask, 2)
        if continuing { go = false; continue }
        break
    }
    mark(mask, 3)
}
fn params(take x: Token, take y: Token, mask: int) {
    defer mark(mask, 2)
    let z = token(mask, 3)
}
struct Bundle[T] { first: T, last: T, mask: int }
impl[T] Drop for Bundle[T] {
    fn drop(mut self) { mark(self.mask, 2) }
}
struct Plain[T] { first: T, last: T }
enum Choice[T] { Empty, Pair(T, T) }
fn structures(mask: int) {
    let x = Bundle { first: token(mask, 0), last: token(mask, 1), mask: mask }
}
fn wraps(mask: int) {
    let x: Result[Option[Choice[Plain[(Token, Array[Token, 2])]]], Token] = Ok(Some(.Pair(
        Plain { first: (token(mask, 0), [token(mask, 1), token(mask, 2)]),
                last: (token(mask, 3), [token(mask, 4), token(mask, 5)]) },
        Plain { first: (token(mask, 6), [token(mask, 7), token(mask, 8)]),
                last: (token(mask, 9), [token(mask, 10), token(mask, 11)]) },
    )))
}
enum Custom { Pair(Token, Token, int), Empty }
impl Drop for Custom { fn drop(mut self) {
    match self {
        .Pair(_, _, mask) => mark(mask, 2),
        .Empty => (),
    }
} }
fn custom_enum(mask: int) {
    let empty = Custom.Empty
    let full = Custom.Pair(token(mask, 0), token(mask, 1), mask)
}
fn early(mask: int) {
    let x = token(mask, 0)
    drop(take x)
    mark(mask, 1)
}
fn replace(mask: int) {
    var x = token(mask, 0)
    x = token(mask, 2)
    mark(mask, 1)
}
fn closures(mask: int, call: bool) {
    let x = token(mask, 0)
    let cb = own once || {
        touch(x)
        mark(mask, 2)
    }
    if call { cb(); mark(mask, 1) }
}
fn mixed_captures(mask: int, consume: bool) {
    let a = token(mask, 0)
    let b = token(mask, 1)
    let cb = own once || {
        if consume { drop(take a) }
        touch(b)
        mark(mask, 2)
    }
    cb()
    mark(mask, 3)
}
fn abandoned(mask: int) {
    let x = token(mask, 0)
    let _ = own once || touch(x)
    mark(mask, 1)
}
fn abandon_call(mask: int) -> ! int {
    let lexical = token(mask, 0)
    defer mark(mask, 1)
    discard(token(mask, 2), { failer()?; 0 })
}
fn abandon_guard(mask: int) {
    match Some(token(mask, 1)) {
        Some(x) if { defer mark(mask, 0); touch(x); return } => (),
        _ => (),
    }
}
struct Projectable { value: int }
impl Projectable {
    accessor slot(mut self) -> mut int {
        let activation = token(self.value, 2)
        yield mut self.value
        defer mark(self.value, 1)
    }
}
fn projected(mask: int) -> ! int {
    let enclosing = token(mask, 3)
    var p = Projectable { value: mask }
    if let mut field = p.slot() {
        let body = token(field, 0)
        failer()?
    }
}
"#;

#[test]
fn native_cleanup_order_through_test_harness() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    let dir = dir.path();
    let mut source = format!(
        "{COUNTS}{ORDER}\nfn mark(mask: int, id: int) {{\n    if (mask & (1 << id)) != 0 {{\n        match id {{\n"
    );
    let mut marker_lines = Vec::new();
    for id in 0..12 {
        marker_lines.push(source.lines().count() + 1);
        writeln!(source, "            {id} => assert(false),").unwrap();
    }
    source.push_str("            _ => assert(false),\n        }\n    }\n}\n");
    let mut witnesses = Vec::new();
    // There is no general output builtin in this slice. Enable each marker alone
    // to prove reachability, then each adjacent pair to prove the total order.
    let mut probe = |call: &str, order: &[usize]| {
        for (i, &first) in order.iter().enumerate() {
            for &second in order.iter().skip(i).take(2) {
                let mask = (1 << first) | (1 << second);
                let call = call.replace('@', &mask.to_string());
                let name = format!("witness {}", witnesses.len());
                writeln!(source, "test \"{name}\" {{ {call} }}").unwrap();
                witnesses.push(marker_lines[first]);
            }
        }
    };
    for route in 0..4 {
        probe(&format!("let _ = exits(@, {route})"), &[3, 2, 1, 0]);
    }
    probe("loop_exit(@, false)", &[2, 1, 0, 3]);
    probe("loop_exit(@, true)", &[2, 1, 0, 3]);
    probe("params(token(@, 0), token(@, 1), @)", &[3, 2, 1, 0]);
    probe("structures(@)", &[2, 1, 0]);
    probe("wraps(@)", &(0..12).rev().collect::<Vec<_>>());
    probe("custom_enum(@)", &[2, 1, 0]);
    probe("early(@)", &[0, 1]);
    probe("replace(@)", &[0, 1, 2]);
    probe("closures(@, false)", &[0]);
    probe("closures(@, true)", &[2, 0, 1]);
    probe("mixed_captures(@, false)", &[2, 1, 0, 3]);
    probe("mixed_captures(@, true)", &[0, 2, 1, 3]);
    probe("abandoned(@)", &[0, 1]);
    probe("let _ = abandon_call(@)", &[2, 1, 0]);
    probe("abandon_guard(@)", &[0, 1]);
    probe("let _ = projected(@)", &[0, 1, 2, 3]);
    probe("compare(@)", &[1, 0]);
    source.push_str("test \"drop counts\" { counts() }\n");
    fs::write(dir.join("drop.vro"), source).unwrap();
    // `wraps` holds an unread Result until scope exit. The advisory must
    // neither reject the program nor change the cleanup order tested below.
    let check = vero(dir, &["check", "drop.vro", "--message-format", "json"]);
    assert!(check.status.success(), "{check:?}");
    let warning: Value = serde_json::from_slice(&check.stderr).unwrap();
    assert_eq!(warning["class"], "warning");
    assert_eq!(warning["code"], "V1012");
    assert!(warning["message"].as_str().unwrap().contains("`x`"));
    let result = vero(dir, &["test", "drop.vro", "--message-format", "json"]);
    assert_eq!(result.status.code(), Some(1), "{result:?}");
    assert!(result.stderr.is_empty(), "{result:?}");
    let events: Vec<Value> = String::from_utf8(result.stdout)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(events.len(), witnesses.len() + 2);
    let mut seen = vec![false; witnesses.len()];
    for event in &events[..witnesses.len() + 1] {
        let id: Value = serde_json::from_str(event["id"].as_str().unwrap()).unwrap();
        let name = id[2].as_str().unwrap();
        if name == "drop counts" {
            assert_eq!(event["status"], "pass", "{event}");
        } else {
            let witness: usize = name.strip_prefix("witness ").unwrap().parse().unwrap();
            assert!(!std::mem::replace(&mut seen[witness], true));
            assert_eq!(event["status"], "trap", "{event}");
            let error = event["error"].as_str().unwrap();
            let line = witnesses[witness];
            assert!(
                error.contains(&format!("drop.vro:{line}:"))
                    && error.ends_with("trap: assertion failed"),
                "{name}: expected line {line}, got {error}"
            );
        }
    }
    assert!(seen.into_iter().all(|seen| seen));
    assert_eq!(events.last().unwrap()["trapped"], witnesses.len());
    assert_eq!(events.last().unwrap()["passed"], 1);
}

#[test]
fn checker_rejects_partial_moves_and_explicit_hooks() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    let dir = dir.path();
    let prefix = "struct Part { n: int }\nstruct Token { part: Part }\nimpl Drop for Token { fn drop(mut self) {} }\n";
    for (body, diagnostic) in [
        (
            "let x = Token { part: Part { n: 1 } }; drop(take x.part)",
            "cannot partially move",
        ),
        (
            "let x = Token { part: Part { n: 1 } }; let Token { part } = take x",
            "cannot partially move",
        ),
        (
            "var x = Token { part: Part { n: 1 } }; x.drop()",
            "Drop.drop cannot be called directly",
        ),
        (
            "var x = Token { part: Part { n: 1 } }; Drop.drop(mut x)",
            "Drop.drop cannot be called directly",
        ),
        (
            "let hook = Drop.drop",
            "Drop.drop cannot be used as a function value",
        ),
        (
            "let x = Token { part: Part { n: 1 } }; let hook = x.drop",
            "Drop.drop cannot be used as a function value",
        ),
    ] {
        fs::write(
            dir.join("main.vro"),
            format!("{prefix}fn main() {{ {body} }}\n"),
        )
        .unwrap();
        let result = vero(dir, &["check", "main.vro"]);
        assert_eq!(result.status.code(), Some(1), "{body}: {result:?}");
        assert!(
            String::from_utf8_lossy(&result.stderr).contains(diagnostic),
            "{body}: {result:?}"
        );
    }
    for source in [
        "struct Token {}\nimpl Drop for Token { fn drop(mut self) -> ! int { fail 1 } }\nfn main() {}",
        "struct Token {}\nimpl Drop for Token { fn drop(mut self) { fail 1 } }\nfn main() {}",
    ] {
        fs::write(dir.join("main.vro"), source).unwrap();
        let result = vero(dir, &["check", "main.vro"]);
        assert_eq!(result.status.code(), Some(1), "{result:?}");
        let error = String::from_utf8_lossy(&result.stderr);
        assert!(
            error.contains("must be non-fallible")
                || error.contains("return type does not match")
                || error.contains("cannot fail here: no enclosing error result"),
            "{error}"
        );
    }
}

#[test]
fn rejects_drop_copy_conflicts_and_retains_backing_until_destruction() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    let dir = dir.path();
    let drop_impl = "impl Drop for Token { fn drop(mut self) {} }";
    let copy_impl = "impl Copy for Token {}";
    for pair in [[drop_impl, copy_impl], [copy_impl, drop_impl]] {
        fs::write(
            dir.join("main.vro"),
            format!("struct Token {{}}\n{}\n{}", pair[0], pair[1]),
        )
        .unwrap();
        let result = vero(dir, &["check", "main.vro"]);
        assert_eq!(result.status.code(), Some(1), "{result:?}");
        assert!(
            String::from_utf8_lossy(&result.stderr).contains("a Copy type cannot implement Drop"),
            "{result:?}"
        );
    }
    fs::write(dir.join("main.vro"), format!("struct Token {{}}\n{drop_impl}\nstruct Wrapper {{ token: Token }}\nimpl Copy for Wrapper {{}}\n")).unwrap();
    let result = vero(dir, &["check", "main.vro"]);
    assert_eq!(result.status.code(), Some(1), "{result:?}");
    assert!(
        String::from_utf8_lossy(&result.stderr)
            .contains("implementing Copy requires Copy components"),
        "{result:?}"
    );
    for body in [
        "let x = counter(mut a); a[0] = 7",
        "assert(count_of(counter(mut a)) == { a[0] = 7; 0 })",
    ] {
        fs::write(
            dir.join("main.vro"),
            format!("{COUNTS}\nfn main() {{ var a = [0]; {body} }}\n"),
        )
        .unwrap();
        let result = vero(dir, &["check", "main.vro"]);
        assert_eq!(result.status.code(), Some(1), "{result:?}");
        assert!(
            String::from_utf8_lossy(&result.stderr).contains("loan"),
            "{result:?}"
        );
    }
}

#[test]
fn restoring_a_moved_hook_receiver_requires_a_whole_value() {
    let tmp = TempDir::new(&std::env::temp_dir()).unwrap();
    let dir = tmp.path();
    let prefix = "import std.sync.{Arc, Mutex}\nstruct Handle { fd: int, log: Arc[Mutex[TextBuilder]] }\nimpl Drop for Handle { fn drop(mut self) { with m = self.log.inspect() { if let Some(lk) = m.try_lock() { var guard = take lk; with mut out = guard.access() { print(self.fd, to: mut out) catch _ => assert(false) } } } } }\nstruct Envelope { handle: Handle, other: Handle }\nfn go(branch: bool, log: Arc[Mutex[TextBuilder]]) {\n    var packet = Envelope { handle: Handle { fd: 1, log: log.share() }, other: Handle { fd: 2, log: log.share() } }\n";
    let main_fn = "fn main() { let log = Arc.new(Mutex.new(TextBuilder.new()) catch _ => trap()) catch _ => { assert(false); return }; go(true, log); with m = log.inspect() { if let Some(lk) = m.try_lock() { var guard = take lk; with out = guard.inspect() { print(out.str(), end: \"\") catch _ => assert(false) } } } }\n";
    for movement in [
        "drop(take packet)",
        "drop(take packet.handle)",
        "if branch { drop(take packet.handle) }",
    ] {
        fs::write(
            dir.join("main.vro"),
            format!("{prefix}    {movement}\n    packet.handle.fd = 3\n}}\n{main_fn}"),
        )
        .unwrap();
        let out = vero(dir, &["check", "main.vro", "--message-format", "json"]);
        assert_eq!(out.status.code(), Some(1), "{out:?}");
        let err: Value = serde_json::from_slice(&out.stderr).unwrap();
        assert_eq!(err["code"], "V1001");
        assert_eq!(err["primary"]["line"], 8);
        assert_eq!(err["related"][0]["line"], 7);
        assert!(
            err["message"]
                .as_str()
                .unwrap()
                .contains("restore the whole"),
            "{err}"
        );
    }
    // Moving a sibling must not freeze this handle. Moving the handle itself
    // allows whole replacement; neither path can run a hook on stale bits.
    fs::write(dir.join("main.vro"), format!("{prefix}    drop(take packet.other)\n    packet.handle.fd = 3\n    drop(take packet.handle)\n    packet.handle = Handle {{ fd: 4, log: log.share() }}\n}}\n{main_fn}")).unwrap();
    let out = vero(dir, &["run", "main.vro"]);
    assert_eq!(out.stdout, b"2\n3\n4\n", "{out:?}");
    success(out);
}

#[test]
fn recursive_scan_preserves_cleanup_across_the_final_call() {
    let tmp = TempDir::new(&std::env::temp_dir()).unwrap();
    let dir = tmp.path();
    fs::create_dir_all(dir.join("src/ledger")).unwrap();
    fs::write(
        dir.join("vero.toml"),
        "[package]\nname = 'scan-cleanup'\nentry = 'src'\n",
    )
    .unwrap();
    fs::write(
        dir.join("src/ledger/lib.vro"),
        include_str!("fixtures/scan_cleanup/ledger.vro"),
    )
    .unwrap();
    let main = dir.join("src/main.vro");
    let source = include_str!("fixtures/scan_cleanup/main.vro");
    fs::write(&main, source).unwrap();
    let out = vero(dir, &["run"]);
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        concat!(
            "2 1 0 ok:1 drop:1 \n",  // caller defers run as the recursion returns
            "0 1 2 ok:1 drop:1 \n",  // helper scope ends before the recursive call
            "0 1 2 ok:1 drop:1 \n",  // same helper in an iterative scanner
            "2 drop:2 1 0 bad:2 \n", // only the refusing callee still owns the ledger
            "0 1 2 drop:2 bad:2 \n",
            "0 1 2 drop:2 bad:2 \n",
            "drop:0 drop:1 drop:2 ok:93 drop:93 \n",
            "drop:0 drop:93 drop:1 drop:2 bad:93 \n",
        ),
        "{out:?}"
    );
    success(out);

    // Native backend qualification, not a source guarantee. Read the input at
    // runtime so a fixed recursion depth cannot disappear by constant folding.
    success(vero(dir, &["build", "-o", "scan"]));
    for mode in ["deep", "mutual", "mutual-result"] {
        for refuse in [false, true] {
            let mut input = vec![b'+'; 65536];
            if refuse {
                input.push(b'?');
            }
            fs::write(dir.join("entries"), input).unwrap();
            let out = Command::new("sh")
                .args(["-c", &format!("ulimit -s 512 && exec ./scan {mode}")])
                .current_dir(dir)
                .output()
                .unwrap();
            let suffix = if refuse {
                "65536 drop:65536 bad:65536 \n"
            } else {
                "65535 ok:65536 drop:65536 \n"
            };
            assert!(
                out.status.success(),
                "deep scan exited with {}: {}",
                out.status,
                String::from_utf8_lossy(&out.stderr)
            );
            assert!(
                out.stdout.ends_with(suffix.as_bytes()),
                "wrong deep scan outcome for {mode} refuse={refuse}"
            );
        }
    }

    let bad = source.replace(
        "defer log_int(log, at,",
        "defer log_int(log, ledger.balance,",
    );
    fs::write(main, &bad).unwrap();
    let out = vero(dir, &["check", "--message-format", "json"]);
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    let err: Value = serde_json::from_slice(&out.stderr).unwrap();
    assert_eq!(err["code"], "V1001");
    assert_eq!(
        err["primary"]["byte_start"],
        bad.find("ledger.balance").unwrap()
    );
    assert_eq!(
        err["related"][0]["byte_start"],
        bad.find("at + 1, take ledger").unwrap() + "at + 1, take ".len()
    );
}

#[test]
fn native_partial_fields_transfer_restore_and_drop_in_reverse_order() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    fs::write(
        dir.path().join("main.vro"),
        include_str!("fixtures/partial_fields.vro"),
    )
    .unwrap();
    success(vero(dir.path(), &["check", "main.vro"]));
    let out = vero(dir.path(), &["run", "main.vro"]);
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        concat!(
            "2,1,error:0,",
            "6,4,ok:5,", // outgoing owner survives cleanup even on fail
            "10,12,11,13,",
            "10,12,11,13,", // restore a hole vs replace a live field
            "21,22,20,32,31,30,",
            "22,21,20,32,31,30,",    // whole replacement after a join
            "42,41,40,43,",          // only one nested field restored after whole move
            "91,90,80,yield:82,81,", // specialized generic and suspended accessor frame
            "100,101,102,",          // restore tuple element 0, then drop 1 before 0
            "72,70,kept:71,",        // explicit whole move followed by a projection
            "next:call:60,62,61,",   // siblings live through the callee
            "next:60,62,61,",        // a later argument fails before the call
            "50,52,51,",             // failed RHS leaves the field uninitialized
        ),
        "{out:?}"
    );
    success(out);
}

#[test]
fn native_drop_interleaves_with_parameterized_accessors_and_binary_temps() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    let dir = dir.path();
    fs::write(
        dir.join("main.vro"),
        r#"
view struct Counter {
    cell: view mut [int],
    id: int,
}

impl Drop for Counter {
    fn drop(mut self) {
        self.cell[0] = self.cell[0] * 10 + self.id
    }
}

fn counter(mut cell: Array[int, 1], id: int) -> Counter from cell {
    return Counter { cell: mut cell[..], id: id }
}

impl Equal for Counter {
    fn eq(self, other: Self) -> bool {
        return self.id == other.id
    }
}

struct Boxed {
    value: int,
}

impl Boxed {
    accessor entry_mut(mut self, key: Counter, take owned: Counter) -> mut int {
        let local = owned
        defer { assert(key.cell[0] == 0) }
        if key.id == 2 {
            yield mut self.value
        }
    }
}

fn failer() -> ! int { fail 7 }

fn run_early(
    mut box_ref: Boxed,
    mut owned_log: Array[int, 1],
    mut body_log: Array[int, 1],
    mut key_log: Array[int, 1],
) -> ! int {
    var outer_log = [0]
    let outer = counter(mut outer_log, 9)
    if let mut v = box_ref.entry_mut(counter(mut key_log, 2), take counter(mut owned_log, 1)) {
        v += 10
        let body = counter(mut body_log, 3)
        failer()?
        let _ = body
    }
    let _ = outer
}

fn main() {
    var eq_a = [0]
    var eq_b = [0]
    assert(counter(mut eq_a, 4) == counter(mut eq_b, 4))
    assert(eq_a[0] == 4)
    assert(eq_b[0] == 4)

    var b = Boxed { value: 5 }
    var owned_log = [0]
    var body_log = [0]
    var key_log = [0]
    match run_early(mut b, mut owned_log, mut body_log, mut key_log) {
        Ok(_) => assert(false),
        Err(code) => assert(code == 7),
    }
    assert(b.value == 15)
    # Body drop (3), accessor take/local drop (1), and Read key temp (2) each
    # run once, with key_log still live during the accessor defer.
    assert(body_log[0] == 3)
    assert(owned_log[0] == 1)
    assert(key_log[0] == 2)

    # Normal hit path.
    var hit_log = [0]
    var hit_key = [0]
    if let mut v = b.entry_mut(counter(mut hit_key, 2), take counter(mut hit_log, 5)) {
        v += 1
    }
    assert(b.value == 16)
    assert(hit_log[0] == 5)
    assert(hit_key[0] == 2)

    # Miss path drops accessor take parameter and Read temporary once each.
    var miss_log = [0]
    var miss_key = [0]
    if let mut v = b.entry_mut(counter(mut miss_key, 9), take counter(mut miss_log, 6)) {
        v += 100
    }
    assert(b.value == 16)
    assert(miss_log[0] == 6)
    assert(miss_key[0] == 9)
}
"#,
    )
    .unwrap();
    success(vero(dir, &["check", "main.vro"]));
    success(vero(dir, &["run", "main.vro"]));
}

#[test]
fn defer_reads_are_checked_per_exit_edge_against_partial_moves() {
    // The defer sees the move state on each exit, including `fail`.
    // Reading a moved field fails at the defer; restoring it before exit
    // or reading an unmoved sibling is valid.
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    let dir = dir.path();
    let prefix = "struct Token { v: int }\nstruct Pair { a: Token, b: int }\n";
    let tail = r#"
fn main() {
    match f() {
        Ok(_) => assert(false),
        Err(code) => assert(code == 7),
    }
}
"#;
    let bad = format!(
        "{prefix}fn f() -> ! int {{\n    var p = Pair {{ a: Token {{ v: 1 }}, b: 2 }}\n    defer {{ assert(p.a.v == 1) }}\n    let t = take p.a\n    let _ = t\n    fail 7\n}}{tail}"
    );
    fs::write(dir.join("main.vro"), &bad).unwrap();
    let result = vero(dir, &["check", "--message-format", "json", "main.vro"]);
    assert_eq!(result.status.code(), Some(1), "{result:?}");
    let stderr = String::from_utf8_lossy(&result.stderr);
    let diag: Value = serde_json::from_str(stderr.lines().next().unwrap()).unwrap();
    assert_eq!(diag["code"], "V1001", "{stderr}");
    assert!(
        diag["message"]
            .as_str()
            .unwrap()
            .contains("use of moved or partially moved"),
        "{stderr}"
    );
    assert_eq!(diag["primary"]["line"], 5, "{stderr}");
    assert_eq!(diag["related"][0]["line"], 6, "{stderr}");

    for good in [
        format!(
            "{prefix}fn f() -> ! int {{\n    var p = Pair {{ a: Token {{ v: 1 }}, b: 2 }}\n    defer {{ assert(p.b == 2) }}\n    let t = take p.a\n    let _ = t\n    fail 7\n}}{tail}"
        ),
        format!(
            "{prefix}fn f() -> ! int {{\n    var p = Pair {{ a: Token {{ v: 1 }}, b: 2 }}\n    defer {{ assert(p.a.v == 1) }}\n    let t = take p.a\n    p.a = t\n    fail 7\n}}{tail}"
        ),
    ] {
        fs::write(dir.join("main.vro"), &good).unwrap();
        success(vero(dir, &["check", "main.vro"]));
        success(vero(dir, &["run", "main.vro"]));
    }
}
