//! Qualify direct LLVM IR and native execution at O0 and O2.
#[path = "support/gpu.rs"]
mod device;
#[allow(dead_code)]
mod stage1;
use vero::backend::{NativeOptions, Tools, llvm};
use vero::util::TempDir;

fn compare(src: &str, code: i32) {
    expect(src, code, "", "");
}

fn expect(src: &str, code: i32, stdout: &str, stderr: &str) {
    let (program, sources) = stage1::check(src);
    if let Err(reason) = Tools::discover() {
        assert_ne!(
            std::env::var("VERO_REQUIRE_LLVM").as_deref(),
            Ok("1"),
            "{reason}"
        );
        return;
    }
    let cpu_only = std::env::var_os("VERO_CPU_ONLY").is_some();
    for level in [0, 2] {
        let d = TempDir::new(&std::env::temp_dir()).unwrap();
        let opts = NativeOptions::new(level);
        let (direct, ir) =
            llvm::build_executable_via_llvm(&program, &sources, &[], d.path(), &opts, None)
                .unwrap();
        assert!(!ir.contains("!llvm."));
        let cwd = TempDir::new(d.path()).unwrap();
        let mut command = device::gpu_command(direct);
        if cpu_only {
            command.env("VERO_GPU_BACKEND", "disabled");
        }
        let output = command
            .env("VERO_STAGE2B", "available")
            .arg("alpha")
            .current_dir(cwd.path())
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(code), "-O{level}: {output:?}");
        for stream in [&output.stdout, &output.stderr] {
            assert!(
                !String::from_utf8_lossy(stream).contains("sensitive"),
                "unredacted report"
            );
        }
        assert_eq!(output.stdout, stdout.as_bytes(), "-O{level}: {output:?}");
        assert_eq!(output.stderr, stderr.as_bytes(), "-O{level}: {output:?}");
    }
}

#[test]
fn entry_capabilities() {
    for (source, env, report) in [
        ("fn main() {}", false, false),
        (
            "import std.env.args\nfn main() { assert(args().len() == 0) }",
            true,
            false,
        ),
        (
            "import std.process.report\nfn main() { report(3) }",
            false,
            true,
        ),
    ] {
        let (checked, sources) = stage1::check(source);
        let ir =
            llvm::lower_to_llvm_ir(&checked, &sources, "x86_64-unknown-linux-gnu", "").unwrap();
        assert_eq!(ir.contains("call void @__vero_env_init("), env);
        assert_eq!(ir.contains("call i32 @__vero_report_status("), report);
    }
}

