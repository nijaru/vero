use serde_json::Value;
use std::fs;
use std::path::Path;
use std::process::{Command, Output};
use vero::util::TempDir;

fn temp() -> TempDir {
    TempDir::new(&std::env::temp_dir()).unwrap()
}

fn write(root: &Path, file: &str, source: &str) {
    let path = root.join(file);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, source).unwrap();
}

fn cli(root: &Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_vero"));
    command.current_dir(root).env_remove("VERO_FAIL_SPAWN_AT");
    command
}

fn vero(root: &Path, args: &[&str]) -> Output {
    cli(root).args(args).output().unwrap()
}

fn success(out: Output) {
    assert!(
        out.status.success() && out.stderr.is_empty(),
        "{out:?}\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

fn check_run(root: &Path, source: &str) {
    write(root, "main.vro", source);
    success(vero(root, &["check", "main.vro"]));
    success(vero(root, &["run", "main.vro"]));
}

// Check only; neither parser errors nor unsupported compiler routes count as
// ownership rejections. Check the diagnostic's file and causal source line.
fn reject(root: &Path, target: &[&str], file: &str, site: &str, messages: &[&str]) {
    let out = cli(root)
        .arg("check")
        .args(target)
        .args(["--message-format", "json"])
        .output()
        .unwrap();
    assert!(!out.status.success(), "accepted {file}: {site}");
    let file = root.join(file).canonicalize().unwrap();
    let source = fs::read_to_string(&file).unwrap();
    let lines = source
        .lines()
        .enumerate()
        .filter_map(|(line, text)| text.contains(site).then_some(line as u64 + 1))
        .collect::<Vec<_>>();
    assert_eq!(
        lines.len(),
        1,
        "ambiguous diagnostic site {site} in {file:?}"
    );
    let stderr = String::from_utf8_lossy(&out.stderr);
    let matches = stderr.lines().any(|line| {
        let diagnostic: Value = serde_json::from_str(line).unwrap();
        let message = diagnostic["message"].as_str().unwrap();
        diagnostic["class"] == "invalid_source"
            && diagnostic["primary"]["file"].as_str() == file.to_str()
            && diagnostic["primary"]["line"] == lines[0]
            && messages.iter().any(|expected| message.contains(expected))
    });
    assert!(
        matches,
        "expected {messages:?} at {file:?}:{}\n{stderr}",
        lines[0]
    );
}

fn reject_source(root: &Path, source: &str, site: &str, messages: &[&str]) {
    write(root, "bad.vro", source);
    reject(root, &["bad.vro"], "bad.vro", site, messages);
}

const LEDGER: &str = r#"
struct Ledger {
    balance: int,
    limit: int,
    events: int,

    region accounting { balance }
    region policy { limit }
    region audit { events }
}

impl Ledger {
    fn charge(mut(accounting) read(policy) self) {
        if self.balance < self.limit {
            self.balance += 1
        }
    }

    fn record(mut(audit) self) {
        self.events += 1
    }
}
"#;

const EXACT_PAIR: &str = r#"
fn process(mut ledger: Ledger) -> void ! SpawnError {
    scope s {
        s.spawn(|| { ledger.charge() })?;
        s.spawn(|| { ledger.record() })?;
    }
}
"#;

const LEDGER_HELPERS: &str = r#"
impl Ledger {
    fn ceiling(read(policy) self) -> int { return self.limit }
    fn set_limit(mut(policy) self) { self.limit = 30 }
}
fn consume(take ledger: Ledger) {}
"#;

#[test]
fn ledger_pair_shared_policy_and_reuse_after_drain() {
    let dir = temp();
    check_run(
        dir.path(),
        &format!(
            r#"{LEDGER}{EXACT_PAIR}{LEDGER_HELPERS}
@derive(Debug)
enum RunError {{ Spawn }}
fn shared_read(mut ledger: Ledger) -> void ! RunError {{
    defer ledger.charge()
    scope s {{
        s.spawn(|| {{ ledger.charge() }}) catch _ => fail .Spawn
        s.spawn(|| {{ assert(ledger.ceiling() == 10) }}) catch _ => fail .Spawn;
        assert(ledger.ceiling() == 10)
    }}
}}
fn main() -> void ! SpawnError {{
    var ledger = Ledger {{ balance: 0, limit: 10, events: 0 }}
    process(mut ledger)?
    assert(ledger.balance == 1 and ledger.events == 1)
    shared_read(mut ledger) catch _ => assert(false)
    assert(ledger.balance == 3 and ledger.events == 1)
    ledger.record()
    assert(ledger.events == 2)
}}
"#
        ),
    );
}

#[test]
fn refusal_cancels_before_local_cleanup_and_drains_before_outer_cleanup() {
    let dir = temp();
    let source = format!(
        r#"import std.sync.Atomic
import std.time.{{Duration, Instant, sleep}}
{LEDGER}
fn wait_for_cancellation() {{
    let Err(.Cancelled) = sleep(Duration.secs(10)) else {{ assert(false); return }}
}}
fn process(mut ledger: Ledger, trace: Atomic[int]) -> void ! SpawnError {{
    defer {{
        assert(trace.load() == 12)
        assert(ledger.balance == 1 and ledger.events == 0)
        ledger.record()
        trace.store(123)
    }}
    scope s {{
        defer {{
            assert(s.is_cancelled() and trace.load() == 0)
            trace.store(1)
        }}
        s.spawn(|| {{
            defer {{
                # Only the parent defer can publish 1. If the parent starts
                # draining before its local cleanup, this task cannot finish.
                let watchdog = Instant.now().after(Duration.secs(5))
                for trace.load() == 0 {{ assert(Instant.now() < watchdog) }}
                assert(trace.load() == 1 and s.is_cancelled())
                ledger.charge()
                trace.store(12)
            }}
            wait_for_cancellation()
        }})?;
        s.spawn(|| {{ ledger.record() }})?;
        assert(false)
    }}
}}
test "refusal drains after local cleanup" {{
    var ledger = Ledger {{ balance: 0, limit: 10, events: 0 }}
    let trace = Atomic.new(0)
    let Err(_) = process(mut ledger, trace) else {{ assert(false); return }}
    assert(trace.load() == 123)
    assert(ledger.balance == 1 and ledger.events == 1)
    ledger.charge()
    assert(ledger.balance == 2)
}}
"#,
    );
    write(dir.path(), "main.vro", &source);
    success(vero(dir.path(), &["check", "main.vro"]));
    success(
        cli(dir.path())
            .args(["test", "main.vro"])
            .env("VERO_FAIL_SPAWN_AT", "2")
            .output()
            .unwrap(),
    );
}

#[test]
fn registrar_loans_exclude_overlap_even_after_abandoning_the_handle() {
    let dir = temp();
    let missing = LEDGER
        .replace("mut(accounting) read(policy) self", "mut(accounting) self")
        .replace("self.balance < self.limit", "self.balance < self.ceiling()");
    reject_source(
        dir.path(),
        &format!("{missing}{LEDGER_HELPERS}{EXACT_PAIR}"),
        "self.balance < self.ceiling()",
        &["requires read(policy)"],
    );

    for (before, conflicting, site) in [
        (
            "",
            "s.spawn(|| { ledger.set_limit() })?;",
            "ledger.set_limit()",
        ),
        ("", "ledger.charge()", "ledger.charge() # conflict"),
        ("", "consume(take ledger)", "consume(take ledger)"),
        ("", "defer ledger.charge()", "defer ledger.charge()"),
        (
            "drop(take handle)",
            "ledger.balance = 8",
            "ledger.balance = 8",
        ),
    ] {
        let source = format!(
            r#"{LEDGER}{LEDGER_HELPERS}
fn bad() -> void ! SpawnError {{
    var ledger = Ledger {{ balance: 0, limit: 10, events: 0 }}
    scope s {{
        let handle = s.spawn(|| {{ ledger.charge() }})?
        {before}
        {conflicting} # conflict
    }}
}}
"#
        );
        reject_source(dir.path(), &source, site, &["conflicts with a live loan"]);
    }
}

#[test]
fn scope_tail_and_transfer_differ_before_cleanup() {
    let dir = temp();
    let source = r#"fn normal() -> int {
    return scope s {
        defer { assert(not s.is_cancelled()) }
        42
    }
}
fn early() -> int {
    scope s {
        defer { assert(s.is_cancelled()) }
        return 42
    }
}
fn main() -> ! SpawnError {
    assert(normal() == early())
    var done = false
    scope work {
        work.spawn(|| { done = true })?;
    }
    assert(done)
}
"#;
    check_run(dir.path(), source);
    let bad = source
        .replace(")?;", ")?")
        .replace("    assert(done)\n", "");
    reject_source(
        dir.path(),
        &bad,
        "work.spawn",
        &["TaskHandle[void], not void"],
    );
    let diagnostic = vero(dir.path(), &["check", "bad.vro"]);
    assert!(String::from_utf8_lossy(&diagnostic.stderr).contains("with `;` inside the block"));
    check_run(dir.path(), &bad.replace("work.spawn", "let _ = work.spawn"));
}

#[test]
fn admission_and_nonvoid_handles_must_be_used() {
    let dir = temp();
    for expression in [
        "s.spawn(|| { assert(true) })",
        "s.spawn(|| 42)?",
        "s.spawn(|| { assert(true) });",
        "let _ = s.spawn(|| { assert(true) })",
        "s.spawn(|| 42)?;",
        "let _ = s.spawn(|| 42)?",
        "let _ = s.spawn(1, |n| n)",
        "let _ = s.spawn(1, |n| n) catch _ => return",
        "let _ = s.spawn(|| 42) catch _ => return",
    ] {
        reject_source(
            dir.path(),
            &format!(
                "fn bad() -> void ! SpawnError {{\n    scope s {{\n        {expression}\n    }}\n}}\n"
            ),
            expression,
            &["must_use", "must use", "must be used"],
        );
    }
}

#[test]
fn forwarding_an_ordinary_scoped_callable_to_a_registrar_rejects_across_modules() {
    let dir = temp();
    let root = dir.path();
    write(
        root,
        "vero.toml",
        "[package]\nname = 'scope_forward'\nentry = 'src'\n",
    );
    write(
        root,
        "src/queue/lib.vro",
        r#"pub fn enqueue(s: Scope, callback: () -> void) -> void ! SpawnError {
    s.spawn(|| { callback() })?;
}
"#,
    );
    write(
        root,
        "src/main.vro",
        r#"import .queue.enqueue
fn main() -> void ! SpawnError {
    var n = 0
    scope s {
        enqueue(s, || { n += 1 })?
    }
    assert(n == 1)
}
"#,
    );
    reject(
        root,
        &[],
        "src/queue/lib.vro",
        "s.spawn(|| { callback() })",
        &["requires Send"],
    );
    write(
        root,
        "src/queue/lib.vro",
        r#"pub fn enqueue_once(s: Scope, callback: (once () -> void) + Send) -> void ! SpawnError {
    s.spawn(|| { callback() })?;
}
"#,
    );
    write(
        root,
        "src/main.vro",
        r#"import .queue.enqueue_once
fn main() -> void ! SpawnError {
    var n = 0
    scope s {
        enqueue_once(s, || { n += 1 })?
    }
    assert(n == 1)
}
"#,
    );
    reject(
        root,
        &[],
        "src/queue/lib.vro",
        "s.spawn(|| { callback() })",
        &["cannot be proven to survive this Scope registrar's drain"],
    );
    write(
        root,
        "src/queue/lib.vro",
        r#"pub fn enqueue_share(s: Scope, callback: (() -> void) + Share) -> void ! SpawnError {
    s.spawn(|| { callback() })?;
}
"#,
    );
    write(
        root,
        "src/main.vro",
        r#"import .queue.enqueue_share
fn main() -> void ! SpawnError {
    let n = 1
    scope s {
        enqueue_share(s, || { assert(n == 1) })?
    }
}
"#,
    );
    reject(
        root,
        &[],
        "src/queue/lib.vro",
        "s.spawn(|| { callback() })",
        &["cannot be proven to survive this Scope registrar's drain"],
    );
}

