# Implementation plan

The language contract is authoritative; prototype behavior does not decide the
language. General-program v0 is one portable, single-threaded CPU profile. Each
implementation slice must end in an executable migration or workload and must
preserve one canonical frontend-to-KIR semantic path.

| Stage | Outcome | Status |
|---|---|---|
| 0. Language alignment | Constitution, grammar, normative specs, roadmap, conformance, release docs, and AI context state one v0 contract | complete in `kero-7xqm` at `6418f57` |
| 1. Profile migration | Parser/checker and manifest distinguish `general-v0` from prototype-superset syntax; removed forms receive stable diagnostics | `kero-h6r0` — **Enforce the general-v0 source profile** |
| 2. Source migration | Arrays/lists, stored fields, dependencies/allocation, tests, examples, fixtures, and compiler-authored Kero source use the v0 surface | `kero-sh7j` — **Migrate arrays lists and stored-field ownership**; `kero-cer2` — **Migrate v0 dependencies and allocation syntax** |
| 3. Canonical execution | Frontend emits KIR once; run, test bodies, interpreter, and native adapter consume the same validated digest | `kero-l2qm` — **Make run consume frontend-produced canonical KIR**; `kero-m6h8` — **Lower test declarations to ordinary KIR functions**; `kero-6rl3`; `kero-wax3` |
| 4. General semantic core | Modules, ADTs/match, generics/static protocols, ownership, views, `Result`/`Optional`, cleanup, and collections work through KIR | planned under `kero-33h7` |
| 5. Provider-backed product | Synchronous filesystem/path/process/console APIs, locked multi-file projects, tests, formatting, and diagnostics work without user Mojo | planned under `kero-uo98` |
| 6. Stable CPU core | Compatibility, reproducibility, target/provider, workload, and release gates freeze the declared profile | planned |
| 7. Later domains | Allocation regions, async/networking, shared ownership, dynamic dispatch, public FFI, hardware, broader targets, and implementation independence | deferred and workload-gated |

## Compiler integration audit — `kero-7plt`

The Mojo compiler (KGEN) was open-sourced in `modular/modular` on 2026-08-18
(Apache 2.0 with LLVM exceptions), with a walkthrough documenting the MLIR
pipeline. The condition that deferred `kero-7plt` is met. Run a bounded audit
before stage 3 native-lowering work:

1. Verify the documented build (`./bazelw run --config=build-mojo KGEN:mojo`);
   record toolchain, cost, and whether a versioned 1.0.0 tree is distinct from
   `main`.
2. Map the integration surface: library entry points for running pass
   pipelines on IR, custom pass/dialect registration, and the versioning or
   compatibility policy.
3. Compare generated-Mojo source against direct KGEN dialect emission for one
   source-mapped Kero semantic operation.

The audit selects the stage 3 native strategy; it does not change the KIR
contract:

- **Versioned embedding available:** native lowering targets KGEN dialect ops
  and the real pass pipeline; the existing direct-MLIR path becomes a parity
  oracle; generated Mojo remains the fallback provider.
- **No usable contract:** the current direct-MLIR path stays primary; KGEN
  source serves mapping, parity debugging, and design reference only.

The canonical artifact remains Kero-owned `kero.kir.v0`; KGEN dialects are a
lowering detail, never KIR. Consuming `main`-line KGEN internals before this
audit is forbidden.

## Stage 0 — language alignment

User-visible result: a reader can determine exactly which forms are portable
v0, what each form means, what is deferred, and which current preview behaviors
must migrate. Completion requires:

- one fixed-array literal rule and explicit growable-list construction;
- one cleanup schedule (`Drop` plus unconditional `defer`);
- ordinary typed dependency parameters instead of source capability lookup;
- no portable exceptions, backend hints, source regions, allocator providers,
  UFCS, `nobreak`, `nosuspend`, `blocking`, or source `comptime` suites;
- stored fields owning by default with all ownership qualifiers rejected;
- tests defined as discovery metadata plus ordinary callable KIR bodies; and
- one frontend-produced KIR authority for every execution path.

Verification: contradiction searches, links, `git diff --check`, `tk check`, and
the full developer-preview release gate with any intentional current/target gap
reported explicitly. This gate completed in `kero-7xqm` and commit `6418f57`; the
preview counts remain historical evidence rather than general-v0 conformance.

## Stage 1 — profile migration

User-visible result: `kero check` accepts only general-program-v0 source by
default and diagnoses prototype-superset forms before semantic analysis.

Required atomic changes:

1. Add `[package].profile = "general-v0"` to `kero.toml`, plus a profile field
   to the conformance manifest, and validate reachable-rule coverage separately
   for `general-v0` and `prototype-superset`.
2. Split portable keywords from deferred prototype recognition; add stable
   feature-unavailable diagnostics.
3. Remove portable `try`/`catch`, `@inline`, foreign declarations, and deferred
   source forms from default acceptance.
4. Rename the legacy `list_expression` grammar/AST concept to array expression
   after fixture IDs and diagnostics migrate.

## Stage 2 — source migration

User-visible result: every checked-in general-v0 example and compiler-authored
Kero module uses the intended language.

Required atomic changes:

1. Type every array literal as `[T; N]`; lower `List.from(array)` and
   `List[T].new()` as explicit allocation boundaries.
2. Migrate owned-list examples, release workloads, fixtures, and typed
   `List[T] = []` initializers.
3. Reject redundant `owned`, plus `borrow` and `mut`, on struct and enum stored
   fields; add positive and negative conformance cases.
4. Remove or replace `errdefer`, capability, region, deferred header, and
   provider syntax in general-v0 sources.
5. Lower each test body as an ordinary zero-argument function and retain only
   test name/origin as runner metadata.

## Stage 3 — canonical execution

User-visible result: `check`, `run`, `test`, and native build agree because they
consume one validated program representation, not because parallel source
interpreters happen to return the same scalar.

Required atomic changes:

1. Move source-to-KIR construction out of `src/kero/mlir.mojo` and remove
   source-shape dispatch from the backend boundary.
2. Route `kero run` through the KIR interpreter.
3. Route test bodies through that interpreter without textual source rewriting.
4. Make native lowering accept validated `KModule` input only.
5. Retire `compiler/scalar.kero` as an independent source-to-MLIR authority.
6. Serialize `kero.kir.v0` using the specified envelope and compute SHA-256
   over `kero.kir.v0`, NUL, and canonical artifact bytes; require that same
   digest in run/test/native conformance cases.

The native lowering strategy (direct MLIR versus the KGEN pipeline) is
selected by the compiler integration audit (`kero-7plt`); the input contract
above is unchanged.

The current scalar, control-flow, owned-list, `Result`, and cleanup workloads are
useful migration fixtures. Their old syntax and parallel execution paths are not
compatibility requirements.

## Product sequence

```text
cohesive language contract
  -> enforced source profile
  -> migrated source corpus
  -> one canonical KIR execution path
  -> general-program semantic core
  -> provider-backed beta
  -> stable CPU core
  -> later domains and optional implementation independence
```

Do not widen async, FFI, GPU, cross-target, package publication, or self-hosting
work while an earlier authority or source-profile gate remains open.
