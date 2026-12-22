use std::fs;
use std::path::Path;
use std::process::{Command, Output};
use vero::util::TempDir;

fn vero(root: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_vero"))
        .current_dir(root)
        .args(args)
        .output()
        .unwrap()
}

fn success(out: Output) {
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn pull_loop_checks_imported_next_and_drops_fresh_cursor_once() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = dir.path();
    fs::write(
        root.join("vero.toml"),
        "[package]\nname = 'pull'\nentry = 'src'\n",
    )
    .unwrap();
    fs::create_dir_all(root.join("src/feed")).unwrap();
    let feed = r#"
pub struct Feed { pos: int }
impl Feed {
    pub fn next(mut self) -> int? ! int {
        self.pos += 1
        if self.pos == 3 { fail 30 }
        Some(self.pos)
    }
}
impl Drop for Feed { fn drop(mut self) { print(self.pos) catch _ => assert(false) } }
pub fn open() -> Feed { Feed { pos: 0 } }
"#;
    let provider = root.join("src/feed/lib.vro");
    fs::write(&provider, feed).unwrap();
    fs::write(
        root.join("src/main.vro"),
        r#"
import .feed.open
enum Problem { @from Input(int), Body(int) }
fn extracted(n: int) -> ! Problem {
    if n == 2 { fail .Body(20) }
}
fn tagged(stop: bool) -> ! Problem {
    for n? in open() {
        if n == 1 { continue }
        if stop { extracted(n)? }
    }
}
fn scan(stop: int) -> ! int {
    for n? in open() {
        if stop == 1 { break }
        if stop == 2 { fail 20 }
        if stop == 3 { return }
        assert(n < 3)
    }
    print(0) catch _ => assert(false)
}
fn main() -> ! int {
    scan(1)?
    let Err(20) = scan(2) else { assert(false); return }
    scan(3)?
    let Err(.Body(20)) = tagged(true) else { trap() }
    let Err(.Input(30)) = tagged(false) else { trap() }
    let Err(30) = scan(4) else { assert(false); return }
    var cursor = open()
    assert((cursor.next()? ?? 0) == 1)
    for n? in mut cursor { assert(n == 2); break }
}
"#,
    )
    .unwrap();
    let out = vero(root, &["run"]);
    assert_eq!(out.stdout, b"1\n0\n1\n1\n2\n3\n3\n2\n", "{out:?}");
    success(out);
    fs::write(
        &provider,
        feed.replace("next(mut self)", "next(self)")
            .replace("self.pos += 1", ""),
    )
    .unwrap();
    let out = vero(root, &["check"]);
    assert!(
        !out.status.success() && String::from_utf8_lossy(&out.stderr).contains("next(mut self)"),
        "{out:?}"
    );
}

const PRODUCER: &str = r#"
import std.collections.{Control, EachMut, Pull}

pub enum ScanError { Refused }
pub struct Reader { buffer: Array[u8, 2], cursor: int, fills: int, cleanups: int }

impl Reader {
    pub fn new() -> Reader { Reader { buffer: [0; 2], cursor: 2, fills: 0, cleanups: 0 } }
    pub fn fills(self) -> int { self.fills }
    pub fn cleanups(self) -> int { self.cleanups }
    pub fn finish(mut self) {
        self.cleanups += 1
        if self.cursor > 0 { self.buffer[self.cursor - 1] = 0 }
    }
}

impl Pull[Span[u8], ScanError] for Reader {
    fn next(mut self) -> Span[u8]? ! ScanError {
        if self.cursor == 2 {
            if self.fills == 2 { fail .Refused }
            self.buffer = [(self.fills * 2 + 1).exact[u8]().or_trap(), (self.fills * 2 + 2).exact[u8]().or_trap()]
            self.fills += 1
            self.cursor = 0
        }
        let start = self.cursor
        self.cursor += 1
        Some(self.buffer.slice(start..self.cursor))
    }
}

# Offer a local view slot, not mutable access to the bytes. Visitor exits
# must unwind through the producer before the caller resumes.
fn offer(mut item: Span[u8], visit: (mut Span[u8]) -> Control) -> Control {
    visit(mut item)
}

impl EachMut[Span[u8], ScanError] for Reader {
    fn each_mut(mut self, visit) {
        defer { self.finish() }
        for item? in mut self {
            var slot = item
            if let .Stop = offer(mut slot, visit) { return }
        }
    }
}

pub fn find_with(
    mut reader: Reader,
    pred: (Span[u8]) -> bool,
    on_match: (Span[u8]) -> void,
) -> bool ! ScanError {
    var matched = false
    for mut item in reader {
        if pred(item) {
            on_match(item)
            matched = true
            break
        }
    }?
    matched
}

pub fn find_map[T: Storable](
    mut reader: Reader,
    project: (Span[u8]) -> Option[T],
) -> Option[T] ! ScanError {
    var answer: Option[T] = None
    for mut item in reader {
        if let Some(value) = project(item) {
            answer = Some(take value)
            break
        }
    }?
    answer
}

pub fn find(mut reader: Reader, needle: u8) -> Option[u8] ! ScanError {
    find_map[u8](mut reader, |item| {
        if item[0] == needle {
            Some(item[0])
        } else {
            None
        }
    })?
}
"#;

fn project(producer: &str, main: &str) -> TempDir {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = dir.path();
    fs::write(
        root.join("vero.toml"),
        "[package]\nname = 'each_gate'\nroot = '.'\nentry = 'app'\n",
    )
    .unwrap();
    fs::create_dir_all(root.join("app/source")).unwrap();
    fs::write(root.join("app/source/reader.vro"), producer).unwrap();
    fs::write(
        root.join("app/main.vro"),
        format!("import .source.{{Reader, ScanError, find, find_map, find_with}}\n{main}"),
    )
    .unwrap();
    dir
}

const NATIVE: &str = r#"
import std.collections.{Each, EachMut, EachTake}

struct Item { n: int }
struct Bag { item: Item }

impl Each[int] for Bag {
    fn each(self, visit) { if let .Stop = visit(self.item.n) { return } }
}
impl EachMut[Item] for Bag {
    fn each_mut(mut self, visit) { if let .Stop = visit(mut self.item) { return } }
}
impl EachTake[Item] for Bag {
    fn each_take(take self, visit) { if let .Stop = visit(take self.item) { return } }
}

fn count[S: Each[int]](source: S) -> int {
    var total = 0
    for x in source { total += x }
    total
}

struct Payload { value: int }
enum BodyError { Body(Payload), Wrapped(ScanError) }
fn refuse(n: u8) -> void ! BodyError { fail .Body(Payload { value: n.widen[int]() }) }

fn drain_wrapped(mut reader: Reader) -> void ! BodyError {
    for mut item in reader {
        let _ = item[0]
    } catch e => {
        # Producer cleanup runs before the catch error handler executes.
        assert(reader.cleanups() == 5)
        fail .Wrapped(take e)
    }
}

fn pending(mut reader: Reader, mut trace: int) -> void ! BodyError {
    defer {
        assert(reader.cleanups() == 3)
        trace = trace * 10 + 9
    }
    for mut item in reader {
        defer { trace = trace * 10 + item[0].widen[int]() }
        refuse(item[0])?
    } catch _ => { assert(false) }
}

fn add(take total: int, item: Span[u8]) -> int ! int {
    if item[0] == 3 { fail total }
    total + item[0].widen[int]()
}

# One cleanup per terminal operation, even when it takes several pulls.
fn scan[T: Storable](mut reader: Reader, consume: (mut Reader) -> T) -> T {
    defer { reader.finish() }
    consume(mut reader)
}

fn folds() {
    var reader = Reader.new()
    let Ok(Err(3)) = scan(mut reader, |mut r| r.try_fold(0, add)) else { assert(false); return }
    assert(reader.fills() == 2 and reader.cleanups() == 1)
    # The step stopped at 3. Resume at 4, then surface the producer's error.
    var last = 0
    let Err(.Refused) = scan(mut reader, |mut r| r.fold(0, |take total, item| {
        last = item[0].widen[int]()
        total + last
    })) else { assert(false); return }
    assert(last == 4 and reader.cleanups() == 2)
    let Err(.Refused) = scan(mut reader, |mut r| r.try_fold(0, add)) else { assert(false); return }
    assert(reader.cleanups() == 3)
}