#[test]
fn scoped_send_and_share_callables_survive_forwarding_modules() {
    let dir = temp();
    let root = dir.path();
    write(
        root,
        "vero.toml",
        "[package]\nname = 'scoped_extract'\nentry = 'src'\n",
    );
    write(
        root,
        "src/lib/lib.vro",
        r#"import std.sync.SpawnError

pub fn both[A: Storable, B: Send + Storable](
    left: once () -> A,
    right: (once () -> B) + Send,
) -> (A, B) ! SpawnError {
    return scope jobs {
        let other = jobs.spawn(|| right())?
        let first = left()
        (take first, (take other).join())
    }
}

fn write_part(mut out: [int], start: int, score: ((int) -> int) + Share) {
    var i = 0
    for i < out.len() {
        out[i] = score(start + i)
        i += 1
    }
}

pub fn fill(mut out: [int], score: ((int) -> int) + Share) {
    let n = out.len()
    if n < 2 {
        write_part(mut out, 0, score)
        return
    }
    let mid = n / 2
    var (left, right) = mut out.split_at(mid)
    scope jobs {
        if let Err(_) = jobs.spawn(|| write_part(mut right, mid, score)) {
            write_part(mut right, mid, score)
        }
        write_part(mut left, 0, score)
    }
}
"#,
    );
    write(
        root,
        "src/fwd/lib.vro",
        r#"import std.sync.SpawnError
import ..lib.{both, fill}

pub fn fwd_both[A: Storable, B: Send + Storable](
    left: once () -> A,
    right: (once () -> B) + Send,
) -> (A, B) ! SpawnError {
    return both(take left, take right)?
}

pub fn fwd_fill(mut out: [int], score: ((int) -> int) + Share) {
    fill(mut out, score)
}
"#,
    );
    write(
        root,
        "src/main.vro",
        r#"import std.sync.{Shared, SpawnError}
import .fwd.{fwd_both, fwd_fill}

fn sum_slice(xs: [int]) -> int {
    var total = 0
    var i = 0
    for i < xs.len() {
        total += xs[i]
        i += 1
    }
    return total
}

fn main() -> void ! SpawnError {
    let a: Array[int, 4] = [1, 2, 3, 4]
    let b: Array[int, 4] = [10, 20, 30, 40]
    let local_only = Shared.new(7) catch _ => trap()

    let (l, r) = fwd_both(
        || {
            var v = 0
            with x = local_only.inspect() { v = x }
            return sum_slice(a[..]) + v
        },
        || sum_slice(b[..]),
    )?
    assert(l == 17)
    assert(r == 100)

    let values: Array[int, 6] = [2, 3, 4, 5, 6, 7]
    let weights: Array[int, 6] = [10, 20, 30, 40, 50, 60]
    var scores: Array[int, 6] = [0; 6]
    fwd_fill(mut scores[..], |i| values[i] * weights[i])
    assert(scores[0] == 20)
    assert(scores[1] == 60)
    assert(scores[2] == 120)
    assert(scores[3] == 200)
    assert(scores[4] == 300)
    assert(scores[5] == 420)
}
"#,
    );
    success(vero(root, &["run", "--no-cache", "src"]));

    // Reject mutating a captured counter in a + Share callback.
    write(
        root,
        "src/main.vro",
        r#"import .fwd.fwd_fill
fn main() {
    var scores: Array[int, 2] = [0; 2]
    var count = 0
    fwd_fill(mut scores[..], |i| { count += 1; return i + count })
}
"#,
    );
    reject(
        root,
        &[],
        "src/main.vro",
        "|i| { count += 1; return i + count }",
        &["does not implement Share"],
    );

    // Reject worker-local Shared on the + Send right branch.
    write(
        root,
        "src/main.vro",
        r#"import std.sync.{Shared, SpawnError}
import .fwd.fwd_both
fn main() -> void ! SpawnError {
    let local_only = Shared.new(7) catch _ => trap()
    let _ = fwd_both(|| 1, || { var v = 0; with x = local_only.inspect() { v = x }; return v })?
}
"#,
    );
    reject(
        root,
        &[],
        "src/main.vro",
        "|| { var v = 0; with x = local_only.inspect() { v = x }; return v }",
        &["does not implement Send"],
    );

    // Reject aliasing the output slice through the callback.
    write(
        root,
        "src/main.vro",
        r#"import .fwd.fwd_fill
fn main() {
    var scores: Array[int, 2] = [1, 2]
    fwd_fill(mut scores[..], |i| scores[i])
}
"#,
    );
    reject(
        root,
        &[],
        "src/main.vro",
        "scores[i]",
        &["conflicts with a live loan"],
    );

    // Reject weakening a forwarding parameter by dropping + Share.
    write(
        root,
        "src/fwd/lib.vro",
        r#"import ..lib.fill
pub fn fwd_fill(mut out: [int], score: (int) -> int) {
    fill(mut out, score)
}
"#,
    );
    write(
        root,
        "src/main.vro",
        r#"import .fwd.fwd_fill
fn main() {
    var scores: Array[int, 2] = [0; 2]
    fwd_fill(mut scores[..], |i| i)
}
"#,
    );
    reject(
        root,
        &[],
        "src/fwd/lib.vro",
        "fill(mut out, score)",
        &["does not implement Share"],
    );
}

