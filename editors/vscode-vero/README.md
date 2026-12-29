# Vero for VS Code, Cursor and VSCodium

Open a `.vro` file for Vero syntax highlighting, `#` comments, bracket
matching and indentation. In a trusted workspace the extension runs
`vero lsp` over stdio. It does not download or install the compiler.

## Build and install

From the Vero repository root, with Node.js 22 or newer and npm:

```sh
cd editors/vscode-vero
npm ci
npm run build
npm test
cp ../../LICENSE .
npx @vscode/vsce package
rm LICENSE
```

For Bun, `bun install && bun run build` also builds the client. Packaging
uses npm and `vsce`. Choose **Extensions: Install from VSIX…** and select
`vero-0.0.1.vsix`. For development without packaging, run
`code --extensionDevelopmentPath="$PWD" ../../examples/ledger` from the
extension directory after building.

Put `vero` on the editor's `PATH` or set the executable in **User Settings**:

```json
{
  "vero.server.enable": true,
  "vero.server.path": "/absolute/path/to/vero"
}
```

Do not include `lsp` in the path. Reload the window after changing either
setting. To use just the syntax features, turn off `vero.server.enable`.
To check the server, open `examples/ledger/src/main/main.vro` and try
**Go to Definition** on `post_batch` in `book.post_batch(...)`. Check **Output → Vero**
and `vero lsp --help` in the integrated terminal if the server won't start.

## Package only the grammar

The [TextMate grammar](syntaxes/vero.tmLanguage.json) and
[language configuration](language-configuration.json) work without the
TypeScript client. From `editors/vscode-vero`, stage a declarative VSIX
without a client entry point, settings or dependencies. This needs npm and
`vsce` but no local install or TypeScript build:

```sh
out="$PWD/vero-syntax.vsix"
stage=$(mktemp -d)
cp -R package.json .vscodeignore README.md ../../LICENSE language-configuration.json syntaxes "$stage/"
(
  cd "$stage" &&
  npm pkg delete main activationEvents capabilities contributes.configuration \
    dependencies devDependencies scripts &&
  npx @vscode/vsce package --no-dependencies --out "$out"
)
rm -rf "$stage"
```

Install one VSIX at a time. Both use the extension ID `nijaru.vero`.
