"""Verify the checkout on this host or in the Linux test image."""

import argparse
import json
import os
import re
import shlex
import shutil
import subprocess
import sys
from pathlib import Path
from tempfile import TemporaryDirectory

ROOT = Path(__file__).resolve().parents[1]
NATIVE_TOOLS = ("opt", "clang")
LLVM_TOOLS = (*NATIVE_TOOLS, "llvm-link", "llvm-ar", "llvm-readobj")
GPU_SUITES = ("gpu_gate4", "gpu_compute")
SANITIZER_SUITES = (
    "drop",
    "accessors",
    "erasure",
    "arena_list",
    "map_gate2",
    "pool",
    "scope_gate3",
    "mutex_channel",
    "net_io",
    "ffi",
    "stdlib_contracts",
    "stdlib_breadth",
    "core_ops",
)


def run(*args, cwd=ROOT):
    display = args if len(args) <= 16 else (*args[:8], f"… ({len(args) - 8} more)")
    print("+", *display, flush=True)
    subprocess.run(args, cwd=cwd, check=True)


def output(*args):
    return subprocess.check_output(args, text=True).strip()


def extract_llvm(directory):
    if sys.platform != "darwin" or not shutil.which("brew"):
        sys.exit("--extract-homebrew-llvm requires macOS and Homebrew")
    bottle = Path(output("brew", "--cache", "llvm@23"))
    if not bottle.is_file():
        sys.exit("No cached LLVM 23 bottle. Run brew fetch llvm@23 first.")
    run("tar", "-xf", bottle, "-C", directory, "--strip-components=2")

    # Homebrew normally relocates these references when pouring the bottle.
    lib = (directory / "lib/libLLVM.dylib").resolve()
    prefix = output("brew", "--prefix")
    changes = []
    for line in output("otool", "-L", lib).splitlines()[2:]:
        name = line.split()[0]
        if name.startswith("@@HOMEBREW_PREFIX@@"):
            relocated = name.replace("@@HOMEBREW_PREFIX@@", prefix)
            if not Path(relocated).is_file():
                sys.exit(f"Missing Homebrew dependency: {relocated}")
            changes.extend(["-change", name, relocated])
    if changes:
        lib.chmod(0o644)
        run("install_name_tool", *changes, lib)
        run("codesign", "--force", "--sign", "-", lib)
    return directory / "bin"


def llvm_problem(directory, required):
    for tool in required:
        path = directory / tool if directory else tool
        try:
            version = output(path, "--version")
        except (OSError, subprocess.CalledProcessError) as error:
            return f"{tool}: {error}"
        if not re.search(r"\bversion 23\.", version):
            first_line = version.partition("\n")[0] or "no version reported"
            return f"{tool}: expected LLVM 23, got {first_line}"
    return None


def configure_llvm(args, temp):
    # Individual suites may build only at -O0 or never archive a library.
    # Let the backend validate optional tools when those routes are taken.
    required = NATIVE_TOOLS if args.suite or args.doctests else LLVM_TOOLS
    if args.extract_homebrew_llvm:
        candidates = [extract_llvm(temp)]
    elif "LLVM_BIN_DIR" in os.environ:
        candidates = [Path(os.environ["LLVM_BIN_DIR"]).resolve()]
    else:
        paths = {
            "darwin": ("/opt/homebrew/opt/llvm@23/bin", "/opt/homebrew/opt/llvm/bin"),
            "linux": ("/usr/lib/llvm/23/bin", "/usr/lib/llvm-23/bin"),
        }
        candidates = [None, *map(Path, paths.get(sys.platform, ()))]
    problems = []
    for directory in candidates:
        problem = llvm_problem(directory, required)
        if problem is None:
            if directory:
                os.environ["LLVM_BIN_DIR"] = str(directory)
            print(f"LLVM 23: {directory or 'PATH'}", flush=True)
            return
        problems.append(f"{directory or 'PATH'}: {problem}")
    sys.exit(
        "\n".join(problems) + "\n"
        f"Set LLVM_BIN_DIR to the LLVM 23 bin directory with {', '.join(required)}."
    )