const DROP_COUNTER: &str = r#"
import std.sync.{Arc, Atomic}
struct Token { drops: Arc[Atomic[int]] }
impl Drop for Token {
    fn drop(mut self) {
        with count = self.drops.inspect() { count.fetch_add(1); }
    }
}
fn assert_drops(counter: Arc[Atomic[int]], expected: int) {
    with count = counter.inspect() { assert(count.load() == expected) }
}
"#;

#[test]
fn refused_preparation_drops_owners_once_without_running_or_retaining_loans() {
    refuse_first_spawn(
        r#"
test "refused preparation" -> ! SpawnError {
    let first = Arc.new(Atomic.new(0)) catch _ => trap()
    let second = Arc.new(Atomic.new(0)) catch _ => trap()
    var n = 0
    var refused = false
    scope s {
        let a = Token { drops: first.share() }
        let b = Token { drops: second.share() }
        match s.spawn(once || {
            n += 90
            drop(take a)
            drop(take b)
            assert(false)
        }) {
            Ok(h) => drop(take h),
            Err(_) => {
                refused = true
                assert(not s.is_cancelled())
                assert_drops(first, 1)
                assert_drops(second, 1)
                # The refusal path can borrow n again before the registrar drains.
                s.spawn(|| { n += 1 })?;
            },
        }
    }
    assert(refused and n == 1)
    assert_drops(first, 1)
    assert_drops(second, 1)
}
"#,
    );
}

#[test]
fn refused_spawn_recovers_only_the_input_and_allows_retry() {
    refuse_first_spawn(
        r#"
test "recover the designated input, not the closure" -> ! SpawnError {
    let input = Arc.new(Atomic.new(0)) catch _ => trap()
    let extra = Arc.new(Atomic.new(0)) catch _ => trap()
    var attempts = 0
    scope s {
        let item = Token { drops: input.share() }
        let other = Token { drops: extra.share() }
        let Err((.Refused, pending)) = s.spawn(take item, |x| {
            attempts += 100
            drop(take other)
            drop(take x)
        }) else { assert(false); return }
        assert_drops(input, 0)
        assert_drops(extra, 1)
        assert(attempts == 0)
        let h = s.spawn(take pending, |x| {
            attempts += 1
            return take x
        }) catch (e, _) => fail e
        let result = (take h).join()
        assert_drops(input, 0)
        drop(take result)
    }
    assert(attempts == 1)
    assert_drops(input, 1)
    assert_drops(extra, 1)

    # Admission transfers even an unused parameter to task cleanup.
    scope s {
        s.spawn(Token { drops: input.share() }, |unused| {}) catch (e, _) => fail e;
    }
    assert_drops(input, 2)
}
"#,
    );
}

#[test]
fn stored_policy_releases_its_table_only_when_the_last_owner_finishes() {
    let dir = temp();
    let root = dir.path();
    write(
        root,
        "vero.toml",
        "[package]\nname = 'scoring'\nentry = 'src'\n",
    );
    let policy = r#"
import std.sync.{Arc, Atomic}

struct Table { scores: Array[int, 3], drops: Arc[Atomic[int]] }
impl Drop for Table {
    fn drop(mut self) {
        with n = self.drops.inspect() { n.fetch_add(1); }
    }
}
pub enum Setup { Unsorted }
pub struct Position { pub index: int }
pub enum Lookup { Outside(Position) }
fn lookup(table: Table, i: int) -> int ! Lookup {
    if i < 0 or i >= 3 { fail .Outside(Position { index: i }) }
    return table.scores[i]
}
pub fn scale(drops: Arc[Atomic[int]], middle: int) -> (pure (int) -> Result[int, Lookup]) + Send ! Setup {
    let table = Table { scores: [3, middle, 9], drops: drops.share() }
    if middle < 3 or middle > 9 { fail .Unsorted }
    return own |i| -> Result[int, Lookup] { return lookup(table, i) }
}
"#;
    write(root, "src/policy/lib.vro", policy);
    write(
        root,
        "src/main.vro",
        r#"
import .policy.{scale, Lookup}
import std.sync.{Arc, Atomic}

pure fn total(score: pure (int) -> Result[int, Lookup]) -> int ! Lookup {
    return score(0)? + score(2)?
}
fn expect(drops: Arc[Atomic[int]], n: int) {
    with count = drops.inspect() { assert(count.load() == n) }
}
test "retry a refused scorer and abandon another" -> ! SpawnError {
    let drops = Arc.new(Atomic.new(0)) catch _ => trap()
    let Ok(rule) = scale(drops, 7) else { trap() }
    let Err(.Unsorted) = scale(drops, 10) else { trap() }
    expect(drops, 1)
    let Err(.Outside(pos)) = rule(3) else { trap() }
    assert(pos.index == 3)
    let Ok(12) = total(rule) else { trap() }
    scope s {
        let Err((.Refused, pending)) = s.spawn(take rule, |r| total(r)) else { assert(false); return }
        expect(drops, 1)
        let h = s.spawn(take pending, |r| total(r)) catch (e, _) => fail e
        let Ok(12) = (take h).join() else { trap() }
        expect(drops, 2)
    }
    expect(drops, 2)
    scope s {
        let Ok(unused) = scale(drops, 7) else { trap() }
        s.cancel()
        let Err((.Refused, abandoned)) = s.spawn(take unused, |r| total(r)) else { assert(false); return }
        expect(drops, 2)
    }
    expect(drops, 3)
}
"#,
    );
    success(vero(root, &["check"]));
    let api = vero(root, &["inspect", "src/policy", "--api"]);
    let text = String::from_utf8(api.stdout.clone()).unwrap();
    success(api);
    assert!(
        text.contains("(pure (int) -> Result[int, Lookup]) + Send ! Setup"),
        "{text}"
    );
    for workers in ["1", "4"] {
        let out = cli(root)
            .arg("test")
            .env("VERO_FAIL_SPAWN_AT", "1")
            .env("VERO_WORKERS", workers)
            .output()
            .unwrap();
        assert!(
            String::from_utf8_lossy(&out.stdout).contains("1 passed, 0 failed"),
            "{out:?}"
        );
        success(out);
    }

    // No worker or test body is needed to check the provider's promise.
    for (edit, expected, site) in [
        (
            policy.replace(
                "return table.scores[i]",
                "print(i) catch _ => {}; return table.scores[i]",
            ),
            "pure contract",
            "print(i)",
        ),
        (
            format!("{policy}\npure fn discard(take table: Table) {{}}"),
            "cleanup contract",
            "take table",
        ),
    ] {
        write(root, "src/policy/lib.vro", &edit);
        let out = vero(root, &["check"]);
        let error = String::from_utf8_lossy(&out.stderr);
        assert!(
            !out.status.success()
                && error.contains("V1010")
                && error.contains(expected)
                && error.contains("policy/lib.vro")
                && error.contains(site),
            "{error}"
        );
    }
}