fn exercise() {
    folds()
    var stream = Reader.new()
    let Ok(true) = scan(mut stream, |mut r| r.any(|item| item[0] == 1)) else { assert(false); return }
    assert(stream.fills() == 1 and stream.cleanups() == 1)
    let Ok(false) = scan(mut stream, |mut r| r.all(|item| item[0] != 2)) else { assert(false); return }
    assert(stream.fills() == 1 and stream.cleanups() == 2)
    var trace_bytes = 0
    let Err(.Refused) = scan(mut stream, |mut r| r.any(|item| {
        trace_bytes = trace_bytes * 10 + item[0].widen[int]()
        false
    })) else { assert(false); return }
    assert(trace_bytes == 34 and stream.cleanups() == 3)
    let Err(.Refused) = scan(mut stream, |mut r| r.all(|item| true)) else { assert(false); return }
    var reader = Reader.new()
    var seen_first: u8 = 0
    let .Ok(true) = find_with(mut reader, |item| item[0] == 1, |item| { seen_first = item[0] }) else {
        assert(false)
        return
    }
    assert(seen_first == 1)
    let .Ok(.Some(2)) = find(mut reader, 2) else { assert(false); return }
    assert(reader.fills() == 1)
    var trace = 0
    let .Err(.Body(payload)) = pending(mut reader, mut trace) else { assert(false); return }
    assert(payload.value == 3)
    assert(trace == 39)
    # Local break on a fallible loop yields Ok(()), leaving producer cleanup complete.
    var stopped_at: u8 = 0
    let .Ok(_) = for mut item in reader {
        stopped_at = item[0]
        break
    } else { assert(false); return }
    assert(stopped_at == 4)
    assert(reader.cleanups() == 4)
    let .Err(.Wrapped(.Refused)) = drain_wrapped(mut reader) else { assert(false); return }

    var bag = Bag { item: Item { n: 7 } }
    assert(count(bag) == 7)
    for mut item in bag { item.n += 1 }
    let first = 'out: loop {
        for item in take bag { break 'out take item }
        break 'out Item { n: 0 }
    }
    assert(first.n == 8)
    let other = Bag { item: Item { n: 9 } }
    for item in take other {
        let owned = take item
        assert(owned.n == 9)
        break
    }

    var xs = [1, 2, 3]
    for mut x in xs { x *= 2 }
    let shared = xs.span()
    assert(count(shared) == 12)
    var total = 0
    for x in xs {
        if x == 2 { continue }
        total += x
        if x == 4 { break }
    }
    assert(total == 4)
    var window = xs.span_mut()
    for mut x in window { x += 1 }
    assert(count(xs) == 15)
    var range_sum = 0
    'outer: for n in 0..=2 {
        for x in xs {
            range_sum += x + n
            continue 'outer
        }
        assert(false)
    }
    assert(range_sum == 12)
}

fn main() { exercise() }
test "all traversal routes" { exercise() }
"#;

#[test]
fn visit_transfers_cancel_only_crossed_registrars_before_cleanup() {
    let dir = project(
        PRODUCER,
        r#"
fn refuse() -> ! ScanError { fail .Refused }
fn scan(mut reader: Reader, mut log: int, propagate: bool) -> ! ScanError {
    defer { log = log * 10 + 8 }
    scope s {
        defer { if s.is_cancelled() { log = log * 10 + 6 } }
        for mut item in reader {
            defer { if s.is_cancelled() { log = log * 10 + 4 } else { log = log * 10 + 5 } }
            if item[0] == 2 {
                if propagate { refuse()? }
                fail .Refused
            }
        }?
    }
}
fn nested(mut first: Reader, mut second: Reader, mut observed: bool) -> ! ScanError {
    scope s {
        for mut a in first {
            for mut b in second {
                defer { observed = s.is_cancelled() }
                return
            }?
        }?
    }
}
fn main() {
    var first = Reader.new()
    var second = Reader.new()
    var observed = false
    nested(mut first, mut second, mut observed) catch _ => { assert(false); return }
    assert(observed and first.cleanups() == 1 and second.cleanups() == 1)
    for i in 0..2 {
        var reader = Reader.new()
        var log = 0
        let .Err(.Refused) = scan(mut reader, mut log, i == 1) else { assert(false); return }
        assert(log == 5468)
        assert(reader.cleanups() == 1)
    }
    scope outer {
        var reader = Reader.new()
        var cancelled = false
        'done: loop {
            scope inner {
                for mut item in reader {
                    defer { cancelled = inner.is_cancelled() }
                    break 'done
                } catch _ => { assert(false); return }
            }
        }
        assert(cancelled)
        assert(not outer.is_cancelled())
    }
}
"#,
    );
    success(vero(dir.path(), &["check"]));
    success(vero(dir.path(), &["run"]));
}

#[test]
fn outer_places_survive_empty_and_stopped_traversals() {
    let dir = project(
        PRODUCER,
        r#"fn recover(mut reader: Reader, take fallback: Text, choose: bool) -> Text {
    for mut line in reader {
        if choose and line[0] == 2 and fallback.str() == "hit" { return take fallback }
    } catch _ => {}
    take fallback
}
fn select(mut reader: Reader, backup: Str) -> Str from backup {
    for mut line in reader {
        if line[0] == 2 { return backup }
    } catch _ => {}
    "empty"
}
fn first(xs: Span[int], take fallback: Text) -> Text {
    for item in xs { if item == 1 { return take fallback } }
    take fallback
}
fn main() {
    var a = Reader.new()
    let hit = recover(mut a, text("hit")?, true)
    assert(hit.str() == "hit" and a.fills() == 1 and a.cleanups() == 1)
    var b = Reader.new()
    let miss = recover(mut b, text("miss")?, false)
    assert(miss.str() == "miss" and b.fills() == 2 and b.cleanups() == 1)
    var c = Reader.new()
    let backing = text("backing")?
    let saved = select(mut c, backing.str())
    drop(take c)
    assert(saved == "backing")
    let items = [1,2]
    let empty = first(items.slice(0..0), text("empty")?)
    assert(empty.str() == "empty")
    let found = first(items.span(), text("found")?)
    assert(found.str() == "found")
}
"#,
    );
    success(vero(dir.path(), &["check"]));
    success(vero(dir.path(), &["run"]));

    for (source, message) in [
        (
            "fn bad(mut r: Reader, take x: Text) -> Text { for mut line in r { let s = x.str(); defer { print(s) catch _ => assert(false) }; return take x } catch _ => {}; take x }",
            "conflicts with a live loan",
        ),
        (
            "fn bad(mut r: Reader, x: Text) -> Text { for mut line in r { return take x } catch _ => {}; text(\"\") catch _ => trap() }",
            "cannot move out of a borrowed parameter",
        ),
        (
            "fn bad(mut r: Reader, take x: Text) -> Text { for mut line in r { defer { let _ = x.str() }; return take x } catch _ => {}; take x }",
            "protected traversal exit place",
        ),
        (
            "fn bad(mut r: Reader, backup: Str, other: Str) -> Str from other { for mut line in r { return backup } catch _ => {}; other }",
            "returned view would escape",
        ),
        (
            "fn bad(take owner: Text) -> Text { for byte in owner.str().bytes() { return take owner }; take owner }",
            "conflicts with a live loan",
        ),
    ] {
        reject(PRODUCER, source, message);
    }
}

#[test]
fn traversal_exit_views_keep_their_own_backing_across_modules() {
    let producer = format!(
        "{PRODUCER}\n{}",
        r#"pub fn select(mut reader: Reader, key: Str, backup: Str) -> Str? from value backup {
    for mut item in reader {
        if item[0] == 2 and key == "hit" { return Some(backup.trim()) }
    } catch _ => {}
    None
}
pub fn pair(input: Str, a: Str, b: Str) -> (Str from value a, Str from value b) {
    for line in input.lines() {
        if line == "x" { return (a.trim(), b.trim()) }
    }
    (a, b)
}"#
    );
    let dir = project(
        &producer,
        r#"import .source.{select, pair}
fn lookup(backup: Str) -> Str? from value backup {
    var reader = Reader.new()
    let key = text("hit") catch _ => trap()
    let answer = select(mut reader, key.str(), backup)
    assert(reader.fills() == 1 and reader.cleanups() == 1)
    answer
}
fn main() {
    let owner = text(" backup ")?
    assert((lookup(owner.str()) ?? "") == "backup")
    var miss = Reader.new()
    let None = select(mut miss, "miss", owner.str()) else { assert(false); return }
    assert(miss.fills() == 2 and miss.cleanups() == 1)
    let (a, b) = pair("x", " left ", " right ")
    assert(a == "left" and b == "right")
}"#,
    );
    success(vero(dir.path(), &["run", "--no-cache"]));

    for (source, message) in [
        (
            "fn bad(input: Str) -> Str? from input { for line in input.lines() { return Some(line.trim()) }; None }",
            "cannot outlive the visit",
        ),
        (
            "fn bad(input: Str) -> Str? from input { for line in input.lines() { let local = text(line) catch _ => trap(); return Some(local.str()) }; None }",
            "cannot outlive the visit",
        ),
        (
            "fn bad(input: Str, backup: Str) -> Str? from input { for line in input.lines() { return Some(backup) }; None }",
            "returned view would escape",
        ),
        (
            "fn bad(input: Str, a: Str, b: Str) -> (Str from value a, Str from value b) { for line in input.lines() { return (b.trim(), a.trim()) }; (a, b) }",
            "returned view would escape",
        ),
        (
            "fn bad(input: Str) -> Str? { let owner = text(input) catch _ => trap(); for line in input.lines() { return Some(owner.str()) }; None }",
            "returned view would escape",
        ),
        (
            r#"fn bad() -> Str? {
    let words = [text("local") catch _ => trap()]
    let items = words.span()
    for line in "x".lines() { return Some(items[0].str()) }
    None
}"#,
            "returned view would escape",
        ),
        (
            r#"fn bad(input: Str) {
    var owner = text("local") catch _ => trap()
    let saved: Str? = 'done: loop {
        for line in input.lines() { break 'done Some(owner.str()) }
        break None
    }
    owner = text("changed") catch _ => trap()
    assert((saved ?? "") == "local")
}"#,
            "conflicts with a live loan",
        ),
        (
            r#"import .source.select
fn main() {
    var reader = Reader.new()
    var backing = text("backup")?
    let result = select(mut reader, "hit", backing.str())
    backing = text("changed")?
    assert((result ?? "") == "backup")
}"#,
            "conflicts with a live loan",
        ),
    ] {
        reject(&producer, source, message);
    }
}

