# Kero

Kero is an experimental systems language for readable native programs with
predictable resource use. Humans and agents use the same source language.
The design is being rebuilt around a small CPU-first core; there is no stable
language or compatibility promise.

The repository contains a Mojo-hosted **prototype**, not the implementation
of the revised design. Its parser, semantic analyzers, interpreter, KIR builder,
and bounded native adapter are useful experiments. Parser acceptance and a
passing fixture do not establish that a whole program is correctly checked or
supported by every execution path. Mojo is an implementation dependency of this
prototype, not a required ecosystem or interoperability partner for Kero.

## Run the prototype

Install [Pixi](https://pixi.sh/), then run from the repository root:

```sh
pixi run build
.kero-build/kero check examples/scalar_precedence.kero
.kero-build/kero run examples/scalar_precedence.kero
.kero-build/kero run --backend=kir examples/scalar_precedence.kero
pixi run direct-mlir
pixi run check
```

The environment pins Mojo, MLIR, and Clang in `mojoproject.toml` and
`pixi.lock`. The qualified prototype target is macOS arm64; listing Linux
in the development environment does not establish language/backend support.

On a Mac whose selected Xcode SDK is too new for the pinned linker, select an
installed compatible SDK explicitly, for example:

```sh
SDKROOT=/Library/Developer/CommandLineTools/SDKs/MacOSX26.5.sdk pixi run check
```

Do not change the system SDK or relax compiler checks to work around linking.

## Limits

- `check` reports prototype source-level facts, not a complete safety proof.
  Unknown API-shaped expressions can pass; `status=valid` does not establish
  that a library operation exists or is safe.
- Default `run` and `test` use a source interpreter. `run --backend=kir`
  uses a separate general KIR builder; it is not yet the checked frontend's
  common output.
- `build` writes seed facts and, when supported, a KIR envelope.
  `build --backend=mlir` emits MLIR for a bounded source-shaped subset.
  `tools/direct_mlir.sh` lowers, links, and executes that subset.
- `fmt` formats one file. Old indentation-based fixtures remain prototype
  inputs; the revised language uses braces.
- There is no supported public FFI, GPU, concurrency, self-hosting, or
  freestanding language profile.

See [examples](examples/README.md) for preview commands and limitations.
The version remains `0.0.1`; this reset is not a release.

## Design and development

- [Design direction](docs/constitution.md): accepted intent and unresolved rules.
- [Roadmap](docs/roadmap.md): the first workload and when later decisions matter.
- [Compiler boundary](docs/compiler-semantics.md): current routes and the shared
  checked representation they must replace.
- [Backend](docs/backend.md): prototype build/target contracts.
- [Verification](docs/conformance.md): what existing checks do and do not prove.

The old broad specifications, self-hosting probes, release plans, and
speculative platform analyzers have been removed rather than maintained as a
second language. Historical work remains in Git.
