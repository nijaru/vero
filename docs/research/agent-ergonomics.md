# Agent ergonomics

Status: research and tooling direction. This document does not introduce agent-only Kero syntax.

## Decision

Humans and coding agents should use the same Kero language.

Kero should become easier for agents primarily through compiler/tooling contracts:

- canonical syntax and formatting;
- deterministic parse/type/ownership behavior;
- stable machine-readable diagnostics;
- structured semantic queries;
- explicit ownership/allocation/failure costs;
- a canonical KIR boundary;
- a large public corpus of correct programs, compiler errors, and repairs.

Do not create a second agent dialect, hidden shorthand, or syntax whose only justification is current model behavior.

The guiding principle is:

> Optimize the feedback loop and semantic observability, not the language for token imitation.

## Why tooling matters more than special syntax

Current code-generation systems are much better at repairing code when given precise compiler, static-analysis, and test feedback than when asked to inspect their own output without external evidence.

A new language also begins with little or no pretraining corpus. Kero cannot assume that models will infer undocumented conventions reliably.

The highest-leverage response is therefore to make the language/compiler a strong interactive oracle:

1. source is canonical and low-ambiguity;
2. every invalid program receives a stable local reason;
3. ownership/effect facts are queryable rather than guessed;
4. repairs can be applied mechanically when the compiler knows a unique fix;
5. tests/KIR/backend output provide objective iteration signals.

## Same source contract

The language constitution should continue to apply one source contract to:

- human-authored code;
- human + agent collaboration;
- agent-led implementation.

Agent support may expose additional machine-readable compiler output, but it must not change source meaning or accept source that human tooling would reject.

A human should be able to review generated Kero in an ordinary terminal diff without decoding an agent-specific representation.

## Canonical source

Agent-generated edits benefit directly from Kero's existing canonicality decisions:

- one block style;
- no semicolons;
- one statement per line;
- deterministic imports;
- no wildcard imports;
- one formatter;
- explicit owning moves through `consume` for named affine places;
- explicit allocation constructors;
- no user-defined operators;
- deterministic named-argument order;
- limited implicit conversions.

Do not add syntax aliases unless they materially improve ordinary readability and have one canonical formatter output.

A parser may accept migration forms temporarily, but `fmt` and diagnostics should converge them immediately to one source spelling.

## Machine-readable diagnostics

Every diagnostic should have a stable structured representation in addition to human text.

Minimum fields:

```text
code
severity
message
primary_span
related_spans[]
notes[]
obligation_category
symbol/type ids where stable
fixes[]
```

A fix should contain:

```text
applicability: machine | maybe | manual
edits[]
explanation
```

`machine` means the compiler guarantees that applying the edit is syntactically valid and preserves the intended local semantic repair class. It does not mean the resulting whole program must pass unrelated checks.

Stable diagnostic codes matter more than stable prose. Human wording may improve without breaking agent integrations.

## Ownership diagnostics

Ownership and dependency errors should expose structured facts rather than only prose.

For a borrow/move/dependency error, tooling should be able to retrieve:

- source owner/place;
- projection/view origin;
- shared versus exclusive access;
- dependency set/path;
- move/drop/invalidation site;
- final live use on each relevant path;
- conflicting operation;
- whether copying/cloning/owning conversion is legal;
- one or more local repair classes.

Examples of repair classes:

- shorten live range;
- move operation after final borrow use;
- use `consume(place)`;
- bind an owned result;
- clone explicitly;
- split a mutable span;
- return an owned value instead of a view;
- declare a public dependency source when the future dependent-values model requires it.

The compiler should not recommend allocation/clone as a generic escape hatch when a zero-cost ownership repair exists.

## Effect and cost summaries

The compiler already computes or plans facts such as allocation and unsafe boundaries. Tooling should expose them uniformly.

A callable semantic query should eventually return facts such as:

```text
allocates: yes | no | conditional | unknown
may_trap: ...
unsafe_ops: [...]
provider_requirements: [...]
blocking/suspend: later-profile facts
ownership_transfers: [...]
result_dependencies: [...]
```

These facts are compiler-derived, not comments inferred from function names.

Only a small subset needs source attributes such as `@no_alloc`. Most should remain inferred and queryable.

## Semantic query API

`kero` tooling should support stable queries useful to editors and agents without requiring source scraping.

Useful operations include:

- parse syntax tree for a file/range;
- symbol at position;
- definition/references;
- type at position;
- callable signature after generic substitution;
- method/protocol resolution;
- public API fingerprint;
- ownership mode of an expression/place;
- move/copy/drop status;
- dependency/provenance sources of a view;
- allocation/effect summary;
- available names/imports at a position;
- possible enum variants/pattern exhaustiveness;
- compiler-known safe casts/conversions;
- source-to-KIR mapping;
- KIR operation/source-origin lookup.