def sources():
    trees = ("examples", "stdlib", "tests/specimens", "tests/fixtures")
    return sorted(path for tree in trees for path in Path(tree).rglob("*.vro"))


def checks():
    run("cargo", "fmt", "--check")
    run("cargo", "clippy", "--locked", "--all-targets", "--", "-D", "warnings")
    run(sys.executable, "tests/check_docs.py")
    run(sys.executable, "-B", "-m", "unittest", "discover", "-s", "tests", "-p", "test_*.py")
    run(
        "cargo",
        "run",
        "--locked",
        "--quiet",
        "--",
        "fmt",
        "--check",
        *sources(),
    )


def check_grammar(temp):
    # Generate in a copy so a stale parser fails without rewriting the checkout.
    grammar = ROOT / "editors/tree-sitter-vero"
    copy = shutil.copytree(
        grammar,
        temp / grammar.name,
        ignore=shutil.ignore_patterns("node_modules", "target"),
    )
    run("tree-sitter", "generate", cwd=copy)
    for file in (copy / "src").rglob("*"):
        original = grammar / file.relative_to(copy)
        if file.is_file() and file.read_bytes() != original.read_bytes():
            sys.exit(f"Stale generated grammar: {original.relative_to(ROOT)}")
    # Run the corpus against the checked-in parser after verifying its bytes.
    # A new directory on every run defeats Tree-sitter's parser cache and
    # charges cold initialization to the first timed case. Exercise the fresh
    # copy separately with the query and whole-file checks below.
    run("tree-sitter", "test", cwd=grammar)
    run("node", "test/queries.js", cwd=copy)
    files = sources()
    paths = temp / "paths"
    paths.write_text("".join(f"{ROOT / path}\n" for path in files))
    run("tree-sitter", "parse", "--paths", paths, "--stat", "--quiet", cwd=copy)


def editors(required):
    # Even patch releases can change the generated C headers.
    vscode = ROOT / "editors/vscode-vero"
    if shutil.which("node") and (vscode / "node_modules").is_dir():
        run("node", "test/validate_grammar.mjs", cwd=vscode)
    elif required:
        sys.exit("VS Code grammar requires Node and npm ci in editors/vscode-vero")
    else:
        print("Skipping VS Code grammar (need Node and npm ci in editors/vscode-vero)")

    version = "0.27.3"
    installed = (
        output("tree-sitter", "--version")
        if shutil.which("tree-sitter")
        else "not installed"
    )
    if installed.split()[:2] == ["tree-sitter", version] and shutil.which("node"):
        with TemporaryDirectory() as temp:
            check_grammar(Path(temp))
    else:
        reason = f"need Node and tree-sitter {version}; found {installed}"
        if required:
            sys.exit(f"Cannot check grammar: {reason}")
        print(f"Skipping grammar checks ({reason})")

    target = "wasm32-wasip2"
    if Path(output("rustc", "--print", "target-libdir", "--target", target)).is_dir():
        run(
            "cargo",
            "build",
            "--locked",
            "--target",
            target,
            "--manifest-path",
            "editors/zed-vero/Cargo.toml",
            "--target-dir",
            "target/zed-vero",
        )
    elif required:
        sys.exit(f"Install the Zed target: rustup target add {target}")
    else:
        print(f"Skipping Zed build (need {target})")


