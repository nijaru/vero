# Roadmap

Development is CPU-first. The [core design](core-design.md) defines accepted
contracts; the [language reference](language.md) describes current behavior.
Later workloads identify constraints to test, not promised features or dates.

Vero should eventually serve ordinary tools, resource-conscious services,
compute runtimes, and low-level systems code. Those workloads should expose
architectural mistakes, not combine into an enormous first release.

## First qualification workload: a file parser/indexer

The current baseline is the synchronous [record parser](../examples/README.md).
It reads a bounded file, retains owned input plus record offsets, and lends
checked views for reporting. Native integration checks include malformed and
truncated input as well as success cases.

The workload should exercise:

- functions and a real cross-module call;
- records, a payload variant, exhaustive branching, and typed failure;
- owned bytes, bounded slices, and a growable collection; validated text has
  a distinct designed contract, not an implicit interpretation of bytes;
- immutable reads, local mutation, ownership transfer, and views anchored to
  the retained input;
- cleanup on success and early error return;
- useful source-located errors for an invalid borrow, invalid mutation, or
  unsupported operation.

Keep the input format small and qualification focused on this synchronous
parser/indexer and the relationships above.

## 1. Establish the executable foundation

The Rust frontend parses, resolves, type/access-checks, and elaborates the
implemented [subset](language.md) into one checked semantic program. Native
execution lowers it through MLIR/LLVM and an explicit runtime boundary for
values, access modes, cleanup, traps, and errors. There is no execution fallback.

Ownership, errors, cleanup, and numeric rules develop together; unsupported
forms are rejected explicitly. The compiler host, backend, and internal runtime
are implementation choices, not interoperability promises.

