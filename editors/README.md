# Vero editor support

[`tree-sitter-vero`](tree-sitter-vero/) parses Clean-Slate `.vro` files.
The C parser and headers are checked in so an editor can build the grammar
without Node or the Tree-sitter CLI. For Zed, see the
[dev extension setup](zed-vero/README.md).

## Regenerate and test

Use Tree-sitter CLI **0.27.2** (ABI 15) and Node. From the repository root:

```sh
cd editors/tree-sitter-vero
tree-sitter --version
tree-sitter generate
tree-sitter test

find ../../examples/hello.vro ../../stdlib ../../docs/specimens ../../tests/fixtures \
  -name '*.vro' -type f | sort | tree-sitter parse --paths /dev/stdin --stat --quiet

for query in queries/*.scm; do
  tree-sitter query --quiet "$query" \
    ../../docs/specimens/kv-server/server/src/main.vro \
    ../../docs/specimens/gpu-transpose/kernels/lib.vro \
    ../../stdlib/*.vro ../../tests/fixtures/journal/*.vro \
    ../../tests/fixtures/inventory/src/*/lib.vro
done
```

`tree-sitter parse` exits nonzero on a tree with an `ERROR` or `MISSING`
node. To inspect the tree, omit `--quiet`. After changing a query, copy
`queries/*.scm` to `../zed-vero/languages/vero/`. The `indents`, `brackets`,
`outline`, and `overrides` queries use Zed capture conventions. `locals.scm`
uses Tree-sitter's syntactic locals conventions; Zed gets semantic navigation
from `vero lsp`.

## Syntax boundary

The grammar follows [`src/syntax`](../src/syntax/) and the
[syntax specification](../docs/spec/01-syntax-and-modules.md). In this
frontend, packages live in `vero.toml`, comments begin with `#`, mutable
bindings use `var`, arrays use `Array[T, N]` with `[value; count]` repeat
expressions, and C declarations use `extern "C" fn`. A scope is
`scope name { ... }` or `scope name(options) { ... }` (also `scope.cleanup`).
There is no `select` block, `as` cast, or prefix `!`; `as` occurs in imports
and explicit type projections, and boolean negation is `not`.

This is an editor parser, not a source validator. It keeps trees for
incomplete edits and some compiler rejections, such as a misplaced attribute
or invalid decoded text. The compiler resolves ambiguous names and bracket
arguments, enforces contextual rules, and reports authoritative diagnostics.
