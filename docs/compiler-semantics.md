# Compiler semantic boundary

The revised language needs one checked semantic program as the authority for
execution. This document separates that requirement from the current prototype.
Its old KIR wire format and preview analyzers are not a stable language contract.

## Current prototype routes

| Entry | Implementation | Limitation |
|---|---|---|
| `check` | `seed.compile_seed` → `semantic.check_complete_sources` | Reports source-analysis facts; not full executable checking |
| Default `run` | Seed checking → `runtime.execute_runtime` | Interpreter constructs its own source-level execution state |
| `run --backend=kir` | `kir_artifact` → `kir_general` → `kir.execute_kir` | Independent parsing/building; does not consume the seed's checked result |
| `test` | Seed checking → `test_runner.execute_test_sources` | Discovers and rewrites test source for the interpreter |
| Default `build` | Seed report plus optional KIR envelope | Source facts can succeed when executable KIR is unavailable |
| `build --backend=mlir` | Seed checking → reparse → `mlir.lower_scalar_module` | Several source-shaped lowering paths; bounded native subset |

The seed orchestrates resolution, flow/types, protocols, contracts, ownership,
borrows, effects, closures, and cleanup. These analyzers often derive facts
independently from tokens. They are prototype evidence, not a complete combined
proof. Parser acceptance is not backend support.

The parser rejects deferred keyword/catalog syntax such as async headers,
capability/region clauses, and foreign declarations. This is not a complete
supported-subset boundary: ordinary API-shaped expressions naming unknown
services or types can still pass source checking. The removed concurrency/FFI
scanners supplied some heuristic diagnostics for those expressions; those
checks are deliberately withdrawn along with the unsupported platform APIs.
A `status=valid` source report does not establish that an API exists or is safe.
The replacement must resolve supported operations and reject unknown ones,
not accumulate reserved-name blacklists or restore independent scanners.

## Required replacement boundary

For a supported executable program:

1. Ingest source with byte spans.
2. Parse and resolve declarations/calls.
3. Check types, initialization, access/ownership, borrowed relationships, and
   required effects under the same function/control-flow model.
4. Elaborate one checked semantic program with explicit moves, borrows,
   allocations, cleanup, typed-error branches, and numerical behavior.
5. Execute or lower that program; never recover language meaning by reparsing
   or recognizing source shapes.

A test body is an ordinary checked callable. Test discovery and reporting are
metadata, not permission to rewrite checked source into a different function.
`check`, execution, and native output must agree about the supported subset;
failed checking must not produce an executable artifact.

Names, types, source origins, and control-flow relationships need coherent
ownership. A backend must reject semantics it cannot preserve. It cannot invent
a clone, silently weaken a bound, or assume an unknown foreign operation is
safe. Error propagation and cleanup are ordinary explicit control flow, not
backend exceptions.

## Representation and targets

Retain source locations and semantic facts until their last consumer. Use the
representations required by actual checking and lowering rather than freezing
a large custom-IR tower. CPU lowering must not erase facts needed to validate
a later hardware boundary.

Target layout and ABI choices are separate from source meaning. Compiler host
objects and interpreter tags must not become portable representations by
accident. A declared target is a compilation input, not a claim that every
machine listed in the environment is qualified.

## Prototype artifacts

`kero.seed.v0` describes source-analysis reports.
`kero.kir.v0` is an experimental KIR/envelope format with source and artifact
digests. Its producer, verifier, and interpreter are in `kir_artifact.mojo`
and `kir.mojo`; artifact tests exercise determinism, tampering, and validation.

An envelope digest proves byte identity, not that the frontend is complete or
that the artifact is safe. The prototype's scalar conventions and serialization
are replaceable. Do not add public schema compatibility, package caching,
semantic services, or self-hosted byte-equivalence work before the executable
boundary works.

See [verification](conformance.md) for the evidence available today and the
[roadmap](roadmap.md) for the qualification workload.
