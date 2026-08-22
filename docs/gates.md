# Product gate matrix

Kero advances through four named product gates. Each gate is an acceptance
contract over the frozen workload corpus (`tests/conformance/workloads/`,
`examples/scalar_*.kero`) and the verification commands in this repository.
A workload that does not declare `profile` and `gate` cannot count toward any
gate above hosted preview.

The conformance manifest validator enforces these fields mechanically:
every workload case must name its `gate` from the set below, and every case
must declare `profile` explicitly.

## Gates

### Gate 0 — hosted preview (active)

The unstable developer preview. Prototype superset surface; seed runtime for
programs outside the lowered families; direct MLIR for the supported subset;
canonical KIR envelopes verified for every family the general lowering covers.

Acceptance:

- `pixi run check` and `pixi run release-check` pass.
- Conformance manifest validates with explicit profiles on all cases.
- Every executable scalar/collection/result/cleanup workload runs through
  `kero run --backend=kir` (digest reported, envelope verified).
- Release notes state the exact unsupported surface.

### Gate 1 — general-program v0

The language ships as specified: general-v0 profile only, single canonical
KIR execution contract, no source-reparse execution anywhere.

Acceptance:

- All `gate = "general-v0"` workloads parse, check, lower, and execute
  through the artifact path with deterministic results.
- No `prototype-superset` case is required to build or run a v0 binary.
- Grammar coverage: 100% of reachable general-v0 productions covered by
  general-v0 conformance cases (validator-enforced).
- JSON parser workload confirms error composition under the normative
  single-`E` + `From[T]` rule (`confirms` field on the case).
- Diagnostics: every workload names its expected diagnostic codes; the
  checker emits exactly those codes on the seeded failure inputs.

### Gate 2 — provider-backed beta

General-program v0 plus platform providers (HTTP, filesystem, clock) behind
the provider-adapter model: effects stay explicit, providers are injected,
the core stays testable without I/O.

Acceptance:

- All Gate 1 acceptance criteria hold.
- Provider adapter contracts are specified and versioned; workloads with
  `provider != "none"` run against a fake provider deterministically.
- Cancellation and cleanup ordering verified for service-family workloads.

### Gate 3 — stable CPU core

Native execution parity and artifact stability on declared CPU targets.

Acceptance:

- Interpreter/native result parity for all Gate 1 workloads on every
  declared target (`[build].target` in `kero.toml`).
- Canonical KIR digests reproducible byte-for-byte across machines for the
  same source and compiler version; digests recorded in release notes as
  release evidence (never pinned in-tree; they change with codegen).
- Direct MLIR suite green on all declared targets.

## Workload corpus contract

Each workload row carries:

| Field        | Meaning                                                        |
| :----------- | :------------------------------------------------------------- |
| `profile`    | `general-v0` or `prototype-superset` (required, enforced)      |
| `gate`       | highest gate this workload must pass (required for workloads)  |
| `family`     | `cli`, `compiler`, `parser`, `data`, `service`, `numeric`, `ffi`, `generated` |
| `ownership`  | ownership/lifetime pressures the workload exercises            |
| `provider`   | platform capability the workload requires (`none` for pure)    |
| `diagnostic` | expected diagnostic codes on seeded failure inputs             |
| `confirms`   | named semantic confirmations the workload pins                 |
| `evidence`   | release evidence kinds: `parse`, `check`, `kir-digest`, `run`, `native-parity` |

Current confirmations:

- `error-composition-single-e-from` — all `?` sites in the workload compose
  into one declared error type, directly or through `From[T]`.

## Str/String naming probe (R4)

The design pass deferred the `Str`/`String` rename and pre-committed to a
trigger instead: if either the human review lane or the agent lane records
more than one confusion event (mislabeling view-vs-owned text types in
review), the names are renamed in one sweep. `tools/str_string_probe.sh`
reports mechanical mixed-usage counts per lane; it informs the trigger
review and does not itself fail the gate.