def relocate_asan(temp):
    # An unpacked Homebrew bottle still has a placeholder install name. Use a
    # private resource directory: /bin/sh strips DYLD_* before launching tests.
    directory = os.environ.get("LLVM_BIN_DIR")
    clang = shutil.which("clang", path=directory)
    resources = Path(output(clang, "-print-resource-dir"))
    runtime = Path("lib/darwin/libclang_rt.asan_osx_dynamic.dylib")
    if "@@HOMEBREW_PREFIX@@" not in output("otool", "-D", resources / runtime):
        return
    private = temp / "resources"
    shutil.copytree(resources / runtime.parent, private / runtime.parent)
    (private / "include").symlink_to(resources / "include")
    dylib = private / runtime
    dylib.chmod(0o644)
    run("install_name_tool", "-id", dylib, dylib)
    run("codesign", "--force", "--sign", "-", dylib)
    tools = temp / "tools"
    tools.mkdir()
    for tool in LLVM_TOOLS:
        if tool != "clang":
            (tools / tool).symlink_to(shutil.which(tool, path=directory))
    wrapper = tools / "clang"
    command = shlex.join([clang, "-resource-dir", str(private)])
    wrapper.write_text(f'#!/bin/sh\nexec {command} "$@"\n')
    wrapper.chmod(0o755)
    os.environ["LLVM_BIN_DIR"] = str(tools)


def sanitizers(temp):
    if sys.platform == "darwin":
        relocate_asan(temp)
    # The allocation-refusal tests deliberately request int.max bytes.
    os.environ.update(
        VERO_SANITIZE="address,undefined",
        ASAN_OPTIONS=f"detect_leaks={int(sys.platform == 'linux')}:allocator_may_return_null=1",
        UBSAN_OPTIONS="print_stacktrace=1:halt_on_error=1",
    )
    targets = [arg for suite in SANITIZER_SUITES for arg in ("--test", suite)]
    run("cargo", "test", "--locked", "--no-fail-fast", *targets)


def installed_tests(vero, cwd, minimum):
    events = subprocess.check_output(
        [vero, "test", "--message-format", "json"], cwd=cwd
    )
    results = [json.loads(line) for line in events.splitlines()]
    if (
        not results
        or any(event.get("schema_version") != 1 for event in results)
        or results[-1].get("event") != "summary"
        or results[-1]["passed"] < minimum
    ):
        sys.exit(f"{cwd.name}: expected at least {minimum} passing tests: {events!r}")
    print(f"{cwd.name}: {results[-1]['passed']} passed", flush=True)


def runtime_tests(temp):
    cargo = ["cargo", "test", "--locked", "--manifest-path", "runtime/Cargo.toml"]
    run(*cargo)
    # A fresh scheduler forces both handle and queue storage to grow.
    run(*cargo, "-p", "vero-tasks", "admission_storage_refusal", "--", "--ignored")
    # Admission counters are process-wide. Arm the refusal in isolation.
    receipt = temp / "admission"
    env = dict(
        os.environ,
        VERO_WORKERS="1",
        VERO_FAIL_SPAWN_AT="2",
        VERO_HOLD_ENTRY_AT="2",
        VERO_HOLD_ENTRY_RELEASE="drain",
        VERO_HOLD_ENTRY_RECEIPT=str(receipt),
    )
    subprocess.run(
        [
            *cargo,
            "-p",
            "vero-tasks",
            "second_spawn_refuses_without_taking_env",
            "--",
            "--ignored",
        ],
        env=env,
        check=True,
    )
    if receipt.read_bytes() != b"admission=2 mode=drain hits=1\n":
        sys.exit("unexpected scheduler admission receipt")


def ensure_sysroot(sanitize="", qualification=False):
    # CI mounts the checkout read-only and supplies a writable Cargo target.
    root = Path(os.environ.get("CARGO_TARGET_DIR", ROOT / "target")) / "vero-sysroot"
    args = [sys.executable, "scripts/build_sysroot.py", "--out", root, "--reuse"]
    if sanitize:
        args.extend(["--sanitize", sanitize])
    if qualification:
        args.append("--qualification")
    run(*args)
    os.environ["VERO_SYSROOT"] = str(root.resolve())