[Verification](conformance.md#platform-evidence) owns native route checkpoints
and gaps. A passed earlier subset does not qualify later work or resolve the
translated x86-64 runner failure.

**Exit evidence:** the real CLI succeeds and reports malformed input correctly;
important illegal programs are rejected; normal/error cleanup is exercised;
native behavior agrees with an independently specified expected result.

## 2. Implement the accepted core

The [core design](core-design.md) defines ownership, parameter access, borrowed
types and storage, matching, generics, methods, captures, cleanup, numerics, and
byte/text boundaries together. Implement these relationships as one model; the
qualification workload tests that model rather than defining its limits.

Implementation follows semantic dependency:

1. Separate logical parameter interfaces, checked caller preparation, and body
   permissions in one checked model. Migrate the declaration-selected Copy/shared
   split to the [unified read contract](core-design.md#read-preparation), preserving
   caller snapshot timing, symbolic lending plans, embedded dependencies, and
   non-owning bodies. Implement the [prepared-input callable boundary](core-design.md#prepared-input-boundary-and-native-representation)
   with actual incoming exercise/storage entitlements and supported outgoing minima;
   opaque transport is not permission to invoke an arbitrary callback. Compatible
   targets need one checked machine-entry ABI; measure alternatives without
   reclassifying source access or introducing guessed adapters.
   Preserve generic/origin facts and separate taking ownership from binding
   writability. Derive origin-only variance from stored representation and
   invocation requirements, not from isolated layout or method-name heuristics.
   Prove destination invocation domains imply source requirements under fresh
   binders; do not accept a variance conversion merely because each endpoint
   independently type-checks. Review changes at the
   [combined contract owner](core-design.md#combined-design-reviews-before-dependent-implementation)
   before dependent implementation; unrelated investigations do not block settled work.
2. Implement phased implicit exclusive call access for functions, methods,
   replacement, and reborrowing under [the call contract](core-design.md#call-preparation-and-exclusive-activation).
   Cover short-lived reads, retained conflicts, receiver identity, aborted
   preparation, and cleanup effects; migrate the current staging-friction cases
   to positive cases without weakening genuine ownership/lifetime negatives.
   Parse compact nested shared references by type/prefix context without changing
   binary logical-and or temporary-descriptor lifetime rules.
   Preserve reference-operand shared matching before automatic dereference, while
   nominal value inspection still snapshots proved-Copy leaves. Qualify scalar
   lending, nested descriptor origins, readonly clamps, and temporary-owner expiry.
   Add nominal `#[no_copy]` independently of Drop/layout and keep moved availability,
   Copy bounds, MustUse, and complete destructuring distinct. Diagnose unsupported
   bracket-attribute forms rather than silently treating safety markers as comments.
   Implement [bounded owned-record field transfers](core-design.md#owned-record-field-transfers)
   with retained structural ownership, exact-hole repair, and path-qualified
   initialization/cleanup. Preserve declared field order, actual capability graphs,
   and result-versus-remaining-cleanup checks; do not project through missing
   ancestors or leave borrowed-storage holes. Continue references, shared/exclusive
   views, stored borrowing, matching, destructuring, and cleanup under that model.
3. Complete user type abstraction across executable bodies, parameterized
   implementations, recursive parameterized data, finite type-changing recursive
   specialization, and trait composition with qualified members. Carry actual
   families through branch-qualified variant/element routes and ordered destruction
   effects: generic rejected-item recovery must not require Copy or fabricate DATA.
   Preserve declaration-scoped applications and minimum interface guarantees at
   abstract checking boundaries; replace the cycle-identity limitation with proved finite
   instance closure, not a recursion-depth heuristic.
4. Implement contextual closures, frozen read-capture construction, and ordinary
   reference-receiver lending for named records and anonymous environments. Borrow
   actual environment storage, not Copy snapshots; retain returned receiver loans
   through use and cleanup without enlarging capture permissions. Separate external
   capture origins from fresh invocation binders and reject consuming self-lending.
   Implement concrete opaque callable leaves within return constructors using
   explicit origin/type-family dependency lists. Preserve one hidden identity per
   position, actual capture multiplicity/authority, cleanup slot effects, and
   published variance. Do not narrow generic captures to Copy or borrow-free types.
   Keep constructor callable values within the same prepared-input model; no
   lifetime erasure, hidden allocation, or specialized source rechecking.
5. Complete runtime allocation and synchronous resource contracts, including
   atomic payload/metadata publication, nonallocating failure packaging, and
   uninserted-owner recovery. Preserve each writer layer's acceptance accounting,
   retained suffix, explicit completion, and callback-result cleanup. Consumption
   does not prove native release or retryability. Migrate core
   numeric, collection, text, and error declarations to their designed contracts.
   Remove the top-level static-descriptor entry-error exclusion while preserving
   actual static-borrow validation and nonallocating reporting.

Use the [language reference](language.md#accepted-core-work-not-yet-implemented)
to identify unfinished parts of these dependency steps; do not redo delivered
slices or treat draft helpers as completion. Allocation-preserving origin-reset
APIs remain an investigation, not a promised `clear()` behavior change.

Each slice includes source checking, diagnostics, checked facts, complete
native lowering, caller migration, and conformance evidence. Implementation
probes test the accepted contract; changing it requires explicit review in
`core-design.md`. No version or stability milestone is implied.

Compiler/runtime foundations precede broad standard-library expansion. Small
library declarations needed to validate ordinary generics, ownership, or resource
contracts belong in core work; they must not become builtin-only exceptions.

**Exit evidence:**

- The combined relationships in [core design §12](core-design.md#12-checked-representation-and-validation)
  work through real entry points, not only isolated helpers. Implementation
  restrictions on accepted core relationships remain unfinished work.
- Collection summaries distinguish alternatives from coexisting elements.
  Proven emptiness supplies no descriptor; repeated-role validity, exclusive
  entitlement, alias effects, and ordered cleanup are checked together.
- Symbolic generic bodies and callable environments preserve declaration-checked
  permissions, checked caller preparations, embedded borrowing, and cleanup through
  specialization and invocation. Concrete/generic read interfaces compose without
  assuming snapshots or erasing abstract invocation entitlements.
- Empty collection construction does not allocate. Recoverable growth covers
  owner metadata as well as payloads, preserves contents on failure, and returns
  an uninserted owner. Resource errors retain causes and accepted-byte progress;
  drop does not stand in for successful completion.
- Valid native cases have independently specified outcomes; invalid counterparts
  are rejected without executing them. Debug/release gates and the parser CLI
  qualify combined behavior. Broaden platform evidence before portability claims.

Assess checker scaling and native costs while implementing these contracts.
Measure increasing program/data sizes, allocation counts, and representative
optimized operations before performance claims or complexity added for speed.
LLVM optimization does not establish frontend scalability or zero-cost runtime
representations. Improve diagnostics alongside semantic work: primary and
secondary causal locations, competing inferred types, resolved passing modes,
and the loan/authority relationship that prevented an operation. Use the same
checked facts rather than heuristics that suggest ownership or lifetime repairs.
These are qualification goals, not arbitrary coverage or performance thresholds.

## 3. Build a practical library and interoperability boundary

After core foundations are qualified, build out ordinary Vero collections,
byte/text processing, structured errors, files, writers, and explicit resource
completion. Move public API policy out of compiler-reserved operations; retain
only necessary checked primitives and trusted runtime boundaries. Qualify useful
CPU applications before widening into networking or asynchronous libraries.

Practical use also needs predictable installation/build behavior, documentation,
debugging, and diagnostics from the ordinary parsed/checked authority. Persistent
caches and broader tooling should follow measured needs, not become prerequisites
for core correctness. Package infrastructure and self-hosting remain deferred.

### Lower-priority editor tooling

After core syntax settles enough to maintain a shared fixture corpus, consider a
Tree-sitter grammar and Zed language extension for highlighting, indentation,
bracket handling, and syntax navigation. Reuse compiler parser/formatter fixtures
to check agreement on comments, statement boundaries, patterns, modes, and
origin applications. Other editor integrations can share the grammar/configuration
where practical. This is tooling work, not a second semantic checker or a syntax
stability/version promise.

Compiler-backed symbols, navigation, and structured diagnostics can later support
an LSP. Keep type, loan, and ownership diagnostics in the ordinary compiler;
editor parsing must not become an alternate executable authority. None of this
blocks core qualification or expands the CPU milestone.

A narrow C import/export workload should precede stabilizing interoperability.
Specify supported layouts, borrowed buffer access, opaque ownership, matching
allocation/destruction, callback retention, and failure/no-unwind behavior.
Header generation and allocator pairing are separate from scalar calling shape.
The current hosted runtime owns process signal/trap policy and borrows its entry
context; embedding must explicitly resolve those assumptions before owners or
callbacks escape. Internal `extern "C"` calls are not a public C or stable Vero ABI.
Source FFI syntax and a general ABI are not specified by this roadmap. Foreign
execution also needs a reviewed floating-point environment policy: rounding and
denormal state must not silently violate strict Vero numeric contracts.

Decide observable ownership/access, allocation-failure ownership, initialization,
cleanup, typed errors, and successful completion before implementing each runtime
slice. Keep internal calling shapes explicit and Rust objects opaque. Rust as the
runtime implementation, handle/layout choices, optimization strategy, and the
hosted allocator do not constitute a stable language or foreign ABI. Public C
layouts, escaping callbacks, runtime removal, and foreign trap/signal/FP policy
wait for their bounded workloads, but must be reviewed before those interfaces
are stabilized—not guessed during lowering.

## 4. Probe later constraints before stabilizing affected contracts

CPU-first does not mean freezing CPU-only assumptions. Revisit these checkpoints
before the indicated interfaces become difficult to change:

| Later workload | Qualification before stabilization | Not required now |
|---|---|---|
| Compute runtime | One real kernel/host boundary; representation and buffer access held through actual completion | Tensor framework, all vendors, distributed training |
| Freestanding/OS code | One payload with explicit entry/linking, runtime dependencies, layout, and volatile/raw access | OS stdlib, driver framework, complete privileged API |
| Concurrent services/tools | One bounded queue/resource handoff with cancellation and fallible shutdown | Universal scheduler, async syntax, actors |
| Foreign embedding | One import and export with ownership and allocator pairing | Native package imports, stable Vero ABI |
| Agent-assisted development | Structured diagnostics and symbols from the ordinary compiler | Persistent semantic service, plugin ABI, semantic-diff platform |

A bounded accelerator probe should precede freezing layout, device eligibility,
or external-completion contracts—not every CPU feature. Likewise, a
freestanding probe precedes claiming the runtime can be omitted. Failed probes
may require local redesign; ignoring these questions until public stabilization
would be more expensive.

## Deferred directions, not active specifications

Async/concurrency, atomics, networking, FFI, SIMD/GPU kernels, freestanding
profiles, WebAssembly, broader targets, verification tools, package
infrastructure, and self-hosting remain possible. No settled syntax, runtime,
release gate, or delivery date is implied.

Keep future roadmap items at the level of workloads and unresolved boundaries.
Write a detailed contract only when it constrains work we can implement and
test.
