#!/usr/bin/env python3
"""Prepare a Zed dev extension that uses this checkout's generated parser."""

import argparse
import json
from pathlib import Path
import shutil
import subprocess


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("output", type=Path, help="new extension directory")
    args = parser.parse_args()
    extension = Path(__file__).resolve().parent
    root = extension.parents[1]
    grammar = extension.parent / "tree-sitter-vero"
    if not (grammar / "src/parser.c").is_file():
        parser.error("generate the grammar before preparing the extension")
    rev = subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=root, text=True).strip()

    # Zed 1.31 still fetches and checks out the revision. The absolute grammar
    # path directs its C build to this checkout, including uncommitted changes.
    manifest = (extension / "extension.toml").read_text(encoding="utf-8")
    manifest = manifest.split("\n[grammars.vero]\n", 1)[0] + (
        "\n[grammars.vero]\n"
        f"repository = {json.dumps(root.as_uri())}\n"
        f'rev = "{rev}"\n'
        f"path = {json.dumps(grammar.as_posix(), ensure_ascii=False)}\n"
    )
    args.output.mkdir()
    for name in ("Cargo.toml", "Cargo.lock"):
        shutil.copy2(extension / name, args.output)
    for name in ("languages", "src"):
        shutil.copytree(extension / name, args.output / name)
    (args.output / "extension.toml").write_text(manifest, encoding="utf-8")
    print(args.output.resolve())


if __name__ == "__main__":
    main()
