use serde_json::Value;
use std::fs;
use std::path::Path;
use std::process::{Command, Output, Stdio};
use std::thread;
use std::time::{Duration, Instant};
use vero::util::TempDir;

const IMPORTS: &str = r#"
import std.net.{SocketAddr, TcpListener, TcpStream, TcpReader, TcpWriter, UdpSocket}
import std.io.{IoError, Output, ProgressWrite, Write, write_all_progress}
import std.time.{Duration, Instant, sleep}
import std.sync.Atomic
@derive(Debug)
enum RunError { Storage(AllocationError), Io(IoError), Admission(SpawnError) }
fn loopback() -> SocketAddr { return SocketAddr.v4(127, 0, 0, 1, 0) }
"#;

fn cli(root: &Path) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_vero"));
    cmd.current_dir(root)
        .env_remove("VERO_FAIL_SPAWN_AT")
        .env_remove("VERO_WORKERS");
    cmd
}

fn success(out: Output) -> Output {
    assert!(
        out.status.success(),
        "{}\n{}\n{}",
        out.status,
        String::from_utf8_lossy(&out.stderr),
        String::from_utf8_lossy(&out.stdout)
    );
    out
}

fn build(root: &Path, source: &str) {
    fs::write(root.join("main.vro"), format!("{IMPORTS}{source}")).unwrap();
    success(cli(root).args(["check", "main.vro"]).output().unwrap());
    success(
        cli(root)
            .args(["build", "main.vro", "-o", "app"])
            .output()
            .unwrap(),
    );
}

fn execute(root: &Path, single: bool) -> Output {
    // An OS-blocked worker may not observe the Vero deadline. Bound the
    // native process independently; exec lets us kill the real entry point.
    let mut cmd = Command::new("/bin/sh");
    cmd.current_dir(root)
        .args(["-c", "ulimit -n 64 && exec ./app"])
        .env_remove("VERO_FAIL_SPAWN_AT")
        .env_remove("VERO_WORKERS")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if single {
        cmd.env("VERO_WORKERS", "1");
    }
    let mut child = cmd.spawn().unwrap();
    let deadline = Instant::now() + Duration::from_secs(15);
    while child.try_wait().unwrap().is_none() {
        if Instant::now() >= deadline {
            let _ = child.kill();
            let out = child.wait_with_output().unwrap();
            panic!("socket program did not drain (single={single}): {out:?}");
        }
        thread::sleep(Duration::from_millis(5));
    }
    success(child.wait_with_output().unwrap())
}

#[test]
fn concurrent_echo_and_socket_cleanup() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    build(dir.path(), TCP);
    for single in [false, true] {
        execute(dir.path(), single);
    }
}

#[test]
fn split_stream_lends_one_direction_to_a_scoped_child() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    build(
        dir.path(),
        r#"
fn receive(mut input: TcpReader) -> ! IoError {
    var buf: Array[u8, 1] = [0]
    assert(input.read(mut buf)? == 1 and buf[0] == 42)
}

fn send(mut output: TcpWriter) -> ! IoError {
    let msg: Array[u8, 1] = [42]
    assert(output.write_progress(msg[..])? == 1)
    output.flush()?
}

fn directions(mut socket: TcpStream) -> (TcpReader, TcpWriter) from socket {
    return mut socket.split()
}

fn exchange(mut socket: TcpStream) -> ! RunError {
    var (input, output) = directions(mut socket)
    scope s {
        s.spawn(|| { receive(mut input) catch _ => assert(false) }) catch cause => fail .Admission(take cause);
        send(mut output) catch cause => fail .Io(take cause)
    }
    socket.close() catch cause => fail .Io(take cause)
}

fn main() -> ! RunError {
    let listener = TcpListener.bind(loopback()) catch cause => fail .Io(take cause)
    let addr = listener.local_addr() catch cause => fail .Io(take cause)
    var client = TcpStream.connect(addr) catch cause => fail .Io(take cause)
    var (server, _) = listener.accept() catch cause => fail .Io(take cause)
    scope s {
        s.spawn(|| { exchange(mut server) catch _ => assert(false) }) catch cause => fail .Admission(take cause);
        exchange(mut client)?
    }
}
"#,
    );
    for single in [false, true] {
        execute(dir.path(), single);
    }
}

#[test]
fn indexed_tcp_directions_keep_their_owner_and_split_authority() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = dir.path();
    let source = r#"
fn exchange(mut sockets: [TcpStream]) -> ! SpawnError {
    var (first, rest) = mut sockets.split_at(1)
    var (input, output) = mut first[0].split()
    scope s {
        s.spawn(|| { var bytes = [0u8; 1]; let _ = input.read(mut bytes) })?;
        let _ = rest[0].close()
        let _ = output.write_all(b"x")
    }
    let _ = first[0].close()
}
fn main() {}
"#;
    fs::write(root.join("main.vro"), format!("{IMPORTS}{source}")).unwrap();
    success(cli(root).args(["check", "main.vro"]).output().unwrap());
    for owner in ["first[0]", "sockets[0]"] {
        let bad = source.replace("rest[0]", owner);
        fs::write(root.join("main.vro"), format!("{IMPORTS}{bad}")).unwrap();
        let out = cli(root).args(["check", "main.vro"]).output().unwrap();
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(
            !out.status.success()
                && err.contains("V1004")
                && err.contains(&format!("{owner}.close()")),
            "{err}"
        );
    }
}

