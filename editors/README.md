# Vero editor support

Vero source files use `.vro`. For diagnostics and navigation,
[install Vero](../README.md#install-and-run) and check `vero lsp --help`
in the editor's terminal. The editor starts `vero lsp` over stdio; you don't
need to start a separate server. Highlighting works without the compiler.

| Editor or service | Syntax | Language server |
| --- | --- | --- |
| [Zed](#zed) | Tree-sitter dev extension | Worktree `PATH` |
| [VS Code, Cursor, VSCodium](#vs-code-cursor-and-vscodium) | TextMate extension (local VSIX) | `PATH` or `vero.server.path` |
| [Neovim](#neovim) | Local `nvim-treesitter` parser | Built-in LSP client |
| [Helix](#helix) | Local Tree-sitter grammar and queries | `languages.toml` |
| [GitHub and Shiki](#github-linguist-and-shiki) | TextMate; manual registration in Shiki | Not applicable |

Run shell commands from the repository root unless noted. To check navigation,
open [Ledger](../examples/ledger/README.md) and go to the definition of
`post` in [main.vro](../examples/ledger/src/main/main.vro). It should open
[the store module](../examples/ledger/src/store/lib.vro).

## Zed

With Zed 1.31 or newer, Python 3 and Rust:

```sh
rustup target add wasm32-wasip2
python3 editors/zed-vero/prepare-dev.py "$(mktemp -d)/zed-vero"
```

Run **zed: install dev extension** in the command palette. Select the printed
directory and keep it and the checkout in place. Zed builds the local parser
and looks for `vero` on the worktree's `PATH`. Restage after changing the
queries or adapter. See [Zed setup](zed-vero/README.md) for syntax-only use,
the HTTPS grammar source and release pinning.

## VS Code, Cursor and VSCodium

With Node.js 22 or newer and npm:

```sh
cd editors/vscode-vero
npm ci
npm run build
cp ../../LICENSE .
npx @vscode/vsce package
rm LICENSE
```

Choose **Extensions: Install from VSIX…** and select `vero-0.0.1.vsix`.
The client starts in trusted workspaces. If `vero` isn't on `PATH`, set
`vero.server.path` to its absolute path in user settings and reload the
window. Set `vero.server.enable` to `false` to disable the client. The
[extension guide](vscode-vero/README.md) also covers Bun and packaging a
grammar-only VSIX without compiling TypeScript.

## Neovim

Use Neovim 0.12 or newer, the `main` API of
[nvim-treesitter](https://github.com/nvim-treesitter/nvim-treesitter),
a C compiler and the Tree-sitter CLI. Add this to your Lua configuration
with the plugin on `runtimepath`. Replace `/absolute/path/to/vero` with
the checkout directory:

```lua
vim.filetype.add({ extension = { vro = 'vero' } })
vim.api.nvim_create_autocmd('User', {
  pattern = 'TSUpdate',
  callback = function()
    require('nvim-treesitter.parsers').vero = {
      install_info = {
        path = '/absolute/path/to/vero/editors/tree-sitter-vero',
        queries = 'queries',
      },
    }
  end,
})
vim.api.nvim_create_autocmd('FileType', {
  pattern = 'vero',
  callback = function() vim.treesitter.start() end,
})
vim.lsp.config('vero', {
  cmd = { 'vero', 'lsp' },
  filetypes = { 'vero' },
  root_markers = { 'vero.toml', '.git' },
})
vim.lsp.enable('vero')
```

Reload your configuration, run `:TSInstall vero` and wait for installation
to finish. Restart Neovim so it picks up the new parser directory, then
open a `.vro` file. Check `:InspectTree` for syntax and `:checkhealth vim.lsp`
for the server.

## Helix

Add this to `~/.config/helix/languages.toml`, replacing the absolute path
with your checkout's grammar directory:

```toml
[language-server.vero]
command = "vero"
args = ["lsp"]

[[language]]
name = "vero"
scope = "source.vero"
file-types = ["vro"]
roots = ["vero.toml", ".git"]
comment-token = "#"
indent = { tab-width = 4, unit = "    " }
language-servers = ["vero"]

[[grammar]]
name = "vero"
source = { path = "/absolute/path/to/vero/editors/tree-sitter-vero" }
```

Helix needs both the parser and the queries. Build just Vero on macOS or
Linux with the Tree-sitter CLI and a C compiler:

```sh
runtime="${XDG_CONFIG_HOME:-$HOME/.config}/helix/runtime"
mkdir -p "$runtime/grammars" "$runtime/queries/vero"
tree-sitter build -o "$runtime/grammars/vero.so" editors/tree-sitter-vero
cp editors/tree-sitter-vero/queries/highlights.scm \
   editors/tree-sitter-vero/queries/locals.scm "$runtime/queries/vero/"
hx --health vero
```

If you already manage grammar sources with `hx --grammar fetch`, you can
use `hx --grammar build` instead of `tree-sitter build`. The local Vero
source needs no fetch. Restart Helix after updating the parser or queries.

## GitHub Linguist and Shiki

The [TextMate grammar](vscode-vero/syntaxes/vero.tmLanguage.json) is ready
for `source.vero`. It does not by itself enable GitHub highlighting.
Linguist submission awaits [public adoption](https://github.com/github-linguist/linguist/blob/main/CONTRIBUTING.md#language-extension-and-filename-usage-requirements):
at least 2,000 public `.vro` files indexed in the last year, excluding forks,
with usage spread across owners and repositories.

For Shiki, register the grammar as a custom language. With `shiki` installed,
run this as a Node.js ES module from the repository root:

```js
import { readFileSync } from 'node:fs';
import { createHighlighter } from 'shiki';

const grammar = JSON.parse(readFileSync('editors/vscode-vero/syntaxes/vero.tmLanguage.json', 'utf8'));
const highlighter = await createHighlighter({
  themes: ['github-dark'],
  langs: [{ ...grammar, name: 'vero' }],
});
const source = readFileSync('examples/hello.vro', 'utf8');
console.log(highlighter.codeToHtml(source, { lang: 'vero', theme: 'github-dark' }));
highlighter.dispose();
```

## Regenerate and test

[`tree-sitter-vero`](tree-sitter-vero/) includes the generated C parser and
headers, so editors can build it without Node. Use Node and Tree-sitter CLI **0.27.2**
(ABI 15) for the parser and query checks:

```sh
cd editors/tree-sitter-vero
tree-sitter generate
tree-sitter test
node test/queries.js
find ../../examples ../../stdlib ../../docs/specimens ../../tests/fixtures \
  -name '*.vro' -type f | sort | tree-sitter parse --paths /dev/stdin --stat --quiet

for query in queries/*.scm; do
  cmp "$query" "../zed-vero/languages/vero/${query##*/}"
  tree-sitter query --quiet "$query" \
    ../../docs/specimens/kv-server/server/src/main.vro \
    ../../docs/specimens/gpu-transpose/kernels/lib.vro \
    ../../stdlib/*.vro ../../tests/fixtures/journal/*.vro \
    ../../tests/fixtures/inventory/src/*/lib.vro
done
```

`tree-sitter parse` exits nonzero for `ERROR` or `MISSING` nodes. Omit
`--quiet` to see the tree. After changing a query, copy `queries/*.scm` to
`../zed-vero/languages/vero/`. The `indents`, `brackets`, `outline` and
`overrides` queries use Zed capture conventions. `locals.scm` describes
syntactic scopes, not compiler name resolution.

From the repository root, check the Zed adapter and TextMate grammar:

```sh
cargo build --locked --target wasm32-wasip2 --manifest-path editors/zed-vero/Cargo.toml
cd editors/vscode-vero
npm ci
npm run build
npm test
```

The [grammar test](vscode-vero/test/validate_grammar.mjs) compiles every
regex with Oniguruma and tokenizes examples and standard library files
with VS Code's TextMate engine. These checks don't launch a graphical editor.

## Syntax boundary

The grammars follow [`src/syntax`](../src/syntax/) and the
[syntax specification](../docs/spec/01-syntax-and-modules.md). Comments
start with `#`, mutable bindings use `var`, and C declarations use
`extern "C" fn`. `as` occurs in imports and explicit type projections,
not casts. Boolean negation is `not`, not prefix `!`.

TextMate uses lexical context for names such as `read` and `value`.
Tree-sitter keeps trees for incomplete edits and some compiler rejections,
such as misplaced attributes or invalid decoded text. The compiler resolves
ambiguous names and bracket arguments and reports authoritative diagnostics.
