"""Verify the checkout on this host or in the Linux test image."""

import argparse
import os
import re
import shutil
import subprocess
import sys
from pathlib import Path
from tempfile import TemporaryDirectory

ROOT = Path(__file__).resolve().parents[1]
LLVM_TOOLS = ("mlir-opt", "mlir-translate", "llvm-link", "opt", "clang", "llvm-ar")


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


def llvm_23(directory):
    for tool in LLVM_TOOLS:
        path = directory / tool if directory else tool
        try:
            version = output(path, "--version")
        except (OSError, subprocess.CalledProcessError):
            return False
        if not re.search(r"\bversion 23\.", version):
            return False
    return True


def configure_llvm(extract, temp):
    if extract:
        candidates = [extract_llvm(temp)]
    elif "LLVM_BIN_DIR" in os.environ:
        candidates = [Path(os.environ["LLVM_BIN_DIR"]).resolve()]
    else:
        candidates = [
            None,  # PATH
            Path("/opt/homebrew/opt/llvm@23/bin"),
            Path("/opt/homebrew/opt/llvm/bin"),
            Path("/usr/lib/llvm/23/bin"),
            Path("/usr/lib/llvm-23/bin"),
        ]
    for directory in candidates:
        if llvm_23(directory):
            if directory:
                os.environ["LLVM_BIN_DIR"] = str(directory)
            print(f"LLVM 23: {directory or 'PATH'}", flush=True)
            return
    sys.exit(
        f"Set LLVM_BIN_DIR to the LLVM 23 bin directory with {', '.join(LLVM_TOOLS)}."
    )


def sources(*trees):
    return sorted(path for tree in trees for path in Path(tree).rglob("*.vro"))


def checks():
    run("cargo", "fmt", "--check")
    run("cargo", "clippy", "--locked", "--all-targets", "--", "-D", "warnings")
    run(sys.executable, "tests/check_docs.py")
    run(sys.executable, "-B", "tests/test_check_docs.py")
    run(
        "cargo",
        "run",
        "--locked",
        "--quiet",
        "--",
        "fmt",
        "--check",
        *sources("examples", "stdlib", "docs/specimens"),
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
    run("tree-sitter", "test", cwd=copy)
    run("node", "test/queries.js", cwd=copy)
    files = sources("examples", "stdlib", "docs/specimens", "tests/fixtures")
    paths = temp / "paths"
    paths.write_text("".join(f"{ROOT / path}\n" for path in files))
    run("tree-sitter", "parse", "--paths", paths, "--stat", "--quiet", cwd=copy)


def editors(required):
    if shutil.which("tree-sitter") and shutil.which("node"):
        with TemporaryDirectory() as temp:
            check_grammar(Path(temp))
    elif required:
        sys.exit("Editor checks require tree-sitter and node")
    else:
        print("Skipping grammar checks (need tree-sitter and node)")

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
    run(
        engine,
        "run",
        "--rm",
        "--platform",
        platform,
        "-v",
        f"{ROOT}:/vero:ro",
        image,
        "python3",
        "scripts/verify.py",
        *flags,
    )


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--linux", action="store_true", help="run in Docker or Podman")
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
    mode.add_argument("--suite", help="run just one Cargo integration test target")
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
        parser.error("--linux supports --arch, --quick or --suite")
    if args.extract_homebrew_llvm and (args.quick or args.editors):
        parser.error("--quick and --editors do not use LLVM")
    suites = sorted(path.stem for path in Path("tests").glob("*.rs"))
    if args.suite is not None and args.suite not in suites:
        parser.error("--suite expects a test name such as net_io")
    if args.linux:
        return linux(args)
    if args.editors:
        return editors(required=True)
    if args.quick:
        checks()
        return run("cargo", "test", "--locked", "--test", "frontend")

    with TemporaryDirectory() as temp:
        configure_llvm(args.extract_homebrew_llvm, Path(temp))
        if os.environ.get("VERO_TEST_VULKAN") and shutil.which("vulkaninfo"):
            run("vulkaninfo", "--summary")
        if args.suite:
            return run("cargo", "test", "--locked", "--test", args.suite)
        checks()
        targets = []
        if args.cpu_only:
            targets = ["--lib", "--bins"]
            for suite in suites:
                if suite not in ("gpu_gate4", "gpu_compute"):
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
