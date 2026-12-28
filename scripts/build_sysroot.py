#!/usr/bin/env python3
"""Produce one native Vero sysroot from the independent runtime workspace."""

import argparse
import hashlib
import json
import os
import re
import shutil
import subprocess
import tempfile
import tomllib
from graphlib import TopologicalSorter
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
RUNTIME = ROOT / "runtime"
CONTRACT = {"format": 1, "runtime_abi": "1", "compiler_contract": "1"}
COMPONENTS = tomllib.loads((RUNTIME / "Cargo.toml").read_text())["workspace"]["members"]
CRATES = {name: RUNTIME / name for name in COMPONENTS}
CRATES["output"] = RUNTIME / "core/output"
DEPS = {
    name: [
        dep.removeprefix("vero-")
        for dep in tomllib.loads((path / "Cargo.toml").read_text()).get(
            "dependencies", {}
        )
    ]
    for name, path in CRATES.items()
}
HOT = [
    "__vero_" + name
    for name in [
        "hash_write",
        "text_view",
        "compare_bytes",
        "str_boundary",
        "parse_int",
        "parse_f32",
        "parse_f64",
        "text_find",
        "split_next",
        "format_integer",
        "format_radix",
    ]
]
HOT_PASSES = [
    "-module-summary",
    "-passes=internalize,globaldce,forceattrs",
    "-internalize-public-api-list",
    ",".join(HOT),
    *[
        f"-force-attribute=__vero_{name}:alwaysinline"
        for name in ("parse_int", "split_next", "format_integer", "text_find")
    ],
]
# rustc defaults to independent function and data sections on both targets.
FLAGS = [
    "--edition=2024",
    "-Cpanic=abort",
    "-Copt-level=2",
    "-Ccodegen-units=1",
    "-Cembed-bitcode=no",
    "-Crelocation-model=pic",
]


def run(*args, cwd=RUNTIME):
    result = subprocess.run(
        args,
        check=False,
        cwd=cwd,
        stdout=subprocess.PIPE,
        stderr=subprocess.STDOUT,
        text=True,
    )
    if result.returncode:
        raise SystemExit(f"{args[0]} failed:\n{result.stdout}")
    return result.stdout


def tool(name, fallback=None):
    for directory in [
        os.getenv("LLVM_BIN_DIR", ""),
        "/usr/lib/llvm/23/bin",
        "/usr/lib/llvm-23/bin",
        "/opt/homebrew/opt/llvm@23/bin",
        None,
    ]:
        if directory == "":
            continue
        path = shutil.which(name, path=directory)
        if path and (
            name != "opt" or re.search(r"LLVM version 23\.", run(path, "--version"))
        ):
            return str(Path(path).absolute())
    if fallback and (path := shutil.which(fallback)):
        return path
    raise SystemExit(f"Missing {name} (set LLVM_BIN_DIR to LLVM 23 bin directory)")