#[test]
fn traversal_exit_tracks_the_incoming_backing_of_rebound_cursors() {
    let swap = r#"pub fn choose(names: Str, a: Str, b: Str) -> Str? from (a, b) {
    var cursors = (a, b)
    for name in names.split(",") {
        if name == "skip" {
            cursors = (cursors.1, cursors.0)
            continue
        }
        return Some(cursors.0.trim())
    }
    None
}"#;
    let producer = format!(
        "{PRODUCER}\n{swap}\n{}",
        r#"fn next(mut rest: Str?) -> Str? from value rest {
    let Some(input) = rest else { return None }
    let Some((head, tail)) = input.split_once(",") else {
        rest = None
        return Some(input)
    }
    rest = Some(tail)
    Some(head)
}
pub fn lookup(names: Str, mut cursor: Str?, key: Str) -> Str? from value cursor {
    for name in names.split(",") {
        let field = next(mut cursor) ?? return None
        if name == key { return Some(field.trim()) }
    }
    None
}"#
    );
    let dir = project(
        &producer,
        r#"import .source.{lookup, choose}
fn main() {
    let row = text("a, b ,c")?
    var cursor = Some(row.str())
    let result = lookup("x,y,z", mut cursor, "y")
    assert((cursor ?? "") == "c")
    cursor = None
    assert((result ?? "") == "b")
    assert((choose("skip,read", "first", "second") ?? "") == "second")
}"#,
    );
    success(vero(dir.path(), &["run", "--no-cache"]));

    // The last visit reads field zero, but a prior visit may have swapped it.
    reject(
        PRODUCER,
        &swap.replace("from (a, b)", "from a"),
        "returned view would escape",
    );
    for (source, message) in [
        (
            r#"fn bad(names: Str, row: Str, other: Str) -> Str? from row {
    var cursor = row
    for name in names.split(",") {
        if name == "skip" { cursor = other; continue }
        return Some(cursor.trim())
    }
    None
}"#,
            "returned view would escape",
        ),
        (
            r#"fn bad(names: Str, row: Str) -> Str? from row {
    let local = text("dead") catch _ => trap()
    var cursor = row
    for name in names.split(",") {
        if name == "skip" { cursor = local.str(); continue }
        return Some(cursor.trim())
    }
    None
}"#,
            "returned view would escape",
        ),
        (
            r#"fn bad(names: Str, mut owner: Text) -> Str? from owner {
    for name in names.split(",") {
        owner = text(name) catch _ => trap()
        return Some(owner.str())
    }
    None
}"#,
            "survives changes to this capture",
        ),
        (
            r#"import .source.lookup
fn main() {
    var owner = text("a,b")?
    var cursor = Some(owner.str())
    let saved = lookup("x,y", mut cursor, "y")
    cursor = None
    owner = text("changed")?
    assert((saved ?? "") == "b")
}"#,
            "conflicts with a live loan",
        ),
    ] {
        reject(&producer, source, message);
    }
}

#[test]
fn traversal_can_update_an_owner_before_returning_it() {
    let dir = project(
        PRODUCER,
        r#"struct State { text: TextBuilder, count: int }
fn collect(mut reader: Reader, stop: u8) -> TextBuilder {
    var state = State { text: TextBuilder.new(), count: 0 }
    for mut line in reader {
        state.count += 1
        state.text.append("x") catch _ => assert(false)
        if line[0] == stop {
            defer { assert(state.count == stop.widen[int]()) }
            return take state.text
        }
    } catch _ => {}
    take state.text
}
fn main() {
    var reader = Reader.new()
    let first = collect(mut reader, 3)
    assert(first.str() == "xxx" and reader.cleanups() == 1)
    let rest = collect(mut reader, 9)
    assert(rest.str() == "x" and reader.cleanups() == 2)
}"#,
    );
    success(vero(dir.path(), &["check"]));
    success(vero(dir.path(), &["run"]));

    reject(
        PRODUCER,
        r#"view struct Saved { line: Span[u8] }
fn bad(mut reader: Reader, fallback: Span[u8]) -> Saved from fallback {
    var saved = Saved { line: fallback }
    for mut line in reader {
        saved.line = line
        return take saved
    } catch _ => {}
    take saved
}"#,
        "cannot retain a view of 'line' in 'saved'",
    );
    for cleanup in [
        "x.append(\"late\") catch _ => assert(false)",
        "x = TextBuilder.new()",
    ] {
        let diag = reject(
            PRODUCER,
            &format!(
                r#"fn bad(mut reader: Reader) -> TextBuilder {{
    var x = TextBuilder.new()
    for mut line in reader {{
        x.append("before") catch _ => assert(false)
        defer {{ {cleanup} }}
        return take x
    }} catch _ => {{}}
    take x
}}"#
            ),
            "cleanup cannot access a protected traversal exit place",
        );
        assert_eq!(diag["code"], "V1002");
        assert_eq!(diag["primary"]["line"], 6, "{diag}");
        assert_eq!(diag["related"][0]["line"], 7, "{diag}");
    }
}

#[test]
fn traversal_exit_moves_only_the_selected_outer_field() {
    let dir = project(
        PRODUCER,
        r#"struct Token { id: int }
impl Drop for Token { fn drop(mut self) { print(self.id) catch _ => assert(false) } }
struct Pair { answer: Token, other: Token }
struct Request { pair: Pair, needle: u8 }
fn choose(mut reader: Reader, take request: Request) -> Token {
    for mut line in reader {
        if line[0] == request.needle and request.pair.answer.id == 1 {
            defer { assert(request.pair.other.id == 2) }
            return take request.pair.answer
        }
    } catch _ => {}
    take request.pair.other
}
fn run_one(needle: u8) {
    var reader = Reader.new()
    let pair = Pair { answer: Token { id: 1 }, other: Token { id: 2 } }
    let result = choose(mut reader, Request { pair: take pair, needle: needle })
    assert(reader.cleanups() == 1)
    print(result.id) catch _ => assert(false)
}
fn first(xs: Span[int], take pair: Pair) -> Token {
    for n in xs { return take pair.answer }
    take pair.answer
}
fn main() {
    run_one(2)
    run_one(9)
    let xs = [1]
    let pair = Pair { answer: Token { id: 3 }, other: Token { id: 4 } }
    let result = first(xs.slice(0..0), take pair)
    print(result.id) catch _ => assert(false)
}
"#,
    );
    success(vero(dir.path(), &["check"]));
    let out = vero(dir.path(), &["run"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    // Early return, producer refusal, empty source: each sibling drops
    // before the result is read, then the caller drops the result once.
    assert_eq!(out.stdout, b"2\n1\n1\n1\n2\n2\n4\n3\n3\n");

    for (declaration, source, message) in [
        (
            "",
            "fn bad(take pair: Pair) -> Text { for n in pair.answer.str().bytes() { return take pair.answer }; take pair.answer }",
            "conflicts with a live loan",
        ),
        (
            "",
            "fn bad(pair: Pair) -> Text { for n in [1] { return take pair.answer }; text(\"\") catch _ => trap() }",
            "cannot move out of a borrowed parameter",
        ),
        (
            "impl Drop for Pair { fn drop(mut self) {} }",
            "fn bad(take pair: Pair) -> Text { for n in [1] { return take pair.answer }; text(\"\") catch _ => trap() }",
            "cannot partially move",
        ),
        (
            "",
            "fn bad(take pair: Pair) -> Text { for n in [1] { defer { let _ = pair.answer.str() }; return take pair.answer }; text(\"\") catch _ => trap() }",
            "protected traversal exit place",
        ),
    ] {
        reject(
            PRODUCER,
            &format!("struct Pair {{ answer: Text }}\n{declaration}\n{source}"),
            message,
        );
    }
}

#[test]
fn refill_stop_resume_and_native_traversal_modes() {
    let dir = project(PRODUCER, NATIVE);
    let root = dir.path();
    for command in ["check", "run", "build", "test"] {
        success(vero(root, &[command, "--manifest", "vero.toml"]));
    }
}

fn reject(producer: &str, main: &str, message: &str) -> serde_json::Value {
    let dir = project(producer, main);
    let out = vero(
        dir.path(),
        &[
            "check",
            "--manifest",
            "vero.toml",
            "--message-format",
            "json",
        ],
    );
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success(), "accepted: {main}\n{producer}");
    assert!(stderr.contains(message), "{message}: {stderr}");
    serde_json::from_str(stderr.lines().next().unwrap()).unwrap()
}

#[test]
fn a_visitor_alone_cannot_supply_a_pull_step() {
    reject(
        PRODUCER,
        r#"struct Visits {}
impl Each[int, ScanError] for Visits {
    fn each(self, visit) { if let .Stop = visit(1) { return } }
}
fn scan(mut visits: Visits) -> ! ScanError { for item? in mut visits {} }
fn main() {}"#,
        "unknown method next",
    );
}

#[test]
fn ranges_and_callback_inference_survive_generic_extraction() {
    let producer = format!(
        "{PRODUCER}\nimport std.collections.Each\n{}",
        r#"pub fn count[T](xs: some Each[T], p: (T) -> bool) -> int {
    var total = 0
    for n in xs { if p(n) { total += 1 } }
    total
}
"#
    );
    let dir = project(
        &producer,
        r#"import std.collections.{Control, Each}
import .source.count
struct Both {}
impl Each[int] for Both {
    fn each(self, visit) { if let .Stop = visit(1) { return } }
}
impl Each[bool] for Both {
    fn each(self, visit) { if let .Stop = visit(true) { return } }
}
fn try_count[T, E: Storable](xs: some Each[T, E], p: (T) -> bool) -> int ! E {
    var total = 0
    (for n in xs { if p(n) { total += 1 } })?
    total
}
fn stop(n: int) -> Control {
    assert(n == 9223372036854775807)
    .Stop
}
const fn sum(end: int) -> int {
    var total = 0
    for i in ..end { total += i }
    total
}
const SIX = sum(4)
fn end(mut calls: int) -> int { calls += 1; 4 }
fn fail_at(xs: some Each[int], mut visits: int) -> void ! int {
    for n in xs {
        defer { visits += 1 }
        if n == 2 { fail n }
    }
}
fn main() {
    assert(count(Both {}, |n: bool| n) == 1)
    var total = 0
    comptime for i in ..4 { total += i }
    assert(total == SIX)
    for n in ..=3 { total -= n }
    assert(total == 0)
    let values = [1, 2, 3]
    assert(count(p: |n| n > 1, xs: values) == 2)
    assert(count(p: |n| n > 1, xs: [0, 2, 3u8]) == 2)
    assert(count(p: |n| n > 1, xs: [3u8, 2, 0]) == 2)
    assert(count(p: |row| row[1] > 1, xs: [[0, 1], [2, 3u8]]) == 1)
    var calls = 0
    assert(count(p: |n| n > 1, xs: 1..end(mut calls)) == 2)
    assert(calls == 1)
    assert(count(p: |r| true, xs: [0..end(mut calls), 1..3]) == 2)
    assert(calls == 2)
    let Ok(2) = try_count(1..5, |n| n > 2) else { assert(false); return }
    (9223372036854775807..).each(stop)
    var visits = 0
    let Err(2) = fail_at(0.., mut visits) else { assert(false); return }
    assert(visits == 3)
    assert(count(..4, |n| n < 2) == 2)
    assert(count(4..1, |n| true) == 0)
    assert(count(1..=4, |n| true) == 4)
    assert(count(9223372036854775806..=9223372036854775807, |n| true) == 2)
    var seen = 0
    let found = (5..).find_map(|n| -> int? {
        seen += 1
        if n == 7 { return Some(n) }
        None
    })
    assert(seen == 3 and (found ?? 0) == 7)
    assert(not (0..0).any(|n| true) and (0..0).all(|n| false))
    assert((1..5).filter(|n| n > 1).all(|n| n >= 2))
    assert((1..5).map(|n| n * 2).any(|n| n == 6))
}"#,
    );
    success(vero(dir.path(), &["run", "--no-cache"]));
    let source = dir.path().join("app/main.vro");
    reject(
        &producer,
        r#"import .source.count
fn end(mut calls: int) -> int { calls += 1; 4 }
fn main() {
    var calls = 0
    let n = count(p: |x| { calls += x; true }, xs: 1..end(mut calls))
}"#,
        "V1004",
    );
    for (array, message) in [
        ("[0, 2, 3]", "cannot infer the type of closure parameter"),
        ("[0u8, 2u16, 3]", "expected u8, found u16"),
        ("[256, 2, 3u8]", "integer value is out of range"),
    ] {
        reject(
            &producer,
            &format!(
                "import .source.count\nfn main() {{ let n = count(p: |x| x > 1, xs: {array}) }}"
            ),
            message,
        );
    }
    for (rows, message) in [
        ("[[0], [1]]", "cannot infer the type of closure parameter"),
        (
            "[[next()], [1u8]]",
            "cannot infer the type of closure parameter",
        ),
        ("[[256], [1u8]]", "integer value is out of range"),
        ("[[0], [1u8, 2]]", "expected 2 array elements, found 1"),
    ] {
        reject(
            &producer,
            &format!(
                "import .source.count\nfn next() -> u8 {{ 0 }}\nfn main() {{ let n = count(p: |row| row[0] > 0, xs: {rows}) }}"
            ),
            message,
        );
    }
    reject(
        &producer,
        r#"import .source.count
fn main() {
    var byte: u8 = 3
    let n = count(p: |x| { byte += 1; true }, xs: [0, byte, 2])
}"#,
        "V1004",
    );
    let ambiguous = fs::read_to_string(&source)
        .unwrap()
        .replace("|n: bool| n", "|n| n == n");
    fs::write(source, ambiguous).unwrap();
    let out = vero(dir.path(), &["check", "--no-cache"]);
    assert!(!out.status.success());
    assert!(
        String::from_utf8_lossy(&out.stderr)
            .contains("cannot infer the type of closure parameter 'n'")
    );
}