Prefer a versioned structured protocol shared by the CLI/LSP rather than separate editor and agent implementations of semantic logic.

## Parse and grammar surfaces

The normative grammar should remain executable and versioned.

For constrained generation and syntax-aware editing, Kero should publish machine-consumable grammar artifacts derived from the same source used by the compiler where practical.

Potential consumers:

- editor incremental parsers;
- syntax-aware diff tools;
- constrained decoders;
- structural search/replace;
- agent edit planners.

Do not maintain a second handwritten “LLM grammar” whose accepted programs differ from the compiler.

## Source edits

Tooling should prefer structural edits over unconstrained whole-file rewriting when the compiler can identify the target.

Examples:

- add/remove import;
- rename symbol;
- wrap one affine argument in `consume(...)`;
- insert explicit result handling;
- add a missing match arm;
- update a named argument;
- apply canonical formatter after edit.

The edit protocol should use source versions/digests so an agent cannot apply a stale patch silently.

## KIR as semantic evidence

KIR is useful to agents when investigating compiler/backend behavior because it exposes the canonical typed semantic boundary.

Agent tooling should be able to request bounded KIR for a source item and inspect:

- ownership operations;
- cleanup schedule;
- allocation operations;
- branch structure;
- source origins;
- dependency/noalias facts retained at the boundary;
- explicit provider/unsafe operations.

KIR is not a second authoring language. Agents should normally edit Kero source and use KIR as evidence/debugging output.

## Determinism

Agent workflows become substantially easier when identical inputs produce identical compiler artifacts.

Maintain deterministic:

- formatting;
- import resolution;
- diagnostics ordering;
- public API fingerprints;
- KIR serialization;
- source/profile digests;
- test discovery order where semantics do not require nondeterminism;
- backend artifact metadata where reproducible builds promise it.

Nondeterministic hash-map iteration must not leak into compiler outputs.

## Corpus strategy

Because Kero begins as a low-resource language, documentation alone is not enough.

Build a public, versioned corpus containing:

1. canonical small examples for every grammar/static rule;
2. positive/negative conformance cases;
3. golden diagnostics;
4. realistic modules and tools;
5. before/after migration examples;
6. ownership-error repair pairs;
7. compiler/backend bug reproductions;
8. systems and performance workloads;
9. Kero implementations of Kero tooling as dogfood grows.

Prefer many executable, canonical examples over prose variants that cannot be checked.

Normative documentation examples should eventually compile/typecheck automatically against the profile they claim to demonstrate. Deferred/prototype examples must be labeled and validated separately so stale syntax cannot train humans or agents incorrectly.

## Evaluation harness

Agent ergonomics should be measured rather than assumed.

Create a benchmark with matched tasks in Kero, Rust, Mojo, and Zig where appropriate. Include:

- greenfield implementation from a natural-language spec;
- repair of compiler errors;
- ownership/refactoring task;
- performance-sensitive task with allocation constraints;
- API migration;
- systems/FFI task;
- bug investigation using tests and compiler diagnostics.

Measure at least:

- compile-success rate;
- functional correctness;
- number of compiler/test iterations;
- unnecessary clone/allocation/unsafe operations;
- source changes required to satisfy ownership;
- final runtime/codegen quality;
- diagnostic/fix usefulness;
- human review burden.

Do not optimize Kero syntax around one model release. Re-run the harness across model generations.

## Mutation call-site experiment

One unresolved human/agent readability question is whether mutation should be marked at the call site.

Current Kero:

```text
sort(items)
```

where the selected parameter may be `mut` and the compiler proves that `items` is a mutable exclusive place.

Alternative experiment:

```text
sort(mut items)
```

Do not change the language now. Test both presentations in the agent/human harness and measure:

- accidental mutation misunderstandings;
- edit/repair errors;
- visual noise in ordinary code;
- refactoring stability;
- whether semantic tooling already removes the ambiguity.

Only add call-site syntax if evidence shows it pays for its recurring source cost.

## Anti-goals

Do not add:

- agent-only syntax;
- hidden permissive parsing for generated code;
- multiple equivalent spellings solely because a model produces them;
- implicit cloning/allocation to make generated code compile;
- automatic `unsafe` insertion;
- a second semantic analyzer for agent tooling;
- source-level proof annotations that exist only because diagnostics are weak.

The compiler should make correct Kero easier to generate and repair without weakening Kero's contract.

## Near-term implementation priorities

Before designing new agent features, ensure the existing general-v0 tooling path provides:

1. canonical `fmt`;
2. stable structured diagnostics with codes/spans;
3. deterministic `check` artifacts;
4. one canonical KIR artifact consumed by run/test/native paths;
5. source-origin mapping through KIR;
6. executable normative examples;
7. basic semantic queries through the same compiler facts used by diagnostics.

Those improvements benefit humans, editors, CI, and agents simultaneously.