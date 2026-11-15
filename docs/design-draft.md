# Working design: values, resources, and explicit access

**Status: working proposal, not an adopted language contract.** This document
captures the from-scratch direction for further refinement. Its syntax and examples
are illustrative: they have not been parsed, checked, executed, or benchmarked.

[Core design](core-design.md) remains the accepted semantic owner;
[language reference](language.md) describes current compiler support. This draft
proposes changes to both, but is not another implementation target. Adopted changes
must be reconciled in Core and the affected existing specimens and witnesses.
[Roadmap open evaluations](roadmap.md#open-design-evaluations) connect this review
to other unresolved choices.

## Purpose and organizing principle

Vero should be a value-oriented native language with first-class resource
ownership:

> Ordinary data should compose easily. Resources should remain controlled.
> Borrowing should be visible without dominating the program.

The goal is readable application and data code that retains dependable control
when the program becomes resource-sensitive. Native speed alone does not compensate
for cumbersome development. The complexity budget should go toward useful safe
composition, not preserving every default-argument trick or minimizing feature
count for its own sake.

The accepted design is a candidate, not a constraint to defend. This proposal
reconsiders acquisition, reference ergonomics, closure captures, failure control,
and callable/default contracts together. It does not assume that the current
compiler or its implementation investment determines the best source language.

Choose syntax and semantics by their effect on complete programs: what readers can
predict, what authors must write, how refactors behave, which guarantees survive,
and what execution and checking cost. Familiarity can reduce initial learning, but
similarity to an established language is not evidence that a choice is clearer or
better. Neither preserving an earlier decision nor adopting a newer one is a reason
by itself. State the benefit, cost, and discriminating program for pivotal choices;
keep working choices revisable.

## Ordinary source

```vero
@derive(Dup, Eq)
struct Row {
    name: Text,
    score: int,
}

fn names_above(ref rows: Seq[Row], minimum: int) -> Seq[Text] {
    rows.iter()
        .filter(fn(row) { row.score >= minimum })
        .map(fn(row) { row.name })
        .collect()
}
```

In this proposal:

- Text and Seq are reusable values.
- ref rows: Seq[Row] borrows the input and names the sequence's target place.
- The closures capture minimum by value.
- Iterator adapters are lazy library objects, not intermediate collections.
- Acquiring a selected name may retain its backing.
- The returned sequence owns its names; it does not borrow rows.

Ordinary users need no lifetime annotations, closure environment declarations, or
result-family queries here. Advanced machinery must serve that experience.

## 1. One ownership rule

An ordinary value position owns its value:

| Operation | Meaning |
|---|---|
| Acquire a Dup value | Duplicate its value representation |
| Acquire another value | Transfer ownership |
| move value | Force transfer, invalidating the source |
| ref place | Borrow shared access |
| mut place | Borrow exclusive access |

The rule applies to bindings, arguments, fields, returns, and captures.

```vero
let first = text
let second = first       // duplicates a Text handle
let last = move first    // first is now unavailable

let file = try File.open(path)
let output = file        // transfers the affine file
```

Unconstrained generic T admits resources. A generic function needs T:Dup only
when it forks ownership. Generic bodies are checked under their declared evidence;
substitution does not silently change their transfer plans into duplication.

### Duplication is a positive promise

Dup permits compiler-defined structural duplication:

- Copy scalar bits.
- Duplicate shared reference descriptors without erasing their loans.
- Retain managed backing.
- Compose those operations through fields.

It does not invoke arbitrary user-defined copy constructors or recursively clone
pointed-to objects. Duplication can still copy a large inline representation; it
is not a universal cheapness guarantee.

User records opt in through a checked derive. A custom Drop implementation excludes
structural Dup. An explicit shared wrapper can deliberately share one resource and
release it when the last owning handle ends.

Keep duplicability, shared identity, thread safety, and representation distinct.
Do not require an everyday Data/Dup/Copy hierarchy. A public conditional Dup promise
is checked against the representation, not assumed because duplication would be
convenient at a call site.

## 2. Convenient data and controlled storage

Provide two complementary library layers:

| Convenient values | Controlled owners |
|---|---|
| Text | Byte/text builders |
| Persistent Seq and maps | Affine buffers and tables |
| Shared[T] | Box[T] |
| Owning text ranges | Borrowed slices |

Reusable collections can require duplicable elements. General owning containers,
inline options/results, and fixed-size aggregates must still accept arbitrary
resource types; managed-data convenience must not constrain all generic storage.

- Records remain inline unless their fields select indirection.
- Recursive datatypes do not become silently boxed.
- A builder's capacity guarantee cannot be invalidated by implicit sharing.
- Recovering unique backing is explicit.
- Retaining a small range may retain a large allocation.

For example, sharing can be selected at the branching boundary:

```vero
@derive(Dup)
enum Expr {
    Name(Text),
    Pair(Shared[(Expr, Expr)]),
}
```

Algorithms reuse expressions through ordinary acquisition. The representation
author chooses where allocation and sharing occur; constructors can encapsulate
that choice without making every recursive helper manipulate handles.

### Allocation policy

Support two explicit library contracts:

- **Hosted conveniences:** documented fatal-on-OOM allocation, keeping ordinary
  programs straightforward.
- **Recoverable allocation APIs:** explicit allocator-aware operations with typed
  failure and specified recovery of actual owners and progress.

These policies do not change between debug and release builds. Recoverable refusal
must be representable without another successful allocation. Where an insertion
promises to return an uninserted owner, it returns the actual owner.

Sharing is not a substitute for compact storage. A cached seven-byte selection can
retain an entire 8192-byte document. Independent copies or compaction remain needed
when the application requires small retained storage or unique old-buffer recovery.

## 3. Borrowed places and reference values

Use borrowed-place binders as the working candidate for ordinary access. Keep
first-class reference values when the reference itself is being manipulated:

```vero
fn increment(mut value: int) {
    value += 1
}

var count = 0
increment(mut count)
```

| Form | Meaning |
|---|---|
| value: T | Own a T |
| ref value: T | Receive ref T and name its read-only target place |
| mut value: T | Receive mut T and name its exclusive target place |
| value: ref T | Own a shared reference descriptor |
| value: mut T | Own an exclusive reference descriptor |

A borrowed-place binder normalizes to its reference input type. It changes how the
body names its input, not the calling convention or the ownership rule. Direct,
generic, and indirect calls use that same normalized interface. Reference transport
remains expressible without binding the target:

```vero
fn relay[origin a, T](value: mut[a] T) -> mut[a] T {
    move value
}
```

let prevents replacing an owned binding; var permits it. ref T grants shared access,
mut T grants exclusive access, and deref reference names the referent when operating
on a descriptor. An immutable binding containing mut T can still modify T. Replacing
the descriptor itself requires a writable slot. Binding writability and referent
permission remain separate.

### Why this is the working candidate

Borrowed-place binders put the access requirement at the boundary and let ordinary
bodies name the data they operate on. Mutation such as value += 1 needs no repeated
dereference notation. Descriptor transport, replacement, and nested references
remain available through plain reference-typed bindings; convenient target access
does not remove those capabilities.

The cost is real: authors must distinguish mut value:T from value:mut T. This is not
proved easier merely because it uses words instead of symbols, or because Vero
previously chose it. The symbolic-reference candidate removed that distinction but
added dereference and reborrow notation. Compare them on scalar mutation, repeated
buffer calls, descriptor rebinding, closure capture, helper extraction, and lending
adapters, including generic and pointer forwarding.

Keep one eventual canonical surface rather than both competing spellings. A
transparent-reference or access-convention alternative can replace this candidate
if it improves those programs without hiding ownership changes, losing descriptor
operations, or shifting the burden into callable contracts.

### No implicit reference-to-value conversion

```vero
identity(ref number)        // transports a reference
identity[int](ref number)   // type error
identity(deref pointer)     // explicitly acquires the referent
```

Expected types must not silently change reference transport into a snapshot.
Keeping the earlier notation does not restore its destination-driven reference
inspection. A borrowed-place name already denotes its target by the written binder;
that is distinct from implicitly peeling an ordinary reference-valued operand.

Method receivers may automatically borrow or reborrow under their declared
receiver contract. Ordinary argument borrowing remains explicit. A named exclusive
descriptor transfers unless explicitly reborrowed. Diagnostics should suggest the
appropriate reborrow rather than expose checker terminology.

This accepts an explicitness cost, especially for nested descriptors and lending
adapters. The ordinary API should expose meaningful operations instead of requiring
callers to traverse reference layers routinely. The precise receiver and reborrow
boundary remains a refinement question below.

Support bounded argument reservations for patterns such as items.push(items.len()),
not general deferred borrowing across arbitrary computations. No optimizer aliasing
assumption starts before the relevant access becomes active.

## 4. Value capture

A closure captures free bindings using ordinary acquisition:

```vero
let minimum = 20
let accepts = fn(ref row: Row) {
    row.score >= minimum
}
```

- Duplicable values are captured as owned snapshots.
- Affine values transfer into the closure.
- Borrowing an outer variable is explicit.
- Private mutable closure state is explicit.

```vero
var update = fn[mut count]() {
    count += 1
}
```

An explicitly captured reference remains a reference; value capture is not deep
snapshotting. A shared mutable handle likewise retains its shared identity.

Retain shared, mutable, and consuming invocation capabilities. Most users encounter
them through inferred closures and simple library bounds, not manually written
environment types. Repeated invocation and duplication of an environment remain
different capabilities.

A callback owns its captures even when never invoked. Skipping it still destroys
those captures. Escape analysis cannot choose a different source capture policy.

## 5. Typed failures without a general effect system

Choose one typed failure channel per callable:

```vero
fn parse(ref input: Text) -> Document throws ParseError
```

A failing call requires explicit admission:

```vero
let document = try parse(ref input)
```

Local recovery is visibly attached to the operation:

```vero
let document = try parse(ref input) catch error {
    return fallback(error)
}
```

There is no implicit error conversion, general resumable handler, continuation
capture, recoverably failing destructor, or automatic rollback. Errors may own
resources and contain valid references.

### Failure polymorphism

A higher-order function can forward the callback's ordinary error type:

```vero
F: FnMut(Item) -> Output throws E
```

When E is uninhabited, the callback is infallible. One implementation can accept
infallible and fallible callbacks without a general row calculus. An infallible
function is not necessarily pure, allocation-free, or free of observable cleanup.

Use an ordinary domain enum when several independent failures need a stable public
interface. Explicit wrapping costs some source, but keeps interfaces understandable
and evolution deliberate. Full inferred failure sets are not foundational in this
proposal.

Result[T,E] remains useful as data, with library operations to capture or re-raise
failure. It is not a second implicit propagation system. Option absence remains an
ordinary value; lazy error construction belongs in normal library operations.

### Interception precedes cleanup of the enclosing scope

```vero
struct FoldError[I, S, E] {
    remaining: I,
    state: S,
    error: E,
}

fn fold[I: Iterator, S, E, F](
    var items: I,
    var state: S,
    var step: F,
) -> S throws FoldError[I, S, E]
where F: FnMut(mut S, I.Item) -> void throws E {
    while let .Some(item) = items.next() {
        try step(mut state, item) catch error {
            throw FoldError {
                remaining: move items,
                state: move state,
                error,
            }
        }
    }
    state
}
```

The callee's crossed cleanup has already run, but the handler intercepts failure
before items and state in its enclosing scope are destroyed. It transfers their
actual progressed state, not reconstructed substitutes. The failure payload is
protected while crossed scopes are cleaned.

## 6. Deterministic cleanup and explicit completion

Normal exits destroy initialized owners exactly once after protecting outgoing
values. Cleanup order is specified. Destruction is a possible use, including through
unknown generic types and captured guards.

Destruction does not certify flushing, commitment, durability, or device quiescence.
Those are explicit operations with state-bearing outcomes:

```vero
struct Pending[U, W: Writer] {
    value: U,
    failure: FinishError[W],
}

fn complete[U, W: Writer](
    value: U,
    output: Buffered[W],
) -> Completed[U, W] throws Pending[U, W] {
    let sink = try output.finish() catch failure {
        throw Pending { value, failure }
    }
    Completed { value, sink }
}
```

Completion failure preserves the body result and actual remaining output state.
Retrying completion does not rerun the body or replay an accepted output prefix.

A destructor may transfer a borrowed value back into a surviving pool. The loan
follows the value; destroying its previous carrier does not erase it. Cleanup must
remain compatible with outgoing values, retained children, and continuing storage.

Traps, including fatal allocation failure, have a separate no-unwind contract.
Affinity and must-use diagnostics do not prove that external completion occurred.

## 7. Powerful, regular abstraction

Retain:

- Traits with associated types and bounded type/origin families.
- Owned and lending iteration, with ordinary for-loops and adapters hiding the
  machinery when possible.
- Opaque returns with precise dependency contracts.
- Naming an applied callable's public result.
- Conditional public properties.
- Explicit dynamic dispatch.

A predicate can publish duplicability without exposing its environment:

```vero
fn at_least(minimum: int)
    -> opaque Fn(ref Row) -> bool + Dup {
    fn(ref row: Row) { row.score >= minimum }
}
```

Generic factories can publish conditional guarantees when those matter. Public
result relationships name existing types; they do not evaluate a function or inspect
specialized bodies. A result independent of a factory receiver's borrow can outlive
that receiver when the actual retained dependencies permit it.

Remove:

- Omission-dependent callable type identities.
- Default-slot type reflection.
- Callable intersections representing many omission shapes.
- Specialization that rechecks generic source.
- Type-directed overload searches that change acquisition.

Defaults remain conventional declaration conveniences. When supplying another
policy changes the generic type relationship, use named operations such as
select_with or install_with. A stored default callback can come from an ordinary
producer with a nameable public result family.

This deliberately loses the ability to recover an arbitrary inline default's type
from a void installer without restructuring that API. It does not discard useful
result naming or conditional properties with the omission machinery.

### Private state and narrow access

Initially expose named borrowed capabilities through ordinary records and
associated types rather than introducing a separate public view-type calculus.
Some APIs must split their capabilities before retaining a loan; this is a real
limitation, not a safety theorem or proof that views have no value.

Managed owning data reduces many such cases, but not all. Public projection
contracts remain a possible targeted extension. They must not grant permission
from a private body, expose private layout, or assume disjointness from names.

## 8. Syntax and inference

Keep:

- Braces and expression results.
- fn, let, var, struct, enum, and exhaustive match.
- Square-bracket generic arguments.
- Explicit public return types.
- Inferred local types and closure signatures.
- Left-to-right evaluation and short-circuiting boolean operators.
- One explicit argument slot per pipe stage.

Infer ordinary origins from public signatures. Ambiguous relationships need names:

```vero
fn lookup[origin a](
    ref[a] document: Document,
    ref key: Text,
) -> Option[ref[a] Text]
```

Inference may determine types and validity relationships. It cannot invent deep
copying, boxing, lifetime extension, or a different capture policy. Contextual enum
cases require an independently determined enum identity.

Do not initially include implicit-instance search, unrestricted macros, general
type-level execution, or flat callback syntax that captures the remainder of a
block. Ordinary functions and explicit callbacks must be sufficient first. Derives
are checked compiler facilities, not an implicit commitment to a macro system.

The exact pipe grammar and reservation interaction need refinement; a pipe is not
a license to change callee evaluation or cleanup order during refactoring.

## 9. Enforcement and native performance

| Concern | Proposed commitment |
|---|---|
| Memory safety | Check initialization, ownership, loans, and cleanup before emission; conflicting access rejects |
| Numeric correctness | Define overflow, conversions, shifts, and bounds behavior independently of optimization mode; wrapping and relaxed arithmetic are explicit |
| Text correctness | Separate validated text from bytes; a byte offset is not a character index |
| Native performance | Inline values, contiguous affine storage, static dispatch by default, specialization of checked IR |
| Managed costs | Declare sharing representations; no arbitrary implicit copy hooks |
| Optimization | Elide retains, use borrowed ABIs, and reuse storage only when observable semantics remain unchanged |
| Compiler responsiveness | Bound solving, use modular interfaces, and avoid specialized source rechecking or combinatorial callable-default contracts |
| FFI and concurrency | Keep explicit trust boundaries; duplicability does not imply safe thread transfer or sharing |

Later-argument mutations, callbacks, uniqueness observations, allocator effects,
and destruction can constrain retain elimination or storage reuse. Private
implementation knowledge may optimize execution, not alter caller acceptance.

Keep one checked program, the Rust frontend, and MLIR/LLVM native lowering.
Backend replacement is not necessary for this source model. Runtime representation
changes require their own contracts and measurements; this proposal is not evidence
for changing the current opaque boundary by assumption.

Cancellation does not prove that a foreign thread or device stopped using memory.
Future compute support should preserve ordinary functions and structured data where
possible, without pretending arbitrary sequential code is parallel or every managed
representation is available on a device.

Syntax cannot guarantee performance. Qualify representative pipelines, allocation
and retention behavior, code size, and edit/check latency. A coherent ownership
model still needs semantic models, adversarial tests, diagnostics, and native
verification; neither this document nor a finite test suite proves soundness.

## 10. Refinement against existing programs

Use the existing complete programs rather than creating a competing example set.
Their current spelling and expected traces are not immutable, but changes need an
explicit replacement guarantee and rationale.

| Program | Question this proposal must answer |
|---|---|
| [Text reload/cache](specimens/text-records/main.vro) | Can owning selections simplify retention while compact copies still permit independent storage and unique old-buffer recovery? Preserve actual rejected input on failure |
| [Owning fold](specimens/numeric-report/fold/lib.vro) | Does local interception return the actual advanced iterator, state, and owned error before cleanup? |
| [Stored factory results](specimens/numeric-report/application/results.vro) and [cache](specimens/numeric-report/application/cache.vro) | Can fixed-shape APIs retain exact stored equality, receiver-independent families, and conditional Dup without omission reflection? State any changed unused-argument cleanup |
| [Owned/lending algorithms](specimens/stdlib/iter/lib.vro) | Can a selected item outlive temporary predicate configuration while continuing to block conflicting source mutation? Preserve the actual item on predicate failure |
| [Pool and lease](specimens/streaming-pipeline/pool/lib.vro) | Does destructor publication preserve loans after the lease ends, without granting conflicting access? |
| [Retained completion](specimens/streaming-pipeline/retained/lib.vro) | Does retry preserve the body result and actual output state, without replaying the body or accepted bytes? |
| [Scoped closures](specimens/closures/scoped/lib.vro) | Are capture acquisition, skipped-callback destruction, repeated invocation, and body-versus-completion refusal understandable under the new surface? |

### Remaining decisions

The direction above is a working choice. Refine these boundaries before treating it
as a complete replacement contract:

- **Borrow ergonomics:** compare the borrowed-place candidate with explicit
  descriptor access and transparent-reference/access-convention alternatives on
  the same complete programs. Settle receiver adjustment, ordinary reborrow, nested
  descriptors, field projection, and reservations across direct, generic,
  method-item, and pointer calls. Neither familiarity nor continuity settles the
  choice; preserve predictable value/reference meaning.
- **Storage:** specify each managed type's duplication, allocation, reclamation,
  cycle, and thread-sharing contracts. Specify builder conversions and unique versus
  copying recovery; do not assume sharing or COW preserves reservation guarantees.
- **Failure surface and ABI:** settle try/catch regions, Result capture/re-raise,
  owned error transport, infallible adaptation, and foreign boundaries. Keep one
  default propagation model and no-unwind traps.
- **Abstraction:** give fixed-shape result projections, conditional guarantees,
  opaque dependency lists, and defaults one precise syntax and domain. Check the
  complete cache replacement rather than assuming named APIs lose no power.
- **Access and iteration:** test capability splitting against real helper extraction;
  specify returned lending-item validity and failure carriers through cleanup. Add
  public projections only for a demonstrated improvement over ordinary capabilities.
- **Source details:** settle public type/origin notation, closed derives, pipes,
  patterns, and callback syntax through connected refactors, not a spelling poll.

Compare ordinary readability and editing against Go, Gleam, Python, and TypeScript;
resource and native control against Rust, Swift, C++, Zig, and Odin; and compute
workflows against Mojo and array-oriented models. [Comparative evidence](../comparisons/contracts.md)
owns the underlying reference findings and their qualification limits. No language's
adoption, paper result, or isolated benchmark establishes that this combination wins.

This draft records the candidate to refine. It does not adopt its syntax, announce
compiler support, advance conformance checkpoints, or authorize treating unresolved
interactions as implemented behavior.
