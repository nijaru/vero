"""Check a native sysroot manifest and link its smallest useful component sets."""

import argparse
import hashlib
import json
import os
import re
import subprocess
import sys
import tempfile
from graphlib import TopologicalSorter
from pathlib import Path

SMOKE = r"""
#include <stdint.h>
#include <stddef.h>
extern int __vero_standard_write(int, const char *, size_t);
extern void __vero_env_init(int, const char **);
extern void *__vero_scope_enter(uint64_t);
extern void __vero_scope_cancel(void *);
extern void __vero_scope_drain(void *);
extern _Bool __vero_sleep_ns(uint64_t);
extern void *__vero_debug_new(void);
extern void __vero_debug_u64(void *, uint64_t, int);
extern void __vero_debug_finish(void *, int);
int main(int argc, const char **argv) {
#ifdef TASKS
    __vero_env_init(argc, argv);
    void *scope = __vero_scope_enter(UINT64_MAX);
    __vero_scope_cancel(scope);
    if (__vero_sleep_ns(0)) return 1;
    __vero_scope_drain(scope);
    if (!__vero_sleep_ns(0)) return 2;
#endif
#ifdef DEBUG_BUFFER
    void *buf = __vero_debug_new();
    __vero_debug_u64(buf, 42, 0);
    __vero_debug_finish(buf, 0);
#endif
    return __vero_standard_write(1, "Vero\n", 5);
}
"""


def checksum(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def check(path):
    repo = Path(__file__).resolve().parents[1]
    assert (repo / "runtime/gpu/src/gpu_abi.rs").read_bytes() == (
        repo / "src/backend/gpu_abi.rs"
    ).read_bytes(), "GPU ABI definitions diverged"
    data = json.loads(path.read_text())
    assert (
        data["format"] == 1
        and data["runtime_abi"] == "1"
        and data["compiler_contract"] == "3"
    )
    assert data["llvm_version"] == 23 and data["data_layout"]
    assert re.fullmatch("[0-9a-f]{64}", data["producer_key"])
    directory = path.parent
    root = directory if not data["sanitize"] else directory.parents[1]
    assert root.name == data["target"]
    std = root.parents[1] / data["stdlib"]["artifact"]
    assert checksum(std) == data["stdlib"]["checksum"]
    for name, digest in json.loads(std.read_text())["files"].items():
        assert checksum(std.parent / name) == digest, name
    components = data["components"]
    assert set(components) == {
        "core",
        "hosted",
        "tasks",
        "gpu",
        "net",
        "test",
        "rust-support",
    }
    for record in [*components.values(), data["hot"]]:
        assert checksum(directory / record["artifact"]) == record["checksum"], record[
            "artifact"
        ]
    exports = [name for record in components.values() for name in record["exports"]]
    assert len(exports) == len(set(exports))
    assert len(data["hot"]["exports"]) == 11 and data["hot"]["module_flags"]
    assert set(data["hot"]["exports"]) <= set(components["core"]["exports"])
    graph = {name: record["requires"] for name, record in components.items()}
    order = list(TopologicalSorter(graph).static_order())
    assert not graph["core"]
    selected = {"tasks"}
    for name in reversed(order):
        if name in selected:
            selected.update(graph[name])
    assert selected == {"tasks", "hosted", "core", "rust-support"}
    print(f"{len(exports)} unique exports; checksums valid")
    return [
        directory / components[name]["artifact"]
        for name in reversed(order)
        if name in selected
    ], data["native_libraries"]


def smoke(path, archives, libs):
    def llvm(name, *args):
        command = Path(os.getenv("LLVM_BIN_DIR", "")) / f"llvm-{name}"
        return subprocess.check_output(
            [command, *args], text=True, stderr=subprocess.DEVNULL
        )

    def check_symbols(binary):
        text = llvm("nm", "-C", binary)
        assert not re.search(
            "gimli|addr2line|backtrace|miniz_oxide|std::panicking", text
        ), binary

    # The macOS C driver already supplies libSystem on the link line.
    if sys.platform == "darwin":
        libs = [arg for arg in libs if arg != "-lSystem"]
    core = path.parent / "core.a"
    check_symbols(core)
    with tempfile.TemporaryDirectory() as tmp:
        source = Path(tmp) / "main.c"
        source.write_text(SMOKE)
        binary = Path(tmp) / "main"
        # No dead-strip flags: a plain C link must only fetch the write member.
        for options in (
            [core],
            ["-DDEBUG_BUFFER", core],
            ["-DTASKS", "-DDEBUG_BUFFER", *archives, *libs],
        ):
            subprocess.run(
                [os.getenv("CC", "cc"), source, *options, "-o", binary], check=True
            )
            result = subprocess.run(
                [binary], capture_output=True, timeout=10, check=True
            )
            assert result.stdout == b"Vero\n"
            assert result.stderr == (b"42\n" if "-DDEBUG_BUFFER" in options else b"")
            if "-DTASKS" not in options:
                check_symbols(binary)
            if options == [core]:
                text = llvm("size", "-A", binary)
                size = int(
                    re.search(r"^(?:\.text|__text)\s+(\d+)", text, re.MULTILINE)[1]
                )
                print(f"write-only text: {size} bytes")
                assert size < 30 * 1024


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("manifest", type=Path)
    manifest = parser.parse_args().manifest.resolve()
    smoke(manifest, *check(manifest))