#[test]
fn grouped_later_sources_keep_their_type_and_access_intent() {
    let dir = project(
        PRODUCER,
        r#"
import std.collections.{EachMut, EachTake}
fn change[T](mut xs: some EachMut[T], visit: (mut T) -> void) {
    for mut x in xs { visit(mut x) }
}
fn drain[T](take xs: some EachTake[T], visit: (take T) -> void) {
    for x in take xs { visit(take x) }
}
fn main() {
    var xs = [1, 2]
    change(visit: |mut x| { x += 1 }, xs: (mut ((xs))))
    var sum = 0
    drain(visit: |take x| { sum += x }, xs: take (xs))
    assert(sum == 5)
}"#,
    );
    success(vero(dir.path(), &["run", "--no-cache"]));
}

#[test]
fn iteration_bounds_supply_context_without_a_callback() {
    let producer = [
        PRODUCER,
        r#"
import std.collections.Each
pub fn cells[T, Row: Each[T]](rows: some Each[Row]) -> int {
    var total = 0
    for row in rows { for _ in row { total += 1 } }
    total
}
pub fn first[T: Copy + Storable](xs: some Each[T], fallback: T) -> T {
    for x in xs { return x }
    fallback
}
"#,
    ]
    .concat();
    let dir = project(
        &producer,
        r#"import .source.{cells, first}
import std.collections.Each
trait Measure {
    fn size[T, S: Each[T]](self, xs: S) -> int
}
struct Counter {}
impl Measure for Counter {
    fn size[T, S: Each[T]](self, xs: S) -> int {
        var total = 0
        for _ in xs { total += 1 }
        total
    }
}
fn via[M: Measure](m: M) -> int {
    m.size(1..4) + Measure.size(m, "x\ny".lines())
}
fn main() {
    assert(cells([[1, 2], [3, 4]]) == 4)
    assert(cells("abc\nd".bytes().lines()) == 4)
    assert(via(Counter {}) == 5)
    let byte: u8 = 9
    let x = first([byte], 0)
    assert(x.widen[int]() == 9)
}"#,
    );
    success(vero(dir.path(), &["run", "--no-cache"]));
    reject(
        &producer,
        "import .source.first\nfn bad(xs: Span[u8]) { let _ = first(xs, 256) }",
        "integer value is out of range",
    );
}

#[test]
fn discarded_traversal_points_to_the_loop_and_explains_propagation() {
    let visit = "fn bad() { let path = args(); for _? in path {} }";
    let diag = reject(
        PRODUCER,
        &format!("import std.env.args\n{visit}"),
        "for x in source { ... }?",
    );
    assert_eq!(diag["primary"]["col"], visit.rfind("path").unwrap() + 1);
    assert!(diag["message"].as_str().unwrap().contains("in mut cursor"));

    let pull = "fn bad(mut r: Reader) -> ! ScanError { for item in mut r {} }";
    let diag = reject(
        PRODUCER,
        &format!("import std.collections.Pull\n{pull}"),
        "fallible cursor requires `for x? in mut cursor`",
    );
    assert_eq!(diag["primary"]["col"], pull.rfind("r {}").unwrap() + 1);
    assert!(
        diag["message"].as_str().unwrap().contains("catch"),
        "{diag}"
    );

    for main in [
        "fn bad(mut r: Reader) { for mut item in r {} }",
        "fn bad(mut r: Reader) -> void ! ScanError { for mut item in r {} }",
        "fn bad(mut r: Reader) { let _ = for mut item in r {} }",
        "fn bad(mut r: Reader) { for mut item in r {}; return }",
    ] {
        let diag = reject(PRODUCER, main, "fallible traversal result must be used");
        assert_eq!(
            diag["primary"]["col"],
            main.find("for mut item").unwrap() + 1
        );
        let hint = diag["hint"].as_str().unwrap();
        assert!(hint.contains("}?") && hint.contains("catch"), "{diag}");
    }
}

#[test]
fn rejects_escape_overlap_discard_and_moves() {
    for (main, message) in [
        (
            "fn bad(mut r: Reader, mut saved: Span[u8]) { let _ = for mut item in r { saved = item } }",
            "cannot retain a view of 'item' in 'saved'",
        ),
        (
            "fn bad(mut r: Reader, mut saved: Span[u8]) -> bool ! ScanError { r.any(|item| { saved = item; true })? }",
            "cannot retain a view of 'item' in 'saved'",
        ),
        (
            "fn bad(mut r: Reader, backup: Span[u8]) -> Span[u8] from backup { let _ = for mut item in r { return item }; backup }",
            "view dependency",
        ),
        (
            "fn use_cb(f: (Span[u8]) -> void, item: Span[u8]) { f(item) }\nfn bad(mut r: Reader, mut saved: Span[u8]) { let _ = for mut item in r { use_cb(|line| { saved = line }, item) } }",
            "cannot retain a view of 'line' in 'saved'",
        ),
        (
            "fn bad(mut r: Reader) -> Option[Span[u8]] ! ScanError from r { find_map[Span[u8]](mut r, |item| Some(item))? }",
            "returned view would escape",
        ),
        (
            "fn bad(cb: (int) -> int) { let f = own || cb(1); let _ = f }",
            "owned closure cannot capture a scoped callable",
        ),
        (
            "fn bad() { var a = [1, 2]; for mut item in a { item += a[0] } }",
            "access conflicts with a live loan",
        ),
        (
            "struct Item { n: int }; fn bad() { let a = [Item { n: 1 }]; for item in a { let owned = take item } }",
            "cannot move out of a borrowed parameter",
        ),
        (
            "struct Item { n: int }; fn bad() { let a = [Item { n: 1 }]; for item in take a { break }; assert(a[0].n == 1) }",
            "moved",
        ),
        (
            "fn bad() { for mut i in 0..3 {} }",
            "missing EachMut traversal witness",
        ),
        (
            "fn bad() { let xs = 1..3; for i in take xs {} }",
            "missing EachTake traversal witness",
        ),
        (
            "fn bad(xs: Span[int]) { for x in take xs {} }",
            "missing EachTake traversal witness",
        ),
    ] {
        reject(PRODUCER, main, message);
    }
}

