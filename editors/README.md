# Vero editor support

Vero source files use `.vro`. For diagnostics and navigation,
[install Vero](../README.md#quick-start) and check `vero lsp --help`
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
`post_batch` in `book.post_batch(...)` in
[main.vro](../examples/ledger/src/main/main.vro). It should open
[the store module](../examples/ledger/src/store/lib.vro).

With only the store file open, ask for incoming calls to `post_batch`.
You should see `main` and the tests in both modules. Expand a caller's
outgoing calls to see its call sites. Find References also includes
non-call uses. Searches use unsaved changes and check unopened consumers
on demand. If the server logs an incomplete search, fix the reported
module and retry. See [search scope](../docs/spec/09-representation-and-tooling.md#language-server-vero-lsp).

## Zed

Follow the [Zed setup](zed-vero/README.md) to stage a local extension.
Keep the staged directory and checkout in place. Restage after changing
the queries or adapter.

## VS Code, Cursor and VSCodium

Follow the [extension guide](vscode-vero/README.md) to build and install
a VSIX. The language client starts only in trusted workspaces. Set
`vero.server.path` if the editor can't find `vero` on `PATH`.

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
GitHub recognition depends on [Linguist's adoption requirements](https://github.com/github-linguist/linguist/blob/main/CONTRIBUTING.md#language-extension-and-filename-usage-requirements).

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
headers, so editors can build it without Node. Use Node and Tree-sitter CLI **0.27.3**
(ABI 15) for the parser and query checks:

```sh
cd editors/tree-sitter-vero
tree-sitter generate
tree-sitter test
node test/queries.js
find ../../examples ../../stdlib ../../tests/specimens ../../tests/fixtures \
  -name '*.vro' -type f | sort | tree-sitter parse --paths /dev/stdin --stat --quiet

for query in queries/*.scm; do
  cmp "$query" "../zed-vero/languages/vero/${query##*/}"
  tree-sitter query --quiet "$query" \
    ../../tests/specimens/kv-server/server/src/main.vro \
    ../../tests/specimens/gpu-transpose/kernels/lib.vro \
    ../../stdlib/*.vro ../../tests/fixtures/journal/*.vro \
    ../../tests/fixtures/inventory/src/*/lib.vro
done
```

`tree-sitter parse` exits nonzero for `ERROR` or `MISSING` nodes. Omit
`--quiet` to see the tree. After changing a query, copy `queries/*.scm` to
`../zed-vero/languages/vero/`. The `indents`, `brackets`, `outline` and
`overrides` queries use Zed capture conventions. `locals.scm` describes
syntactic scopes, not compiler name resolution.

To check all three integrations from the repository root, install the
[Zed adapter target](zed-vero/README.md#install-from-a-local-checkout) and
[VS Code dependencies](vscode-vero/README.md#build-and-install), then run:

```sh
python3 scripts/verify.py --editors
```

This regenerates the parser in a temporary copy and compares it with the
checked-in files. It also builds the Zed adapter and runs the TextMate
grammar test. It does not build the TypeScript language client; run
`npm run build` in `editors/vscode-vero` for client changes.

The [grammar test](vscode-vero/test/validate_grammar.mjs) compiles every
regex with Oniguruma and tokenizes examples and standard library files
with VS Code's TextMate engine. These checks don't launch a graphical editor.

## Syntax boundary

The grammars follow [`src/syntax`](../src/syntax/) and the
[syntax specification](../docs/spec/01-syntax-and-modules.md). Comments
start with `#`, mutable bindings use `var`, and C declarations use
`extern "C" fn`. `as` occurs in imports and explicit type projections,
not casts. Boolean negation is `not`, not prefix `!`.

Type applications use `Array[u8, N]`; expression specialization uses
`load.[const xs[0]]`. The [traversal corpus](tree-sitter-vero/test/corpus/traversal.txt)
checks `for` heads, range types, capture lists and `lends(...)` contracts.
Tree-sitter distinguishes selectors and formal substitutions from calls.
The compiler checks the validity of lending promises, visible bindings,
explicit returns and recovery grouping.

TextMate uses lexical context for names such as `read` and `value`.
Tree-sitter keeps trees for incomplete edits and some compiler rejections,
including misplaced attributes, invalid decoded text and `read(region)`
where the compiler requires a name such as `policy` in `read(policy)`.
The compiler resolves names and checks generic arguments and reports
authoritative diagnostics.