fn refuse_first_spawn(test: &str) {
    let dir = temp();
    write(dir.path(), "main.vro", &format!("{DROP_COUNTER}\n{test}"));
    success(vero(dir.path(), &["check", "main.vro"]));
    success(
        cli(dir.path())
            .args(["test", "main.vro"])
            .env("VERO_FAIL_SPAWN_AT", "1")
            .output()
            .unwrap(),
    );
}

#[test]
fn spawn_input_transfers_generic_owners_across_modules_and_cancellation() {
    let dir = temp();
    write(
        dir.path(),
        "src/jobs/lib.vro",
        r#"
pub fn transfer[T: Send + Storable](take item: T, cancel: bool) -> T ! (SpawnError, T) {
    return scope s {
        if cancel { s.cancel() }
        let h = s.spawn(take item, |x| take x)?
        (take h).join()
    }
}
"#,
    );
    write(
        dir.path(),
        "vero.toml",
        "[package]\nname = 'jobs-test'\nentry = 'src'\n",
    );
    write(
        dir.path(),
        "src/main.vro",
        r#"
import .jobs.transfer
fn main() {
    let Err((.Refused, pending)) = transfer(List.from([7])?, true) else { assert(false); return }
    let Ok(done) = transfer(take pending, false) else { assert(false); return }
    assert(done[0] == 7)
    let Err((.Refused, (left, right))) = transfer((take done, text("right")?), true) else {
        assert(false)
        return
    }
    assert(left[0] == 7 and right.str() == "right")
}
"#,
    );
    success(vero(dir.path(), &["run"]));
}

#[test]
fn spawn_input_keeps_writebacks_from_every_ordinary_capture() {
    let dir = temp();
    let source = r#"fn main() -> ! SpawnError {
    let empty: Array[int, 0] = []
    var v = empty[..]
    var backing = [1, 2]
    scope s {
        let h = s.spawn(0, |x| { v = backing[..] }) catch (e, _) => fail e
        drop(take h)
    }
    backing[0] = 9
    assert(v[0] == 1)
}
"#;
    reject_source(dir.path(), source, "backing[0] = 9", &["loan"]);
    reject_source(
        dir.path(),
        &source.replace(
            "0, |x| { v = backing[..]",
            "List.from([1]) catch _ => trap(), |x| { v = x[..]",
        ),
        "v = x[..]",
        &["view dependency"],
    );
    check_run(dir.path(), &source.replace("    backing[0] = 9\n", ""));
}

#[test]
fn named_task_captures_keep_unlisted_places_borrowed() {
    let dir = temp();
    let source = r#"fn main() -> ! SpawnError {
    let empty: Array[int, 0] = []
    var v = empty[..]
    var backing = [1, 2]
    let item = List.from([1]) catch _ => trap()
    scope s {
        s.spawn(take(item) || { assert(item.len() == 1); v = backing[..] })?;
    }
    backing[0] = 9
    assert(v[0] == 1)
}
"#;
    reject_source(dir.path(), source, "backing[0] = 9", &["loan"]);
    let valid = source.replace("    backing[0] = 9\n", "");
    reject_source(
        dir.path(),
        &valid.replace("v = backing[..]", "v = item[..]"),
        "v = item[..]",
        &["view dependency"],
    );
    reject_source(
        dir.path(),
        &valid
            .replace("take(item)", "take(backing)")
            .replace("assert(item.len() == 1)", "drop(take item)"),
        "drop(take item)",
        &["unlisted capture"],
    );
    check_run(dir.path(), &valid);
}

#[test]
fn spawn_checks_input_and_preserves_other_admissions() {
    let dir = temp();
    for (body, message) in [
        ("s.spawn()", "spawn(input, task)"),
        ("s.spawn(1, 2, |x| {})", "spawn(input, task)"),
        ("s.spawn(|x| {})", "no parameters"),
        ("s.spawn(item, |x| {})", "requires take"),
        ("s.spawn(take item, || {})", "one task parameter"),
        ("s.spawn(take item, |mut x| {})", "one task parameter"),
        ("s.spawn(item[..], |x| {})", "Storable"),
        (
            "s.spawn(take item, |x| { assert(item.len() == 1) })",
            "moved",
        ),
        ("s.spawn(take item, |x| x[..])", "backing"),
    ] {
        reject_source(
            dir.path(),
            &format!(
                "fn bad() {{\n let item = List.from([1]) catch _ => trap()\n scope s {{\n  {body} catch _ => return;\n }}\n}}"
            ),
            body,
            &[message],
        );
    }
    for (bound, required) in [("Send", "Storable"), ("Storable", "Send")] {
        reject_source(
            dir.path(),
            &format!(
                "fn bad[T: {bound}](take item: T) {{\n scope s {{\n  s.spawn(take item, |x| {{}}) catch _ => return;\n }}\n}}"
            ),
            "spawn",
            &[required],
        );
    }
    reject_source(
        dir.path(),
        r#"
fn bad() -> ! SpawnError {
    var n = 0
    scope s {
        s.spawn(|| { n += 1 })?
        s.spawn(2, |x| {}) catch (_, pending) => {
            n += pending
            return
        };
    }
}
"#,
        "n += pending",
        &["loan"],
    );
}

#[test]
fn executable_ignores_spawn_fault_injection() {
    let dir = temp();
    write(
        dir.path(),
        "main.vro",
        r#"
fn main() -> void ! SpawnError {
    var value = 0
    scope s { s.spawn(|| { value += 1 })?; }
    assert(value == 1)
}
"#,
    );
    success(vero(dir.path(), &["build", "main.vro", "-o", "app"]));
    success(
        Command::new(dir.path().join("app"))
            .env("VERO_FAIL_SPAWN_AT", "1")
            .output()
            .unwrap(),
    );
}

#[test]
fn replacing_a_spawn_result_cannot_discharge_its_pending_admission() {
    let dir = temp();
    reject_source(
        dir.path(),
        r#"
fn replace_result(mut outcome: Result[TaskHandle[void], SpawnError]) {
    outcome = Err(.Refused)
}
fn main() -> void ! SpawnError {
    var value = 0
    scope s {
        var outcome = s.spawn(|| { value += 1 })
        replace_result(mut outcome)
        match take outcome {
            Ok(h) => drop(take h),
            Err(_) => { value += 2 },
        }
    }
}
"#,
        "value += 2",
        &["conflicts with a live loan"],
    );
}

