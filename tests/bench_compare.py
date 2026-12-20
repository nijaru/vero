#!/usr/bin/env python3
"""Comparative kernels: Vero vs Rust vs Go on identical workloads.

Each program builds the same deterministic workload (same LCG), times the
kernel inside the process, and prints `<nanoseconds>` then `<checksum>`.
Checksums must agree across languages per kernel; the harness asserts that
before reporting medians, so a faster-but-different computation cannot win
silently. Search is reported naive-vs-naive (same algorithm) plus each
ecosystem's optimized library search (memchr / bytes.Index) as separate
rows. Requires Rust and LLVM 23 for the Vero/Rust builds; Go is used when
a `go` binary is on PATH (or passed via --go-binary), otherwise Go rows
are skipped and the report says so.
"""

import argparse
import json
import os
from pathlib import Path
import platform
import statistics
import subprocess
import sys
import tempfile
import time

REPO = Path(__file__).resolve().parents[1]
SAMPLES = 5
KERNELS = ("search", "search_lib", "json", "sort")

VERO_PROGRAMS = {
    "search": r"""
import std.time.{Duration, Instant}

fn main() {
    var hay = List[u8].new()
    var x: i64 = 123456789
    for _ in 0..8388608 {
        x = x * 48271 % 2147483647
        hay.push(u8.from((x >> 16) & 255))?
    }
    let needle: Array[u8, 8] = [222, 173, 190, 239, 1, 2, 3, 4]
    var at = 0
    while at < hay.len() {
        for j in 0..8 { hay[at + j] = needle[j] }
        at += 1048576
    }
    let start = Instant.now()
    var count = 0
    var i = 0
    while i + 8 <= hay.len() {
        var hit = true
        var j = 0
        while j < 8 {
            if hay[i + j] != needle[j] { hit = false; break }
            j += 1
        }
        if hit { count += 1 }
        i += 1
    }
    print(Instant.now().duration_since(start).as_ns())
    print(count)
}
""",
    "json": r"""
import std.json.validate
import std.time.{Duration, Instant}

fn main() {
    let doc = "{\"name\":\"item\",\"size\":12345,\"tags\":[\"a\",\"b\"],\"ok\":true}"
    var ok = 0
    let start = Instant.now()
    for _ in 0..200000 {
        match validate(doc) {
            Ok(()) => { ok += 1 },
            Err(_) => (),
        }
    }
    print(Instant.now().duration_since(start).as_ns())
    print(ok)
}
""",
    "sort": r"""
import std.time.{Duration, Instant}

fn main() {
    var xs = List[i64].new()
    var x: i64 = 123456789
    for _ in 0..1000000 {
        x = x * 48271 % 2147483647
        xs.push(x)?
    }
    let start = Instant.now()
    xs.sort_by(|a, b| Order.cmp(a, b))
    print(Instant.now().duration_since(start).as_ns())
    var digest: i64 = 0
    for i in 0..xs.len() {
        if i > 0 { assert(xs[i - 1] <= xs[i]) }
        digest = (digest * 31 + xs[i]) % 2147483647
    }
    print(digest)
}
""",
}

RUST_PROGRAM = r"""
use std::time::Instant;

fn haystack() -> Vec<u8> {
    let mut x: i64 = 123456789;
    let mut hay = Vec::with_capacity(8388608);
    for _ in 0..8388608 {
        x = x * 48271 % 2147483647;
        hay.push(((x >> 16) & 0xff) as u8);
    }
    const NEEDLE: [u8; 8] = [222, 173, 190, 239, 1, 2, 3, 4];
    let mut at = 0;
    while at < hay.len() {
        hay[at..at + 8].copy_from_slice(&NEEDLE);
        at += 1048576;
    }
    hay
}

fn search() {
    let hay = haystack();
    const NEEDLE: [u8; 8] = [222, 173, 190, 239, 1, 2, 3, 4];
    let start = Instant::now();
    let mut count = 0u64;
    let mut i = 0;
    while i + 8 <= hay.len() {
        let mut hit = true;
        for j in 0..8 {
            if hay[i + j] != NEEDLE[j] { hit = false; break; }
        }
        if hit { count += 1; }
        i += 1;
    }
    println!("{}", start.elapsed().as_nanos());
    println!("{count}");
}

fn search_lib() {
    let hay = haystack();
    const NEEDLE: [u8; 8] = [222, 173, 190, 239, 1, 2, 3, 4];
    let start = Instant::now();
    let mut count = 0u64;
    let mut pos = 0;
    while let Some(found) = memchr::memmem::find(&hay[pos..], &NEEDLE) {
        count += 1;
        pos += found + 1;
    }
    println!("{}", start.elapsed().as_nanos());
    println!("{count}");
}

fn json() {
    let doc = "{\"name\":\"item\",\"size\":12345,\"tags\":[\"a\",\"b\"],\"ok\":true}";
    let start = Instant::now();
    let mut ok = 0u64;
    for _ in 0..200000 {
        if serde_json::from_str::<serde::de::IgnoredAny>(doc).is_ok() { ok += 1; }
    }
    println!("{}", start.elapsed().as_nanos());
    println!("{ok}");
}

fn sort() {
    let mut x: i64 = 123456789;
    let mut xs = Vec::with_capacity(1000000);
    for _ in 0..1000000 {
        x = x * 48271 % 2147483647;
        xs.push(x);
    }
    let start = Instant::now();
    xs.sort();
    println!("{}", start.elapsed().as_nanos());
    assert!(xs.is_sorted());
    println!("{}", xs.iter().fold(0i64, |d, x| (d * 31 + x) % 2147483647));
}

fn main() {
    match std::env::args().nth(1).unwrap().as_str() {
        "search" => search(),
        "search_lib" => search_lib(),
        "json" => json(),
        "sort" => sort(),
        _ => panic!("unknown kernel"),
    }
}
"""