#[test]
fn stop_frame_interrupts_a_backpressured_write_on_the_same_socket() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    build(
        dir.path(),
        r#"
fn main() -> ! RunError {
    let listener = TcpListener.bind(loopback()) catch cause => fail .Io(take cause)
    let addr = listener.local_addr() catch cause => fail .Io(take cause)
    var client = TcpStream.connect(addr) catch cause => fail .Io(take cause)
    var (server, _) = listener.accept() catch cause => fail .Io(take cause)
    let payload = Bytes.filled(16 * 1024 * 1024, b'x') catch cause => fail .Storage(take cause)
    let started = Atomic.new(false)
    var accepted = 0
    scope peers(deadline: Instant.now().after(Duration.secs(5))) {
        peers.spawn(|| {
            var (input, output) = mut server.split()
            scope request {
                let _ = request.spawn(|| {
                    var frame = [0u8; 1]
                    assert((input.read(mut frame) catch _ => trap()) == 1 and frame[0] == b'!')
                    request.cancel()
                }) catch _ => trap()
                started.store(true)
                match write_all_progress(mut output, payload[..]) {
                    Err((.Write(.Cancelled), prefix)) => { accepted = prefix },
                    _ => trap(),
                }
            }
            server.close() catch _ => trap()
        }) catch cause => fail .Admission(take cause);
        for not started.load() { sleep(Duration.ms(1)) catch _ => trap() }
        sleep(Duration.ms(50)) catch _ => trap()
        client.write_all(b"!") catch cause => fail .Io(take cause)
    }
    assert(accepted > 0 and accepted < payload.len())
    var received = 0
    var bytes = [0u8; 4096]
    for {
        let n = client.read(mut bytes) catch cause => fail .Io(take cause)
        if n == 0 { break }
        received += n
    }
    assert(received == accepted)
}
"#,
    );
    for single in [true, false] {
        execute(dir.path(), single);
    }
}

const TCP: &str = r#"
fn echo(mut stream: TcpStream, addr: SocketAddr) -> ! IoError {
    assert(stream.peer_addr()? == addr)
    var buf: Array[u8, 1] = [0]
    assert(stream.read(mut buf)? == 1)
    stream.write_all(buf[..])?
    stream.flush()?
}

fn client(addr: SocketAddr, byte: u8) -> ! IoError {
    var socket = TcpStream.connect(addr)?
    assert(socket.peer_addr()? == addr and socket.local_addr()?.port() != 0)
    sleep(Duration.ms(5)) catch _ => assert(false)
    let msg = [byte]
    assert(socket.write_progress(msg[..])? == 1)
    var echo: Array[u8, 1] = [0]
    assert(socket.read(mut echo)? == 1 and echo[0] == byte)
    assert(socket.read(mut echo)? == 0)
}

fn concurrent() -> ! RunError {
    let listener = TcpListener.bind(loopback()) catch cause => fail .Io(take cause)
    let addr = listener.local_addr() catch cause => fail .Io(take cause)
    assert(addr.port() != 0)
    scope s(deadline: Instant.now().after(Duration.secs(5))) {
        s.spawn(own || {
            let listener = take listener
            for _ in 0..8 {
                var (stream, peer) = listener.accept() catch _ => { assert(false); return }
                echo(mut stream, peer) catch _ => assert(false)
            }
        }) catch cause => fail .Admission(take cause);
        for byte in "12345678".bytes() {
            s.spawn(own || {
                sleep(Duration.ms(5)) catch _ => assert(false)
                client(addr, byte) catch _ => assert(false)
            }) catch cause => fail .Admission(take cause);
        }
    }
}

fn main() -> ! RunError {
    concurrent()?
    # Ordinary Drop has to release all three descriptor types under ulimit.
    for _ in 0..128 {
        let udp = UdpSocket.bind(loopback()) catch cause => fail .Io(take cause)
        assert((udp.local_addr() catch cause => fail .Io(take cause)).port() != 0)
        let listener = TcpListener.bind(loopback()) catch cause => fail .Io(take cause)
        let sock = TcpStream.connect(listener.local_addr() catch cause => fail .Io(take cause)) catch cause => fail .Io(take cause)
        let (peer, addr) = listener.accept() catch cause => fail .Io(take cause)
        assert(addr == (sock.local_addr() catch cause => fail .Io(take cause)) and (peer.peer_addr() catch cause => fail .Io(take cause)) == addr)
    }
    var listener = TcpListener.bind(loopback()) catch cause => fail .Io(take cause)
    listener.close() catch cause => fail .Io(take cause)
    listener.close() catch cause => fail .Io(take cause)
    let Err(.Open) = listener.accept() else { assert(false); return }
}
"#;

#[test]
fn cancellation_deregisters_reads_accepts_and_partial_writes() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    build(dir.path(), CANCELLATION);
    for single in [false, true] {
        execute(dir.path(), single);
    }
}

