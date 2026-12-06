# Vero for Zed

This extension associates `.vro` files with Vero and provides highlighting,
indentation, matching brackets, and an outline. The Rust adapter starts
`vero lsp` from the worktree's `PATH`. It does not install Vero or download a
compiler.

## Install from a local checkout

Use Zed 1.31 or newer, Python 3, and a Rust toolchain with the
`wasm32-wasip2` target. Zed can obtain the WASI SDK for the grammar build.
From the Vero repository root:

```sh
rustup target add wasm32-wasip2
python3 editors/zed-vero/prepare-dev.py "$(mktemp -d)/zed-vero"
```

Run **zed: install dev extension** in Zed's command palette and select the
printed directory. Open a `.vro` file to verify the language is **Vero**;
if the server is enabled, run `vero lsp --help` in a Zed terminal to confirm
that Zed can find the compiler. To use syntax support without the server,
set `"language_servers": ["!vero"]` under `"languages": { "Vero": … }` in
Zed settings.

The prepare script copies the manifest, adapter, and queries into a new
directory. Zed fetches the current Git revision from the local checkout but
builds the grammar from the checkout's generated C files, including
uncommitted edits. Keep the checkout in place while using the extension.
Regenerate the C parser after editing the grammar; restage the extension
when its queries, manifest, or adapter change.

After the grammar lands on the repository's `main`, the checked-in manifest
can also be installed directly from `editors/zed-vero/`. That route fetches
the grammar over Git SSH and requires repository access. Pin `rev` to a
commit that includes the generated grammar for reproducible builds.

## Build the server adapter without Zed

```sh
cargo build --locked --target wasm32-wasip2 \
  --manifest-path editors/zed-vero/Cargo.toml
```

The [editor README](../README.md) has the grammar and query checks.
