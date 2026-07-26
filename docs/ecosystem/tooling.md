# Tooling

## Guiding principle

The language must ship as a product, not just a compiler.

## Integrated CLI

The project should provide one obvious command-line workflow via the `kero` binary:

```bash
kero new
kero init
kero add
kero remove
kero build
kero run
kero test
kero bench
kero fmt
kero lint
kero check
kero doc
kero publish
kero upgrade
kero fix
kero repl
kero doctor
kero --version
```

## Package manifest and reproducible graph

Each package has a `kero.toml` manifest separate from the Mojo environment
manifest. It declares the Kero edition, package version, target triple, backend
adapter, pinned toolchain, profile, dependencies, and enabled features. The
build graph normalizes workspace-relative module paths, sorts dependencies and
features, rejects duplicate module keys, and includes every declared input in
the deterministic `kero.cache.v0` key. Host paths, ambient CPU features, and
unordered traversal never affect package identity or public-interface hashes.

The command model is shared by `version`, `new`, `check`, `build`, `run`,
`test`, `fmt`, `doc`, `fix`, and `clean`. Parsing produces one request containing the command,
package, edition, target, profile, message format, and positional arguments;
planning then selects the pipeline without shelling one command into another.
Human and JSON output are projections of the same diagnostic records, and
unknown commands/options use stable `C5001`/`C5002` errors.

The current Mojo host implements `version`, `check`, `build`, `run`, `fmt`, and
a bounded `test` command.
`kero --version` and `kero version` report `0.0.1 (unstable developer preview)`;
the project makes no compatibility promise at this version. `run` validates
the source set and executes a zero-argument `main` through the seed runtime
subset; it reports the result and runtime diagnostics. `run --backend=mlir` is
rejected explicitly because direct MLIR execution still uses the audited
`tools/direct_mlir.sh` path. The practical native parity workflow is
`tools/preview.sh verify SOURCE [OUTPUT]`: it runs the seed result, derives the
expected exit status, and checks it against direct MLIR. `test` executes bare
`test "name":` declarations
through the seed runtime, including `assert` and the current runtime subset.
Async, fallible, and capability-bearing test headers are rejected with `T7002`;
backend selection is not implemented for tests and returns `C5006`.
`fmt` accepts one source path, prints canonical source by default, and writes
canonical source when `--out` is supplied; it is source-only and does not
perform package-wide or semantic formatting.
The remaining command names retain their planned pipelines until their
execution services are wired; invoking one returns
`C5007` instead of a successful-looking plan.

The bootstrap development surface also exposes `kero selfhost --stage2`. This
is a checked seed-built probe: it generates a Mojo source artifact from the
stable Kero/host overlap, while `pixi run stage2-probe` compiles and executes
that artifact. It is intentionally separate from the eventual self-hosted
compiler command and from ordinary user builds.

Test, documentation-example, conformance, and benchmark cases share one
deterministically sorted runner plan. The preview test command executes the
supported bare unit cases through the seed runtime; documentation examples,
conformance cases, and benchmarks still stop at planned results until their
configured runners are wired. Each case carries its source, declared target,
and schedule seed, and duplicate case names are rejected before execution.

The incremental semantic service is revisioned per open document. Open/change/
close preserve the document identity, and hover, definition, completion,
rename, formatting, diagnostics, and fixes all check the requested revision
before publishing. A stale request returns `L6002` instead of partial results;
batch parsing remains the source of truth for every response.

The source-only workflow gate composes the shared command model, revisioned
service, deterministic runner, migration checker, and lowering-preservation
report over one representative package. It records `new`, edit/check, format,
test, build, run, and upgrade steps and verifies CLI/LSP parity before any
backend execution is attempted.

Bootstrap evidence uses the same reproducibility inputs as the build graph. A
`kero.bootstrap.v0` record archives source/compiler/dependency hashes, the
pinned toolchain, declared target, and exact seed/stage-2/stage-3 commands.
The report rejects missing provenance, ambient host metadata, wrong stage
commands, and non-identical stage-2/stage-3 semantic or normalized-object
hashes before a self-hosting result can be called reproducible.

The compiler workload checkpoint exposes the remaining host-independent pieces
needed by a Kero implementation: source-file IO, movable arenas and interners,
sorted deterministic maps, explicit child-process requests/responses, and a
workspace wrapper over the canonical package graph. Process execution is an
adapter boundary: program, arguments, working directory, and environment are
explicit, and incomplete responses cannot enter compiler facts.

## Required first-party tooling

1. Package/build tool
   - lockfile
   - workspaces/monorepos
   - target profiles
   - reproducible builds
   - cross-compilation
2. Formatter
   - mandatory
   - first-party
   - canonical style
3. Linter
   - correctness
   - performance
   - allocation (reports actual allocations; `@no_alloc` scopes are *guaranteed* allocation-free by the type system)
   - concurrency
   - unsafe
   - style
   - semantic clarity rules