const CANCELLATION: &str = r#"
fn cancel_waits(explicit: bool) -> ! RunError {
    let listener = TcpListener.bind(loopback()) catch cause => fail .Io(take cause)
    var writer = TcpStream.connect(listener.local_addr() catch cause => fail .Io(take cause)) catch cause => fail .Io(take cause)
    var (reader, _) = listener.accept() catch cause => fail .Io(take cause)
    var buf: Array[u8, 2] = [42; 2]
    let started = Atomic.new(0)
    let start = Instant.now()
    let budget = if explicit { Duration.secs(8) } else { Duration.ms(200) }
    scope s(deadline: start.after(budget)) {
        s.spawn(once || {
            let listener = take listener
            started.fetch_add(1);
            let Err(.Cancelled) = listener.accept() else { assert(false); return }
        }) catch cause => fail .Admission(take cause);
        s.spawn(|| {
            started.fetch_add(1);
            let Err(.Cancelled) = reader.read(mut buf) else { assert(false); return }
        }) catch cause => fail .Admission(take cause);
        if explicit {
            for started.load() != 2 { sleep(Duration.ms(1)) catch _ => assert(false) }
            sleep(Duration.ms(15)) catch _ => assert(false)
            s.cancel()
        }
    }
    assert(Instant.now() < start.after(Duration.secs(3)))
    assert(started.load() == 2 and buf[0] == 42 and buf[1] == 42)
    # Reuse the same descriptor and backing buffer in a fresh context. The
    # cancelled wait must neither consume new input nor write to old storage.
    scope retry(deadline: Instant.now().after(Duration.secs(5))) {
        retry.spawn(|| {
            sleep(Duration.ms(5)) catch _ => assert(false)
            writer.write_all("!".bytes()) catch _ => assert(false)
        }) catch cause => fail .Admission(take cause);
        assert((reader.read(mut buf) catch cause => fail .Io(take cause)) == 1 and buf[0] == b'!' and buf[1] == 42)
    }
}

fn cancel_progress() -> ! RunError {
    let listener = TcpListener.bind(loopback()) catch cause => fail .Io(take cause)
    var writer = TcpStream.connect(listener.local_addr() catch cause => fail .Io(take cause)) catch cause => fail .Io(take cause)
    var (reader, _) = listener.accept() catch cause => fail .Io(take cause)
    let size = 16 * 1024 * 1024
    var payload: Bytes = Bytes.new()
    for _ in 0..size { payload.push(b'z') catch cause => fail .Storage(take cause) }
    var accepted = 0
    scope s(deadline: Instant.now().after(Duration.ms(150))) {
        s.spawn(|| {
            match write_all_progress(mut writer, payload[..]) {
                Err((.Write(.Cancelled), prefix)) => { accepted = prefix },
                _ => assert(false),
            }
        }) catch cause => fail .Admission(take cause);
    }
    assert(accepted > 0 and accepted < size)
    var received = 0
    var buf: Array[u8, 4096] = [0; 4096]
    scope drain(deadline: Instant.now().after(Duration.secs(5))) {
        drain.spawn(once || {
            var writer = take writer
            writer.write_all(payload[accepted..]) catch _ => assert(false)
            writer.close() catch _ => assert(false)
            writer.close() catch _ => assert(false)
            let (count, outcome) = writer.write_some("?".bytes())
            assert(count == 0)
            let Err(.Write) = outcome else { assert(false); return }
        }) catch cause => fail .Admission(take cause);
        for {
            let n = reader.read(mut buf) catch cause => fail .Io(take cause)
            if n == 0 { break }
            received += n
            assert(buf[0] == b'z' and buf[n - 1] == b'z')
        }
    }
    # TCP preserved the accepted prefix; retrying only the suffix must
    # neither duplicate bytes nor omit any when the receiver resumes.
    assert(received == size)
}

fn main() -> ! RunError {
    cancel_waits(true)?
    cancel_waits(false)?
    cancel_progress()?
}
"#;

#[test]
fn udp_and_address_values() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    build(dir.path(), UDP);
    for single in [false, true] {
        let out = execute(dir.path(), single);
        assert_eq!(out.stdout, b"127.0.0.1:4321 [::1]:4321\n");
    }
    let out = success(cli(dir.path()).args(["test", "main.vro"]).output().unwrap());
    assert!(String::from_utf8_lossy(&out.stdout).contains("1 passed, 0 failed"));
}

const UDP: &str = r#"
fn copy_share[T: Copy + Clone + Share + Send + Equal + Hash + Debug](value: T) -> T {
    let copied = value
    assert(copied == value)
    return value.clone()
}