#[test]
fn text_args() {
    expect(
        r#"import std.env.args
fn main() {
    let a = args()
    assert(a.len() == 1)
    let Ok(Some(arg)) = a.get(0) else { trap() }
    assert(arg == "alpha")
    let Some(program) = a.program_bytes() else { trap() }
    let Ok(Some(path)) = a.program() else { trap() }
    assert(program.len() > 0 and path.len() == program.len())
    let Some(raw) = a.get_bytes(0) else { trap() }
    assert(raw == b"alpha")
    let Ok(None) = a.get(1) else { trap() }
    for word in a.bytes() { assert(word.len() == 5) }
    var b = TextBuilder.with_capacity(16)?
    b.append(" hello ")?
    let t = (take b).finish()
    let upper = t.str().trim().to_ascii_uppercase()?
    let r = upper.str().replace("LL", "ll")?
    assert(r.str() == "HEllO")
    var cloned = r.clone()
    cloned.compact()?
    let bytes = (take r).into_bytes()?
    let s = Str.try_from_bytes(bytes) catch _ => trap()
    assert(s.starts_with("HE") and s.ends_with("O") and s.contains("ll"))
    let Some(left) = s.strip_suffix("O") else { trap() }
    let Some(right) = left.strip_prefix("HE") else { trap() }
    assert(right == "ll")
    let Some((first, last)) = s.split_once("ll") else { trap() }
    assert(first == "HE" and last == "O")
    for line in "x\r\ny".lines(crlf: true) { assert(line.len() == 1) }
    let Err(.Overflow) = i8.parse("128") else { trap() }
    let n = int.parse("ff", radix: 16) catch _ => trap()
    let f = f64.parse("2.5") catch _ => trap()
    let h = n.to_text(radix: 16)?
    for x in "a,b".split(",") { print(x, n, f, h.str())? }
}"#,
        0,
        "a 255 2.5 ff\nb 255 2.5 ff\n",
        "",
    )
}
#[test]
fn sinks() {
    expect(
        r#"import std.io.Write
@derive(Debug)
view enum Record { Item(int, Str) }
enum Refusal { Full }
struct Writer { calls: int }
impl Write for Writer {
    type Error = Refusal
    fn write_all(mut self, bytes: [u8]) -> void ! Refusal {
        self.calls += 1
        if self.calls == 2 { fail .Full }
    }
}
fn main() {
    var w = Writer { calls: 0 }
    let Err(.Full) = print(17, true, to: mut w) else { trap() }
    assert(w.calls == 2)
    var b = TextBuilder.new()
    print(42, false, sep: ":", end: "!", to: mut b)?
    assert(b.str() == "42:false!")
    let record = Record.Item(5, "x\ny")
    record.debug(mut b)?
    print(b.str())?
}"#,
        0,
        "42:false!Item(5, \"x\\ny\")\n",
        "",
    )
}
#[test]
fn report() {
    expect(
        r#"import std.process.report
view enum Problem { Invalid(Str, int) }
fn main() { report(Problem.Invalid("sensitive", 3), context: "input"); report(false) }"#,
        1,
        "",
        "Invalid(<text>, 3): input\nfalse\n",
    )
}
#[test]
fn exit_status() {
    compare("import std.process.exit\nfn main() { exit(47) }", 47);
    expect(
        "import std.process.report\nfn main() -> i64 { report(3); return 7 }",
        7,
        "",
        "3\n",
    );
}
#[test]
fn entry_error() {
    expect(
        r#"@derive(Debug)
enum Failure { Bad(int) }
fn main() -> ! Failure { fail .Bad(42) }"#,
        1,
        "",
        "Bad(42)\n",
    )
}
#[test]
fn files() {
    compare(
        r#"import std.fs
import std.io.{IoError, Output}
fn main() -> ! IoError {
    fs.write_bytes("data", b"abc", atomic: true)?
    var f = fs.File.open("data")?
    assert(f.seek(.Start(1))? == 1)
    var buf = [0u8; 2]
    assert(f.read(mut buf)? == 2 and buf[1] == b'c')
    f.close()?
    var dir = fs.entries(".")?
    let Some((name, kind)) = dir.next_with_kind()? else { trap() }
    assert(name == "data")
    assert(fs.read_bytes("data", 3)?[..] == b"abc")
    let Err(.NotFound) = fs.File.open("missing") else { trap() }
    var input = fs.File.open("data")?
    for step in mut input.lines() { let line = step?; assert(line == "abc") }
    var output = fs.File.create("result")?
    output.write_str("ok")?
    output.flush()?
    output.sync_all()?
    output.close()?
    assert(fs.file_size("result")? == 2)
    let loaded = fs.read("result")?
    assert(loaded.str() == "ok")
    let names = fs.read_dir(".")?
    assert(names.len() == 2)
    var raw = fs.entries_bytes(".")?
    let Some((bytes, tag)) = raw.next_with_kind()? else { trap() }
    assert(bytes.len() > 0)
}"#,
        0,
    )
}
#[test]
fn process() {
    compare(
        r#"import std.io.IoError
import std.process.Command
import std.env
fn main() -> ! IoError {
    let Some(v) = env.get_var("VERO_STAGE2B")? else { trap() }
    assert(v.str() == "available")
    assert(not env.current_dir()?.is_empty() and not env.temp_dir()?.is_empty())
    var cmd = Command.new("/bin/sh", [])?
    cmd.add_arg("-c")?
    cmd.add_arg("printf abc")?
    let out = cmd.capture()?
    assert(out.stdout[..] == b"abc" and out.status == 0)
    var count = 0
    let status = cmd.stream(|channel, chunk| { count += chunk.len(); return Ok(.More) })?
    assert(count == 3 and status == Some(0))
}"#,
        0,
    )
}
#[test]
fn clocks_atomics() {
    compare(
        r#"import std.time.{Duration, Instant, sleep, sleep_until, Cancelled}
import std.sync.Atomic
fn main() -> ! Cancelled {
    let start = Instant.now()
    let end = start.after(Duration.ms(1))
    sleep(Duration.ns(1))?
    sleep_until(end)?
    assert(start.elapsed().as_ms() >= 1 and end.duration_since(start).as_ns() == 1000000)
    let a = Atomic.new(value: 2)
    a.store(value: 3)
    assert(a.fetch_add(value: 4) == 3 and a.fetch_sub(1) == 7)
    assert(a.swap(8) == 6)
    let Ok(previous) = a.compare_exchange(8, 9) else { trap() }
    assert(previous == 8 and a.load() == 9)
}"#,
        0,
    )
}
#[test]
fn references() {
    for family in ["Arc", "Shared"] {
        compare(
            &r#"import std.sync.Family
fn main() {
    let x = Family.new(42)?
    let y = x.share()
    let w = y.downgrade()
    let Some(z) = w.upgrade() else { trap() }
    with n = z.inspect() { assert(n == 42) }
    drop(take x)
    drop(take y)
    drop(take z)
    let None = w.upgrade() else { trap() }
}"#
            .replace("Family", family),
            0,
        )
    }
}
#[test]
fn tasks() {
    compare(
        r#"import std.sync.{Mutex, Channel}
fn main() {
    let m = Mutex.new(4)?
    var (tx, rx) = Channel.[int].bounded(1) catch _ => trap()
    scope s {
        let task = s.spawn(|| {
            var g = m.lock()
            with mut n = g.access() { n += 1 }
            (take g).unlock()
            tx.send(42) catch _ => trap()
        }) catch _ => trap()
        let Some(n) = rx.recv() catch _ => trap() else { trap() }
        assert(n == 42)
        (take task).join()
    }
    let Some(g) = m.try_lock() else { trap() }
    with n = g.inspect() { assert(n == 5) }
}"#,
        0,
    )
}
#[test]
fn channels_and_cancel() {
    compare(
        r#"import std.sync.{Channel, available_parallelism}
fn main() {
    assert(available_parallelism() > 0)
    var (tx, rx) = Channel.[int].bounded(1) catch _ => trap()
    tx.clone().close()
    let Err(.Empty) = rx.try_recv() else { trap() }
    tx.try_send(7) catch _ => trap()
    let Err(.Full(8)) = tx.try_send(8) else { trap() }
    let Ok(7) = rx.try_recv() else { trap() }
    (take tx).close()
    let Err(.Closed) = rx.try_recv() else { trap() }
    rx.close()
    scope s {
        assert(not s.is_cancelled())
        s.cancel()
        assert(s.is_cancelled())
    }
}"#,
        0,
    )
}
#[test]
fn sockets() {
    expect(
        r#"import std.net.{SocketAddr, TcpListener, TcpStream, UdpSocket}
import std.io.{IoError, Output, Write}
fn main() -> ! IoError {
    let addr = SocketAddr.v4(127, 0, 0, 1, 0)
    let parsed = SocketAddr.parse("127.0.0.1:4321")?
    print(parsed) catch _ => trap()
    let listener = TcpListener.bind(addr)?
    var client = TcpStream.connect(listener.local_addr()?)?
    var (peer, remote) = listener.accept()?
    assert(remote.port() != 0)
    client.write_all(b"A")?
    var buf = [0u8; 1]
    assert(peer.read(mut buf)? == 1 and buf[0] == b'A')
    peer.close()?
    var a = UdpSocket.bind(addr)?
    var b = UdpSocket.bind(addr)?
    assert(a.send_to(b"B", b.local_addr()?)? == 1)
    let (n, src) = b.recv_from(mut buf)?
    assert(n == 1 and buf[0] == b'B' and src == a.local_addr()?)
}"#,
        0,
        "127.0.0.1:4321\n",
        "",
    )
}
#[test]
fn compute() {
    compare(
        r#"import std.compute
portable fn id(x: f32) -> f32 { return x }
portable fn add(a: f32, b: f32) -> f32 { return a + b }
fn main() -> ! compute.Error {
    let t = compute.Tensor.from_span([1.0f32, 2.0, 3.0])?
    let gain = 3.0f32
    let scale = own |x: f32| x * gain
    let result = compute.map_to_host(.Cpu, t, scale)?
    assert(result[1] == 6.0)
    let sum = compute.map_reduce(.Cpu, t, id, add, seed: 4.0f32, policy: .FixedTree)?
    assert(sum == 10.0)
    let hist = compute.histogram_u8(.Cpu, b"aba")?
    assert(hist[97] == 2)
    if let Some(target) = compute.accelerator() {
        let mapped = compute.map_to_host(target, t, scale)?
        assert(mapped[1] == result[1])
        let reduced = compute.map_reduce(target, t, id, add, seed: 4.0f32, policy: .FixedTree)?
        assert(reduced == sum)
        let bins = compute.histogram_u8(target, b"aba")?
        assert(bins[97] == hist[97])
    }
}"#,
        0,
    )
}
#[test]
fn gpu() {
    if std::env::var_os("VERO_CPU_ONLY").is_some() || !device::gpu_required() {
        return;
    }
    compare(
        r#"import std.gpu
import std.compute.DeviceMutSpan
kernel[gpu] fn fill(grid: gpu.Grid[1, 1], mut xs: DeviceMutSpan[u32], value: u32)
    requires grid.groups().0 > 0
{
    for mut x in grid.partition(mut xs) { x = value }
}
fn main() -> ! gpu.Error {
    let d = gpu.open()?
    var buffer = d.allocate_zeroed.[u32](5)?
    var xs = mut buffer.span()
    match d.submit(fill, gpu.linear(0), mut xs, 42) {
        Ok(h) => { (take h).wait()?; trap() }
        Err(e) => assert(e == .Admission)
    }
    d.submit(fill, gpu.linear(2), mut xs, 42)?.wait()?
    var out = [0u32; 5]
    d.download_async(buffer.span(), mut out)?.wait()?
    for x in out { assert(x == 42) }
    let filled = d.allocate_filled(5, 9u32)?
    d.download_async(filled.span(), mut out)?.wait()?
    assert(out[4] == 9)
}"#,
        0,
    )
}
