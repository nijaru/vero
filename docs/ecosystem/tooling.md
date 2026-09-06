# Tooling

## Guiding principle

The language must work before its ecosystem can be productized. Tooling work is
prioritized only when it makes the core language faster to implement, easier to
validate, or usable in ordinary programs. A speculative command is not progress
on the language.

## Three supported workflows

Kero tooling serves human-only, hybrid, and agent-led development through one
semantic engine and one canonical source form:

- **Human-only:** the CLI, docs, formatter, checker, test runner, and ordinary
  editor integration are sufficient without an AI service.
- **Hybrid:** humans can delegate bounded edits or exploration, review a normal
  Kero diff, and inspect the same diagnostics and test evidence produced by the
  tools.
- **Agent-led:** the supported toolchain must expose stable command and JSON
  interfaces, source locations, semantic facts, fix-its, and deterministic
  tests so agents can make and repair changes. The resulting source remains
  readable and reviewable by a person.

These are workflow requirements, not language features. An agent must not need
an agent-only syntax, hidden compiler state, or a second semantic model. The
human and machine output forms are projections of the same structured facts;
their usefulness is measured by workload completion, repair iterations,
diagnostic correctness, and review outcomes rather than assumed from the
presence of JSON or an LSP.

## Integrated CLI

The project provides one obvious command-line workflow through the `kero`
binary. The unstable developer preview implements only the core loop:

```bash
kero check
kero build
kero run
kero test
kero fmt
kero version
```

This surface follows the established Go/Cargo pattern: one project driver owns
the normal workflow, while compiler internals and backend tools remain
implementation details. `check` is the fast semantic loop; `build` produces an
artifact; `run` and `test` build only what they need; `fmt` is canonical.

After the core language, canonical KIR, native lowering, and ordinary module
workflow are useful, the next justified package commands are `init`, `new`,
`add`, `remove`, and `update`. `doc` follows a stable module and public-API
model. Publishing, automated fixes, a REPL, dedicated benchmarking, environment
diagnosis, cache cleaning, and specialized inspection commands remain deferred
until a concrete workflow demonstrates that each needs first-party support.

There is no separate v0 `lint` command. Correctness checks and a small,
conservative set of semantic warnings belong to `kero check`; canonical style
belongs to `kero fmt`. Additional lint groups require measured signal and must
not make the default check loop noisy.

## Priority order

The tooling roadmap follows the provider-backed product gates. Self-hosting and
direct-MLIR independence are not allowed to displace the ordinary project
workflow.

1. **Core language and compiler correctness**
   - canonical typed KIR and source origins
   - parsing, types, ownership, effects, cleanup, and diagnostics
   - interpreter/native parity on representative language workloads
2. **Essential developer loop**
   - fast `check`
   - reproducible `build`
   - ordinary `run` and `test`
   - deterministic `fmt`
3. **Ordinary project workflow**
   - directory modules and imports
   - manifest, lockfile, local/path dependencies, provider/toolchain inputs
   - deterministic dependency resolution and `dev`/`release` profiles
   - provider-backed standard-library APIs usable without writing Mojo
4. **Stable-core workflow**
   - clean-checkout builds and offline/locked automation
   - source/API compatibility reports
   - basic LSP integration backed by the same semantic engine as `check`
   - generated/queryable documentation and doc tests once public APIs stabilize
5. **Platform and ecosystem expansion**
   - async/networking workflow, richer FFI, additional targets, publishing,
     debugger integration, and hardware-specific tooling when workloads justify
     them
6. **Implementation-independence evidence**
   - stage-2/stage-3 bootstrap, direct MLIR, and backend replacement checks
7. **Evidence-gated additions**
   - benchmarks, profiling integrations, automated migration, REPL/notebook,
     fuzzing, tracing, visualization, and other specialized tools

Later levels must not displace unfinished work at an earlier level. A tool can
move earlier only when it directly closes a language/compiler correctness gate.

## Package manifest and reproducible graph

Each package has a `kero.toml` manifest separate from the Mojo environment
manifest. The package section declares the Kero edition, package version, and
language profile; the build section separately declares target, adapter,
toolchain, and optimization profile:

```toml
[package]
edition = "0"
profile = "general-v0"

[build]
profile = "debug"
```

Dependencies and enabled features complete the graph. The
build graph normalizes workspace-relative module paths, sorts dependencies and
features, rejects duplicate module keys, and includes every declared input in
the deterministic `kero.cache.v0` key. Provider and backend adapter versions
are also build inputs, but cannot select new Kero source semantics. Host paths,
ambient CPU features, and unordered traversal never affect package identity or
public-interface hashes. Dependency commands update the manifest and lockfile
together. Normal `check`/`build`/`run`/`test` commands consume that locked graph
automatically; CI eventually receives conventional locked and offline modes.
Kero does not add a separate environment-sync workflow unless its package model
later requires one.

The implemented command model is shared by `version`, `check`, `build`, `run`,
`test`, and `fmt`. Parsing produces one request containing the command, package,
edition, target, profile, message format, and positional arguments; planning
then selects the pipeline without shelling one command into another. Human and
JSON output are projections of the same diagnostic records, and unknown
commands/options use stable `C5001`/`C5002` errors.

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
`test "name" {` declarations through the seed runtime, including `assert` and
the current runtime subset. The preview runner currently reparses and rewrites
test source; it must instead invoke an ordinary zero-argument KIR function from
the frontend-produced artifact. Async, fallible, and prototype capability-
bearing test headers are rejected with `T7002`; backend selection is not
implemented for tests and returns `C5006`.
`fmt` accepts one source path, prints canonical source by default, and writes
canonical source when `--out` is supplied; it is source-only and does not
perform package-wide or semantic formatting.
An unimplemented command is not part of the public plan merely because the
parser recognizes its name. It returns `C5007` instead of a successful-looking
plan and may be removed before release.