#[test]
fn each_take_drops_unvisited_drop_suffix_and_temporary_each_arrays() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = dir.path();
    fs::write(
        root.join("main.vro"),
        r#"
view struct Counter {
    cell: MutSpan[int],
    id: int,
}

impl Drop for Counter {
    fn drop(mut self) {
        self.cell[0] += 1
    }
}

fn counter(mut cell: Array[int, 1], id: int) -> Counter from cell {
    Counter { cell: cell.span_mut(), id: id }
}

struct OwnedToken {
    id: int,
}

impl Drop for OwnedToken {
    fn drop(mut self) {
        assert(self.id > 0)
    }
}

struct TakeError {
    failed: OwnedToken,
}

fn fail_with(take tok: OwnedToken) -> void ! TakeError {
    fail TakeError { failed: take tok }
}

fn early_fail() -> void ! TakeError {
    let items = [
        OwnedToken { id: 1 },
        OwnedToken { id: 2 },
        OwnedToken { id: 3 },
        OwnedToken { id: 4 },
    ]
    for item in take items {
        if item.id == 2 {
            fail_with(take item)?
        }
    }
}

fn main() {
    # 1. Early break on EachTake[Counter] drops visited items 1 and 2 in visit
    #    cleanup and unvisited suffix items 3 and 4 exactly once before exit.
    var c1 = [0]
    var c2 = [0]
    var c3 = [0]
    var c4 = [0]
    {
        let items = [
            counter(mut c1, 1),
            counter(mut c2, 2),
            counter(mut c3, 3),
            counter(mut c4, 4),
        ]
        var visited = 0
        for item in take items {
            visited += item.id
            if item.id == 2 {
                break
            }
        }
        assert(visited == 3)
        assert(c1[0] == 1)
        assert(c2[0] == 1)
        assert(c3[0] == 1)
        assert(c4[0] == 1)
    }
    assert(c1[0] == 1)
    assert(c2[0] == 1)
    assert(c3[0] == 1)
    assert(c4[0] == 1)

    # 2. Early labeled break keeps moved owned Drop item alive while dropping
    #    unvisited suffix items once.
    let kept = 'keep: loop {
        let items = [
            OwnedToken { id: 1 },
            OwnedToken { id: 2 },
            OwnedToken { id: 3 },
            OwnedToken { id: 4 },
        ]
        for item in take items {
            if item.id == 2 {
                break 'keep Some(take item)
            }
        }
        break 'keep None
    }
    let Some(taken) = take kept else { assert(false); return }
    assert(taken.id == 2)

    # 3. Full EachTake traversal drops every element exactly once.
    var f1 = [0]
    var f2 = [0]
    var f3 = [0]
    let full = [counter(mut f1, 1), counter(mut f2, 2), counter(mut f3, 3)]
    var seen = 0
    for item in take full {
        seen += item.id
    }
    assert(seen == 6)
    assert(f1[0] == 1)
    assert(f2[0] == 1)
    assert(f3[0] == 1)

    # 4. Pending ? exit preserves owned Drop error payload while dropping
    #    unvisited suffix items before returning.
    match early_fail() {
        Ok(_) => assert(false),
        Err(err) => assert(err.failed.id == 2),
    }

    # 5. Temporary array traversed by Each stays alive during visits and drops once after.
    var t1 = [0]
    var t2 = [0]
    var sum = 0
    for item in [counter(mut t1, 10), counter(mut t2, 20)] {
        sum += item.id
    }
    assert(sum == 30)
    assert(t1[0] == 1)
    assert(t2[0] == 1)
}
"#,
    )
    .unwrap();
    success(vero(root, &["check", "main.vro"]));
    success(vero(root, &["run", "main.vro"]));
}

#[test]
fn specialized_traversal_mlir_has_no_indirect_calls_or_heap_allocation() {
    let dir = project(PRODUCER, NATIVE);
    let root = dir.path();
    let manifest = root.join("vero.toml");
    let graph = vero::pkg::load(
        root,
        None,
        Some(&manifest),
        vero::pkg::Target::host(),
        vero::pkg::Mode::Compile,
    )
    .unwrap();
    let mut sources = vero::diag::SourceMap::default();
    let hir = vero::hir::build(&graph, &mut sources).unwrap();
    let checked = vero::checked::check_package(&hir, &graph).unwrap();
    let mlir = vero::backend::emit_mlir(&checked, &sources).unwrap();
    assert!(
        mlir.contains("llvm.call @vero_fn_"),
        "expected specialized direct function calls in MLIR"
    );
    assert!(
        !mlir.contains("llvm.call %"),
        "specialized traversal must not emit indirect virtual calls:\n{mlir}"
    );
    for alloc in ["malloc", "calloc", "realloc", "__vero_alloc"] {
        assert!(
            !mlir.contains(alloc),
            "specialized traversal must not emit heap allocation ({alloc})"
        );
    }
}

#[test]
fn deferred_visit_allows_more_and_runs_previously_registered_cleanup() {
    let dir = project(
        PRODUCER,
        r#"fn finish(mut log: int, visit: (int) -> Control) {
    defer { log = log * 10 + 2 }
    defer { if let .More = visit(1) { log = log * 10 + 1 } }
}
fn main() {
    var log = 0
    finish(mut log, |n| .Stop)
    assert(log == 2)
    finish(mut log, |n| .More)
    assert(log == 212)
}"#,
    );
    success(vero(dir.path(), &["check"]));
    success(vero(dir.path(), &["run"]));
}

#[test]
fn adapters_forward_stop_through_loops_and_scoped_callbacks() {
    let producer = format!(
        "{PRODUCER}\n{}",
        r#"
pub fn even(mut r: Reader, visit: (u8) -> Control) -> ! ScanError {
    for mut item in r {
        if item[0] % 2 == 0 {
            if let .Stop = visit(item[0]) { break }
        }
    }?
}

pub fn until_stop(mut r: Reader, visit: (u8) -> Control) -> ! ScanError {
    for mut item in r {
        if item[0] == 0 { fail .Refused }
        if let .Stop = visit(item[0]) { return }
    }?
    fail .Refused
}

pub fn relay(visit: (int) -> Control) -> Control {
    visit(7)
}
"#
    );
    let dir = project(
        &producer,
        r#"
import .source.{even, relay, until_stop}
import std.collections.{Each, Control}

fn selected(xs: some Each[int], visit: (int) -> Control) {
    xs.each(|n| if n < 2 { .More } else { visit(n) })
}

fn named(xs: some Each[int], visit: (int) -> Control) {
    let step = |n: int| visit(n + 1)
    if let .Stop = step(0) { return }
    let filtered = |n: int| if n < 2 { .More } else { step(n) }
    let relay = |n: int| filtered(n)
    xs.each(relay)
}

fn nested(xs: some Each[int], visit: (int) -> Control) {
    for n in xs {
        for m in xs {
            if let .Stop = visit(n + m) { return }
        }
    }
    assert(false)
}

fn offer(visit: (int) -> Control) -> Control {
    relay(|n| visit(n + 1))
}

fn offer_named(visit: (int) -> Control) -> Control {
    let bump = |n: int| visit(n + 1)
    relay(bump)
}

fn main() {
    var reader = Reader.new()
    var total = 0
    let .Ok(()) = even(mut reader, |n| { total += n.widen[int](); .Stop }) else {
        assert(false); return
    }
    assert(total == 2 and reader.fills() == 1 and reader.cleanups() == 1)
    let .Err(.Refused) = even(mut reader, |n| { total += n.widen[int](); .More }) else {
        assert(false); return
    }
    assert(total == 6 and reader.fills() == 2 and reader.cleanups() == 2)
    var fresh = Reader.new()
    let .Ok(()) = until_stop(mut fresh, |n| .Stop) else { assert(false); return }
    assert(fresh.fills() == 1 and fresh.cleanups() == 1)
    let .Err(.Refused) = until_stop(mut fresh, |n| .More) else { assert(false); return }
    assert(fresh.fills() == 2 and fresh.cleanups() == 2)
    var trace = 0
    named(0..5, |n| { trace = trace * 10 + n; if n == 3 { .Stop } else { .More } })
    assert(trace == 13)
    named(0..5, |n| { trace = trace * 10 + n; .Stop })
    assert(trace == 131)
    nested(1..3, |n| { assert(n == 2); .Stop })
    selected(0..10, |n| { total += n; .Stop })
    assert(total == 8)
    let .Stop = offer(|n| { total += n; .Stop }) else { assert(false); return }
    assert(total == 16)
    let .Stop = offer_named(|n| { total += n; .Stop }) else { assert(false); return }
    assert(total == 24)
}
"#,
    );
    success(vero(dir.path(), &["run", "--manifest", "vero.toml"]));
}

