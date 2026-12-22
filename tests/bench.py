#!/usr/bin/env python3
"""Benchmark Vero's project cache and hosted runtime. Requires Rust and LLVM 23.

Cold CLI samples clear the project cache, not the OS page cache. The shared
runtime archive is primed outside the timed region. Runtime samples measure
inside the native process (no compile or process startup time).

`--scale` raises the runtime workloads toward the 100k-connection design
goal: 100,000 simultaneously live fibers and 512 concurrent loopback TCP
clients, recording peak child RSS, the observed fd limit, and tail
(max/p90) sample latency alongside medians.
"""

import argparse
import json
import os
from pathlib import Path
import platform
import resource
import shlex
import shutil
import statistics
import subprocess
import sys
import tempfile
import time


REPO = Path(__file__).resolve().parents[1]
SAMPLES = 5
OPERATIONS = 10_000
TCP_CLIENTS = 16
CHANNEL_CAPACITY = 64

RUNTIME_SOURCE = r"""
import std.io.{IoError, Write}
import std.net.{SocketAddr, TcpListener, TcpStream}
import std.sync.{Atomic, Channel, Mutex}
import std.time.{Duration, Instant}

@derive(Debug)
enum BenchError { @from Io(IoError), @from Admission(SpawnError) }

const operations: int = @OPERATIONS@
const clients: int = @TCP_CLIENTS@
const channel_capacity: int = @CHANNEL_CAPACITY@

fn fibers() -> ! BenchError {
    let gate = Mutex.new(0)
    let done = Atomic.new(0)
    scope s {
        let held = gate.lock()
        for _ in 0..operations {
            s.spawn(|| {
                let turn = gate.lock()
                turn.unlock()
                done.fetch_add(1);
            })?;
        }
        # All fibers are live before any can finish. Scope drain joins them.
        assert(done.load() == 0)
        held.unlock()
    }
    assert(done.load() == operations)
}

fn channel() -> ! BenchError {
    var (tx, rx) = Channel[int].bounded(channel_capacity) catch _ => { assert(false); return }
    scope s {
        let producer = s.spawn(|| {
            for i in 0..operations {
                tx.send(i) catch _ => assert(false)
            }
            tx.close()
        })?
        for i in 0..operations {
            assert((rx.recv() catch _ => { assert(false); return }) == Some(i))
        }
        assert((rx.recv() catch _ => { assert(false); return }) == None)
        producer.join()
    }
}

fn echo(mut peer: TcpStream) -> ! IoError {
    var byte: Array[u8, 1] = [0]
    for _ in 0..(operations / clients) {
        assert(peer.read(mut byte)? == 1)
        peer.write_all(byte.span())?
    }
    assert(peer.read(mut byte)? == 0)
}

fn serve(take listener: TcpListener) -> ! BenchError {
    scope peers {
        for _ in 0..clients {
            var (peer, _) = listener.accept()?
            peers.spawn(own || {
                var peer = take peer
                echo(mut peer) catch _ => assert(false)
            })?;
        }
    }
}

fn request(addr: SocketAddr) -> ! IoError {
    var peer = TcpStream.connect(addr)?
    var reply: Array[u8, 1] = [0]
    for i in 0..(operations / clients) {
        let byte = [(i % 251).exact[u8]().or_trap()]
        peer.write_all(byte.span())?
        assert(peer.read(mut reply)? == 1 and reply[0] == byte[0])
    }
    peer.close()?
}

fn tcp() -> ! BenchError {
    let listener = TcpListener.bind(SocketAddr.v4(127, 0, 0, 1, 0))?
    let addr = listener.local_addr()?
    scope s(deadline: Instant.now().after(Duration.secs(60))) {
        let server = s.spawn(own || serve(take listener))?
        for _ in 0..clients {
            s.spawn(own || request(addr) catch _ => assert(false))?;
        }
        server.join()?
    }
}

fn main() -> ! BenchError {
    # Start the worker pool before any timed workload.
    scope warmup { warmup.spawn(|| {})?; }
    let start = Instant.now()
    fibers()?
    print(Instant.now().duration_since(start).as_ns())
    let start = Instant.now()
    channel()?
    print(Instant.now().duration_since(start).as_ns())
    let start = Instant.now()
    tcp()?
    print(Instant.now().duration_since(start).as_ns())
}
"""