fn roundtrip(a: SocketAddr) -> ! RunError {
    var server = UdpSocket.bind(a) catch cause => fail .Io(take cause)
    var client = UdpSocket.bind(a) catch cause => fail .Io(take cause)
    let server_addr = server.local_addr() catch cause => fail .Io(take cause)
    let client_addr = client.local_addr() catch cause => fail .Io(take cause)
    var buf: Array[u8, 3] = [0, 0, 99]
    scope s(deadline: Instant.now().after(Duration.secs(5))) {
        s.spawn(|| {
            let (n, peer) = server.recv_from(mut buf) catch _ => { assert(false); return }
            assert(n == 2 and peer == client_addr and buf[0] == b'p' and buf[2] == 99)
            let sent = server.send_to("ok".bytes(), peer) catch _ => 0
            assert(sent == 2)
        }) catch cause => fail .Admission(take cause);
        s.spawn(|| {
            sleep(Duration.ms(5)) catch _ => assert(false)
            let sent = client.send_to("ping".bytes()[..2], server_addr) catch _ => 0
            assert(sent == 2)
            var reply: Array[u8, 2] = [0; 2]
            let (n, peer) = client.recv_from(mut reply) catch _ => { assert(false); return }
            assert(n == 2 and peer == server_addr and reply[1] == b'k')
        }) catch cause => fail .Admission(take cause);
    }
    server.close() catch cause => fail .Io(take cause)
    let Err(.Write) = server.send_to("".bytes(), client_addr) else { assert(false); return }
}

fn addresses() -> ! RunError {
    let ipv4 = SocketAddr.parse("127.0.0.1:4321") catch cause => fail .Io(take cause)
    let ipv6 = SocketAddr.parse("[0:0:0:0:0:0:0:1]:4321") catch cause => fail .Io(take cause)
    assert(ipv4 == SocketAddr.v4(127, 0, 0, 1, 4321) and ipv4 != ipv6)
    assert(copy_share(ipv6).port() == 4321)
    var mapping = Map.[SocketAddr, int].new()
    mapping.insert(ipv6, 4) catch _ => assert(false)
    assert(mapping.get(SocketAddr.parse("[::1]:4321") catch cause => fail .Io(take cause)) == Some(4))
    let Err(.Argument) = SocketAddr.parse("localhost:4321") else { assert(false); return }
    let Err(.Argument) = SocketAddr.parse("127.0.0.1:65536") else { assert(false); return }
}

fn main() -> ! RunError {
    addresses()?
    roundtrip(loopback())?
    roundtrip(SocketAddr.parse("[::1]:0") catch cause => fail .Io(take cause))?
    print(SocketAddr.parse("127.0.0.1:4321") catch cause => fail .Io(take cause), SocketAddr.parse("[::1]:4321") catch cause => fail .Io(take cause)) catch _ => assert(false)
}

test "socket address and UDP" -> ! RunError {
    addresses()?
    roundtrip(loopback())?
}
"#;

