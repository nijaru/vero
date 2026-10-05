# Verification

Checks are evidence about a named implementation contract, not language
completeness. The revised design is in [constitution.md](constitution.md);
old preview fixtures do not define its requirements.

## Current checks

Run `pixi run check` for the retained CPU prototype gates:

- `test`: source model, parser/formatter, resolution, type/flow, protocols,
  contracts, ownership/borrows, effects, closures, cleanup, CLI, artifact, and
  native-lowering tests;
- `runtime-test` and `test-runner-test`: source-interpreter behavior;
- `direct-mlir-suite`: bounded source-shaped CPU native workloads;
- `preview-suite`: source-interpreter/native comparison for that subset;
- `conformance`: manifest/fixture consistency, not compiler execution;
- `cli-smoke`: actual CLI artifact emission, KIR execution, formatting output,
  and test dispatch/backend rejection, isolated from release qualification.

The source model's UTF-8 and byte-span boundaries, ownership/borrow failures,
cleanup paths, KIR structural validation, and tampering checks remain useful
regression protection. Removed tests belonged to removed self-hosting,
semantic-service, migration/compatibility, concurrency, and FFI experiments.
They do not protect a supported platform feature in this prototype. Removing
platform scanners also withdraws their heuristic rejection of some API-shaped
expressions; keyword rejection alone is not a complete supported-subset check.

The manifest retains `general-v0` and `prototype-superset` as historical
parser-dialect labels. Product-gate metadata is historical, not release
qualification. The grammar documents are corpus references for these labels,
not the redesigned language specification. Expected diagnostic messages and
numbers are unstable preview contracts.

No self-hosting, release, broad portability, or hardware gate is active.

## Limits of parity

The preview runner derives native expectations from the source interpreter.
This catches disagreement but can preserve a shared mistake. An independent
expected value or semantic reference is required for claims about correctness.

A valid KIR digest establishes identity of serialized input, not full type,
ownership, or effect soundness. Current source execution and native compilation
do not consume the same checked program. A passing prototype suite therefore
does not establish memory/type safety of the revised language.

## Tests for the foundation

Test the real parser/indexer CLI and the checked program it consumes. Retain
focused protection for:

- valid input, malformed/truncated input, bounded slicing, and typed errors;
- owned input and views, exclusive mutation, transfer, and invalid escaping
  borrows;
- cleanup across branches, success, and early error return;
- declared numeric boundaries and native behavior;
- source-located rejection of unsupported operations.

Use the cheapest layer that exposes each failure, then exercise the actual
entry point where helpers miss the risk. Keep diagnostics byte-based and
source-located. Permanent tests need a meaningful contract and an independent
expected outcome; fixture-count targets, private call sequences, and giant
snapshots are not acceptance criteria.

Fuzzing, sanitizer-backed boundary tests, a second CPU target, and hardware
probes follow the corresponding implementation risks. Optional static proof
tools stay outside ordinary validity and the initial checking loop.
