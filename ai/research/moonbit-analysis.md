---
date: 2026-04-07
summary: MoonBit language design analysis and applicability to Kero
status: active
---

# MoonBit Language Design Analysis

## 1. MoonBit Overview

MoonBit is a statically-typed, multi-paradigm language designed primarily for WebAssembly deployment, created by Hongbo Zhang (previously of ReScript/BuckleScript at Meta, contributor to OCaml and Flow). It launched in late 2022, reached beta in mid-2025, and targets 1.0 in H1 2026.

**Core goals:**

- Extremely fast compilation (function-level parallel semantic analysis; benchmarks: 626 packages in 1.06s vs. Go's 9.01s)
- Tiny WebAssembly output via whole-program optimization (27KB HTTP server vs. 100KB for Rust)
- Developer ergonomics between Go's simplicity and Rust's expressiveness
- AI-native toolchain — language design specifically accommodates LLM code generation
- No unsafe pointer arithmetic or lifetime annotations; GC-managed

**Target audience:** Application/cloud/edge developers who want Rust-level type safety and expressiveness without lifetime complexity, targeting WebAssembly as a first-class runtime.

**Key lineage:** MoonBit's design is a deliberate synthesis of OCaml (algebraic types, type inference, structural traits), Go (package system, compilation speed, simplicity), and Rust (pattern matching, ADTs, error handling orientation). It has since added a native/LLVM backend and async runtime.

---

## 2. Key Design Ideas

### 2.1 Type System

- **Hindley-Milner based inference** with local type inference for functions. Top-level definitions require explicit type signatures (AI toolchain design decision).
- **Structural trait system**: A type satisfies a trait if it provides the required methods — no `impl Trait for Type` declaration needed. Explicit `impl Trait for Type with method() { ... }` is also supported for clarity.
- **Trait objects** use `&Trait` syntax (changed from bare `Trait` in late 2024 to separate trait-as-constraint from trait-as-type).
- **Bounded generics**: `fn make[T: Default]() -> Queue[T]`. Can call trait methods inside generic functions.
- **Derive**: `derive(Eq, Compare, Default, Debug)` generates boilerplate implementations automatically.
- **Trait system limitation (current)**: Traits cannot accept type parameters, preventing Functor/Monad abstractions. This is a known gap.
- **Operators**: Overloaded via named methods (`op_equal`, `op_add`).

### 2.2 Error Handling

MoonBit has gone through multiple error handling iterations. As of 0.8.0:

- **Type signature syntax**: `fn div(x: Int, y: Int) -> Int raise String` — the `raise` annotation in the signature declares what error type may be thrown. Older syntax was `-> Int!String`.
- **Propagation**: The `!` call-site marker was required then removed (June 2025). Now effectful calls are tracked by the IDE via semantic highlighting (underlines for raise, italics for async) rather than syntax.
- **Error catching**: `try { ... } catch { pattern => handler }` blocks.
- **Result conversion**: `try? expr` converts a raising expression to `Result[T, E]` — equivalent to `try Ok(expr) catch { err => err }`. Can wrap multiple calls in one `try?` block.
- **Error type declaration**: Enum-like syntax; the older `suberror Err PayloadType` is deprecated.
- **Effect inference for local functions**: Deprecated in 0.8.0 — explicit `raise`/`async` markers now required at the point of definition.

**Key tension**: MoonBit moved away from call-site `!` markers because they added noise. They now rely on IDE visual affordance. This is a significant UX bet: error tracking becomes a tooling concern, not a syntax concern.

### 2.3 Async/Concurrency

- **`async fn` prefix syntax** — function is declared `async`, callers do not need `await` keywords; the compiler infers which calls are async from types.
- **Structured concurrency via task groups**: `@async.with_task_group` creates a lexically scoped group. Parent waits for all children; if any child fails, siblings are cancelled and the error propagates upward. No orphan tasks.
- **Single-threaded multi-tasking model** (like Node.js) — one OS thread with an event loop, epoll/kqueue for I/O. Rationale: I/O-bound async programs don't need multi-core; this eliminates data races and lock overhead.
- **No `await` keyword**: The IDE renders async calls in italics instead. Callers don't visually distinguish sync vs. async unless they look at the type or the IDE rendering.
- **Fine-grained control**: `group.return_immediately()`, `group.spawn_bg(allow_failure=true)` for escape hatches.
- **`async test`**: Tests can be async natively.

### 2.4 Memory Management

- **GC-primary**: The wasm-gc backend uses the WebAssembly GC proposal (Chrome 119+, Firefox 120+, Safari 18.2+). The native backend uses a custom GC.
- **Reference counting (Perceus algorithm)**: Added to the Wasm MVP (Wasm 1.0) backend in mid-2024 as an alternative to tracing GC.
- **Value types (`#valtype` annotation)**: Structs annotated `#valtype` use stack/inline allocation instead of heap allocation. Eliminates GC overhead for small, value-like types. Benchmarks: FFT implementation 33% faster than Rust, 133% faster than Swift. This is a manual opt-in.
- **No ownership/borrow checker** — no Rust-style affine types. This simplifies the model but reference cycles cause memory leaks on wasm/native backends (open issue #879 as of July 2025).
- **No arenas/regions** — allocation is always GC-managed or value-type (stack).

### 2.5 Pattern Matching

- **ADT matching**: Standard constructor pattern matching with exhaustiveness checking.
- **String patterns**: Array-style string patterns with `..` for substring matching. Example: `[.."https:", ..rest]`.
- **Bit patterns (`u1`, `u4`, `u13`, `u64le`)**: Match arbitrary-length bit segments from binary data, with big/little-endian support. Critical for network protocol parsing and binary data processing.
- **View patterns** (roadmap, not shipped): Enable custom destructuring methods for third-party bindings.
- **Guards**: Pattern guards with `if` conditions.
- **`match` is an expression**.

### 2.6 Build System and Toolchain

The `moon` CLI is MoonBit's unified toolchain:

| Command                    | Function                                                                                |
| -------------------------- | --------------------------------------------------------------------------------------- |
| `moon new` / `moon init`   | Project scaffolding                                                                     |
| `moon build`               | Compilation                                                                             |
| `moon run`                 | Run with target selection (js, native, wasm-gc)                                         |
| `moon test`                | Unit tests, doc tests, snapshot tests; `-j` parallel; `--outline` list; range selection |
| `moon test -u`             | Auto-update snapshot expected values                                                    |
| `moon bench`               | Benchmarking with stats (avg, stddev, min/max, iterations)                              |
| `moon check`               | Type check + lint (unified — no separate linter binary)                                 |
| `moon fmt`                 | Formatter                                                                               |
| `moon doc`                 | Documentation; `moon doc StringView` queries types/methods in terminal                  |
| `moon coverage analyze`    | Coverage report                                                                         |
| `moon ide find-references` | LSP-powered symbol search from CLI                                                      |
| `moon ide goto-definition` | LSP navigation from CLI                                                                 |

**Package config**: `moon.pkg` DSL (migrated from `moon.pkg.json` in 0.8.0). Simpler module config format.

**Doc tests**: Embedded in code comments as ` ```mbt test ` blocks — tested by `moon test`.

### 2.7 Snapshot/Expect Testing

`inspect(obj, ~content="")` is the snapshot primitive:

- First run without `~content`: prints actual output
- `moon test -u`: auto-populates `~content` parameters with current output
- Subsequent runs: compare actual vs. `~content`
- No external dependencies — built into the test runner
- Workflow: write test, run `moon test -u` to seed, commit the snapshot values inline in the source file

This is different from file-based snapshot systems (like insta in Rust): expected values live inline in the test function itself.

### 2.8 AI-Native Design

Explicit design choices to improve LLM code generation:

- **Flat structure over nesting**: Avoids deeply nested code to minimize KV-cache pressure in autoregressive generation
- **Mandatory top-level type signatures**: Makes context unambiguous for LLMs and humans alike
- **`declare` keyword**: Allows interface declarations without implementations (warning, not error), enabling AI to fill in stubs incrementally
- **Structural traits**: Methods are not confined to `impl` blocks, so the LLM doesn't need to navigate back to find the right `impl` scope
- **Constrained token sampling**: IDE/compiler provides valid token sets for completion — reduces syntax errors in generated code by ~3% overhead
- **Incremental validation**: Missing `declare` implementations are warnings; the compiler guides the LLM toward valid completions rather than blocking

### 2.9 Diagnostics Philosophy

- Unified type checking and linting in `moon check`; `--deny-warn` converts warnings to errors for CI
- Backtrace support with source mapping on wasm-gc, native, and LLVM backends
- Improved error messages show only differing parts of mismatched signatures (0.8.0)
- Effect inference deprecation was communicated via warnings before becoming errors

### 2.10 Labeled / Optional Arguments

- Labeled params: `~label : Type` in definition, `label=value` at call site
- Optional params: `~label? : Type = default` with compile-time default
- Both can be passed in any order at the call site
- Tilde `~` as the syntactic marker for labeled/optional distinction

### 2.11 Multiple Backends

MoonBit compiles to: wasm-gc (primary), Wasm MVP (legacy), JavaScript, native (LLVM). This is a deliberate hedge: wasm-gc is the preferred target but JS is needed for environments that can't use Wasm.

---

## 3. Applicability to Kero

| MoonBit Idea                               | Kero Relevance  | Notes                                                                                                              |
| ------------------------------------------ | --------------- | ------------------------------------------------------------------------------------------------------------------ |
| Structural trait system                    | **High**        | Kero uses `extend X: Y` (explicit) vs. MoonBit's structural implicit. Both valid; worth evaluating tradeoffs     |
| `raise` in function signature              | **High**        | Kero currently uses `Result[T, E]` + `?`. MoonBit shows a hybrid is viable but adds complexity                     |
| Async marker after params (`fn ... async ->`) | **High**        | Settled 2026-06-25 (Swift-style); resolves async marker position          |
| Structured concurrency (task groups)       | **High**        | Kero has the same model — MoonBit confirms this is implementable and ergonomic                                     |
| No `await` keyword                         | **High**        | Novel: removes boilerplate while IDE provides visual affordance. Relevant to Kero's async UX                       |
| Snapshot/expect testing (`inspect` + `-u`) | **High**        | Kero's tooling plan has snapshot tests — MoonBit's inline approach is simpler than file-based                      |
| Unified `check` (type + lint)              | **High**        | Kero's tooling plan should unify these too                                                                         |
| `moon doc TypeName` terminal query         | **High**        | Simple feature with high ergonomic payoff for discovery                                                            |
| `declare` keyword for stubs                | **Medium-High** | Kero has no AI-native design focus but `declare` is useful for any incremental workflow                            |
| Value types (`#valtype`)                   | **Medium-High** | Kero uses regions for allocation control; value types are a complementary per-type opt-in                          |
| Bit patterns in match                      | **Medium-High** | Kero targets systems work; binary protocol parsing is in scope                                                     |
| Labeled/optional arguments with `~`        | **Medium**      | Kero doesn't specify labeled arg syntax yet; MoonBit's `~` is a clean prior art                                    |
| Mandatory top-level type signatures        | **Medium**      | Kero's inference boundaries are an open question; MoonBit's approach is pragmatic                                  |
| `derive` for common traits                 | **Medium**      | Standard ergonomics; Kero will need this for `Eq`, `Hash`, `Debug`, etc.                                           |
| Removal of call-site effect markers        | **Medium**      | Kero plans `?` propagation (not call-site `!`); but the IDE-only tracking MoonBit settled on is a warning for Kero |
| AI-native compiler design                  | **Low-Medium**  | Not a Kero goal, but `declare`-style stubs are worth borrowing                                                     |
| GC-primary memory model                    | **Low**         | Kero explicitly rejects GC; ownership + regions is the differentiator                                              |
| Single-threaded async (no multi-core)      | **Low**         | Kero targets systems/HPC work where multi-core compute matters                                                     |
| WASM-first target                          | **Low**         | Kero targets Mojo/MLIR/native; WASM is not a v0 concern                                                            |
| Perceus reference counting                 | **Low**         | Interesting algorithm but Kero's ownership model makes RC unnecessary                                              |

---

## 4. Deep Dives

### 4.1 Async Marker Position: Prefix vs. Suffix

**Kero's open question**: Where does `async` go in a function signature?

**What MoonBit does**: Prefix — `async fn process(...)`. This is also Python's and Rust's choice.

**MoonBit's most novel decision**: Removing `await`. In MoonBit, you simply call an async function; the compiler knows from the callee's type that it's async. The IDE renders those calls in italics. There is no `await` keyword at all.

**Analysis for Kero:**

Kero's current example already shows prefix position:

```
fn parse_config(path: String, fs: FileSystem) async -> Result[Config, Error]
```

That's suffix — `async` comes after the return type, modifying the whole function form. The MoonBit prior art strongly favors prefix, and the broader language ecosystem (Rust, Python, JS, Swift, C#) universally uses prefix. Suffix `async` is unusual and creates a scanning problem: you read the function name, the params, the return type, and only then learn it's async. Prefix puts the most relevant constraint first.

**Recommendation** *(superseded — see decision 2026-06-25)*: This research recommended the `async fn` prefix. The settled design instead places `async` **after the parameter list** (Swift-style: `fn parse_config(path: Str, fs: FileSystem) async -> Result[Config, Error]`), treating async as a property of the call type rather than a prefix. Explicit `await` is retained. The late-disambiguation concern is accepted in exchange for scaling with future markers and matching the function-type spelling.

**On removing `await`**: MoonBit's IDE-only tracking is a notable ergonomic bet that works if your IDE is always present. For a systems language where code is read in PRs, diffs, and editors without rich LSP, removing `await` syntax makes async boundaries invisible in plain text. Kero should keep explicit `await` or `await`-equivalent syntax. The IDE can _additionally_ provide italic rendering as a bonus, but not as the only indicator.

### 4.2 Error Handling: `Result[T,E]` vs. `raise`

**Kero's current model**: `Result[T, E]` with `?` propagation. Clean, compositional, no hidden control flow.

**What MoonBit does**: A hybrid. Functions declare `raise ErrorType` in their signature. At call sites, the compiler tracks which functions may raise. `try?` converts a raising expression to `Result`. The call-site `!` marker was tried then abandoned in favor of IDE visual cues.

**MoonBit's error type evolution** (worth noting for Kero's syntax stability):

- 2024-06: `-> Int!String` syntax introduced
- 2024-07: `f?(x)` replaces `f(x)!!` for Result conversion
- 2025-06: Call-site `!` removed entirely; IDE underlining replaces it
- 2026-02: `suberror` syntax fully deprecated; enum-style error types only

This is 4 breaking changes to error handling in roughly 2 years. MoonBit paid a significant stability tax for evolving the error model.

**Analysis for Kero:**

Kero's `Result[T,E]` + `?` is stable and well-understood (Rust, Swift, Kotlin all validate it). The `raise` model MoonBit uses is effectively checked exceptions — there's a reason Java's checked exceptions are widely considered a mistake, though the ML-style tracked errors are cleaner.

Key risk: MoonBit's `raise` requires tracking error types through the call stack. When a function calls multiple functions with different error types, the caller must either handle each type or declare a union. This creates the "what error type am I?" inference problem at every call site. Kero's `Result[T, E]` makes the error type explicit in the signature and lets `?` propagate it. This is cleaner for systems code where error types encode domain semantics.

**One thing to steal**: MoonBit's `try? expr` block for wrapping multi-call expressions is elegant:

```moonbit
let result = try? {
  let a = may_fail_a()?
  let b = may_fail_b(a)?
  b
}
```

Kero already has this with `?` operator composition. No change needed.

**What to avoid**: Removing call-site markers for error propagation. Kero's `?` is a visible, explicit signal in plain text that "this call can fail and I'm propagating the error." It has zero IDE dependency. Keep it.

### 4.3 Snapshot Testing Design

**MoonBit's approach**: `inspect(value, ~content="expected_string")` stored inline in source. `moon test -u` rewrites the `~content` argument in-place.

**Alternative (file-based)**: Rust's `insta`, Jest's snapshot system — expected values in separate `.snap` files.

**MoonBit's tradeoffs:**

| Aspect             | Inline (MoonBit)                          | File-based (insta)           |
| ------------------ | ----------------------------------------- | ---------------------------- |
| Discoverability    | Read source, see expected value           | Need to open .snap file      |
| Diff readability   | Test file diffs show intent + expectation | Separate file diffs          |
| Large outputs      | Pollutes source file                      | Contained in .snap file      |
| Refactoring        | Update sources directly                   | snap files can drift         |
| Tooling complexity | `-u` rewrites source                      | Separate snapshot management |

**Analysis for Kero (superseded 2026-07-29)**: Inline snapshots remain useful
prior art, but snapshot rewriting is not a core-language or core-tooling
requirement. Kero should keep deterministic conformance fixtures and ordinary
assertions first, then add snapshots only if repeated real tests demonstrate
that they reduce maintenance cost.

```kero
test "parse expression":
    let ast = parse("1 + 2")
    inspect(ast, content: "Add(Int(1), Int(2))")
```

The example above is illustrative research, not a committed Kero command or
test-runner feature.

### 4.4 Unified Check Command and Diagnostic Architecture

**MoonBit's design**: `moon check` performs type checking and linting in a single pass. No separate `lint` binary. `--deny-warn` escalates all warnings to errors for CI.

**Kero's current plan (updated 2026-07-29)**: `kero check` is the sole v0
semantic-checking command.

**Case for unification**: Type checking and linting share the same semantic representation (the typed AST). Running them separately means building the type-checked AST twice or requiring a shared daemon. For incremental compilation, a unified checker with pluggable rules is more efficient.

**Case for separation**: `lint` can be run without a full build (e.g., on save in a large codebase). Some lint rules don't need type information. Rust separates `rustc` (errors) from `clippy` (lints) precisely because clippy is unstable/opinionated.

**Recommendation for Kero (updated 2026-07-29)**: Keep one `kero check`
surface. It runs correctness checks and a small conservative set of semantic
rules through the compiler's typed representation. Stable, namespaced
diagnostics allow CI to escalate relevant categories without a second command:

```
kero check --deny=alloc --deny=unsafe
```

This would make the linter valuable for allocation-aware systems code, which is Kero's target domain.

### 4.5 Type Inference Boundaries

**Kero's open question**: Where must type annotations be explicit? Where can inference operate?

**MoonBit's settled policy** (post-0.8.0):

- Top-level `fn` definitions: always require explicit type signatures
- Local `let` bindings: inferred
- Local function expressions (closures): inferred if context provides types
- Effect annotations (`raise`, `async`) on local functions: explicit (inference was deprecated in 0.8.0)
- `impl Trait for Type`: compiler infers parameter/return types from trait definition

**Rationale (MoonBit's explicit reasoning)**:

1. Top-level signatures are documentation — they must be explicit for both humans and LLMs
2. Local inference reduces noise without reducing clarity — the context always appears in the same function body
3. Cross-function inference (where you rely on the caller to determine the callee's type) creates error messages that are hard to localize

**Analysis for Kero**: This is the right policy. Kero should adopt the same boundary:

- `fn` at module level: explicit parameter and return types required
- `let`/`var` in function body: infer from RHS
- Closure arguments: infer from context (e.g., `numbers.map(fn(x) => x * 2)` — `x`'s type comes from `numbers`)
- Effect markers (`async`, `unsafe`): explicit on every `fn` that has them; no inference

The one Kero-specific wrinkle: `borrow` and `mut` annotations. Should these be inferred for function parameters? Kero currently seems to require explicit `borrow` and `mut` annotations (e.g., `fn dot(a: borrow Vec[F32], ...)`). This is correct — borrow/mut is part of the function's contract and should appear at the definition site. MoonBit has no equivalent because it has no ownership model.

---

## 5. Ideas Kero Should Steal

### High-priority

**1. Async marker position** *(superseded — see decision 2026-06-25)*
This analysis recommended the `async fn` prefix for familiarity. The settled design places `async` **after the parameter list** (`fn name(...) async -> T`, Swift-style) to treat async as a property of the call type. Explicit `await` retained.

**2. No `await` as an _option_, not the default**
Kero should keep explicit async call markers (whether that's `await expr` or something else) for plain-text readability. But the IDE _should_ also render async calls distinctly (italics or color). Make syntax the source of truth; IDE rendering is additive.

**3. Inline snapshot testing (deferred)**
MoonBit's inline model is useful prior art, but Kero should not add source
rewriting or snapshot management until ordinary tests and conformance fixtures
are insufficient for real compiler/library workloads.

**4. `moon doc TypeName` terminal query**
`kero doc StringView` — print all methods and type signatures for a type without opening docs in a browser. Trivially implementable, massively useful for iterative development. MoonBit ships this today.

**5. Bit patterns in match**
`u1`, `u4`, `u13`, `u64le` bit-width extractors in pattern match arms. Essential for network protocols, binary formats, and systems code. MoonBit's implementation is a concrete reference point.

**6. `derive` for standard protocols**
`derive(Eq, Hash, Debug, Clone)` on struct/enum. Every language needs this; MoonBit's implementation confirms it works well with conditional conformance (`derive` only succeeds if member types also implement the protocol).

**7. Mandatory top-level type signatures as explicit policy**
Make "all top-level `fn` definitions require explicit type annotations" a language rule, not just a convention. Document the rationale (errors localize, docs are clear, no surprise inference through boundaries).

**8. Unified `check` with per-category `--deny` flags**
Rather than separate `check` and `lint` commands, unify into a single semantic engine. Expose diagnostic categories with stable codes that can be denied individually in CI.

**9. Effect annotation deprecation path (MoonBit lesson)**
MoonBit's evolution of effect markers was expensive in stability terms. Kero should freeze the effect model (`async`, `unsafe`) before shipping v0 and avoid adding more effect markers later. The capability-passing model for `io`/`alloc` is the right call — it sidesteps the combinatorial effect-annotation problem MoonBit was trying to solve with `!`.

### Medium-priority

**10. `#valtype` / value type annotation**
Kero has regions for bulk allocation. But for small, hot, value-like structs (complex numbers, vectors, SIMD types) that are passed by value and never individually heap-allocated, a per-type opt-in annotation is valuable. Regions handle bulk lifetime; value types handle hot-path inlining. These are orthogonal.

**11. `declare` keyword for stub-first development**
Functions declared with `declare` emit a warning (not an error) if unimplemented. Useful not just for AI workflows but for any incremental development: sketch the interface, get type-checked callers, fill in implementations. Well-suited to Kero's design-phase workflow.

**12. `nobreak` instead of `else` on loops**
MoonBit 0.8.0 renamed `for ... else` to `for ... nobreak` because it reads more clearly: "the body after `nobreak` runs only if the loop completed without breaking." This is a concrete syntax improvement over Python's `for/else` (which confuses everyone).

---

## 6. Ideas to Avoid

### 6.1 GC-Primary Memory Model

MoonBit uses tracing GC (or RC via Perceus for Wasm 1.0) as the primary memory model. Reference cycles cause leaks on wasm/native backends (active open issue). This is the core tradeoff MoonBit accepts: simpler ownership model at the cost of deterministic destruction and GC overhead.

**Kero's position**: Correct to reject this. Kero's ownership + regions model gives deterministic destruction, predictable allocation, and GC-free operation — these are hard requirements for the HPC, systems, and research domains Kero targets.

### 6.2 Single-Threaded Async Runtime

MoonBit's async model runs on a single OS thread with an event loop (Node.js model). The rationale is "async programs are I/O-bound." This is fine for web servers but disqualifies MoonBit for any compute-parallel workload.

**Kero's position**: Correct to reject this. Kero targets ML/scientific computing where you want structured concurrency _and_ multi-core compute. The task group model should support multi-threaded execution with data race prevention via regions.

### 6.3 Removing Call-Site Effect Markers

MoonBit removed the `!` call-site marker for raising functions, replacing it with IDE-only visual indicators (underlines, italics). This trades static visible semantics for a tooling dependency.

**Kero's position**: Kero's `?` operator is the right call-site marker — it is explicit in plain text, meaningful in diffs, and carries semantic weight (error propagation, not just tagging). Never remove it. The lesson from MoonBit is that going IDE-only for effect tracking creates code that is opaque without a rich LSP.

### 6.4 WASM-First Architecture

MoonBit's output size optimization and whole-program DCE are tuned for WASM deployment. The native backend is secondary. This informs many of MoonBit's toolchain decisions (build system targets, binary size benchmarks, wasm-gc GC integration).

**Kero's position**: Kero targets Mojo/MLIR/native as the primary path. WASM is irrelevant for v0. Do not let WASM-oriented design thinking (e.g., minimizing binary size, avoiding threading) influence Kero's core decisions.

### 6.5 Structural (Implicit) Trait Satisfaction

MoonBit's structural trait system means a type automatically satisfies a trait if it provides the required methods — no declaration needed. This reduces boilerplate but creates a problem: it's not always clear which traits a type satisfies (intent is implicit), and accidental structural compatibility can mask API evolution bugs.

**Kero's position**: Kero's `extend Type: Protocol` model requires explicit declaration. This is the right choice for a systems language where API stability matters. The explicit declaration creates a documented, searchable conformance record, and the compiler can warn when an `extend` is removed without downstream cleanup.

### 6.6 Removing Explicit `async` Inference at Local Scope

MoonBit in 0.8.0 deprecated effect inference for local functions — `async` and `raise` must now be explicit even on local closures. This was correct but added a rough upgrade path.

**Kero's position**: Never start with inference for effect markers, even locally. Explicit markers everywhere from day one avoids the migration pain MoonBit experienced.

### 6.7 `~` for Labeled Arguments

MoonBit uses `~label : Type` in definitions and `label=value` at call sites. The `~` sigil is a non-obvious choice — it's not a common syntax in any major language and requires explanation. OCaml uses `~` for the same purpose (MoonBit likely inherits this).

**Kero's position**: If Kero adds labeled arguments (not currently specced for v0), prefer a keyword-based syntax that doesn't require a special sigil. Options: `label:` at definition and `label:` at call site (like Swift/Kotlin), or just positional with default values initially.

---

## 7. Missed Opportunities (Things MoonBit Does That Kero Hasn't Addressed)

These are features MoonBit ships that Kero's current design docs don't mention:

**A. Diagnostic codes with per-category CI control**
Kero's `docs/ecosystem/tooling.md` describes linter categories but doesn't specify a diagnostic code system. MoonBit's `--deny-warn` (all-or-nothing) is too coarse but at least exists. Kero needs a stable diagnostic code scheme before 1.0.

**B. Doc tests embedded in source comments**
Kero has `test "name": ...` blocks but no specification for doc tests in doc comments (e.g., ` ```kero test ` in doc comments that are run by `kero test`). MoonBit ships this. It's essential for stdlib documentation quality.

**C. Allocation-aware lint rules**
Kero's linter plan lists "allocation" as a category. MoonBit doesn't have this (no ownership model). This is a Kero-specific opportunity to ship something no other language offers: IDE warnings when a function unexpectedly allocates in a performance-critical region.

**D. Backtrace mapping from day one**
MoonBit now provides backtrace support with source mapping on wasm-gc, native, and LLVM backends. Kero's design should specify that stack traces always map back to `.kero` source lines (not Mojo IR lines). This needs to be designed into the Mojo backend from the start.

**E. Compiler-tracked stub/`declare` mechanism**
Kero has no equivalent to MoonBit's `declare` keyword. For the design-phase workflow (write protocol, declare functions, fill in later), a `todo` or `declare` mechanism with compiler warnings would improve the iterative development experience.

**F. Range expression syntax decision**
MoonBit explicitly uses `x..<y` (exclusive) and `x..<=y` (inclusive) for ranges, and `x>..y` / `x>=..y` for reversed ranges. Kero's `0..<a.len` is already visible in `docs/02-surface-syntax.md` but inclusive ranges and reversed ranges aren't specified.

---

## 8. Summary Table: MoonBit → Kero Action Items

| Action                                      | Priority | Resolves                        |
| ------------------------------------------- | -------- | ------------------------------- |
| ~~Fix async marker to `async fn` prefix~~   | ~~High~~   | Resolved 2026-06-25: `fn ... async -> T` (Swift-style)          |
| Design per-category diagnostic codes        | High     | Open question: diagnostics MVP  |
| Specify doc-test format in comments         | High     | Tooling completeness            |
| Adopt inline snapshot testing pattern       | High     | Tooling completeness            |
| Add `kero doc TypeName` terminal query      | Medium   | Tooling ergonomics              |
| Specify bit patterns in match               | Medium   | Systems/binary use cases        |
| Specify `derive` on struct/enum             | Medium   | Protocol boilerplate            |
| Add `declare` / stub mechanism              | Medium   | Design-phase ergonomics         |
| Design backtrace mapping through Mojo       | Medium   | Open question: backend coupling |
| Specify range syntax (inclusive + reversed) | Low      | Syntax stability                |
| Consider per-type value annotation          | Low      | Allocation visibility           |
| Specify labeled arg syntax (or defer to v1) | Low      | Syntax stability                |

---

## Sources

- [MoonBit first announcement (2023)](https://www.moonbitlang.com/blog/first-announce)
- [MoonBit AI-Native Toolchain design post (2024)](https://www.moonbitlang.com/blog/moonbit-ai)
- [Introducing Async Programming in MoonBit (2025)](https://www.moonbitlang.com/blog/moonbit-async)
- [Value Types and Bits Pattern in MoonBit (2025)](https://www.moonbitlang.com/blog/moonbit-value-type)
- [MoonBit Beta Preview (2025)](https://www.moonbitlang.com/blog/beta-preview)
- [MoonBit 0.8.0 Release (2026)](https://www.moonbitlang.com/blog/moonbit-0-8-0-release)
- [MoonBit 1.0 Roadmap Preview (2025)](https://www.moonbitlang.com/blog/roadmap)
- [MoonBit Error Handling Tour](https://tour.moonbitlang.com/basics/exception/index.html)
- [MoonBit Traits Textbook Chapter](https://moonbitlang.github.io/moonbit-textbook/traits/)
- [MoonBit 2025-06-03 Update: Removal of ! for effectful calls](https://www.moonbitlang.com/updates/2025/06/03/index)
- [MoonBit Expect Testing blog post](https://www.moonbitlang.com/blog/expect-testing)
- [MoonBit moon CLI useful features (Zenn)](https://zenn.dev/mizchi/articles/moonbit-useful-tips?locale=en)
- [MoonBit: A Modern Language for WebAssembly/JS/Native (DEV.to)](https://dev.to/mizchi/moonbit-a-modern-language-for-webassemblyjsnative-4p71)
- [MoonBit HN discussion (2023)](https://news.ycombinator.com/item?id=37174619)
- [MoonBit 0.8.0 Release Notes: error handling evolution](https://www.moonbitlang.com/updates/2024/06/17/weekly-06-17)
- [MoonBit reference cycle memory leak issue #879](https://github.com/moonbitlang/moonbit-docs/issues/879)
- [MoonBit Function Tour](https://tour.moonbitlang.com/basics/function/index.html)