#[test]
fn socket_api_effects_and_affinity_rejections() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = dir.path();
    fs::write(
        root.join("api.vro"),
        "pub import std.net.{SocketAddr, TcpListener, TcpStream, TcpReader, TcpWriter, UdpSocket}\n",
    )
    .unwrap();
    let out = success(
        cli(root)
            .args(["inspect", "api.vro", "--api"])
            .output()
            .unwrap(),
    );
    let api: Value = serde_json::from_slice(&out.stdout).unwrap();
    let decls = api["declarations"].as_array().unwrap();
    let info = |name: &str| decls.iter().find(|d| d["name"] == name).unwrap();
    for (name, suspends) in [
        ("SocketAddr.v4", false),
        ("SocketAddr.parse", false),
        ("SocketAddr.port", false),
        ("TcpListener.bind", false),
        ("TcpListener.local_addr", false),
        ("TcpListener.accept", true),
        ("TcpListener.close", false),
        ("TcpStream.connect", true),
        ("TcpStream.local_addr", false),
        ("TcpStream.peer_addr", false),
        ("TcpStream.read", true),
        ("TcpStream.split", false),
        ("TcpReader.read", true),
        ("TcpStream.close", false),
        ("UdpSocket.bind", false),
        ("UdpSocket.local_addr", false),
        ("UdpSocket.close", false),
        ("UdpSocket.send_to", true),
        ("UdpSocket.recv_from", true),
    ] {
        assert_eq!(info(name)["may_suspend"], suspends, "{name}");
    }
    assert_eq!(info("SocketAddr")["copy"], true);
    assert_eq!(info("SocketAddr")["debug"], true);
    assert!(!decls.iter().any(|d| d["name"] == "SocketAddr.format_into"));
    let impls = api["impls"].as_array().unwrap();
    let effect = |target: &str, tr: &str, method: &str| {
        let imp = impls
            .iter()
            .find(|imp| imp["target"] == target && imp["trait"] == tr)
            .unwrap();
        imp["method_effects"]
            .as_array()
            .unwrap()
            .iter()
            .find(|effect| effect["name"] == method)
            .unwrap()["may_suspend"]
            .as_bool()
            .unwrap()
    };
    for resource in ["TcpListener", "TcpStream", "UdpSocket"] {
        assert_eq!(info(resource)["copy"], false);
        assert_eq!(info(resource)["fields"], serde_json::json!([]));
        assert!(!effect(resource, "Drop", "drop"));
    }
    assert!(effect("TcpReader", "Read", "read"));
    assert!(effect("TcpWriter", "ProgressWrite", "write_some"));
    assert!(effect("TcpStream", "Read", "read"));
    assert!(effect("TcpStream", "Write", "write_all"));
    assert!(effect("TcpStream", "TextSink", "write_str"));
    assert!(!effect("TcpStream", "Output", "flush"));
    assert!(effect("TcpStream", "ProgressWrite", "write_some"));
    assert!(effect("TcpStream", "ProgressWrite", "write_progress"));
    assert!(effect("SocketAddr", "Display", "display"));

    for (source, site, diagnostic) in [
        (
            r#"
struct Guard { listener: TcpListener }
impl Drop for Guard {
    fn drop(mut self) {
        match self.listener.accept() { _ => () }
    }
}
"#,
            "self.listener.accept()",
            "Drop.drop must be non-suspending",
        ),
        (
            r#"
portable fn bad(addr: SocketAddr) {
    match TcpStream.connect(addr) { _ => () }
}
"#,
            "TcpStream.connect(addr)",
            "portable fn",
        ),
        (
            r#"
fn shared[T: Share](value: T) {}
fn bad(sock: UdpSocket) { shared(sock) }
"#,
            "shared(sock)",
            "Share",
        ),
        (
            r#"
fn dup[T: Copy](value: T) {}
fn bad(sock: TcpStream) { dup(sock) }
"#,
            "dup(sock)",
            "Copy",
        ),
        (
            r#"
fn bad(take sock: TcpStream) -> TcpReader {
    var socket = take sock
    var (input, _) = mut socket.split()
    return take input
}
"#,
            "return take input",
            "escape",
        ),
        (
            r#"
fn store[T: Storable](t: T) {}
fn bad(mut sock: TcpStream) {
    var (_, output) = mut sock.split()
    store(output)
}
"#,
            "store(output)",
            "Storable",
        ),
        (
            r#"
fn bad(mut sock: TcpStream, mut buf: [u8]) -> ! RunError {
    var (input, _) = mut sock.split()
    scope s {
        s.spawn(|| { let _ = input.read(mut buf) }) catch cause => fail .Admission(cause);
        let _ = sock.close()
    }
}
"#,
            "sock.close()",
            "loan",
        ),
        (
            r#"
fn bad(mut sock: TcpStream, mut buf: [u8]) -> ! RunError {
    var (input, _) = mut sock.split()
    scope s {
        s.spawn(|| { let _ = input.read(mut buf) }) catch cause => fail .Admission(cause);
        var second: Array[u8, 1] = [0]
        let _ = input.read(mut second)
    }
}
"#,
            "input.read(mut second)",
            "loan",
        ),
        (
            r#"
fn bad(mut sock: TcpStream, mut buf: [u8]) -> ! RunError {
    scope s {
        s.spawn(|| { let _ = sock.read(mut buf) }) catch cause => fail .Admission(cause);
        buf[0] = 42
    }
}
"#,
            "buf[0] = 42",
            "loan",
        ),
    ] {
        let source = format!("{IMPORTS}{source}");
        let expected_line = source.lines().position(|line| line.contains(site)).unwrap() + 1;
        fs::write(root.join("bad.vro"), source).unwrap();
        let out = cli(root)
            .args(["check", "bad.vro", "--message-format", "json"])
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(
            !out.status.success()
                && stderr.lines().any(|line| {
                    let d: Value = serde_json::from_str(line).unwrap();
                    d["class"] == "invalid_source"
                        && d["primary"]["line"] == expected_line
                        && d["message"].as_str().unwrap().contains(diagnostic)
                }),
            "expected {diagnostic} at line {expected_line}: {stderr}"
        );
    }
}

#[test]
fn udp_recv_from_cancellation_reuses_socket_and_early_exit() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    build(dir.path(), UDP_CANCEL);
    for single in [false, true] {
        execute(dir.path(), single);
    }
}

const UDP_CANCEL: &str = r#"
fn cancel_udp_recv(explicit: bool) -> ! RunError {
    var server = UdpSocket.bind(loopback()) catch cause => fail .Io(take cause)
    var client = UdpSocket.bind(loopback()) catch cause => fail .Io(take cause)
    let server_addr = server.local_addr() catch cause => fail .Io(take cause)
    let client_addr = client.local_addr() catch cause => fail .Io(take cause)
    var buf: Array[u8, 3] = [42; 3]
    let started = Atomic.new(0)
    let start = Instant.now()
    let budget = if explicit { Duration.secs(8) } else { Duration.ms(200) }
    scope s(deadline: start.after(budget)) {
        s.spawn(|| {
            started.fetch_add(1);
            let Err(.Cancelled) = server.recv_from(mut buf) else { assert(false); return }
        }) catch cause => fail .Admission(take cause);
        if explicit {
            for started.load() != 1 { sleep(Duration.ms(1)) catch _ => assert(false) }
            sleep(Duration.ms(15)) catch _ => assert(false)
            s.cancel()
        }
    }
    assert(Instant.now() < start.after(Duration.secs(3)))
    assert(started.load() == 1 and buf[0] == 42 and buf[1] == 42 and buf[2] == 42)
    # Reuse the same socket in a fresh context: the cancelled wait must not
    # consume a datagram sent afterwards or disturb the buffer.
    scope retry(deadline: Instant.now().after(Duration.secs(5))) {
        assert((client.send_to("hi".bytes(), server_addr) catch cause => fail .Io(take cause)) == 2)
        let (n, peer) = server.recv_from(mut buf) catch cause => fail .Io(take cause)
        assert(n == 2 and peer == client_addr and buf[0] == b'h' and buf[1] == b'i' and buf[2] == 42)
    }
    # Close and reopen: the fresh socket reuses the freed descriptor, so a
    # leaked readiness registration for the old socket would corrupt this.
    server.close() catch cause => fail .Io(take cause)
    server.close() catch cause => fail .Io(take cause)
    server = UdpSocket.bind(loopback()) catch cause => fail .Io(take cause)
    let reopened_addr = server.local_addr() catch cause => fail .Io(take cause)
    assert(reopened_addr.port() != 0)
    scope again(deadline: Instant.now().after(Duration.secs(5))) {
        assert((client.send_to("ok".bytes(), reopened_addr) catch cause => fail .Io(take cause)) == 2)
        var reply: Array[u8, 2] = [7; 2]
        let (n, peer) = server.recv_from(mut reply) catch cause => fail .Io(take cause)
        assert(n == 2 and peer == client_addr and reply[0] == b'o' and reply[1] == b'k')
    }
}