#[test]
fn adapters_cannot_erase_or_resume_a_stopped_visit() {
    let producer = format!(
        "{PRODUCER}\n{}",
        r#"
pub fn relay(visit: (int) -> Control) -> Control { visit(7) }
pub fn discard[R](callback: (int) -> R) { let _ = callback(1) }
"#
    );
    for (body, message) in [
        (
            "xs.each(|n| { if let .Stop = visit(n) { return .More }; .More })",
            "after .Stop",
        ),
        (
            "xs.each(|n| { let _ = visit(n); .More })",
            "visit result cannot be ignored",
        ),
        ("xs.each(|n| visit(n)); fail .Refused", "after .Stop"),
        (
            "defer { xs.each(|n| visit(n)) }; xs.each(|n| visit(n))",
            "after .Stop",
        ),
        (
            "for n in xs { for m in xs { if let .Stop = visit(m) { break } } }",
            "after .Stop",
        ),
        (
            "for n in xs { if let .Stop = visit(n) { continue } }",
            "after .Stop",
        ),
        (
            "for n in xs { if let .Stop = visit(n) { break } }; print(1) catch _ => assert(false)",
            "after .Stop",
        ),
        (
            "for n in xs { if let .Stop = visit(n) { fail .Refused } }",
            "after .Stop",
        ),
        (
            "for n in xs { if n == 0 { return }; if let .Stop = visit(n) { break } }; print(1) catch _ => assert(false)",
            "after .Stop",
        ),
        (
            "for n in xs { if n == 0 { if let .Stop = visit(n) { return } } else { if let .Stop = visit(n) { break } } }; print(1) catch _ => assert(false)",
            "after .Stop",
        ),
        (
            "let step = |n: int| visit(n); discard(step)",
            "declared to return Control",
        ),
        (
            "let step = |n: int| visit(n); xs.each(step); fail .Refused",
            "after .Stop",
        ),
        (
            "let step = |n: int| visit(n); let wrap = |n: int| step(n); let _ = wrap(1)",
            "visit result cannot be ignored",
        ),
        (
            "let step = |n: int| visit(n); let wrap = |n: int| step(n); if let .Stop = wrap(1) { return }; let _ = step(2)",
            "visit result cannot be ignored",
        ),
        (
            "let hide = |n: int| { if let .Stop = visit(n) { return } }; hide(1)",
            "adapter must return Control",
        ),
        (
            "if let .Stop = visit(1) { let step = |n: int| visit(n); return }",
            "cannot form an adapter after .Stop",
        ),
        (
            "let step = |n: int| visit(n); defer { if let .Stop = step(2) {} }; if let .Stop = step(1) { return }",
            "after .Stop",
        ),
        ("discard(visit)", "declared to return Control"),
        ("discard(|n| visit(n))", "declared to return Control"),
        (
            "let _ = relay(|n| visit(n))",
            "visit result cannot be ignored",
        ),
        (
            "var seen = false; if let .Stop = relay(|n| { seen = true; visit(n) }) { return }; if seen { let _ = visit(1) }",
            "visit result cannot be ignored",
        ),
    ] {
        let main = format!(
            r#"
import .source.{{relay, discard}}
import std.collections.{{Each, Control}}
fn bad(xs: some Each[int], visit: (int) -> Control) -> ! ScanError {{
    {body}
}}
fn main() {{}}
"#
        );
        let diagnostic = reject(&producer, &main, message);
        assert_eq!(diagnostic["code"], "V1012");
    }
}

#[test]
fn forwarding_loops_resume_the_saved_control_after_cleanup() {
    let producer = format!(
        "{PRODUCER}\n{}",
        r#"import std.collections.Each
pub fn pairs(xs: some Each[int], mut cleanups: int, visit: (int) -> Control) -> Control {
    defer { cleanups += 1 }
    for n in xs {
        for m in xs {
            let decision = visit(n + m)
            if n == m {
                if let .Stop = decision { return .Stop }
            } else {
                if let .Stop = decision { return decision }
            }
        }
    }
    .More
}"#
    );
    let dir = project(
        &producer,
        r#"import .source.pairs
fn main() {
    var calls = 0
    var cleanups = 0
    let .Stop = pairs(1..3, mut cleanups, |n| {
        calls += 1
        if n == 3 { .Stop } else { .More }
    }) else { assert(false); return }
    assert(calls == 2 and cleanups == 1)
    let .More = pairs(1..3, mut cleanups, |n| { calls += 1; .More }) else {
        assert(false); return
    }
    assert(calls == 6 and cleanups == 2)
    let .Stop = pairs(1..3, mut cleanups, |n| .Stop) else { assert(false); return }
    assert(cleanups == 3)
}"#,
    );
    success(vero(dir.path(), &["run"]));

    for (exit, message) in [
        ("return .More", "after .Stop"),
        ("return visit(n)", "after .Stop"),
    ] {
        let main = format!(
            r#"import std.collections.{{Control, Each}}
fn wrong(xs: some Each[int], visit: (int) -> Control) -> Control {{
    for n in xs {{
        if let .Stop = visit(n) {{ {exit} }}
    }}
    .More
}}
fn main() {{}}"#
        );
        let diag = reject(PRODUCER, &main, message);
        assert_eq!(diag["primary"]["line"], 5, "{diag}");
    }
}

#[test]
fn forwarding_control_keeps_the_stop_obligation_during_cleanup() {
    let helper = r#"fn advance(mut r: Reader) { let _ = find(mut r, 3) }"#;
    let dir = project(
        PRODUCER,
        &format!(
            r#"{helper}
fn produce(mut r: Reader, visit: (int) -> Control) {{
    if let .Stop = visit(1) {{ return }}
    defer {{ advance(mut r) }}
}}"#
        ),
    );
    success(vero(dir.path(), &["check"]));
    let diag = reject(
        PRODUCER,
        &format!(
            r#"{helper}
fn forward(mut r: Reader, visit: (int) -> Control) -> Control {{
    defer {{ advance(mut r) }}
    visit(1)
}}"#
        ),
        "check the visit result",
    );
    assert_eq!(diag["primary"]["line"], 4, "{diag}");
    let diag = reject(
        PRODUCER,
        &format!(
            r#"{helper}
fn forward(mut r: Reader, visit: (int) -> Control) -> Control {{
    defer {{ advance(mut r) }}
    for n in 0..3 {{ if let .Stop = visit(n) {{ return .Stop }} }}
    .More
}}"#
        ),
        "cleanup may advance a stream after .Stop",
    );
    assert_eq!(diag["primary"]["line"], 4, "{diag}");
}

#[test]
fn stopped_visit_checks_accessor_resumption_not_acquisition() {
    let producer = format!(
        "{PRODUCER}\n{}",
        r#"
pub struct Slot { n: int }
impl Slot {
    pub fn new() -> Slot { Slot { n: 1 } }
    pub accessor always current(mut self, finish: () -> void) -> mut int {
        finish()
        yield mut self.n
    }
    pub accessor forwarded(mut self, finish: () -> void) -> mut int {
        with mut n = self.current(finish) { yield mut n }
    }
}
"#
    );
    let main = r#"import .source.Slot
fn produce(mut s: Slot, visit: (mut int) -> Control, finish: () -> void) {
    if let mut n = s.forwarded(finish) {
        if let .Stop = visit(mut n) { return }
    }
}
fn main() {
    var s = Slot.new()
    var reader = Reader.new()
    produce(mut s, |mut n| .Stop, || { let _ = find(mut reader, 1) })
    assert(reader.fills() == 1)
}"#;
    let dir = project(&producer, main);
    let root = dir.path();
    success(vero(root, &["run", "--no-cache"]));
    success(vero(root, &["check"]));

    // Only a dependency body changes. The forwarded signature stays the same.
    let late = producer.replace("        finish()", "        defer finish()");
    fs::write(root.join("app/source/reader.vro"), &late).unwrap();
    let out = vero(root, &["check", "--message-format", "json"]);
    assert!(!out.status.success());
    let diag: serde_json::Value = serde_json::from_slice(&out.stderr).unwrap();
    assert_eq!(diag["code"], "V1012", "{diag}");
    assert_eq!(diag["primary"]["line"], 4, "{diag}");
    let message = "accessor cleanup may advance a stream after .Stop";
    assert_eq!(diag["message"], message);

    let direct = main.replace("if let mut n = s.forwarded", "with mut n = s.current");
    let after = producer.replace(
        "finish()\n        yield mut self.n",
        "yield mut self.n\n        defer finish()",
    );
    reject(&after, &direct, message);
    let pending = r#"import .source.Slot
fn forward(mut s: Slot, visit: (mut int) -> Control, finish: () -> void) -> Control {
    with mut n = s.current(finish) { return visit(mut n) }
}
fn main() {}"#;
    success(vero(project(&producer, pending).path(), &["check"]));
    reject(&late, pending, message);

    // An exit from the miss branch has no suspended projection to resume.
    let miss = main
        .replace(
            "s.forwarded(finish) {",
            "s.forwarded(finish) { n += 1 } else {",
        )
        .replace("visit(mut n)", "visit(mut fallback)")
        .replace("    if let mut n", "    var fallback = 0\n    if let mut n");
    success(vero(project(&late, &miss).path(), &["check"]));
}