#[test]
fn scope_drain_is_suspending_even_without_children() {
    let dir = temp();
    reject_source(
        dir.path(),
        r#"
struct Owner { id: int }
impl Drop for Owner {
    fn drop(mut self) {
        scope unused {}
    }
}
fn main() { let owner = Owner { id: 0 } }
"#,
        "scope unused",
        &["must be non-suspending"],
    );
}

#[test]
fn descendant_admitted_to_the_same_registrar_drains_after_cancellation() {
    let dir = temp();
    check_run(
        dir.path(),
        r#"
import std.sync.Atomic
import std.time.{Duration, sleep}
fn main() -> void ! SpawnError {
    let ready = Atomic.new(false)
    let completed = Atomic.new(0)
    var value = 0
    scope s {
        defer { ready.store(true) }
        s.spawn(|| {
            for not ready.load() { sleep(Duration.ms(1)) catch _ => assert(false) }
            assert(not s.is_cancelled())
            s.spawn(|| {
                defer { completed.fetch_add(1); }
                # Cancellation does not prevent admitted bodies or cleanup.
                sleep(Duration.ms(5)) catch _ => {};
                completed.fetch_add(1);
                value += 7
            }) catch _ => { assert(false); return };
            s.cancel()
            assert(s.is_cancelled())
        })?;
    }
    assert(completed.load() == 2 and value == 7)
}
"#,
    );
}

#[test]
fn join_observes_failure_cleanup_but_only_drain_releases_descendant_storage() {
    let dir = temp();
    let root = dir.path();
    write(
        root,
        "vero.toml",
        "[package]\nname = 'visibility'\nentry = 'src'\n",
    );
    // Relaxed markers do not themselves supply a release/acquire pair.
    write(
        root,
        "src/work/lib.vro",
        r#"import std.sync.Atomic
pub fn attempt(input: Atomic[int], cleaned: Atomic[int]) -> int ! int {
    defer { cleaned.store(42, order: .Relaxed) }
    fail input.load(order: .Relaxed)
}
"#,
    );
    let source = r#"import .work.attempt
import std.sync.Atomic
fn main() -> ! SpawnError {
    for i in 1..65 {
        let input = Atomic.new(0)
        let cleaned = Atomic.new(0)
        var scratch = 0
        scope s {
            input.store(i, order: .Relaxed)
            let parent = s.spawn(|| -> int ! int {
                s.spawn(|| { scratch = 7 }) catch _ => fail 0;
                return attempt(input, cleaned)?
            })?
            let Err(code) = (take parent).join() else { assert(false); return }
            assert(code == i and cleaned.load(order: .Relaxed) == 42)
        }
        assert(scratch == 7)
    }
}
"#;
    write(root, "src/main.vro", source);
    for opt in ["0", "3"] {
        success(vero(root, &["build", "--opt", opt, "-o", "app"]));
        for workers in ["1", "4"] {
            success(
                Command::new(root.join("app"))
                    .env("VERO_WORKERS", workers)
                    .output()
                    .unwrap(),
            );
        }
    }
    let early = source.replace(
        "        }\n        assert(scratch == 7)",
        "            assert(scratch == 7)\n        }",
    );
    write(root, "src/main.vro", &early);
    reject(
        root,
        &[],
        "src/main.vro",
        "assert(scratch == 7)",
        &["conflicts with a live loan"],
    );
}

const JOIN_VIEW: &str = r#"
fn main() -> void ! SpawnError {
    var backing = [21, 22]
    let empty: Array[int, 0] = []
    var view_result = empty[..]
    var answer = 0
    scope s {
        let h = s.spawn(|| { return (42, backing[..]) })?
        let (value, bytes) = (take h).join()
        answer = value
        view_result = bytes
    }
    assert(answer == 42)
    assert(view_result[0] == 21 and view_result[1] == 22)
    backing[0] = 7
    assert(backing[0] == 7)
}
"#;

#[test]
fn join_delivers_a_value_and_its_view_outlives_the_registrar() {
    let dir = temp();
    check_run(dir.path(), JOIN_VIEW);
    let early_write = JOIN_VIEW.replace(
        "    assert(view_result[0] == 21 and view_result[1] == 22)\n    backing[0] = 7",
        "    backing[0] = 7\n    assert(view_result[0] == 21 and view_result[1] == 22)",
    );
    reject_source(
        dir.path(),
        &early_write,
        "backing[0] = 7",
        &["conflicts with a live loan"],
    );
    reject_source(
        dir.path(),
        &JOIN_VIEW.replace(
            "        view_result = bytes",
            "        view_result = bytes\n        let duplicate = (take h).join()",
        ),
        "let duplicate = (take h).join()",
        &["use of moved", "already joined"],
    );
}

#[test]
fn replacing_a_ticket_preserves_the_handle_and_result_dependencies_separately() {
    let dir = temp();
    let source = r#"
fn main() -> void ! SpawnError {
    var data = [1]
    var buf = mut data[..]
    scope s {
        let task = s.spawn(|| take buf)?
        var slots: Array[TaskHandle[view mut [int]]?, 2] = [None, None]
        drop(replace(mut slots[0], Some(take task)))
        let Some(h) = replace(mut slots[0], None) else { return }
        buf = (take h).join()
    }
    buf[0] = 2
}
"#;
    write(dir.path(), "main.vro", source);
    success(vero(dir.path(), &["check", "main.vro"]));
    reject_source(
        dir.path(),
        &source.replace("    buf[0] = 2", "    data[0] = 3\n    buf[0] = 2"),
        "data[0] = 3",
        &["conflicts with a live loan"],
    );
    reject_source(
        dir.path(),
        r#"
fn main() -> void ! SpawnError {
    var escaped: TaskHandle[int]? = None
    scope s {
        var slot = Some(s.spawn(|| 1)?)
        escaped = replace(mut slot, None)
    }
    drop(take escaped)
}
"#,
        "var slot = Some(s.spawn",
        &["cannot escape"],
    );
}

#[test]
fn generic_task_delivers_a_moved_view_with_the_published_dependency() {
    let dir = temp();
    check_run(
        dir.path(),
        r#"
fn through[T: Send](take item: T) -> T ! SpawnError from item {
    return scope s {
        let handle = s.spawn(|| take item)?
        (take handle).join()
    }
}
fn main() -> void ! SpawnError {
    var backing = [42]
    let view_result = through(backing[..])?
    assert(view_result[0] == 42)
    backing[0] = 43
}
"#,
    );
}

#[test]
fn a_handle_cannot_escape_and_a_result_cannot_borrow_task_local_storage() {
    let dir = temp();
    reject_source(
        dir.path(),
        r#"
fn bad() -> void ! SpawnError {
    var escaped: TaskHandle[int]? = None
    scope s {
        escaped = Some(s.spawn(|| 42)?)
    }
    drop(take escaped)
}
"#,
        "escaped = Some(s.spawn",
        &["dependency", "escape", "outlive"],
    );
    reject_source(
        dir.path(),
        r#"
fn bad() -> void ! SpawnError {
    scope s {
        let h = s.spawn(|| {
            let local = [42]
            return local[..]
        })?
        let v = (take h).join()
        assert(v[0] == 42)
    }
}
"#,
        "local[..]",
        &["returned view would escape its permitted backing storage"],
    );
    reject_source(
        dir.path(),
        r#"
fn bad() -> void ! SpawnError {
    let backing = [1]
    let descriptors = [backing[..]]
    scope s {
        let h = s.spawn(own || descriptors[..])?
        drop((take h).join())
    }
}
"#,
        "own || descriptors[..]",
        &["returned view would escape its permitted backing storage"],
    );
}