fn early_exit_udp(mut server: UdpSocket, mut buf: Array[u8, 3], done: Atomic[int]) -> ! RunError {
    scope s {
        s.spawn(|| {
            let Err(.Cancelled) = server.recv_from(mut buf) else { assert(false); return }
            done.fetch_add(1);
        }) catch cause => fail .Admission(take cause);
        sleep(Duration.ms(15)) catch _ => assert(false)
        # Early fail exit: leaving this scope requests cancellation and
        # drains the blocked receiver before the error reaches the caller.
        match SocketAddr.parse("bad") {
            Err(err) => fail .Io(err),
            Ok(_) => assert(false),
        }
    }
}

fn main() -> ! RunError {
    cancel_udp_recv(true)?
    cancel_udp_recv(false)?
    for _ in 0..3 {
        cancel_udp_recv(true)?
    }
    var server = UdpSocket.bind(loopback()) catch cause => fail .Io(take cause)
    var client = UdpSocket.bind(loopback()) catch cause => fail .Io(take cause)
    let server_addr = server.local_addr() catch cause => fail .Io(take cause)
    let client_addr = client.local_addr() catch cause => fail .Io(take cause)
    var buf: Array[u8, 3] = [42; 3]
    let done = Atomic.new(0)
    let Err(.Io(.Argument)) = early_exit_udp(mut server, mut buf, done) else { assert(false); return }
    assert(done.load() == 1 and buf[0] == 42 and buf[1] == 42 and buf[2] == 42)
    scope retry(deadline: Instant.now().after(Duration.secs(5))) {
        assert((client.send_to("yo".bytes(), server_addr) catch cause => fail .Io(take cause)) == 2)
        let (n, peer) = server.recv_from(mut buf) catch cause => fail .Io(take cause)
        assert(n == 2 and peer == client_addr and buf[0] == b'y' and buf[1] == b'o' and buf[2] == 42)
    }
}
"#;

#[test]
fn repeated_blocked_io_cancellation_cycles_close_and_reopen() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    build(dir.path(), CYCLES);
    for single in [false, true] {
        execute(dir.path(), single);
    }
}

const CYCLES: &str = r#"
fn accept_read_cycle(explicit: bool) -> ! RunError {
    let listener = TcpListener.bind(loopback()) catch cause => fail .Io(take cause)
    var writer = TcpStream.connect(listener.local_addr() catch cause => fail .Io(take cause)) catch cause => fail .Io(take cause)
    var (reader, _) = listener.accept() catch cause => fail .Io(take cause)
    var buf: Array[u8, 2] = [42; 2]
    let started = Atomic.new(0)
    let start = Instant.now()
    let budget = if explicit { Duration.secs(8) } else { Duration.ms(200) }
    scope s(deadline: start.after(budget)) {
        s.spawn(once || {
            let listener = take listener
            started.fetch_add(1);
            let Err(.Cancelled) = listener.accept() else { assert(false); return }
        }) catch cause => fail .Admission(take cause);
        s.spawn(|| {
            started.fetch_add(1);
            let Err(.Cancelled) = reader.read(mut buf) else { assert(false); return }
        }) catch cause => fail .Admission(take cause);
        if explicit {
            for started.load() != 2 { sleep(Duration.ms(1)) catch _ => assert(false) }
            sleep(Duration.ms(15)) catch _ => assert(false)
            s.cancel()
        }
    }
    assert(Instant.now() < start.after(Duration.secs(3)))
    assert(started.load() == 2 and buf[0] == 42 and buf[1] == 42)
    scope retry(deadline: Instant.now().after(Duration.secs(5))) {
        retry.spawn(|| {
            sleep(Duration.ms(5)) catch _ => assert(false)
            writer.write_all("!".bytes()) catch _ => assert(false)
        }) catch cause => fail .Admission(take cause);
        assert((reader.read(mut buf) catch cause => fail .Io(take cause)) == 1 and buf[0] == b'!' and buf[1] == 42)
    }
    reader.close() catch cause => fail .Io(take cause)
    writer.close() catch cause => fail .Io(take cause)
    writer.close() catch cause => fail .Io(take cause)
    # The listener was dropped by the cancelled acceptor; the next cycle
    # reopens fresh descriptors on the freed numbers.
}