def run(args, *, cwd, env, timeout=180):
    result = subprocess.run(
        args, cwd=cwd, env=env, capture_output=True, text=True, timeout=timeout,
    )
    if result.returncode:
        raise RuntimeError(
            f"{shlex.join(map(str, args))} exited with {result.returncode}\n"
            f"{result.stdout}{result.stderr}"
        )
    return result.stdout


def release_vero(env):
    output = run(
        ["cargo", "build", "--release", "--bin", "vero", "--message-format=json-render-diagnostics"],
        cwd=REPO, env=env, timeout=600,
    )
    for line in output.splitlines():
        message = json.loads(line)
        if (
            message.get("reason") == "compiler-artifact"
            and message.get("executable")
            and message["target"]["name"] == "vero"
            and "bin" in message["target"]["kind"]
        ):
            return Path(message["executable"]).resolve()
    raise RuntimeError("cargo did not report the release vero executable")


def bench_cli(vero, root, env, samples=SAMPLES):
    kv = root / "kv-server"
    shutil.copytree(
        REPO / "tests/specimens/kv-server", kv,
        ignore=shutil.ignore_patterns(".vero-cache", "build"),
    )
    server = kv / "server"
    manifest = ["--manifest", server / "vero.toml"]
    project_cache = server / ".vero-cache"
    custom = root / "custom" / "server"
    default = server / "build/bin/server"
    # Prime the shared runtime in this benchmark's own TMPDIR.
    run([vero, "build", *manifest, "-o", custom], cwd=root, env=env)
    results = {}
    for name, args, output in (
        ("check", ["check", *manifest], None),
        ("test", ["test", *manifest], None),
        ("build_default", ["build", *manifest], default),
        ("build_custom", ["build", *manifest, "-o", custom], custom),
    ):
        cold, warm = [], []
        for _ in range(samples):
            shutil.rmtree(project_cache)
            for timings in (cold, warm):
                if output is not None:
                    output.unlink(missing_ok=True)
                start = time.perf_counter_ns()
                stdout = run([vero, *args], cwd=root, env=env)
                timings.append((time.perf_counter_ns() - start) / 1e6)
                if name == "test" and "2 passed, 0 failed, 0 trapped" not in stdout:
                    raise RuntimeError(f"unexpected server test results: {stdout!r}")
                if output is not None and not os.access(output, os.X_OK):
                    raise RuntimeError(f"build did not install executable: {output}")
        cold_ms, warm_ms = statistics.median(cold), statistics.median(warm)
        results[name] = {
            "cold_ms": cold_ms, "warm_ms": warm_ms, "speedup": cold_ms / warm_ms,
            "cold_samples_ms": cold, "warm_samples_ms": warm,
        }
    return results


def bench_runtime(vero, root, env, samples=SAMPLES, operations=OPERATIONS, tcp_clients=TCP_CLIENTS):
    source = root / "benchmark.vro"
    text = RUNTIME_SOURCE.replace("@OPERATIONS@", str(operations))
    text = text.replace("@TCP_CLIENTS@", str(tcp_clients))
    text = text.replace("@CHANNEL_CAPACITY@", str(CHANNEL_CAPACITY))
    source.write_text(text, encoding="utf-8")
    binary = root / "benchmark"
    run([vero, "build", source, "-o", binary], cwd=root, env=env)
    names = ("fibers", "channel", "tcp")
    single = dict(env, VERO_WORKERS="1")
    results = {workers: {name: [] for name in names} for workers in ("default", "1")}
    peak_rss_bytes = 0
    for _ in range(samples):
        for workers, config in (("default", env), ("1", single)):
            stdout = run([binary], cwd=root, env=config)
            child_rss = resource.getrusage(resource.RUSAGE_CHILDREN).ru_maxrss
            # Linux reports KiB, macOS bytes; this is the peak over all
            # children so far, which is the honest observable here.
            peak_rss_bytes = max(peak_rss_bytes, child_rss if platform.system() == "Darwin" else child_rss * 1024)
            durations = [int(value) for value in stdout.splitlines()]
            if len(durations) != len(names) or min(durations) <= 0:
                raise RuntimeError(f"invalid runtime samples: {stdout!r}")
            for name, ns in zip(names, durations):
                results[workers][name].append(ns / 1e6)
    def summarize(samples):
        median_ms = statistics.median(samples)
        ordered = sorted(samples)
        return {
            "median_ms": median_ms,
            "p90_ms": ordered[min(len(ordered) - 1, int(0.9 * len(ordered)))],
            "max_ms": ordered[-1],
            "operations_per_second": operations * 1000 / median_ms,
            "samples_ms": samples,
        }

    return {
        "peak_child_rss_bytes": peak_rss_bytes,
        "nofile_soft": resource.getrlimit(resource.RLIMIT_NOFILE)[0],
        "workloads": {
            workers: {name: summarize(samples) for name, samples in workloads.items()}
            for workers, workloads in results.items()
        },
    }