#[test]
fn drain_destroys_an_abandoned_result_with_its_backing_still_live() {
    let dir = temp();
    check_run(
        dir.path(),
        r#"
view struct Receipt { ledger: view mut [int] }
impl Drop for Receipt {
    fn drop(mut self) {
        assert(self.ledger[0] == 7)
        self.ledger[0] += 1
    }
}
fn receipt(mut ledger: Array[int, 1]) -> Receipt from ledger {
    return Receipt { ledger: mut ledger[..] }
}
fn exercise(mut ledger: Array[int, 1]) -> void ! SpawnError {
    defer { assert(ledger[0] == 8); ledger[0] += 1 }
    scope s {
        let h = s.spawn(|| { return receipt(mut ledger) })?
        drop(take h)
    }
}
fn main() -> void ! SpawnError {
    var ledger = [7]
    exercise(mut ledger)?
    assert(ledger[0] == 9)
}
"#,
    );
}

#[test]
fn deadline_wakes_sleep_and_cleanup_uses_a_fresh_context() {
    let dir = temp();
    // On macOS these waits exercise the hosted kqueue timer reactor. The
    // later inner deadline must not replace the outer one.
    check_run(
        dir.path(),
        r#"
import std.sync.Atomic
import std.time.{Duration, Instant, sleep, sleep_until}
fn long_wait() {
    let Err(.Cancelled) = sleep(Duration.secs(5)) else { assert(false); return }
}
fn exercise() -> void ! SpawnError {
    let cleaned = Atomic.new(false)
    let started = Instant.now()
    scope brief(deadline: started.after(Duration.ms(20))) {
        let Err(.Cancelled) = sleep(Duration.secs(10)) else { assert(false); return }
        assert(brief.is_cancelled() and started.elapsed() < Duration.secs(2))
    }
    let outer_deadline = Instant.now().after(Duration.ms(250))
    scope outer(deadline: outer_deadline) {
        defer {
            assert(outer.is_cancelled() and cleaned.load())
            scope.cleanup(deadline: Instant.now().after(Duration.secs(2))) {
                scope nested {
                    assert(not nested.is_cancelled())
                    sleep(Duration.ms(5)) catch _ => assert(false)
                }
            }
            # Leaving cleanup restores the cancelled enclosing context.
            match sleep(Duration.ns(0)) {
                Err(.Cancelled) => {},
                Ok(()) => assert(false),
            }
        }
        let h = outer.spawn(|| {
            defer { cleaned.store(true) }
            long_wait()
            assert(outer.is_cancelled())
        })?
        scope inner(deadline: outer_deadline.after(Duration.secs(10))) {
            let Err(.Cancelled) = sleep_until(outer_deadline.after(Duration.secs(5))) else { assert(false); return }
            assert(inner.is_cancelled() and outer.is_cancelled())
            assert(Instant.now() >= outer_deadline)
        }
        (take h).join()
    }
    assert(cleaned.load())
    scope parent {
        scope child {
            child.cancel()
            assert(child.is_cancelled() and not parent.is_cancelled())
        }
        scope.cleanup(deadline: Instant.now().after(Duration.ms(5))) {
            scope nested {
                long_wait()
                assert(nested.is_cancelled())
            }
        }
        assert(not parent.is_cancelled())
        sleep(Duration.ns(0)) catch _ => assert(false)
    }
}
fn main() -> void ! SpawnError { exercise()? }
"#,
    );
}

#[test]
fn disjoint_mutspan_split_can_be_updated_by_two_tasks() {
    let dir = temp();
    check_run(
        dir.path(),
        r#"
fn bump_pair(mut xs: [u32]) -> void ! SpawnError {
    var (left, right) = mut xs.split_at(1)
    scope s {
        s.spawn(|| { left[0] = left[0].wrapping_add(1) })?
        s.spawn(|| { right[0] = right[0].wrapping_add(1) })?;
    }
}
fn main() -> void ! SpawnError {
    var data = [19u32, 29u32]
    bump_pair(mut data)?
    assert(data[0] == 20u32 and data[1] == 30u32)
}
"#,
    );
}

#[test]
fn thousand_parked_tasks_make_progress_on_the_hosted_scheduler() {
    let dir = temp();
    check_run(
        dir.path(),
        r#"
import std.sync.Atomic
import std.time.{Duration, Instant, sleep}
fn main() -> void ! SpawnError {
    let started = Atomic.new(0)
    let finished = Atomic.new(0)
    let release = Atomic.new(false)
    scope s(deadline: Instant.now().after(Duration.secs(20))) {
        for _ in 0..1024 {
            s.spawn(|| {
                started.fetch_add(1);
                # No task may finish before all 1,024 have started. A worker
                # blocked by sleep instead of parking its fiber cannot do this.
                for not release.load() { sleep(Duration.ms(2)) catch _ => assert(false) }
                finished.fetch_add(1);
            })?;
        }
        for started.load() != 1024 { sleep(Duration.ms(2)) catch _ => assert(false) }
        assert(finished.load() == 0)
        release.store(true)
    }
    assert(finished.load() == 1024)
}
"#,
    );
}

#[test]
fn descendant_keeps_original_scalar_storage_and_takes_its_own_input() {
    let dir = temp();
    let root = dir.path();
    write(
        root,
        "main.vro",
        r#"
fn main() -> ! SpawnError {
    let value = 41
    let owned = text("ok") catch _ => trap()
    scope s {
        s.spawn(|| {
            let _ = s.spawn(1, |x| {
                assert(value + x == 42)
                assert(owned.str() == "ok")
                drop(take owned)
            }) catch _ => trap()
        })?;
    }
}
"#,
    );
    for opt in ["0", "2"] {
        success(
            cli(root)
                .env("VERO_WORKERS", "1")
                .args(["run", "--no-cache", "--opt", opt, "main.vro"])
                .output()
                .unwrap(),
        );
    }
}

#[test]
fn local_channel_wake_reaches_an_idle_worker_before_the_sender_yields() {
    let dir = temp();
    let root = dir.path();
    write(
        root,
        "main.vro",
        r#"
import std.sync.{Atomic, Channel}
import std.time.{Duration, Instant, sleep}
fn main() -> ! SpawnError {
    let done = Atomic.new(0)
    var (tx, rx) = Channel.[int].bounded(1) catch _ => trap()
    scope s {
        s.spawn(|| {
            for i in 1..129 {
                assert((rx.recv() catch _ => trap()) == Some(i))
                done.store(i)
            }
        })?
        s.spawn(|| {
            for i in 1..129 {
                # Let the receiver park and both workers go idle between sends.
                sleep(Duration.ms(1)) catch _ => trap()
                tx.send(i) catch _ => trap()
                let start = Instant.now()
                for done.load() != i { assert(start.elapsed().as_secs() < 5) }
            }
        })?;
    }
    assert(done.load() == 128)
}
"#,
    );
    success(
        cli(root)
            .env("VERO_WORKERS", "2")
            .args(["run", "main.vro"])
            .output()
            .unwrap(),
    );
}