fn partial_write_cycle() -> ! RunError {
    var listener = TcpListener.bind(loopback()) catch cause => fail .Io(take cause)
    var writer = TcpStream.connect(listener.local_addr() catch cause => fail .Io(take cause)) catch cause => fail .Io(take cause)
    var (reader, _) = listener.accept() catch cause => fail .Io(take cause)
    let size = 8 * 1024 * 1024
    var payload: Bytes = Bytes.new()
    for _ in 0..size { payload.push(b'z') catch cause => fail .Storage(take cause) }
    var accepted = 0
    scope s(deadline: Instant.now().after(Duration.ms(150))) {
        s.spawn(|| {
            match write_all_progress(mut writer, payload[..]) {
                Err((.Write(.Cancelled), prefix)) => { accepted = prefix },
                _ => assert(false),
            }
        }) catch cause => fail .Admission(take cause);
    }
    assert(accepted > 0 and accepted < size)
    var received = 0
    var buf: Array[u8, 4096] = [0; 4096]
    scope drain(deadline: Instant.now().after(Duration.secs(5))) {
        drain.spawn(once || {
            var writer = take writer
            writer.write_all(payload[accepted..]) catch _ => assert(false)
            writer.close() catch _ => assert(false)
        }) catch cause => fail .Admission(take cause);
        for {
            let n = reader.read(mut buf) catch cause => fail .Io(take cause)
            if n == 0 { break }
            received += n
            assert(buf[0] == b'z' and buf[n - 1] == b'z')
        }
    }
    assert(received == size)
    reader.close() catch cause => fail .Io(take cause)
    listener.close() catch cause => fail .Io(take cause)
}

fn connect_cancel_cycle() -> ! RunError {
    # TEST-NET-1: no listener answers, so connect either stays blocked until
    # cancellation or fails outright; it must never hang the drain.
    let target = SocketAddr.parse("192.0.2.1:65000") catch cause => fail .Io(take cause)
    let started = Atomic.new(0)
    let start = Instant.now()
    scope s(deadline: Instant.now().after(Duration.secs(5))) {
        s.spawn(|| {
            started.fetch_add(1);
            match TcpStream.connect(target) {
                Err(.Cancelled) => {},
                Err(.Open) => {},
                Err(_) => assert(false),
                Ok(_) => assert(false),
            }
        }) catch cause => fail .Admission(take cause);
        for started.load() != 1 { sleep(Duration.ms(1)) catch _ => assert(false) }
        sleep(Duration.ms(15)) catch _ => assert(false)
        s.cancel()
    }
    assert(started.load() == 1 and Instant.now() < start.after(Duration.secs(3)))
    # The cancelled/failed connect dropped its descriptor; a fresh
    # connection on a reused descriptor must work normally.
    var listener = TcpListener.bind(loopback()) catch cause => fail .Io(take cause)
    var client = TcpStream.connect(listener.local_addr() catch cause => fail .Io(take cause)) catch cause => fail .Io(take cause)
    var (peer, _) = listener.accept() catch cause => fail .Io(take cause)
    assert((client.write_progress("x".bytes()) catch cause => fail .Io(take cause)) == 1)
    var buf: Array[u8, 1] = [0]
    assert((peer.read(mut buf) catch cause => fail .Io(take cause)) == 1 and buf[0] == b'x')
    client.close() catch cause => fail .Io(take cause)
    peer.close() catch cause => fail .Io(take cause)
    listener.close() catch cause => fail .Io(take cause)
}

fn main() -> ! RunError {
    for _ in 0..6 {
        accept_read_cycle(true)?
    }
    accept_read_cycle(false)?
    partial_write_cycle()?
    partial_write_cycle()?
    connect_cancel_cycle()?
}
"#;

#[test]
fn mixed_load_echo_parked_readers_and_channel_drain() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    build(dir.path(), MIXED);
    for single in [false, true] {
        execute(dir.path(), single);
    }
}

const MIXED: &str = r#"
import std.sync.{Arc, Channel}
fn atomic_value(counter: Arc[Atomic[int]]) -> int {
    with value = counter.inspect() { return value.load() }
}

fn echo_once(mut stream: TcpStream, addr: SocketAddr) -> ! IoError {
    assert(stream.peer_addr()? == addr)
    var buf: Array[u8, 1] = [0]
    assert(stream.read(mut buf)? == 1)
    stream.write_all(buf[..])?
    stream.flush()?
}

fn parked_tcp() -> ! RunError {
    let listener = TcpListener.bind(loopback()) catch cause => fail .Io(take cause)
    var writer = TcpStream.connect(listener.local_addr() catch cause => fail .Io(take cause)) catch cause => fail .Io(take cause)
    var (reader, _) = listener.accept() catch cause => fail .Io(take cause)
    var buf: Array[u8, 2] = [42; 2]
    scope mine(deadline: Instant.now().after(Duration.ms(250))) {
        let Err(.Cancelled) = reader.read(mut buf) else { assert(false); return }
    }
    assert(buf[0] == 42 and buf[1] == 42)
    writer.write_str("!") catch cause => fail .Io(take cause)
    assert((reader.read(mut buf) catch cause => fail .Io(take cause)) == 1 and buf[0] == b'!' and buf[1] == 42)
}