def print_report(report):
    print(f"{report['host']} | {report['samples']} samples per configuration (median)")
    runtime_meta = report["runtime"]
    print(
        f"peak child RSS {runtime_meta['peak_child_rss_bytes'] / 1e6:.1f} MB | "
        f"RLIMIT_NOFILE soft {runtime_meta['nofile_soft']}"
    )
    print("\nkv-server CLI: cold/warm project cache, shared runtime already built")
    print(f"  {'command':<16} {'cold (ms)':>12} {'warm (ms)':>12} {'speedup':>10}")
    for name, sample in report["kv_server"].items():
        print(
            f"  {name:<16} {sample['cold_ms']:12.2f} "
            f"{sample['warm_ms']:12.2f} {sample['speedup']:9.1f}x"
        )
    print(
        f"\nRuntime: {report['operations']:,} operations each; channel capacity {CHANNEL_CAPACITY}; "
        f"TCP {report['tcp_clients']} persistent loopback clients"
    )
    print(f"  {'workers':<10} {'workload':<12} {'median (ms)':>13} {'p90 (ms)':>13} {'max (ms)':>13} {'ops/s':>14}")
    for workers, workloads in report["runtime"]["workloads"].items():
        for name, sample in workloads.items():
            print(
                f"  {workers:<10} {name:<12} {sample['median_ms']:13.2f} "
                f"{sample['p90_ms']:13.2f} {sample['max_ms']:13.2f} "
                f"{sample['operations_per_second']:14,.0f}"
            )


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--vero", type=Path, help="use an existing release vero instead of building")
    parser.add_argument("--json", action="store_true", help="emit JSON, including all timing samples")
    parser.add_argument("--scale", action="store_true", help="100k live fibers / 512 TCP clients")
    parser.add_argument("--operations", type=int, default=None, help="runtime operations per workload")
    parser.add_argument("--tcp-clients", type=int, default=None, help="concurrent loopback TCP clients")
    parser.add_argument("--samples", type=int, default=SAMPLES, help="samples per configuration")
    args = parser.parse_args()
    if args.operations is None:
        args.operations = 100_000 if args.scale else OPERATIONS
    if args.tcp_clients is None:
        args.tcp_clients = 512 if args.scale else TCP_CLIENTS
    env = {
        key: value for key, value in os.environ.items()
        if key not in {"VERO_NO_CACHE", "VERO_WORKERS", "VERO_FAIL_SPAWN_AT"}
    }
    vero = args.vero.resolve() if args.vero else release_vero(env)
    with tempfile.TemporaryDirectory(prefix="vero-bench-") as directory:
        root = Path(directory).resolve()
        env["TMPDIR"] = str(root)
        report = {
            "host": (
                f"{platform.system()} {platform.release()} {platform.machine()} "
                f"({os.cpu_count()} logical CPUs)"
            ),
            "vero": str(vero),
            "llvm_bin_dir": env.get("LLVM_BIN_DIR"),
            "samples": args.samples,
            "operations": args.operations,
            "channel_capacity": CHANNEL_CAPACITY,
            "tcp_clients": args.tcp_clients,
            "kv_server": bench_cli(vero, root, env, samples=args.samples),
            "runtime": bench_runtime(
                vero, root, env,
                samples=args.samples,
                operations=args.operations,
                tcp_clients=args.tcp_clients,
            ),
        }
    if args.json:
        print(json.dumps(report, indent=2))
    else:
        print_report(report)


if __name__ == "__main__":
    try:
        main()
    except (OSError, subprocess.SubprocessError, RuntimeError, ValueError) as error:
        sys.exit(f"bench: {error}")