GO_PROGRAM = r"""
package main

import (
	"bytes"
	"cmp"
	"encoding/json"
	"fmt"
	"os"
	"slices"
	"time"
)

func haystack() []byte {
	var x int64 = 123456789
	hay := make([]byte, 0, 8388608)
	for i := 0; i < 8388608; i++ {
		x = x * 48271 % 2147483647
		hay = append(hay, byte((x>>16)&0xff))
	}
	needle := []byte{222, 173, 190, 239, 1, 2, 3, 4}
	for at := 0; at < len(hay); at += 1048576 {
		copy(hay[at:at+8], needle)
	}
	return hay
}

func main() {
	needle := []byte{222, 173, 190, 239, 1, 2, 3, 4}
	switch os.Args[1] {
	case "search_lib":
		hay := haystack()
		start := time.Now()
		var count uint64
		pos := 0
		for {
			found := bytes.Index(hay[pos:], needle)
			if found < 0 {
				break
			}
			count++
			pos += found + 1
		}
		fmt.Println(time.Since(start).Nanoseconds())
		fmt.Println(count)
	case "json":
		doc := []byte("{\"name\":\"item\",\"size\":12345,\"tags\":[\"a\",\"b\"],\"ok\":true}")
		start := time.Now()
		var ok uint64
		for i := 0; i < 200000; i++ {
			if json.Valid(doc) {
				ok++
			}
		}
		fmt.Println(time.Since(start).Nanoseconds())
		fmt.Println(ok)
	case "sort":
		var x int64 = 123456789
		xs := make([]int64, 0, 1000000)
		for i := 0; i < 1000000; i++ {
			x = x * 48271 % 2147483647
			xs = append(xs, x)
		}
		start := time.Now()
		slices.SortStableFunc(xs, cmp.Compare[int64])
		fmt.Println(time.Since(start).Nanoseconds())
		if !slices.IsSorted(xs) { panic("not sorted") }
		var digest int64
		for _, x := range xs { digest = (digest*31 + x) % 2147483647 }
		fmt.Println(digest)
	}
}
"""


def run(args, *, cwd, env, timeout=600):
    result = subprocess.run(args, cwd=cwd, env=env, capture_output=True, text=True, timeout=timeout)
    if result.returncode:
        raise RuntimeError(f"{args} exited {result.returncode}\n{result.stdout}{result.stderr}")
    return result.stdout


def sample(binary_args, env, cwd):
    out = run(binary_args, cwd=cwd, env=env)
    lines = out.splitlines()
    return int(lines[0]), lines[1].strip()