fn parked_udp() -> ! RunError {
    var server = UdpSocket.bind(loopback()) catch cause => fail .Io(take cause)
    var client = UdpSocket.bind(loopback()) catch cause => fail .Io(take cause)
    let server_addr = server.local_addr() catch cause => fail .Io(take cause)
    let client_addr = client.local_addr() catch cause => fail .Io(take cause)
    var buf: Array[u8, 3] = [42; 3]
    scope mine(deadline: Instant.now().after(Duration.ms(250))) {
        let Err(.Cancelled) = server.recv_from(mut buf) else { assert(false); return }
    }
    assert(buf[0] == 42 and buf[1] == 42 and buf[2] == 42)
    assert((client.send_to("hi".bytes(), server_addr) catch cause => fail .Io(take cause)) == 2)
    let (n, peer) = server.recv_from(mut buf) catch cause => fail .Io(take cause)
    assert(n == 2 and peer == client_addr and buf[0] == b'h' and buf[1] == b'i' and buf[2] == 42)
}

fn parked_channel() {
    var (tx, rx) = Channel.[int].bounded(1) catch _ => { assert(false); return }
    scope mine(deadline: Instant.now().after(Duration.ms(250))) {
        let Err(.Cancelled) = rx.recv() else { assert(false); return }
    }
    tx.send(42) catch _ => assert(false)
    let Some(value) = rx.recv() catch _ => { assert(false); return } else { assert(false); return }
    assert(value == 42)
}

fn mixed() -> ! RunError {
    let listener = TcpListener.bind(loopback()) catch cause => fail .Io(take cause)
    let addr = listener.local_addr() catch cause => fail .Io(take cause)
    let clients_started = Arc.new(Atomic.new(0)) catch cause => fail .Storage(take cause)
    let echoed = Arc.new(Atomic.new(0)) catch cause => fail .Storage(take cause)
    let parked_done = Atomic.new(0)
    var (tx, rx) = Channel.[int].bounded(4) catch _ => { assert(false); return }
    let sender = tx.clone()
    let start = Instant.now()
    let watchdog = start.after(Duration.secs(5))
    scope s(deadline: start.after(Duration.secs(8))) {
        s.spawn(once || {
            let listener = take listener
            for _ in 0..12 {
                var (stream, peer) = listener.accept() catch _ => { assert(false); return }
                echo_once(mut stream, peer) catch _ => assert(false)
            }
        }) catch cause => fail .Admission(take cause);
        for byte in "123456789abc".bytes() {
            let started_counter = clients_started.share()
            let echoed_counter = echoed.share()
            s.spawn(own || {
                var socket = TcpStream.connect(addr) catch _ => { assert(false); return }
                let peer = socket.peer_addr() catch _ => { assert(false); return }
                assert(peer == addr)
                with counter = started_counter.inspect() { counter.fetch_add(1); }
                sleep(Duration.ms(400)) catch _ => assert(false)
                let msg = [byte]
                let written = socket.write_progress(msg[..]) catch _ => 0
                assert(written == 1)
                var echo_buf: Array[u8, 1] = [0]
                let got = socket.read(mut echo_buf) catch _ => 0
                assert(got == 1 and echo_buf[0] == byte)
                let eof = socket.read(mut echo_buf) catch _ => -1
                assert(eof == 0)
                with counter = echoed_counter.inspect() { counter.fetch_add(1); }
            }) catch cause => fail .Admission(take cause);
        }
        for _ in 0..4 {
            s.spawn(|| {
                parked_tcp() catch _ => assert(false)
                parked_done.fetch_add(1);
            }) catch cause => fail .Admission(take cause);
        }
        for _ in 0..2 {
            s.spawn(|| {
                parked_udp() catch _ => assert(false)
                parked_done.fetch_add(1);
            }) catch cause => fail .Admission(take cause);
        }
        s.spawn(|| {
            parked_channel()
            parked_done.fetch_add(1);
        }) catch cause => fail .Admission(take cause);
        s.spawn(once || {
            for n in 0..24 {
                sender.send(n) catch _ => assert(false)
            }
        }) catch cause => fail .Admission(take cause);
        var sum = 0
        for _ in 0..24 {
            let Some(n) = rx.recv() catch _ => { assert(false); return } else { assert(false); return }
            sum += n
        }
        assert(sum == 276)
        # Clients and the acceptor must keep progressing while the parked
        # readers above are still waiting for their own deadlines.
        for atomic_value(clients_started) != 12 {
            assert(Instant.now() < watchdog)
            sleep(Duration.ms(2)) catch _ => assert(false)
        }
        for atomic_value(echoed) != 12 or parked_done.load() != 7 {
            assert(Instant.now() < watchdog)
            sleep(Duration.ms(2)) catch _ => assert(false)
        }
    }
    assert(atomic_value(echoed) == 12 and parked_done.load() == 7)
    assert(Instant.now() < start.after(Duration.secs(4)))
}

fn main() -> ! RunError {
    mixed()?
}
"#;