def installed(temp, examples):
    """Check the documented source install without using a developer's vero."""
    prefix = temp / "install"
    run("cargo", "install", "--locked", "--path", ".", "--root", prefix)
    vero = prefix / "bin/vero"
    shutil.copytree(
        os.environ.pop("VERO_SYSROOT"),
        prefix / "lib/vero",
        ignore=shutil.ignore_patterns("qualification", "sanitizers"),
    )
    tools = temp / "tools"
    tools.mkdir()
    for name in (*LLVM_TOOLS, "ld", "as", "xcrun"):
        directory = os.environ.get("LLVM_BIN_DIR") if name in LLVM_TOOLS else None
        if path := shutil.which(name, path=directory):
            (tools / name).symlink_to(path)
    os.environ.update(PATH=str(tools), LLVM_BIN_DIR=str(tools))
    for name in ("rustc", "cargo"):
        assert shutil.which(name, path=os.environ["PATH"]) is None
    print("Installed PATH contains neither rustc nor cargo", flush=True)
    (temp / "examples").mkdir()
    for name, expected in [
        ("hello", b"Vero\n"),
        ("views", b"Ada\nGrace\n"),
        ("readings", b"42\nInvalid reading\n"),
        ("jobs", b"build\ntest\n"),
    ]:
        source = f"examples/{name}.vro"
        shutil.copyfile(ROOT / source, temp / source)
        run(vero, "check", source, cwd=temp)
        run(vero, "fmt", "--check", source, cwd=temp)
        run(vero, "build", source, "-o", name, cwd=temp)
        run(vero, "test", source, cwd=temp)
        actual = subprocess.check_output([vero, "run", source], cwd=temp)
        if actual != expected:
            sys.exit(f"unexpected {name} output: {actual!r}")
    run(vero, "init", "demo", cwd=temp)
    demo = temp / "demo"
    # Exercise bundled source, then extract the generated greeting into a
    # separate module. Imports are file-local, including in test files.
    (demo / "src/path_test.vro").write_text(
        'import std.path\n\ntest "join" -> ! AllocationError {\n    assert(path.join("a", "b")?.str() == "a/b")\n}\n',
        encoding="utf-8",
    )
    caller = demo / "src/main.vro"
    test = demo / "src/main_test.vro"
    helper = demo / "src/message/lib.vro"
    helper.parent.mkdir()
    greeting, main = caller.read_text(encoding="utf-8").split("\n\n", 1)
    source = f"pub {greeting}\n"
    helper.write_text(source, encoding="utf-8")
    imports = "import .message.greeting\n\n"
    caller.write_text(imports + main, encoding="utf-8")
    test.write_text(imports + test.read_text(encoding="utf-8"), encoding="utf-8")
    run(vero, "fmt", "--check", cwd=demo)
    run(vero, "check", "--all", cwd=demo)
    helper.write_text(source.replace("greeting()", "greeting(name: Str)"), encoding="utf-8")
    invalid = subprocess.run(
        [vero, "check", "--all", "--message-format", "json"],
        check=False, cwd=demo, capture_output=True, text=True,
    )
    if invalid.returncode != 1:
        sys.exit(f"expected a missing argument after editing {helper}: {invalid}")
    error = json.loads(invalid.stderr)
    if (
        error["code"] != "V1010"
        or Path(error["primary"]["file"]) != caller.resolve()
        or not any(Path(site["file"]) == helper.resolve() for site in error["related"])
    ):
        sys.exit(f"expected caller and parameter locations: {error}")
    helper.write_text(source, encoding="utf-8")
    run(vero, "check", "--all", cwd=demo)
    run(vero, "build", cwd=demo)
    installed_tests(vero, demo, 2)

    # Rebuild the supplied applications without reformatting or reusing artifacts.
    # Older compatibility checkouts predate Frequency and later application tests.
    current = examples.resolve() == ROOT / "examples"
    apps = (
        {"ledger": 6, "logscope": 17, "frequency": 4, "interpreter": 7}
        if current else {"ledger": 3, "logscope": 13}
    )
    for app, tests in apps.items():
        cwd = shutil.copytree(
            examples / app,
            temp / app,
            ignore=shutil.ignore_patterns(".vero-cache", "build"),
        )
        run(vero, "check", "--all", cwd=cwd)
        run(vero, "build", cwd=cwd)
        installed_tests(vero, cwd, tests)

    if current:
        for app, data, expected in [
            ("frequency", "red 茶 red", "red 2\n茶 1\n"),
            ("interpreter", "2+3*4\n(2+3)*4", "14\n20\n"),
        ]:
            actual = subprocess.check_output(
                [vero, "run"], cwd=temp / app, input=data.encode()
            )
            if actual != expected.encode():
                sys.exit(f"unexpected {app} output: {actual!r}")

    # An API client should still see the same loans and ownership transfers.
    api = json.loads(
        subprocess.check_output([vero, "inspect", "--api", "src"], cwd=temp / "ledger")
    )
    declarations = {item["name"]: item for item in api["declarations"]}
    entries = declarations["Ledger.entries"]
    if current:
        module = json.dumps(
            declarations["Entry"]["origin"][:2], ensure_ascii=False, separators=(",", ":")
        )
        if entries["return_type"] != f"view [{module}::Entry]":
            sys.exit(f"unexpected Ledger.entries return type: {entries['return_type']}")
    if (
        api["schema_version"] != 1
        or entries["from"] != ["self"]
        or [p["intent"] for p in declarations["Ledger.post"]["params"]]
        != ["mut", "take"]
    ):
        sys.exit(
            "Ledger API changed: check the entries loan and post parameter intents"
        )

    for cwd, args, expected in [
        (demo, [], b"Hello, Vero!\n"),
        (
            temp / "ledger",
            ["--", "deposit:1250", "lunch:-475"],
            b"deposit: 1250 cents\nlunch: -475 cents\nbalance: 775 cents\n",
        ),
        (
            temp / "logscope",
            ["--", "filter", "api", "east.log", "west.log"],
            (
                b"1700000000010 ERROR api 503 12.25 upstream unavailable\n"
                b"1700000000020 INFO api 200 3.25 retry succeeded\n"
            ),
        ),
    ]:
        actual = subprocess.check_output([vero, "run", *args], cwd=cwd)
        if actual != expected:
            sys.exit(f"vero run {args}: expected {expected!r}, got {actual!r}")