#[test]
fn ready_operations_and_checkpoints_give_peers_a_turn_on_one_worker() {
    let dir = temp();
    write(
        dir.path(),
        "main.vro",
        r#"
import std.sync.{Atomic, Cancelled, Channel, Shared, checkpoint}
import std.time.{Duration, Instant}

fn scan() -> ! Cancelled {
    for _ in 0..8192 { checkpoint()? }
}

fn main() -> ! SpawnError {
    # Without a host scheduler there is no peer to yield to.
    checkpoint() catch _ => trap()
    let done = Atomic.new(false)
    let (tx, rx) = Channel.[int].bounded(1) catch _ => trap()
    scope s {
        s.spawn(|| {
            let _ = s.spawn(|| { done.store(true) }) catch _ => trap()
            for i in 0..8192 {
                tx.send(i) catch _ => trap()
                assert((rx.recv() catch _ => trap()) == Some(i))
            }
            assert(done.load())
        })?;
    }
    scope request {
        request.spawn(|| {
            let local = Shared.new(7) catch _ => trap()
            let _ = request.spawn(|| { request.cancel() }) catch _ => trap()
            let Err(.Cancelled) = scan() else { trap() }
            with x = local.inspect() { assert(x == 7) }
            scope.cleanup(deadline: Instant.now().after(Duration.secs(2))) {
                checkpoint() catch _ => trap()
            }
            let Err(.Cancelled) = checkpoint() else { trap() }
        })?;
    }
    # A newly runnable pinned waiter must also get a turn.
    let resumed = Atomic.new(false)
    scope pair {
        pair.spawn(|| {
            let local = Shared.new(9) catch _ => trap()
            let _ = pair.spawn(|| {
                let pin = Shared.new(8) catch _ => trap()
                tx.send(42) catch _ => trap()
                scan() catch _ => trap()
                with x = pin.inspect() { assert(x == 8) }
                assert(resumed.load())
            }) catch _ => trap()
            assert((rx.recv() catch _ => trap()) == Some(42))
            with x = local.inspect() { assert(x == 9) }
            resumed.store(true)
        })?;
    }
    scope expired(deadline: Instant.now()) {
        let Err(.Cancelled) = checkpoint() else { trap() }
    }
}
"#,
    );
    success(
        cli(dir.path())
            .env("VERO_WORKERS", "1")
            .args(["run", "main.vro"])
            .output()
            .unwrap(),
    );

    reject_source(
        dir.path(),
        r#"
import std.sync.checkpoint
fn scan() { checkpoint() catch _ => {} }
struct Owner { id: int }
impl Drop for Owner {
    fn drop(mut self) { scan() }
}
fn main() { let owner = Owner { id: 0 } }
"#,
        "fn drop",
        &["must be non-suspending"],
    );
}

#[test]
fn single_worker_channel_ping_pong_does_not_starve_older_local_task() {
    let dir = temp();
    let root = dir.path();
    fs::write(
        root.join("main.vro"),
        r#"
import std.sync.{Atomic, Channel}
import std.time.{Duration, Instant}
fn main() -> void ! SpawnError {
    let done = Atomic.new(false)
    var (tx1, rx1) = Channel.[int].bounded(1) catch _ => trap()
    var (tx2, rx2) = Channel.[int].bounded(1) catch _ => trap()
    scope s(deadline: Instant.now().after(Duration.secs(5))) {
        s.spawn(|| {
            let _ = s.spawn(|| { done.store(true) }) catch _ => trap()
            let _ = s.spawn(|| {
                for i in 0..128 {
                    tx1.send(i) catch _ => trap()
                    assert((rx2.recv() catch _ => trap()) == Some(i))
                }
                # No timer or channel closure should be needed to run the older task.
                assert(done.load())
            }) catch _ => trap()
            let _ = s.spawn(|| {
                for i in 0..128 {
                    assert((rx1.recv() catch _ => trap()) == Some(i))
                    tx2.send(i) catch _ => trap()
                }
            }) catch _ => trap()
        })?;
    }
    assert(done.load())
}
"#,
    )
    .unwrap();
    let out = cli(root)
        .env("VERO_WORKERS", "1")
        .args(["run", "main.vro"])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "stdout: {}\nstderr: {}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn shared_and_arena_cannot_cross_workers_in_a_task_capture() {
    let dir = temp();
    for (setup, body, marker) in [
        (
            "let local = Shared.new(1) catch _ => trap()",
            "once || { drop(take local) }",
            "Send",
        ),
        (
            "let local = Shared.new(1) catch _ => trap()",
            "|| { let clone = local.share(); drop(take clone) }",
            "Share",
        ),
        (
            "let local = Arena.new(16) catch _ => trap()",
            "once || { drop(take local) }",
            "Send",
        ),
    ] {
        let spawn = format!("s.spawn({body})?;");
        reject_source(
            dir.path(),
            &format!(
                "import std.sync.Shared\nfn bad() -> void ! SpawnError {{\n    {setup}\n    scope s {{\n        {spawn}\n    }}\n}}\n"
            ),
            &spawn,
            &[marker],
        );
    }
    reject_source(
        dir.path(),
        r#"
import std.sync.Shared
fn bad() -> void ! SpawnError {
    scope s {
        let handle = s.spawn(|| Shared.new(1) catch _ => trap())?
        drop((take handle).join())
    }
}
"#,
        "(take handle).join()",
        &["task result of type Shared[int] requires Send"],
    );
}

#[test]
fn abandoned_worker_local_results_drop_once_before_drain_returns() {
    let dir = temp();
    let source = format!(
        "import std.sync.Shared\n{DROP_COUNTER}\n{}",
        r#"
fn main() -> void ! SpawnError {
    let count = Arc.new(Atomic.new(0)) catch _ => trap()
    scope s {
        for i in 0..32 {
            let token = Token { drops: count.share() }
            let handle = s.spawn(once || Shared.new(take token) catch _ => trap())?
            drop(take handle)
        }
    }
    assert_drops(count, 32)
}
"#
    );
    check_run(dir.path(), &source);
    success(
        cli(dir.path())
            .args(["run", "main.vro"])
            .env("VERO_WORKERS", "1")
            .output()
            .unwrap(),
    );
}

const STREAM_MANIFEST: &str = include_str!("specimens/streaming-processor/vero.toml");
const STREAM_MAIN: &str = include_str!("specimens/streaming-processor/main.vro");
const STREAM_PROCESSOR: &str = include_str!("specimens/streaming-processor/processor/lib.vro");

fn streaming_processor() -> TempDir {
    let dir = temp();
    let root = dir.path();
    write(root, "vero.toml", STREAM_MANIFEST);
    write(root, "main.vro", STREAM_MAIN);
    write(root, "processor/lib.vro", STREAM_PROCESSOR);
    write(root, "stream.log", "x\nfour\ny\nseven\n");
    dir
}

#[test]
fn streaming_processor_progress_write_and_deliver_run_natively() {
    let dir = streaming_processor();
    write(
        dir.path(),
        "main_test.vro",
        include_str!("specimens/streaming-processor/main_test.vro"),
    );
    let out = vero(dir.path(), &["test"]);
    assert!(out.stdout.starts_with(b"pass "), "{out:?}");
    success(out);
}

#[test]
fn full_streaming_processor_and_readme_controls() {
    let dir = streaming_processor();
    let root = dir.path();

    success(vero(root, &["check"]));
    success(vero(root, &["run"]));
    success(vero(root, &["build", "-o", "stream-app"]));
    success(
        Command::new(root.join("stream-app"))
            .current_dir(root)
            .env_remove("VERO_FAIL_SPAWN_AT")
            .output()
            .unwrap(),
    );

    let retained = STREAM_PROCESSOR
        .replace("var first = 0", "var first: Str = \"\"")
        .replace("first = line.len()", "first = line")
        .replace("first + (second", "first.len() + (second");
    write(root, "processor/lib.vro", &retained);
    reject(
        root,
        &[],
        "processor/lib.vro",
        "for item in mut lines",
        &["cursor step loan cannot outlive"],
    );

    write(root, "processor/lib.vro", STREAM_PROCESSOR);
    let overlap = STREAM_MAIN.replace(
        "processor.charge(7)",
        "let _ = processor.scan(\"stream.log\")",
    );
    write(root, "main.vro", &overlap);
    reject(
        root,
        &[],
        "main.vro",
        "let _ = processor.scan",
        &["conflicts with a live loan"],
    );
}