The bootstrap development surface also exposes `kero selfhost --stage2`. This
is a checked seed-built probe: it generates a Mojo source artifact from the
stable Kero/host overlap, while `pixi run stage2-probe` compiles and executes
that artifact. It is intentionally separate from the eventual self-hosted
compiler command and from ordinary user builds.

Test and conformance cases share one deterministically sorted runner plan. Each
case records its language profile and canonical KIR digest. The preview test
command executes the supported bare unit cases through the seed runtime; the
general-v0 runner must invoke their ordinary zero-argument KIR functions without
rewriting source. Documentation examples can join that runner after public
modules and documentation are stable enough to justify doc tests. Dedicated benchmark and
snapshot workflows are not v0 requirements. Each supported case carries its
source, declared target, and schedule seed, and duplicate case names are
rejected before execution.

The incremental semantic service is revisioned per open document. Open/change/
close preserve the document identity, and hover, definition, completion,
rename, formatting, diagnostics, and fixes all check the requested revision
before publishing. A stale request returns `L6002` instead of partial results;
batch parsing remains the source of truth for every response.

The source-only workflow gate composes the shared command model and
deterministic runner over one representative package. It records edit/check,
format, test, build, and run steps. CLI/LSP parity, package creation, and
migration checks become gates only after those services are on the active
milestone.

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

The v0 requirement is deliberately smaller than the eventual ecosystem:

1. A package/build driver with deterministic inputs, reproducible artifacts,
   and `dev`/`release` profiles.
2. A fast semantic checker used by CLI, tests, and eventually the language
   server.
3. A mandatory first-party formatter with one canonical default style.
4. A deterministic test runner for unit, compile-pass, compile-fail, and
   conformance cases.
5. Stable source-mapped diagnostics with machine-readable output and safe
   fix-it records.

Workspaces, dependency mutation, cross-compilation, documentation, richer LSP
features, installers, profiling, fuzzing, and compatibility checks are valuable
later capabilities. They are not prerequisites for making the core language
execute correctly.

## Tooling UX principles

- one obvious workflow
- fast feedback loops
- minimal configuration burden
- excellent defaults
- official formatter and semantic checker
- stable diagnostics
- coherent docs
- no public command without a demonstrated workflow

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
| `alloc`  | unexpected allocation or verified provider-contract violation |
| `unsafe` | unsafe boundary violations, raw pointer use |
| `move`   | use-after-move, double-move                  |
| `must_use` | discarded `Result`, `Optional`, or `@must_use` value; explicit `let _ =` fix-it |
| `profile` | syntax or semantic feature unavailable in the selected language profile |
| `async` / `blocking` | later-profile task, suspension, or scheduler-effect violations |
| `style`  | high-signal semantic clarity rules; formatting stays in `kero fmt` |

The same diagnostic engine serves batch checking and editor requests. Errors
establish correctness; warnings are conservative; hints are explicitly
non-authoritative and appear only when the compiler can name the evidence and
an actionable remedy. Optimization remains automatic.

### Doc comments and doc-tests

`##` denotes a doc comment (see [syntax.md](../spec/syntax.md#doc-comments)).
Doc comments support embedded runnable examples using fenced code blocks. Once
doc tests enter the active milestone, the ordinary test runner will execute
them rather than introducing a second runner.

````text
## Example

```kero test
let x = Buffer.with_capacity(4)
x.push(1)
assert x.len == 1
```
````

### Terminal doc querying (later)

`kero doc TypeName` can later query method lists and signatures directly in the
terminal without a browser. This is a proven `go doc` pattern, but it follows
stable modules and public interfaces rather than preceding them.

```bash
kero doc Buffer           # list all methods on Buffer
kero doc Buffer.push      # show signature and doc comment for push
kero doc net.http.Server  # qualified path lookup
```

### Advanced inspection

Compiler developers retain deterministic internal KIR and backend artifacts for
conformance tests and debugging. If advanced public inspection is later needed,
prefer conventional emitted IR/assembly, standard profiler/debugger formats,
and opt-in compiler optimization remarks. Kero does not commit to separate
`describe`, `trace`, facts, expansion, or lowering-explanation products without
a demonstrated workflow that existing compiler and backend tools cannot serve.

## Prior art

- Go command suite and formatter: https://go.dev/doc/cmd
- Official Go language server: https://go.dev/gopls/
- Cargo project model and fast checking:
  https://doc.rust-lang.org/cargo/guide/why-cargo-exists.html and
  https://doc.rust-lang.org/cargo/commands/cargo-check.html
- Cargo profiles and machine integration:
  https://doc.rust-lang.org/cargo/reference/profiles.html and
  https://doc.rust-lang.org/cargo/reference/external-tools.html
- uv project locking/execution: https://docs.astral.sh/uv/guides/projects/ and
  https://docs.astral.sh/uv/concepts/projects/sync/
- Ruff checking/formatting and ty checking/LSP:
  https://docs.astral.sh/ruff/ and https://docs.astral.sh/ty/