def checksum(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def write_json(path, data):
    path.write_text(json.dumps(data, indent=2, sort_keys=True) + "\n")


def artifact(path, exports):
    return {
        "artifact": path.name,
        "checksum": checksum(path),
        "exports": sorted(exports),
    }


def symbols(nm, path, apple):
    text = run(nm, "-g", path)
    prefix = "_" if apple else ""
    return re.findall(
        rf"^[0-9a-fA-F]+\s+[A-TV-Z]\s+{prefix}(__vero_\w+)$", text, re.MULTILINE
    )


def compile_runtime(work, asan, qualification):
    # Build rlibs, not six staticlibs. Keep the compiler's actual member set
    # and native library list from a single terminal rustc invocation.
    rustc = ["rustc", *FLAGS, "--out-dir", work, "-L", work]
    if qualification:
        rustc.extend(["--cfg", 'feature="qualification"'])
    for name in TopologicalSorter(DEPS).static_order():
        requires = DEPS[name]
        args = []
        if name == "core":
            args.append("--emit=link,llvm-ir")
        if name == "gpu" and asan:
            args += ["--cfg", "vero_gpu_asan"]
        for dep in requires:
            args += ["--extern", f"vero_{dep}={work}/libvero_{dep}.rlib"]
        run(
            *rustc,
            "--crate-type=rlib",
            "--crate-name",
            f"vero_{name}",
            *args,
            CRATES[name].relative_to(RUNTIME) / "src/lib.rs",
        )
    deps = [f"--extern=vero_{name}={work}/libvero_{name}.rlib" for name in DEPS]
    notes = run(
        *rustc,
        "--crate-type=staticlib",
        "--print=native-static-libs",
        *deps,
        "support.rs",
    )
    match = re.search(r"^note: native-static-libs: (.*)$", notes, re.MULTILINE)
    if not match:
        raise SystemExit("rustc did not report native library requirements")
    return match[1].split()


def fallback(work, tools, apple):
    # Weak definitions are necessary even with a separate archive member:
    # a core-first link may pull it before std's strong definitions arrive.
    run(
        "rustc",
        *FLAGS,
        "--crate-type=lib",
        "--emit=asm",
        "core_panic.rs",
        "--out-dir",
        work,
    )
    asm = (work / "core_panic.s").read_text()
    refs = run(tools["nm"], "-u", *work.glob("alloc-*.o"))
    match = re.search(r"\b\w*__rust_alloc_error_handler\b", refs)
    if not match:
        raise SystemExit("missing Rust allocation failure handler reference")
    handler = match[0]
    asm = asm.replace("_allocation_failure" if apple else "allocation_failure", handler)
    weak = r"\g<0>\n\t.weak_definition\t\1" if apple else r"\t.weak\t\1"
    asm, count = re.subn(r"^\s*\.globl\s+(\w+)", weak, asm, flags=re.MULTILINE)
    if count != 3:
        raise SystemExit("unexpected panic substrate assembly")
    (work / "fallback.s").write_text(asm)
    run(tools["clang"], "-c", "fallback.s", "-o", "core_panic.o", cwd=work)


def prune_support(work, tools, apple):
    # Prebuilt libcore and liballoc include the entire Rust API and embedded
    # bitcode. Retain the closure used by *all* components, including std,
    # before splitting the archive. Only cross-object names must survive.
    # Mach-O archive scans otherwise read embedded IR, which can omit
    # references introduced by native code generation in std.
    refs = run(tools["nm"], "--no-llvm-bc", "-u", "-j", "libsupport.a", cwd=work)
    prefix = "_" if apple else ""
    (work / "roots").write_text(
        "\n".join(s.removeprefix(prefix) for s in refs.splitlines())
    )
    section = "__LLVM,__bitcode" if apple else ".llvmbc"
    for crate in ("core", "alloc"):
        for obj in work.glob(f"{crate}-*.o"):
            run(
                tools["llvm-objcopy"],
                f"--dump-section={section}=input.bc",
                obj,
                "unused.o",
                cwd=work,
            )
            run(
                tools["opt"],
                "-passes=internalize,globaldce,strip",
                "-internalize-public-api-file=roots",
                "input.bc",
                "-o",
                "private.bc",
                cwd=work,
            )
            run(
                tools["llc"],
                "-filetype=obj",
                "-function-sections",
                "-data-sections",
                "-relocation-model=pic",
                "private.bc",
                "-o",
                obj,
                cwd=work,
            )


def partition(work, dest, tools, apple, libs):
    ar = tools["llvm-ar"]
    members = run(ar, "t", "libsupport.a", cwd=work).splitlines()
    if len(members) != len(set(members)):
        raise SystemExit("duplicate runtime object names")
    run(ar, "x", "libsupport.a", cwd=work)
    fallback(work, tools, apple)
    prune_support(work, tools, apple)
    groups = {name: [] for name in [*COMPONENTS, "rust-support"]}
    for member in members:
        if member.startswith("vero_output."):
            name = "core"
        elif member.startswith("vero_"):
            name = member.split(".")[0].removeprefix("vero_")
        elif member.startswith(("core-", "alloc-", "compiler_builtins-", "support.")):
            # The driver owns the global allocator shim. Its bodies call Posix.
            name = "core"
        else:
            name = "rust-support"
        groups[name].append(member)
    groups["core"].append("core_panic.o")
    components = {}
    seen = set()
    for name, objects in groups.items():
        archive = dest / (name + ".a")
        run(ar, "crs", archive, *objects, cwd=work)
        exports = symbols(tools["nm"], archive, apple)
        if (
            len(exports) != len(set(exports))
            or seen.intersection(exports)
            or bool(exports) != (name != "rust-support")
        ):
            raise SystemExit(f"invalid export ownership: {name}")
        seen.update(exports)
        requires = [dep for dep in DEPS.get(name, []) if dep in COMPONENTS]
        if name == "hosted":
            requires.append("rust-support")
        elif name == "rust-support":
            # std uses the shared allocator and libcore. A reverse topological
            # traversal therefore gives the correct single-pass ELF link order.
            requires.append("core")
        components[name] = dict(
            **artifact(archive, exports),
            requires=requires,
            native_libraries=libs.get(name, []),
        )
    if sorted(seen) != sorted(symbols(tools["nm"], work / "libsupport.a", apple)):
        raise SystemExit("runtime export set changed during partition")
    return components


def extract_hot(ir, dest, opt):
    bc = dest / "hot.bc"
    run(opt, *HOT_PASSES, ir, "-o", bc)
    text = run(opt, "-S", bc, "-o", "-")
    exports = re.findall(
        r"^define (?!internal |private ).*?@(__vero_\w+)\(", text, re.MULTILINE
    )
    if sorted(exports) != sorted(HOT):
        raise SystemExit(f"bad hot roots: {exports}")
    ids = re.search(r"^!llvm.module.flags = !\{(.*)\}", text, re.MULTILINE)[1].split(
        ", "
    )
    flags = [re.search(rf"^{key} = (.*)$", text, re.MULTILINE)[1] for key in ids]
    return dict(**artifact(bc, exports), module_flags=flags)


def producer_key(metadata, tools, rustc):
    sources = [*RUNTIME.glob("*.rs"), RUNTIME / "Cargo.toml", RUNTIME / "Cargo.lock"]
    for path in CRATES.values():
        sources.append(path / "Cargo.toml")
        sources.extend((path / "src").rglob("*.rs"))
    inputs = {str(path.relative_to(RUNTIME)): checksum(path) for path in sources}
    versions = {
        name: run(path, "--version").split("Registered Targets:")[0].strip()
        for name, path in tools.items()
    }
    policy = {
        "metadata": metadata,
        "producer": checksum(Path(__file__)),
        "sources": inputs,
        "rustc": rustc,
        "tools": versions,
        "flags": FLAGS,
        "hot": HOT_PASSES,
    }
    return hashlib.sha256(json.dumps(policy, sort_keys=True).encode()).hexdigest()


def intact(out, final, key, root, std_files):
    # Bind the complete generated manifest (including export/dependency tables,
    # flags and ABI fields) to the producer inputs, not just the payload hashes.
    path = final / "manifest.json"
    if (final / "manifest.sha256").read_text().strip() != checksum(path):
        return False
    data = json.loads(path.read_text())
    if (
        data["producer_key"] != key
        or json.loads((out / "sysroot.json").read_text()) != root
    ):
        return False
    if std_files is not None:
        std = out / "std"
        index = std / "manifest.json"
        if checksum(index) != data["stdlib"]["checksum"] or json.loads(
            index.read_text()
        ) != {"format": 1, "files": std_files}:
            return False
        if any(checksum(std / name) != digest for name, digest in std_files.items()):
            return False
    return all(
        checksum(final / f["artifact"]) == f["checksum"]
        for f in [*data["components"].values(), data["hot"]]
    )


def build(out, sanitize, reuse, qualification):
    rustc = run("rustc", "-vV")
    target = re.search("^host: (.*)$", rustc, re.MULTILINE)[1]
    apple = target.endswith("apple-darwin")
    tools = {
        "llvm-ar": tool("llvm-ar", "ar"),
        "nm": tool("llvm-nm", "nm"),
        "clang": tool("clang"),
    }
    for name in ("opt", "llvm-objcopy", "llc"):
        tools[name] = tool(name)
    final = out / "targets" / target
    if sanitize:
        final = final / "sanitizers" / sanitize
    if qualification:
        final = final / "qualification"
    policy = dict(
        **CONTRACT,
        target=target,
        sanitize=sanitize,
        qualification=qualification,
        deployment=os.getenv("MACOSX_DEPLOYMENT_TARGET"),
    )
    std = ROOT / "stdlib"
    if std.is_dir():
        policy["stdlib"] = {
            str(p.relative_to(std)): checksum(p)
            for p in sorted(std.rglob("*"))
            if p.is_file()
        }
    key = producer_key(policy, tools, rustc)
    root = dict(**CONTRACT, targets="targets", stdlib="std" if std.is_dir() else None)
    if reuse:
        try:
            if intact(out, final, key, root, policy.get("stdlib")):
                print(f"Reusing {final / 'manifest.json'}")
                return
        except (OSError, ValueError, KeyError, TypeError):
            pass
    final.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=final.parent) as tmp:
        work = Path(tmp)
        dest = work / "sysroot"
        dest.mkdir()
        native = compile_runtime(work, "address" in sanitize.split(","), qualification)
        ir = work / "vero_core.ll"
        text = ir.read_text()
        layout = re.search(r'^target datalayout = "(.*)"', text, re.MULTILINE)[1]
        triple = re.search(r'^target triple = "(.*)"', text, re.MULTILINE)[1]
        libs = {
            "core": ["-lSystem" if apple else "-lc"],
            "rust-support": native,
            "gpu": ["-framework", "Metal", "-framework", "Foundation", "-lobjc"]
            if apple
            else ["-ldl"],
        }
        manifest = dict(
            **CONTRACT,
            target=target,
            llvm_triple=triple,
            data_layout=layout,
            llvm_version=23,
            sanitize=sanitize,
            features=["qualification"] if qualification else [],
            native_libraries=native,
        )
        manifest["producer_key"] = key
        manifest["components"] = partition(work, dest, tools, apple, libs)
        manifest["hot"] = extract_hot(ir, dest, tools["opt"])
        if std.is_dir():
            files = policy["stdlib"]
            shutil.copytree(std, out / "std", dirs_exist_ok=True)
            write_json(out / "std/manifest.json", {"format": 1, "files": files})
            manifest["stdlib"] = {
                "artifact": "std/manifest.json",
                "checksum": checksum(out / "std/manifest.json"),
            }
        write_json(dest / "manifest.json", manifest)
        final.mkdir(exist_ok=True)
        for path in dest.glob("*.a"):
            path.replace(final / path.name)
        (dest / "hot.bc").replace(final / "hot.bc")
        (dest / "manifest.sha256").write_text(checksum(dest / "manifest.json") + "\n")
        (dest / "manifest.json").replace(final / "manifest.json")
        (dest / "manifest.sha256").replace(final / "manifest.sha256")
        write_json(out / "sysroot.json", root)
    print(final / "manifest.json")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--out", type=Path, required=True, help="installation root (lib/vero)"
    )
    parser.add_argument("--sanitize", default="")
    parser.add_argument(
        "--reuse", action="store_true", help="reuse a matching, intact sysroot"
    )
    parser.add_argument(
        "--qualification",
        action="store_true",
        help="build separate allocation-ledger fixtures",
    )
    args = parser.parse_args()
    if args.sanitize and not re.fullmatch(
        "[a-z][a-z0-9-]*(,[a-z][a-z0-9-]*)*", args.sanitize
    ):
        parser.error("invalid sanitizer list")
    build(args.out.resolve(), args.sanitize, args.reuse, args.qualification)


if __name__ == "__main__":
    main()