4. Language server
   - jump to definition
   - rename
   - hover
   - fix-its
   - ownership/effect explanations, including declared host-thread blocking versus suspension
   - machine-readable API and effect summaries (`kero api --json`)
5. Documentation generator
   - API docs
   - runnable examples
   - versioned docs
   - source links
6. Test runner
   - unit tests
   - explicit bare, fallible, and async test headers; no inferred error union
   - fixture capability providers matched by lexical name
   - doc tests (runnable examples in doc comments)
   - snapshot tests — inline style: expected values live next to assertions in source, updated via `kero test --update` (inspired by Jest/`insta`). Prefer inline over file-based snapshots for the common case.
   - property tests later
   - fuzz integration later
7. Benchmark/profiling integration
   - allocation profiling
   - region lifetime visualization
   - flamegraphs
   - parallel/GPU diagnostics
   - lowering explanations (`kero build --explain-lower`)
8. Unsafe checker / memory debugger
   - move/borrow visualization
   - aliasing diagnostics
   - region leak detection
   - unsafe boundary auditing
9. Installer / version manager
   - compiler
   - stdlib
   - formatter
   - linter
   - language server
   - optional backend components
10. Specification-test runner
   - grammar and desugaring tests
   - compile-pass and compile-fail semantic examples
   - golden diagnostics and lowering checks
11. REPL / notebook mode

- important for research adoption
- scratch evaluation
- exploratory workflow

## Tooling UX principles

- one obvious workflow
- fast feedback loops
- minimal configuration burden
- excellent defaults
- official formatter and linter
- stable diagnostics
- coherent docs

## Diagnostics principles

Compiler UX should be explicit and productized.

Define:

- error message tone
- fix-it format
- diagnostic codes
- ownership visualization
- refactor support goals

### Diagnostic message format

Error messages follow the Elm/Rust model:

1. **Location + severity + code + title** on one line
2. **Description** — the compiler's perspective ("I expected X but found Y")
3. **Code span** — the problematic code with highlighting
4. **Advice** — quick fix and explanation to prevent the same mistake

Example:

```
error[E0301]: cannot borrow `buf` as mutable more than once
  --> src/main.kero:12:5
   |
10 |     let a = buf
   |             --- first mutable borrow occurs here
11 |     let b = buf
   |             --- second mutable borrow occurs here
12 |     a.push(b)
   |     ^^^^^^^^^
   |
   help: `buf` was already moved to `a`. Use `a` directly or create a new binding.
```

### Stable diagnostic codes

Diagnostic codes must be stable and category-tagged from day one so CI pipelines can pin specific categories:

```bash
kero check --deny=alloc   # treat allocation warnings as errors
kero check --deny=unsafe  # treat unsafe boundary warnings as errors
kero check --deny-warn    # treat all warnings as errors
```

Category namespaces (provisional):

| Category | Examples                                    |
| -------- | ------------------------------------------- |
| `alloc`  | unexpected allocation, verified/assumed contract violation, region escape |
| `unsafe` | unsafe boundary violations, raw pointer use |
| `async`  | unawaited task, invalid scoped capture, cancellation boundary, suspension misuse |
| `move`   | use-after-move, double-move                  |
| `must_use` | discarded `Result`, `Optional`, `Task`, or `@must_use` value; explicit `let _ =` fix-it |
| `blocking` | missing or propagated public blocking effect; unknown foreign blocking contract |
| `style`  | naming, formatting deviations               |

The `kero check` and `kero lint` commands are user-facing names but should route to the same diagnostic engine.

### Doc comments and doc-tests

`##` denotes a doc comment (see [syntax.md](../spec/syntax.md#doc-comments)). Doc comments support embedded runnable examples using fenced code blocks. The test runner executes them as part of `kero test`.

````text
## Example

```kero test
let x = Buffer.with_capacity(4)
x.push(1)
assert x.len == 1
```
````

### Terminal doc querying

`kero doc TypeName` queries method lists and signatures directly in the terminal without a browser. Inspired by `go doc`.

```bash
kero doc Buffer           # list all methods on Buffer
kero doc Buffer.push      # show signature and doc comment for push
kero doc net.http.Server  # qualified path lookup
```

### Agent-facing structural inspection (planned)

The compiler should expose one non-interactive, compiler-backed inspection
surface for agents and humans who need more than text search. `kero describe`
will query a module or symbol and report its canonical signature, source
origins, dependencies, references, ownership/effect summary, and generated
lowering boundary in human or JSON form. It is an inspection projection of the
same facts used by `kero check`, not a second parser or a heuristic grep tool.

`kero trace` will later record deterministic execution/lowering events for
tests, allocation provenance, task cancellation, and backend selection. Replay
must preserve the source/build identity and report schedule-dependent outcomes
as observations rather than silently changing language semantics. These
surfaces adopt BoundaryML's useful agent-oriented ergonomics while keeping
Kero's static type, ownership, and effect contracts intact.