#[test]
fn blocking_worker_refusal_preserves_inputs_and_allows_retry_and_close() {
    let dir = temp();
    let root = dir.path();
    write(root, "data", "first\nsecond");
    write(
        root,
        "main.vro",
        r#"import std.fs
import std.io.{IoError, Write}

test "blocking startup" -> ! IoError {
    var file = fs.File.open("data")?
    var input = fs.File.open("data")?
    var out = fs.File.create("result")?
    out.write_all(b"before")?
    scope group {
        let job = group.spawn(|| {
            scope cancelled {
                cancelled.cancel()
                let Err(.Cancelled) = fs.read("data") else { trap() }
            }
            let Err(.Allocation) = fs.write("data", "lost") else { trap() }
            assert(not fs.exists("data"))
            let Err(.Allocation) = out.write_all(b"lost") else { trap() }
            let Err(.Allocation) = out.sync_all() else { trap() }
            var lines = file.lines()
            let Some(Err(.Allocation)) = lines.next() else { trap() }
            var buf = [33u8; 2]
            let Err(.Allocation) = input.read(mut buf) else { trap() }
            assert(buf[..] == b"!!")
            # The seventh refusal hits mandatory retirement, not ordinary I/O.
            out.close() catch _ => trap()
            let Err(.Write) = out.write_all(b"closed") else { trap() }
            let Some(Ok("first")) = lines.next() else { trap() }
            let Ok(2) = input.read(mut buf) else { trap() }
            assert(buf[..] == b"fi" and fs.exists("data"))
        }) catch _ => trap()
        (take job).join()
    }
}
"#,
    );
    success(
        cli(root)
            .args(["test", "main.vro"])
            .env("VERO_WORKERS", "1")
            .env("VERO_BLOCKING_THREADS", "1")
            .env("VERO_FAIL_BLOCKING_STARTS", "7")
            .output()
            .unwrap(),
    );
    assert_eq!(fs::read(root.join("data")).unwrap(), b"first\nsecond");
    assert_eq!(fs::read(root.join("result")).unwrap(), b"before");
}

#[test]
fn cancellation_preserves_file_position_and_terminal_line_results() {
    let dir = temp();
    let root = dir.path();
    write(root, "data", "first\nsecond");
    write(
        root,
        "main.vro",
        r#"import std.fs
import std.fs.File
import std.io.{IoError, Write}

fn exercise() -> ! IoError {
    var f = File.open("data")?
    var live = f.lines()
    let Some(Ok("first")) = live.next() else { trap() }
    var g = File.open("data")?
    var ended = g.lines(limit: 2)
    let Some(Err(.TooLarge)) = ended.next() else { trap() }
    var out = File.create("result")?
    out.write_all(b"before")?
    scope request {
        request.cancel()
        let Err(.Cancelled) = out.write_all(b"lost") else { trap() }
        let Err(.Cancelled) = fs.write("result", "bad", atomic: true) else { trap() }
        let Some(Err(.Cancelled)) = live.next() else { trap() }
        assert(ended.next() == None)
        out.close()?
    }
    let Some(Ok("second")) = live.next() else { trap() }
    assert(live.next() == None)
    scope again {
        again.cancel()
        assert(live.next() == None and ended.next() == None)
    }
    let Err(.Write) = out.write_all(b"after") else { trap() }
}

fn main() {
    scope group {
        let task = group.spawn(|| exercise())?
        (take task).join()?
    }
}
"#,
    );
    success(vero(root, &["run", "main.vro"]));
    assert_eq!(fs::read(root.join("result")).unwrap(), b"before");
}

#[test]
fn blocking_pool_isolates_workers_cancels_queued_and_preserves_retirement_and_stream_visits() {
    let dir = temp();
    let root = dir.path();
    write(
        root,
        "vero.toml",
        "[package]\nname = 'blocking_pool'\nentry = 'src'\n",
    );
    write(root, "probe.txt", "ok-payload");
    write(
        root,
        "src/main.vro",
        r#"import std.fs
import std.fs.File
import std.io.IoError
import std.process.Command
import std.sync.{Channel, SpawnError}
import std.time.{Duration, Instant, sleep}

fn main() -> void ! SpawnError {
    var open_file = File.open("probe.txt") catch _ => trap()

    scope outer {
        # Occupy the single normal blocking worker (VERO_BLOCKING_THREADS=1) for 300ms.
        let blocker = outer.spawn(|| {
            let cmd = Command.new("/bin/sh", ["-c", "sleep 0.30"]) catch _ => trap()
            let status = cmd.run() catch _ => trap()
            assert(status == 0)
        })?

        # Wait briefly so `blocker` claims the single blocking worker slot.
        sleep(Duration.ms(30)) catch _ => trap()

        let start = Instant.now()

        # 1. Fiber worker stays responsive on VERO_WORKERS=1 while blocking worker is busy.
        let (tx, rx) = Channel.[int].bounded(1) catch _ => trap()
        let ping = outer.spawn(take(tx) || {
            tx.send(42) catch _ => trap()
        })?
        let Ok(Some(v)) = rx.recv() else { assert(false); return }
        assert(v == 42)
        (take ping).join()

        # 2. Mandatory retirement (File.close) uses the reserved retirement lane and
        #    completes immediately even while the 1 normal blocking worker is wedged.
        let retire = outer.spawn(take(open_file) || {
            open_file.close() catch _ => trap()
        })?
        (take retire).join()
        assert(start.elapsed() < Duration.ms(200))

        # 3. A cancellable blocking read queued on the saturated 1-slot pool observes
        #    its 40ms scope deadline with IoError.Cancelled without waiting 300ms.
        let queued_start = Instant.now()
        var cancelled_err = false
        scope req(deadline: Instant.now().after(Duration.ms(40))) {
            let queued = req.spawn(|| fs.read("probe.txt"))?
            let res = (take queued).join()
            match res {
                Err(.Cancelled) => { cancelled_err = true },
                _ => { assert(false) },
            }
        }
        assert(cancelled_err)
        assert(queued_start.elapsed() < Duration.ms(200))

        (take blocker).join()

        # 4. Command.stream releases its blocking slot before invoking the scoped visitor,
        #    so a visitor calling fs.read_text does not deadlock on VERO_BLOCKING_THREADS=1.
        let stream_task = outer.spawn(|| {
            let cmd = Command.new("/bin/sh", ["-c", "printf 'hi'"]) catch _ => trap()
            var seen = 0
            let status = cmd.stream(|_, chunk| {
                let text = fs.read("probe.txt")?
                assert(text.str() == "ok-payload")
                seen += chunk.len()
                return Ok(.More)
            }) catch _ => trap()
            assert(status == Some(0))
            assert(seen == 2)
        })?
        (take stream_task).join()
    }
}
"#,
    );

    success(vero(root, &["build", "-o", "blocking-app"]));
    let out = Command::new(root.join("blocking-app"))
        .current_dir(root)
        .env("VERO_WORKERS", "1")
        .env("VERO_BLOCKING_THREADS", "1")
        .env_remove("VERO_FAIL_SPAWN_AT")
        .output()
        .unwrap();
    success(out);
}