def bench_language(name, commands, env, cwd):
    """commands: kernel -> argv (without trailing kernel arg handling)."""
    results = {}
    for kernel in KERNELS:
        argv = commands.get(kernel)
        if argv is None:
            continue
        times, checksums = [], set()
        for _ in range(SAMPLES):
            ns, checksum = sample(argv, env, cwd)
            times.append(ns / 1e6)
            checksums.add(checksum)
        if len(checksums) != 1:
            raise RuntimeError(f"{name}/{kernel}: unstable checksum {checksums}")
        results[kernel] = {"median_ms": statistics.median(times), "samples_ms": times,
                           "checksum": checksums.pop()}
    return results


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--vero", type=Path, help="existing release vero binary")
    parser.add_argument("--go-binary", type=Path, help="prebuilt Go kernel binary")
    parser.add_argument("--json", action="store_true", help="emit JSON")
    args = parser.parse_args()

    env = {k: v for k, v in os.environ.items() if k not in {"VERO_NO_CACHE", "VERO_WORKERS"}}
    vero = args.vero.resolve() if args.vero else REPO / "target/release/vero"
    if not vero.exists():
        sys.exit("bench-compare: release vero not found; build it or pass --vero")

    with tempfile.TemporaryDirectory(prefix="vero-compare-") as directory:
        root = Path(directory).resolve()
        env["TMPDIR"] = str(root)
        languages = {}

        # Vero kernels (search_lib has no Vero entry: it is the library row).
        vero_commands = {}
        for kernel in ("search", "json", "sort"):
            source = root / f"{kernel}.vro"
            source.write_text(VERO_PROGRAMS[kernel], encoding="utf-8")
            binary = root / f"vero-{kernel}"
            run([vero, "build", source, "-o", binary], cwd=root, env=env)
            vero_commands[kernel] = [binary]
        languages["vero"] = bench_language("vero", vero_commands, env, root)

        # Rust kernels.
        proj = root / "rust-kernel"
        (proj / "src").mkdir(parents=True)
        (proj / "Cargo.toml").write_text(
            '[package]\nname = "kernel"\nversion = "0.1.0"\nedition = "2021"\n\n'
            '[dependencies]\nmemchr = "2"\nserde = "1"\nserde_json = "1"\n\n'
            "[profile.release]\nopt-level = 3\n",
            encoding="utf-8",
        )
        (proj / "src/main.rs").write_text(RUST_PROGRAM, encoding="utf-8")
        run(["cargo", "build", "--release", "--quiet"], cwd=proj, env=env)
        rust_binary = proj / "target/release/kernel"
        languages["rust"] = bench_language(
            "rust", {k: [rust_binary, k] for k in KERNELS}, env, root)

        # Go kernels when a binary is available.
        go_binary = args.go_binary.resolve() if args.go_binary else None
        if go_binary is None and _which_go(env):
            godir = root / "go-kernel"
            godir.mkdir()
            (godir / "main.go").write_text(GO_PROGRAM, encoding="utf-8")
            run(["go", "build", "-o", "kernel", "main.go"], cwd=godir, env=env)
            go_binary = godir / "kernel"
        if go_binary is not None:
            languages["go"] = bench_language(
                "go", {k: [go_binary, k] for k in ("search_lib", "json", "sort")}, env, root)

    # Library and manual searches must find the same occurrences.
    for kernel in ("search", "json", "sort"):
        checksums = {
            f"{lang}/{name}": result["checksum"]
            for lang, results in languages.items()
            for name, result in results.items()
            if name.removesuffix("_lib") == kernel
        }
        if len(set(checksums.values())) != 1:
            raise RuntimeError(f"{kernel} checksum mismatch: {checksums}")

    report = {
        "host": f"{platform.system()} {platform.release()} {platform.machine()} ({os.cpu_count()} logical CPUs)",
        "samples": SAMPLES,
        "languages": languages,
        "go_missing": "go" not in languages,
    }
    if args.json:
        print(json.dumps(report, indent=2))
        return
    print(f"{report['host']} | {SAMPLES} samples (median), checksums cross-verified")
    if report["go_missing"]:
        print("note: Go rows skipped (no go toolchain/binary available)")
    print(f"\n{'kernel':<12} {'vero (ms)':>12} {'rust (ms)':>12} {'go (ms)':>12}")
    for kernel in KERNELS:
        def cell(lang):
            res = languages.get(lang, {}).get(kernel)
            return f"{res['median_ms']:12.2f}" if res else "           -"
        print(f"{kernel:<12} {cell('vero'):>12} {cell('rust'):>12} {cell('go'):>12}")
    print("\nsearch = naive scan; search_lib = memchr (rust), bytes.Index (go). "
          "json = non-DOM scan; sort = stable, 1M i64.")


def _which_go(env):
    for entry in env.get("PATH", "").split(os.pathsep):
        if entry and (Path(entry) / "go").exists():
            return True
    return False


if __name__ == "__main__":
    try:
        main()
    except (OSError, subprocess.SubprocessError, RuntimeError, ValueError) as error:
        sys.exit(f"bench-compare: {error}")