#[test]
fn stopped_cleanup_checks_every_branch_of_an_immutable_pointer() {
    let producer = format!(
        "{PRODUCER}\n{}",
        r#"pub fn record(mut r: Reader) { r.cleanups += 1 }
pub fn twice(mut r: Reader) { r.cleanups += 2 }
pub fn advance(mut r: Reader) { let _ = find(mut r, 3) }"#
    );
    let main = r#"import .source.{record, twice, advance}
fn finish(mut r: Reader, mode: int, unknown: fn(mut Reader) -> void, visit: (int) -> Control) {
    let pair: fn(mut Reader) -> void = if mode == 0 { record } else { twice }
    let chosen: fn(mut Reader) -> void = match mode { 2 => record, _ => pair }
    let cleanup = chosen
    defer { cleanup(mut r) }
    if let .Stop = visit(1) { return }
}
fn main() {
    var r = Reader.new()
    finish(mut r, 0, advance, |n| .Stop)
    assert(r.cleanups() == 1)
    finish(mut r, 1, advance, |n| .Stop)
    assert(r.cleanups() == 3)
    finish(mut r, 2, advance, |n| .Stop)
    assert(r.cleanups() == 4 and r.fills() == 0)
}"#;
    let dir = project(&producer, main);
    success(vero(dir.path(), &["run", "--no-cache"]));
    for bad in [
        main.replace("{ record }", "{ advance }"),
        main.replace("{ twice }", "{ unknown }"),
        main.replace("2 => record", "2 => advance"),
        main.replace("_ => pair", "_ => unknown"),
    ] {
        let diag = reject(&producer, &bad, "cleanup may advance a stream after .Stop");
        assert_eq!(diag["primary"]["line"], 7, "{diag}");
    }
}

#[test]
fn consumer_reports_after_cleanup_without_forwarding_a_stop() {
    let producer = format!(
        "{PRODUCER}\n{}",
        r#"pub fn search(mut r: Reader, accept: (u8) -> bool, report: (int) -> void) -> bool ! int {
    defer { report(r.cleanups()) }
    for mut item in r {
        if accept(item[0]) { return true }
        if item[0] == 2 { fail 2 }
    } catch _ => fail 3
    false
}"#
    );
    let caller = r#"import .source.search
fn main() {
    # The consumer can report after the producer has finished, including
    # on a saved body exit and on an error from the producer itself.
    var rows = Reader.new()
    var log = 0
    let Ok(true) = search(mut rows, |n| n == 1, |n| { log = log * 10 + n }) else { assert(false); return }
    let Err(2) = search(mut rows, |n| false, |n| { log = log * 10 + n }) else { assert(false); return }
    var seen = 0
    let Err(3) = search(mut rows, |n| {
        seen = seen * 10 + n.widen[int]()
        false
    }, |n| { log = log * 10 + n }) else { assert(false); return }
    assert(seen == 34)
    assert(log == 123)
}"#;
    let dir = project(&producer, caller);
    success(vero(dir.path(), &["run", "--no-cache"]));

    // Even a scalar-only hook is unresolved while forwarding a visitor.
    let forward = r#"fn forward(mut r: Reader, report: (int) -> void, visit: (u8) -> Control) -> ! ScanError {
    defer { report(r.cleanups()) }
    for mut item in r {
        if let .Stop = visit(item[0]) { return }
    }?
}"#;
    reject(
        &producer,
        forward,
        "cleanup may advance a stream after .Stop",
    );
    reject(
        &producer,
        &caller.replace(
            "|n| { log = log * 10 + n }",
            "|_| { let _ = find(mut rows, 3) }",
        ),
        "conflicts with a live loan",
    );
}

#[test]
fn stopped_cleanup_requires_a_proven_non_advancing_target() {
    let producer = format!(
        "{PRODUCER}\n{}",
        r#"pub fn record(mut r: Reader) { r.cleanups += 1 }
pub fn advance(mut r: Reader) { let _ = find(mut r, 3) }
pub fn invoke(mut r: Reader, hook: (mut Reader) -> void) { hook(mut r) }"#
    );
    let known = r#"import .source.{record, advance}
fn finish(mut r: Reader, visit: (int) -> Control) {
    let target: fn(mut Reader) -> void = record
    let cleanup = target
    defer { cleanup(mut r) }
    if let .Stop = visit(1) { return }
}
fn more_only(mut r: Reader, action: (mut Reader) -> void, visit: (int) -> Control) {
    if let .Stop = visit(1) { return }
    defer { action(mut r) }
}
fn main() {
    var r = Reader.new()
    finish(mut r, |n| .Stop)
    more_only(mut r, advance, |n| .Stop)
    assert(r.cleanups() == 1 and r.fills() == 0)
    more_only(mut r, advance, |n| .More)
    assert(r.fills() == 2)
}"#;
    let dir = project(&producer, known);
    success(vero(dir.path(), &["run", "--no-cache"]));
    let message = "cleanup may advance a stream after .Stop";
    reject(&producer, &known.replace("= record", "= advance"), message);
    reject(
        &producer,
        &known.replace(
            "let cleanup = target",
            "var cleanup = target; cleanup = advance",
        ),
        message,
    );
    for (generic, ty, call) in [
        ("", "(mut Reader) -> void", "hook(mut r)"),
        ("", "fn(mut Reader) -> void", "hook(mut r)"),
        ("", "(mut Reader) -> void", "invoke(mut r, hook)"),
        ("[C: Cleanup]", "C", "hook.run(mut r)"),
        ("", "dyn Cleanup", "hook.run(mut r)"),
    ] {
        let source = format!(
            r#"import .source.invoke
trait Cleanup {{ fn run(self, mut r: Reader) }}
fn finish{generic}(mut r: Reader, hook: {ty}, visit: (int) -> Control) {{
    defer {{ {call} }}
    if let .Stop = visit(1) {{ return }}
}}"#
        );
        let diag = reject(&producer, &source, message);
        assert_eq!(diag["primary"]["line"], 5, "{diag}");
        let forwarded = source
            .replace("-> Control) {", "-> Control) -> Control {")
            .replace("if let .Stop = visit(1) { return }", "visit(1)");
        reject(&producer, &forwarded, "check the visit result");
    }
}

#[test]
fn visit_protocol_joins_equivalent_expression_paths_before_the_limit() {
    // Each conditional has two runtime outcomes but leaves the same protocol
    // state. The callback's More and Stop outcomes must still stay distinct.
    let fields = (0..14)
        .map(|i| format!("if flags[{i}] {{ {i} }} else {{ 0 }}"))
        .collect::<Vec<_>>()
        .join(", ");
    let producer = format!(
        "{PRODUCER}\npub fn emit(flags: Array[bool, 14], visit: (int) -> Control) {{
    let row: Array[int, 14] = [{fields}]
    if let .Stop = visit(row[13]) {{ return }}
}}"
    );
    let main =
        "import .source.emit\nfn main() { emit([true; 14], |n| { assert(n == 13); .Stop }) }";
    let dir = project(&producer, main);
    success(vero(dir.path(), &["run"]));
    let bad = producer.replace(
        "visit(row[13]) { return }",
        "visit(row[13]) { if let .Stop = visit(0) { return } }",
    );
    reject(&bad, main, "after .Stop");
}

#[test]
fn visit_path_limit_reports_the_producer_not_the_builtin_control_type() {
    // Unlike the array elements above, these bindings keep distinct facts.
    let choices = (0..13)
        .map(|i| format!("let b{i} = if flags[{i}] {{ true }} else {{ false }}\n"))
        .collect::<String>();
    let producer = format!(
        "{PRODUCER}\nfn emit(flags: Array[bool, 13], visit: (int) -> Control) {{
{choices}    if let .Stop = visit(1) {{ return }}
}}"
    );
    let diag = reject(
        &producer,
        "fn main() {}",
        "visit protocol analysis exceeded its path limit",
    );
    assert_eq!(diag["code"], "V1012");
    assert!(
        diag["primary"]["file"]
            .as_str()
            .unwrap()
            .ends_with("reader.vro")
    );
    assert_eq!(diag["primary"]["line"], PRODUCER.lines().count() + 2);
}

#[test]
fn rejects_stop_contract_violations_without_native_execution() {
    for (body, message) in [
        ("visit(1)", "visit result cannot be ignored"),
        (
            "defer { if let .Stop = visit(1) { advance() } }",
            "after .Stop",
        ),
        (
            "defer { var pos = 0; if let .Stop = decision(visit) { pos += 1 } }",
            "after .Stop",
        ),
        (
            "if let .Stop = visit(1) { if let .Stop = visit(2) { return } }",
            "after .Stop",
        ),
        ("if let .Stop = visit(1) { fail .Refused }", "after .Stop"),
        (
            "var pos = 0; if let .Stop = visit(1) { pos += 1; return }",
            "after .Stop",
        ),
        (
            "if let .Stop = visit(1) { advance(); return }",
            "after .Stop",
        ),
        (
            "if let .Stop = visit(1) { defer { advance() }; return }",
            "after .Stop",
        ),
        (
            "loop { if let .Stop = visit(1) { continue }; break }",
            "after .Stop",
        ),
        ("step(visit)?; advance()", "after .Stop"),
        ("if let .Stop = visit(1) { loop {} }", "after .Stop"),
        ("if let .Stop = visit(1) { step(visit)? }", "after .Stop"),
        (
            "step(visit)?; if let .Stop = visit(2) { return }",
            "after .Stop",
        ),
        (
            "let decision = decision(visit); step(visit)?; if let .Stop = decision { return }",
            "check the visit result",
        ),
        (
            "defer { let _ = step(visit) }; if let .Stop = visit(1) { return }",
            "after .Stop",
        ),
        (
            "let b = Boxed { v: 1 }; if let x = b.peek(visit) { let _ = x }",
            "pass visit directly",
        ),
    ] {
        reject(
            PRODUCER,
            &format!(
                r#"
struct Boxed {{ v: int }}
impl Boxed {{
    accessor peek(self, cb: (int) -> Control) -> read int {{
        yield self.v
    }}
}}
fn advance() {{}}
fn decision(visit: (int) -> Control) -> Control {{ visit(1) }}
fn step(visit: (int) -> Control) -> void ! ScanError {{ if let .Stop = decision(visit) {{ return }} }}
fn broken(visit: (int) -> Control) -> void ! ScanError {{ {body}; return }}
"#
            ),
            message,
        );
    }
}