def linux(args):
    engine = shutil.which("docker") or shutil.which("podman")
    if not engine:
        sys.exit("--linux requires Docker or Podman")
    arch = args.arch or "amd64"
    platform = f"linux/{arch}"
    image = f"vero-linux-test:{arch}"
    run(engine, "build", "--platform", platform, "-t", image, "tests/linux")
    flags = ["--suite", args.suite] if args.suite else []
    if args.quick:
        flags.append("--quick")
    if args.sanitizers:
        flags.append("--sanitizers")
    if args.doctests:
        flags.append("--doctests")
    if args.installed:
        flags.extend(["--installed", "/compat"])
    run(
        engine,
        "run",
        "--rm",
        "--platform",
        platform,
        "-v",
        f"{ROOT}:/vero:ro",
        *(["-v", f"{args.installed.resolve()}:/compat:ro"] if args.installed else []),
        image,
        "python3",
        "scripts/verify.py",
        *flags,
    )


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--linux",
        action="store_true",
        help="use Docker or Podman with software Vulkan (Lavapipe)",
    )
    parser.add_argument(
        "--arch", choices=("amd64", "arm64"), help="Linux image (default: amd64)"
    )
    parser.add_argument(
        "--extract-homebrew-llvm",
        action="store_true",
        help="use a cached LLVM 23 bottle without installing it",
    )
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument(
        "--quick", action="store_true", help="lint, docs, formatting and frontend only"
    )
    mode.add_argument(
        "--installed",
        type=Path,
        nargs="?",
        const=Path("examples"),
        metavar="EXAMPLES",
        help="install the CLI and test unchanged applications from EXAMPLES (default: examples/)",
    )
    mode.add_argument("--suite", help="run just one Cargo integration test target")
    mode.add_argument(
        "--sanitizers",
        action="store_true",
        help="exercise native programs under ASan and UBSan",
    )
    mode.add_argument(
        "--doctests",
        action="store_true",
        help="check and run complete Vero documentation examples",
    )
    mode.add_argument(
        "--editors", action="store_true", help="require and run only editor checks"
    )
    mode.add_argument(
        "--cpu-only",
        action="store_true",
        help="omit GPU suites on macOS VMs without Metal",
    )
    args = parser.parse_args()
    if args.arch and not args.linux:
        parser.error("--arch requires --linux")
    if args.linux and (args.extract_homebrew_llvm or args.editors or args.cpu_only):
        parser.error(
            "--linux supports --arch, --quick, --suite, --installed, --sanitizers or --doctests"
        )
    if args.extract_homebrew_llvm and (args.quick or args.editors):
        parser.error("--quick and --editors do not use LLVM")
    suites = sorted(path.stem for path in Path("tests").glob("*.rs"))
    if args.suite is not None and args.suite not in suites:
        parser.error("--suite expects a test name such as net_io")
    if args.linux:
        runs_gpu = args.suite in GPU_SUITES or not (
            args.suite or args.quick or args.sanitizers or args.installed or args.doctests
        )
        if runs_gpu and ("VERO_TEST_CUDA" in os.environ or "VERO_TEST_VULKAN" in os.environ):
            parser.error(
                "--linux uses software Vulkan (Lavapipe), not the selected host backend. "
                "Run without --linux on the target host or unset VERO_TEST_CUDA and VERO_TEST_VULKAN."
            )
        return linux(args)
    if args.editors:
        return editors(required=True)
    if args.quick:
        checks()
        return run("cargo", "test", "--locked", "--test", "frontend")

    with TemporaryDirectory() as temp:
        configure_llvm(args, Path(temp))
        ensure_sysroot()
        if args.sanitizers:
            ensure_sysroot("address,undefined")
        if not (args.installed or args.sanitizers or args.doctests or args.suite):
            host = next(line.removeprefix("host: ") for line in output("rustc", "-vV").splitlines() if line.startswith("host: "))
            manifest = Path(os.environ["VERO_SYSROOT"]) / "targets" / host / "manifest.json"
            run(sys.executable, "tests/check_sysroot.py", manifest)
            ensure_sysroot(qualification=True)
            runtime_tests(Path(temp))
        if args.installed:
            return installed(Path(temp), args.installed)
        if args.sanitizers:
            return sanitizers(Path(temp))
        if args.doctests:
            return run(sys.executable, "tests/check_doctests.py")
        if args.cpu_only:
            os.environ["VERO_CPU_ONLY"] = "1"
        elif os.environ.get("VERO_TEST_VULKAN") and shutil.which("vulkaninfo"):
            run("vulkaninfo", "--summary")
        if args.suite:
            return run("cargo", "test", "--locked", "--test", args.suite)
        checks()
        targets = []
        if args.cpu_only:
            targets = ["--lib", "--bins"]
            for suite in suites:
                if suite not in GPU_SUITES:
                    targets.extend(["--test", suite])
        run("cargo", "test", "--locked", *targets)
        if args.cpu_only:
            run("cargo", "test", "--locked", "--doc")
        editors(required=False)


if __name__ == "__main__":
    os.chdir(ROOT)
    try:
        main()
    except subprocess.CalledProcessError as error:
        sys.exit(error.returncode)
    except OSError as error:
        sys.exit(str(error))