#[test]
fn custom_cursor_cleanup_isolates_advancement_through_access_and_regions() {
    let producer = format!(
        "{PRODUCER}\n{}",
        r##"
pub view struct Input { pub rest: Str }
pub view struct Records {
    pub input: Input,
    visits: int,
    scans: int,
    region data { input }
    region metrics { visits, scans }
}
pub enum SettingError { MissingEquals, EmptyName }

fn next_line(mut rest: Str) -> Str? from value rest {
    if rest.is_empty() { return None }
    if let Some((head, tail)) = rest.split_once("\n") {
        rest = tail
        return Some(head)
    }
    let last = rest
    rest = ""
    Some(last)
}

fn significant(mut rest: Str) -> Str? from value rest {
    while let Some(line) = next_line(mut rest) {
        let text = line.trim()
        if not text.is_empty() and not text.starts_with("#") {
            return Some(text)
        }
    }
    None
}

impl Records {
    pub fn new(text: Str) -> Records from value text {
        Records { input: Input { rest: text }, visits: 0, scans: 0 }
    }
    pub fn visits(read(metrics) self) -> int { self.visits }
    pub fn scans(read(metrics) self) -> int { self.scans }
    pub fn next(mut(data) self) -> Str? from value self.input.rest {
        significant(mut self.input.rest)
    }
    pub fn setting(mut(data) self) -> (Str, Str)? ! SettingError from value self.input.rest {
        var trial = self.input.rest
        let line = significant(mut trial) ?? return None
        if line.starts_with("[") and line.ends_with("]") { return None }
        let (key, value) = line.split_once("=") ?? fail .MissingEquals
        let name = key.trim()
        if name.is_empty() { fail .EmptyName }
        self.input.rest = trial
        Some((name, value.trim()))
    }
    pub fn finish(mut(metrics) self, count: int) {
        self.visits += count
        self.scans += 1
    }
}

pub trait Source {
    type Item
    fn pull(mut self) -> Self.Item? from self
}

impl Source for Input {
    type Item = Str
    fn pull(mut self) -> Str? from self { significant(mut self.rest) }
}

pub fn seek[S: Source](mut source: S, matches: (S.Item) -> bool, finish: (int) -> void) -> bool {
    var count = 0
    defer { finish(count) }
    while let Some(item) = source.pull() {
        count += 1
        if matches(item) { return true }
    }
    false
}
"##
    );

    let main = r##"import .source.{Records, SettingError, seek}

fn visit_marker(mut rows: Records, marker: Str) -> bool {
    var count = 0
    defer { rows.finish(count) }
    for row in mut rows {
        count += 1
        if row == marker { return true }
    }
    false
}

fn seek_marker(mut rows: Records, marker: Str) -> bool {
    seek(mut rows.input, |row| row == marker, |count| rows.finish(count))
}

fn check_resume(skip_to: (mut Records, Str) -> bool) {
    let owner = text("# header\n[dev]\nport=80\n[prod]\nport = 443\n[empty]\n") catch _ => trap()
    var rows = Records.new(owner.str())
    assert(skip_to(mut rows, "[prod]"))
    assert(rows.visits() == 3 and rows.scans() == 1)
    let Ok(Some((k, v))) = rows.setting() else { assert(false); return }
    assert(k == "port" and v == "443")
    assert(skip_to(mut rows, "[empty]"))
    assert(rows.visits() == 4 and rows.scans() == 2)
    let Ok(None) = rows.setting() else { assert(false); return }
}

fn check_reader() -> ! ScanError {
    # Gate 1 refillable Reader: defer scrubs consumed byte and tracks cleanups.
    var reader = Reader.new()
    var seen: u8 = 0
    for mut item in reader {
        seen = item[0]
        break
    }?
    assert(seen == 1 and reader.cleanups() == 1 and reader.fills() == 1)
    assert(find(mut reader, 2)? == Some(2))
    assert(reader.cleanups() == 2 and reader.fills() == 1)
}

fn main() {
    let Ok(()) = check_reader() else { assert(false); return }

    # Custom cursor with regional metrics cleanup and exact resumption.
    check_resume(visit_marker)
    check_resume(seek_marker)

    # Malformed settings report typed errors without consuming the cursor line.
    var bad = Records.new("not a setting\n =bad\nok = yes\n")
    let Err(.MissingEquals) = bad.setting() else { assert(false); return }
    assert((bad.next() ?? "") == "not a setting")
    let Err(.EmptyName) = bad.setting() else { assert(false); return }
    assert((bad.next() ?? "") == "=bad")
    let Ok(Some((k, v))) = bad.setting() else { assert(false); return }
    assert(k == "ok" and v == "yes")
}
"##;
    let dir = project(&producer, main);
    success(vero(dir.path(), &["check", "--no-cache"]));
    success(vero(dir.path(), &["run", "--no-cache"]));

    // A metrics-only cleanup helper cannot advance the input region.
    let bad_metrics_producer = producer.replace(
        "self.visits += count\n        self.scans += 1",
        "self.visits += count\n        let _ = self.next()",
    );
    let diag = reject(&bad_metrics_producer, main, "region");
    assert_eq!(diag["code"], "V1003", "{diag}");

    // A seek cleanup callback cannot advance the exclusively borrowed input.
    let bad_seek_main = main.replace("|count| rows.finish(count)", "|_| { let _ = rows.next() }");
    let diag = reject(&producer, &bad_seek_main, "conflicts with a live loan");
    assert_eq!(diag["code"], "V1004", "{diag}");
}

#[test]
fn pull_impl_without_inherent_next_works_in_for_and_field_place() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = dir.path();
    fs::write(
        root.join("vero.toml"),
        "[package]\nname = 'pull_trait'\nentry = 'src'\n",
    )
    .unwrap();
    fs::create_dir_all(root.join("src")).unwrap();
    fs::write(
        root.join("src/main.vro"),
        r#"
import std.collections.Pull
struct Counter { n: int, limit: int }
impl Pull[int] for Counter {
    fn next(mut self) -> int? {
        if self.n >= self.limit { return None }
        self.n += 1
        Some(self.n)
    }
}
struct Holder { cursor: Counter }
fn main() {
    var c = Counter { n: 0, limit: 4 }
    assert((c.next() ?? 0) == 1)
    var sum = 0
    for x in mut c { sum += x }
    assert(sum == 9)

    var h = Holder { cursor: Counter { n: 0, limit: 3 } }
    var hsum = 0
    for x in mut h.cursor { hsum += x }
    assert(hsum == 6)
}
"#,
    )
    .unwrap();
    success(vero(root, &["run"]));
}

#[test]
fn pull_adapter_match_does_not_pin_callback_captures() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = dir.path();
    fs::write(
        root.join("vero.toml"),
        "[package]\nname = 'pull_loan'\nentry = 'src'\n",
    )
    .unwrap();
    fs::create_dir_all(root.join("src")).unwrap();
    let ok = r#"
import std.collections.Pull
struct BufCursor { data: Array[u8, 4], done: bool }
impl Pull[Span[u8]] for BufCursor {
    fn next(mut self) -> Span[u8]? {
        if self.done { return None }
        self.done = true
        Some(self.data.span())
    }
}
fn pick(mut c: BufCursor, min_arr: Array[u8, 1]) -> Span[u8]? from c {
    c.filter(|s| s.len() >= min_arr.len()).find(|_| true)
}
fn main() {
    var needle = [1u8, 2u8]
    var c = BufCursor { data: [10u8, 20u8, 30u8, 40u8], done: false }
    let Some(hit) = c.filter(|s| s.len() >= needle.len()).find(|_| true) else { assert(false); return }
    needle[0] = 9u8
    assert(hit[0] == 10u8 and needle[0] == 9u8)
    var c2 = BufCursor { data: [5u8, 6u8, 7u8, 8u8], done: false }
    let min_arr = [1u8]
    let Some(hit2) = pick(mut c2, min_arr) else { assert(false); return }
    assert(hit2[0] == 5u8)
}
"#;
    fs::write(root.join("src/main.vro"), ok).unwrap();
    success(vero(root, &["run"]));

    // Advancing the cursor while the match is live must still be rejected.
    let bad = ok.replace(
        "assert(hit[0] == 10u8 and needle[0] == 9u8)",
        "let _ = c.next()\n    assert(hit[0] == 10u8 and needle[0] == 9u8)",
    );
    fs::write(root.join("src/main.vro"), bad).unwrap();
    let out = vero(root, &["check", "--message-format", "json"]);
    assert!(!out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("V1004"), "{stderr}");
}
