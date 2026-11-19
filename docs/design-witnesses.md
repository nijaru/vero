# Design witnesses

These are behavioral obligations for the [accepted core](core-design.md), not
claims that today's compiler accepts the snippets. Standalone snippets are separate
modules. Larger API relationships below are qualification scenarios, not fabricated
executed programs. The [language reference](language.md) owns implemented support
and [conformance](conformance.md) owns actual evidence.

This catalog owns standalone accept/reject controls and cross-contract interactions.
Linked specimen guides own complete-program observations and traces; link to them
rather than copying their expected outputs. Core owns the rules those controls test.
Each witness protects a meaningful interaction. Implementations may consolidate
existing tests that cover it; this is neither a test-count target nor permission
to change expectations to whatever the compiler currently does. Proposed alternative
outcomes belong to [open contract evaluations](roadmap.md#open-design-evaluations)
until accepted at the core contract; reconcile the affected witness when adopting
that change, not merely when a reviewer prefers it.

## Integrated stress test

The [borrowed-buffer pipeline](specimens/streaming-pipeline/README.md) supplies complete
library and driver source plus composition mutations for this core. Its expected
observations are obligations, not Vero execution evidence. Do not specialize the
generic lender, assume a globally releasing Drop, or add recovery clauses to make it
pass. The source and mutations expose the costs of the chosen model as well as its
required successes.

## Cohesive surface refactors

Evaluate a surface change against the [shared invariants](core-design.md#0-semantic-invariants-and-design-choices),
not just its signature length. These existing complete programs connect the layers;
reuse their outcomes rather than creating a parallel example or test quota.

| Connected contract | Program and required observation | Refactor risk |
|---|---|---|
| Value versus place binding and call adaptation | [Closure program](specimens/closures/main.vro): place_bindings reaches count 5 and calls 2, borrowed Some payload 4, and returns affine Limits(7) while installing Limits(9). stateful_callbacks also invokes a place-bound literal by its published slot label | Direct, pointer and generic calls must keep the same reference input; a body alias cannot change its public input's adjustment or select specialization-dependent binding |
| Capture construction and invocation | The same program's computed alias counter reaches 2; mixed capture initializers select second.end=7 before inference, later pointer rebinding changes only first.end to 1, and an unused captured guard drops once | Explicit construction precedes inferred value acquisition; body names must not be captured twice, upgrade remainder permissions, or prune unused owners |
| Generic fallback and actual owner recovery | [Error composition](specimens/error-composition/main.vro) forwards unknown affine T through a convenience default, recovers its actual ticket, then disposes it once; contextual cases separate a scalar snapshot from a retained reference | Defaults cannot override determined arguments, merge partial type shapes or change selection with traversal order; generic bodies remain symbolic |
| Generic algorithms and ownership | [Shared search and mutable sort](specimens/stdlib/README.md#complete-callers-and-expected-outcomes) retain duplicate-first lookup, stable serials, actual comparison error/permutation and exactly-once record cleanup | Place-bound slice access must admit unsized referents, preserve comparator ownership/domain and leave explicit descriptor forwarding available |
| Reference inspection and scalar access | [Iterator caller](specimens/stdlib/iteration/lib.vro) reads nested references through direct, pointer, generic and pipe inputs; keeps a snapshot at 4 while the target reaches 6; selects and writes original 7 as 70 | Projection must preserve reference transport, shared clamps, real slot leases, evaluation order and the selected generic interface |
| Stored descriptors and independent items | [Row-store cursor](specimens/row-store/README.md) retains two disjoint mutable results after cursor disposal | Do not turn a stored descriptor into a borrowed-place alias, flatten its slot lease, or infer that ending metadata ends its data loans |
| Callback control and external completion | [Nested resource composition](specimens/closures/README.md#explicit-callback-boundaries) writes AB and flush once on success; refusal discards pending A; completion failure returns the actual buffer and destroys the receipt once | A callback boundary governs return/propagation, a borrowed writer capture retains actual dependencies, and less indentation cannot select a different flush/recovery policy |
| Public origins and abstraction | Closure bounded_viewer preserves the receiver relationship beyond short limits; external_view returns data beyond temporary callback metadata. [Lending selection](specimens/stdlib/README.md#iterator-adapters-and-lending-selection) retains its full fresh-family predicate domain | Local type omissions may use an independent expected contract, not private provenance, unconditional static, or family covariance |
| Evaluation, errors and numbers | [Numeric report mutations](specimens/numeric-report/mutations.md) retain written argument order, pipe preparation/cancellation, actual refused owners and declared arithmetic failures | A named slot, conversion abbreviation or error wrapper must not silently reorder effects, retype prior arithmetic or choose an error route |

These are preservation obligations when the operation and public contract are
intended to stay equivalent. A new owned parameter, capture, reference derivation,
or cleanup region can intentionally change them; record that semantic difference
instead of claiming a formatting-only refactor. Native and authoring qualification
remain distinct from reviewing the source.

### Place-binding separation controls

The [binding rule](core-design.md#place-binding-leaves) must reject a target type invented
under symbolic checking, an affine extraction through
an alias, mutation through shared protection, and a nested-origin escape:

```vero
fn unknown[T](var item: T) -> void { let mut alias: int = item } # T is not known int.
fn extract[T](mut value: T) -> T { value }        # Borrowing does not own T.
fn write_shared(ref slot: mut i64) -> void { deref slot = 7 }
fn escape[origin slot, origin data, T](mut[slot] slot: mut[data] T)
    -> mut[data] T { mut deref slot }                 # No origin slot: data promise.
```

Each is a separate negative module. A parameter `fn lend[T](mut value: T)` is
positive: its input is normalized to mut T before symbolic checking. A local
`let mut alias: T = item` also accepts for writable item:T: the explicit leaf
requests a borrow of that known T, not a guess that T is reference-shaped. The
negative above instead tries to invent T=int. Replacing escape's output by mut[slot] T
is positive; initialized exchange with an incoming mut[data] T can instead return the
actual detached mut[data] T. A var declaration covering an alias diagnoses, whereas
`let (var owned, mut alias) = pair` retains separate slot and target permissions.
Alternatives must agree on the alias's complete access/origin contract, not just a
scalar target type. Acquiring an affine reference field through an owned Drop
ancestor remains forbidden; borrowed decomposition can alias its actual descriptor
slot without extracting it.

With `var parent: mut int = mut count`, both `let mut child = parent` and
`let mut child: int = parent` lend the referent. `let mut child: mut int = parent`
rejects rather than borrowing the descriptor slot. `let mut slot: mut int = mut parent`
lends that slot and permits initialized descriptor exchange; it needs `var parent`.
Plain `let child: mut int = parent` still transfers the descriptor.

A failed guard must not fabricate a provisional-slot escape error or erase a
published target loan. This negative keeps a real payload view across another
candidate's exclusive acquisition:

```vero
fn retained_guard() -> i64 {
    var input = Some(3)
    var retained: Option[ref i64] = None
    match mut input {
        Some(mut item) if { retained = Some(ref item); false } => {},
        Some(mut item) => { item += 1 },
        Option.None => {},
    }
    match retained {
        Some(value) => { deref value },
        Option.None => { 0 },
    }
}
```

Reject because the retained view conflicts with subsequent exclusive access. Replacing
the guard's publication by a local, nonescaping inspection is positive. Apply the same
rule if guard cleanup publishes the view. Consuming an alias-capturing environment
still cannot extract an affine referent; lending through a borrowed environment must
retain its actual receiver/storage lease. Rejection for unsupported syntax does not
qualify these negative controls.

### Reference-inspection controls

The [inspection contract](core-design.md#reference-inspection) distinguishes exact
descriptor transport, target reads, bounded shared-input borrowing and explicit
exclusive children. The complete iterator program exercises each route without
requiring Copy items. reference_inputs requests an i64 target alias through its
three reference layers, then passes the original outer descriptor through direct,
pointer, generic and pipe shared inputs. Each independently requires ref i64 and
reads 4 without moving the exclusive descriptor or copying out an intermediate
reference. Both target addition orders produce 5; a target-bound u8 shift count 9
produces u64 512 without retargeting the left width. arithmetic_snapshot
copies 4 before the RHS writes 7, producing 5.

By contrast, `deref parent == { deref parent = 7; 7 }` retains shared comparison
access and rejects the overlapping RHS write. Comparison does not insert a snapshot
to rescue the program. A descriptor itself remains a descriptor operand.

Each negative function below is a separate checker-only module with its helpers,
rejecting for the stated contract, not unsupported syntax. Never native-execute
these intended-negative programs:

```vero
fn write_shared(slot: ref mut i64) { deref deref slot += 1 }

fn bump(mut value: i64) { value += 1 }
fn reuse_moved(parent: mut i64) { bump(move parent); bump(parent) }
fn wrong_layer(var parent: mut i64) { bump(mut parent) }

fn escape_slot[origin slot, origin data](value: ref[slot] mut[data] i64)
    -> ref[data] i64 { ref deref deref value }
```

write_shared rejects the shared clamp even after explicitly selecting the integer.
The explicit move in reuse_moved transfers its descriptor; the second bump reuses
a moved value. Omitting move still transfers and rejects reuse. Request mut deref
parent children for repetition. wrong_layer borrows metadata storage, not the mut
i64 bump requires.
escape_slot cannot export data beyond its real continuing descriptor-storage lease
without origin slot: data.

Positive controls:

```vero
fn bump(mut value: i64) { value += 1 }
fn inspect_owner(ref value: Bytes) { let _ = value.len() }
fn owner_borrow(bytes: Bytes) {
    inspect_owner(bytes)
    let _ = bytes.len()
}
fn reborrow_twice(parent: mut i64) {
    bump(mut deref parent)
    bump(mut deref parent)
}
fn copy_out[T: Copy](ref value: T) -> T { value }
```

A borrowed target may duplicate T under public Copy evidence, including a managed
value, not just scalar bits. Copying a stored shared descriptor preserves independent
data validity and all real inherited ancestry; it does not create a lease to the
dead parameter slot or erase other live loans and observing cleanup.

For `observe[T](a:ref T,b:ref T)`, ref int and ref ref int conflict in either argument
order when T has no independent constraint: each supplies its immediate target,
int versus ref int. Do not let the first operand choose the second's projection.
An explicit observe[int] or monomorphic ref-int pointer instead requests shared
views of int from both; observe(p,deref q) also supplies matching immediate types.
Neither route copies an int. By contrast, `add[int](p,p)` and an expected int output
do not peel p into owning int inputs; use target reads or target binders. A failed
reference Add bound cannot retry a primitive implementation.

compound_target keeps a=16 and b=9 when rebinding an independent owned descriptor
during RHS preparation. Through continuing borrowed descriptor storage, replacing
that storage while its traversed lease remains live rejects. Abandonment cancels
only the operation's reservation, not completed effects, moves or real loans.

### Sequence-input view controls

Known slice inputs share one bounded view plan through direct, pointer, generic and
piped calls. This design-only program must return true:

```vero
fn size(ref values: Slice[int]) -> int { values.len() }
fn first[origin a, T](ref[a] values: Slice[T]) -> Option[ref[a] T] { values.get(0) }
fn call_size[F](ref values: Slice[int], read: F) -> int
where F: fn(ref Slice[int]) -> int { read(values) }
fn fill(mut values: Slice[int], count: int) {
    for index in 0..count { values[index] = index }
}
fn sequence_views() -> bool {
    var values: Array[int, 3] = [7, 8, 9]
    let inspect: fnptr(ref Slice[int]) -> int = size
    let lengths = size(values) + inspect(values) + call_size(values, size)
    let piped = values |> size(_)
    fill(mut values, values.len())
    let parent = mut values
    fill(mut deref parent, 3)
    let _ = parent
    var owned = List[int].new()
    # Caller policy: terminate focused fixture setup on allocation refusal.
    owned.push(4).unwrap()
    let length = size(owned)
    lengths == 9 and piped == 3 and values[2] == 2 and length == owned.len()
}
```

No owner/element Copy bound is introduced by either view. A Slice element hole may
infer from an Array/List, but unrelated unknown value T still preserves its original
type and acquisition; explicit identity[ref Slice[int]] requests a view. Jointly
inferred shared inputs must not let argument order choose a sequence projection.
Alias and phantom validity requirements remain checked. A local explicit target
binder `let mut slice: Slice[int] = values` requests an active borrow, not a
reservation; the direct fill call above reserves before reading values.len().

Separate negative controls: passing mut parent to fill borrows a reference-storage
slot, not its array. Both fill(parent, 3) and fill(move parent, 3) consume the
exclusive Array descriptor into a slice view and reject later parent reuse.
fill(mut deref parent, 3) explicitly retains it; projection is not fresh-borrow-only.
A shared route cannot yield an exclusive slice. Returning a data-long slice through `mut[slot] mut[data] List[int]`
cannot erase slot; an explicit target borrow still retains that outer lease.
`let item = first([1, 2]).unwrap()` followed by using item rejects when first returns
a reference to its slice input: the array's initializer lifetime was not extended.
Keep ordinary explicit view methods for independent stored-descriptor use.

### Native counts and refusal boundaries

The [slice driver](specimens/stdlib/main.vro) must return None for -1, int.min and
int.max optional lookups into its two-element array, including exclusive lookups;
negative slicing returns Bounds. Empty reverse traversal starts at len-1 = -1 and
performs no indexing. Direct negative indexing and negative split positions trap.
These are signed-domain obligations, not permission to omit bounds checks.

At a valid List[void] logical length int.max, push(()) and reserve(1) must
refuse before overflowing length arithmetic. Separately, a representable positive
count whose rounded byte layout exceeds int.max must refuse while preserving the
actual uninserted affine item and all existing owners. Negative capacity requests
trap instead of becoming allocation refusal. A bounded valid runtime fixture or
arithmetic model is not execution evidence for the other route; avoid billions of
insertions merely to build a boundary fixture.

The [numeric wire caller](specimens/numeric-report/main.vro) distinguishes native32
and native64 representation limits before slice bounds. The text builder must
reject a negative duplicate start as Bounds before inspecting UTF-8 or changing
bytes. A Writer's accepted count must be in 0..submitted length on either result;
the pipeline validates that public protocol before progress arithmetic. Negative
fault-model allowances and policy capacities violate constructor preconditions.

## Value and reference acquisition

```vero
fn identity[T](value: T) -> T { value }
fn increment(value: mut i64, amount: i64) -> void {
    deref value = deref value + amount
    deref value = deref value + amount
}
fn main() -> i64 {
    var n = 1
    increment(mut n, n)
    identity(n)
}
```

Expected: return 3. The amount is copied before invocation; the direct exclusive
argument reserves then activates. Replacing amount with a retained overlapping
reference must reject, not produce alias-dependent 4. A function-value call with
the same signature has the same rule.

An ordinary `identity(parent)` where parent is an exclusive descriptor transfers
it. `identity(mut deref parent)` transfers a fresh child and preserves the parent slot.
A later parent use is allowed only after all conflicting child dependencies end.
Explicitly fixing identity[mut i64] or selecting a monomorphic mut-i64 callable
input still moves the descriptor, just like an operand-inferred unknown T.
A block result { parent } owns its value before call delivery, as do tuple/field construction and the return in identity's
body. move parent forces exact transfer without changing the selected input type. A static generic identity item chooses its instantiation per call. A void result does not imply release either: a callee
may publish its input descriptor into a continuing writable slot. Identity
does not receive private permission to accept a suspended parent that the ordinary owning
interface cannot accept. Locals, literal aggregates, captures, patterns, and
initialized exchange also reject acquiring that suspended parent. Moving a ready
descriptor preserves lineage rather than retargeting children.


### Annotation-neutral acquisition controls

Check these design-only controls separately; they are not compiler results:

```vero
fn identity[T](value: T) -> T { value }
fn concrete[origin a](value: mut[a] int) -> mut[a] int {
    let saved: mut[a] int = value
    saved
}
fn generic[T](value: T) -> T {
    let saved: T = value
    saved
}
fn once_reference[origin a](value: mut[a] int)
    -> opaque[origin a] consume fn() -> mut[a] int {
    fn[value]() -> mut[a] int { value }
}
trait Deliver { fn deliver(self: Self) }
impl[origin a] Deliver for mut[a] int {
    fn deliver(self: Self) {}
}
```

- With a ready parent:mut int, `identity(parent)`, `identity[mut int](parent)`,
  `concrete(parent)`, and `generic(parent)` all transfer. Each accepts in isolation;
  reusing that parent afterward rejects. Repeat with a fnptr(mut int)->mut int
  and a plain typed local, field, result and assignment RHS: the annotation does
  not select a child. Removing saved's redundant annotation preserves acquisition.
- The earlier generic once and once_reference both move their owned affine capture
  on plain return and consume the environment. Omitting a literal result annotation
  supplied by the same expected interface preserves that plan. In contrast,
  fn[value]() -> mut int { mut deref value } explicitly lends through an exclusive
  environment; a retained result blocks a second invocation. Plain return must not
  become this lending body merely because its result is known to be a reference.
- parent.deliver() consumes the exclusive reference under owning Self;
  Deliver.deliver(parent) has the same outcome. A second call rejects. Borrowed
  receiver methods such as an iterator's next() retain their declared adjustment;
  neither rule depends on whether reference-Self was inferred or annotated.
- Compare concrete versus generic acquisition only under equal declaration-visible
  Copy evidence. A shared-reference concrete body can copy, while rigid T without
  Copy evidence moves even when instantiated with that shared type. Adding T:Copy
  changes the evidence and may change acquisition; it is not an annotation-neutral
  control. With T:Copy, both concrete and generic shared-descriptor controls copy
  while preserving all actual loans.

### Repeated exclusive call inputs

The complete [iterator caller](specimens/stdlib/iteration/lib.vro) includes
repeated_call_inputs through direct, pointer, generic and piped calls, returned
children, and named/moved descriptor-tuple spreads. Its helper bodies remain at
that source owner rather than a second copied implementation here.

Expected: true. Parenthesized explicit borrows have the same plan. Scalar reads
finish before each reserved child activates. The generic invoke body explicitly
requests its step's child, without rechecking a concrete body. forward transfers
its owned parameter, not a loan of its dying descriptor slot. A live
returned child suspends conflicting parent use; disposal does not erase derivatives
retained elsewhere. The moved parent and moved tuple are unavailable afterward.

Separate negative controls: a retained `ref deref parent` argument at activation,
a RHS write to the reserved target, overlapping
f(mut deref parent,g(mut deref parent)) preparations,
or exclusive access through shared descriptor storage all reject. Reusing parent
after ordinary transfer rejects even if its target remains alive. Retaining a child
through borrowed descriptor storage keeps that actual outer storage lease; a direct
owned descriptor reborrow does not invent an extra metadata-slot dependency.

Value construction still completes before outer delivery: a tuple literal has its
own selected field plans and activates its eligible reservations at that boundary;
it transports completed values, not reservations. A named tuple spread moves its
affine descriptor fields; explicit child tuples retain them. A moved tuple forwards
its owned fields. A preceding call returning a reference likewise
establishes its loan before outer arguments; lowered temporary storage cannot defer
that source creation. Unknown T, unannotated let saved=parent, explicit [parent] capture
and pattern transport still acquire ordinarily, with no inference/access-error retry.

The same caller's known_input_storage must return true: explicit children in typed
locals, a reference field literal and constructor pointer, and direct/pointer Option
constructors retain their source parent, as do explicit target binders; the scalar
reaches 7. Explicitly borrowed exclusive Array-to-Slice views modify [1,2] to [3,5]
without consuming the parent. Immediate literals share the call preparation opportunity, but activate at their own boundary
before outer delivery. The [closure construction callers](specimens/closures/README.md)
own the combined literal/capture and assignment observations. A plain local view
still activates immediately; a completed RHS cannot defer activation until its
assignment destination is evaluated.

Important separate controls: let child=parent and let child:mut T=parent both move;
let mut child:T=parent explicitly requests a child. Returning an owned parameter
or arm-local descriptor transfers; explicitly borrowing its external target is also
allowed. Returning metadata/owned local backing still rejects. A child through
borrowed mut[slot]mut[data]T cannot escape for data without the required relation.
A captured descriptor's plain return consumes its owned environment in concrete and
generic code. Explicit mut deref capture instead lends through its environment and
retains the real invocation lease. An annotation cannot choose between those plans;
a lifetime failure cannot silently retry as consuming invocation. No owner cleanup
or held-result dependency is bypassed.

## Generic destruction is ordinary

```vero
struct Guard[origin a] { counter: mut[a] i64 }
impl[origin a] Drop for Guard[origin a] {
    fn drop(self: mut Guard[origin a]) -> void {
        deref self.counter = deref self.counter + 1
    }
}
fn discard[T](value: T) -> void {}
fn main() -> i64 {
    var count = 0
    discard(Guard { counter: mut count })
    count
}
```

Expected: return 1. No Copy, static, or borrow-free bound is permitted as a workaround.
Generic overwrite and an untaken branch of a generic chooser must also destroy
exactly the actual value. A chooser over two guards uses independent counters;
its returned guard remains live until its eventual destruction. A result cannot
escape if destroying the unreturned value could invalidate the result's borrowing.

## Nominal affinity and public Copy

```vero
struct Permit { id: i64 }
@derive(Copy)
struct Point { x: i64, y: i64 }
fn take(value: Permit) -> i64 { value.id }
fn main() -> i64 {
    let p = Point { x: 2, y: 3 }
    let q = p
    let permit = Permit { id: 7 }
    take(permit) + p.x + q.y
}
```

Expected: return 12. A later use of permit rejects although its representation
contains only an integer. Point copies by explicit promise. A marked generic
record containing T is Copy conditionally on its stored T; a phantom parameter
does not acquire an irrelevant Copy requirement. Adding custom Drop to a Copy
nominal declaration rejects. Unknown attributes and unknown or repeated derive
entries diagnose; the empty derive list also rejects.

### Dropping named Copy owners

This design-only control must warn at drop(alias) and return true:

```vero
fn releasing_claims() -> bool {
    # Caller policy: terminate focused fixture setup on allocation refusal.
    let root = Shared.new(7).unwrap()
    let alias = root
    drop(alias)  # Warn: a duplicate is dropped; alias remains an owner.
    let retained = match (move root).try_unwrap() {
        Ok(_) => { return false },
        Err(owner) => { move owner },
    }
    drop(move alias)
    match (move retained).try_unwrap() {
        Ok(value) => value == 7,
        Err(_) => false,
    }
}
```

The first refusal is required because the named alias still retains a claim;
ordinary drop cannot pretend to release it. Replacing `drop(alias)` with
`let _ = alias` must also warn and still refuse recovery. Replacing `drop(move alias)`
with `let _ = move alias` releases the original claim without a warning, before
unique recovery. A scalar `let _ = n` does not acquire the managed-owner warning.
Do not describe managed Copy as effect-free or as
arbitrary deep cloning. Fresh values and forced moves do not warn. A rigid unknown T
that transfers does not acquire the warning at a later Copy specialization; a
T:Copy body that actually duplicates can warn at its definition.

Cover standard-drop aliases by resolved identity, not spelling; unrelated user
functions named drop are ordinary calls. A borrowed target, custom-Drop field or
loan-obstructed owner must not receive an invalid move suggestion. The diagnostic
changes neither acquisition nor lexical owner cleanup.

## Structural equality marker

```vero
import std.ops

@derive(Equal)
struct Point { x: i64, y: i64 }

@derive(Equal)
enum Shape {
    Circle(i64),
    Named { name: i64, tag: i64 },
}

@derive(Equal)
struct Pair[T] { left: T, right: T }

@derive(Equal)
struct Node {
    value: i64,
    next: Option[Box[Node]],
}

struct Opaque { value: i64 }

fn same_pair[T: ops.Equal](a: Pair[T], b: Pair[T]) -> bool {
    a == b
}

fn main() -> i64 {
    let a = Point { x: 1, y: 2 }
    let b = Point { x: 1, y: 2 }
    let c = Point { x: 1, y: 3 }
    let equal_points = if a == b { 1 } else { 0 }
    let unequal_points = if a == c { 1 } else { 0 }
    let equal_circles = if Shape.Circle(4) == Shape.Circle(4) { 1 } else { 0 }
    let different_variants =
        if Shape.Circle(4) == (Shape.Named { name: 4, tag: 5 }) { 1 } else { 0 }
    equal_points + unequal_points + equal_circles + different_variants
}
```

Expected: return 2. `@derive(Equal)` publishes one field-wise `Equal[Self]` implementation;
`==` uses it for records and enums without a manual impl. The two points and the
two circles compare equal; the differing point and the differing variant do not.
Comparison borrows both operands, so `a`, `b`, and `c` remain usable.

`Pair[T]` publishes an implementation conditional on `T: Equal`; `same_pair` may
rely on that requirement. `Node` accepts because a recursive field uses the
implementation being generated, not an extra self-referential bound; equality
compares `value` and then recursively compares `next`. `same_pair` names the trait
through the ops import; the marker itself needs no import.
`same_pair(Pair { left: Opaque { value: 1 }, right: Opaque { value: 2 } },
Pair { left: Opaque { value: 1 }, right: Opaque { value: 2 } })` rejects because
Opaque lacks Equal, not because the arguments have the wrong outer type.
`@derive(Equal) struct Holder { inner: Opaque }` rejects at the marker for a concrete
field with no visible Equal. A manual `impl ops.Equal for Point` conflicts with
the generated implementation. `@derive(Equal)` adds no PartialOrder, formatting, hashing,
or heterogeneous Equal[Rhs] implementation.

Requirements follow actual field types rather than syntactic parameter occurrence:

```vero
trait Source { type Key: ops.Equal }

@derive(Equal)
struct Keyed[S: Source] { key: S.Key }

fn same_keyed[S: Source](left: ref Keyed[S], right: ref Keyed[S]) -> bool {
    left == right
}
```

Expected: accept without S: Equal. Source already supplies equality for S.Key;
equality of S itself would establish nothing about an unconstrained associated key.
Likewise an unconditionally comparable Wrapper[T] field must not introduce T: Equal
merely because T appears in that field's type. Pair[T], whose fields are actually T,
still requires T: Equal on its generated implementation, not on the Pair declaration.

## Shared diagnostic derivation

The [numeric diagnostic program](specimens/numeric-report/debug/lib.vro) compares the
manual and generated Envelope[T] formatters over the same affine Refused/Number,
then disposes it once. Number's manual implementation deliberately omits the private
counter; the outer generated implementation cannot inspect Number's layout or acquire
it. Both share the value under its whole readable envelope. Conditional Debug bounds
follow actual field implementations, not phantom arguments or Copy, and do not
restrict constructing a nonformattable Envelope. Known unsupported concrete fields,
overlapping manual impls, and requirements exposing private identities diagnose.

Write is an ordinary associated-error interface, not a finalization capability.
Exercise short writes/zero progress through the existing memory adapter. The initial
allowance leaves En in the manual formatter's explicit first fragment; retrying the
whole format produces EnEnvelope, not a resumable suffix. Generated literal-emission
chunk boundaries are not fixed, so their per-write counts must not be asserted as
a whole-format coordinate. An owned error returned by the one-shot sink keeps its actual Number alive
after the sink is destroyed, then drops exactly once on explicit disposal. No universal
error, implicit conversion or carrier-ending loan erasure is allowed. A failing UTF-8
write may stop inside a scalar; success presentation and error atomicity are distinct.

Aliases must agree: Bytes/List[u8] and ByteView/ref Slice[u8] print numeric elements.
The explicit fmt.bytes view adapter escapes 255 without copying or text validation,
and retains real borrowing. Reject hidden pointer display, inferred redaction, private
layout traversal, copying affine fields or narrow-body permission. The marker is not a
codec, no output/depth truncation is inserted, and bounded sinks impose their own
explicit refusal. Source remains design-only and unexecuted.

## Must-use boundary

```vero
@must_use
struct Receipt { number: i64 }

struct Envelope { receipt: Receipt }

type Alias = Receipt

fn make() -> Receipt { Receipt { number: 7 } }
fn forward() -> Receipt { make() }
fn ignore[T](value: T) -> void {
    value;
}

fn drop_wrapped() -> void {
    Some(make());
}

fn main() -> i64 {
    let _ = make()
    let wrapped = Some(make())
    let envelope = Envelope { receipt: make() }
    ignore(make())
    forward().number + wrapped.unwrap().number + envelope.receipt.number
}
```

Expected: accept and return 21, with general unused-value warnings for
`Some(make())` in `drop_wrapped` and the generic `value;` in `ignore`. A direct
unused marked expression rejects:
`fn main() -> i64 { make(); 0 }` and `let receipt: Alias = make(); receipt; 0`
are invalid because `Receipt`, including through its alias, is marked. Explicit
discard, binding, return, transfer into an aggregate field, and acquisition by a
generic parameter all acknowledge the value.

The marker does not propagate. The unused `Some(make())` in `drop_wrapped` is
accepted because `Option[Receipt]` is not itself marked; it still receives the
general unused-value warning. The generic `value;` in `ignore` is not a must-use
error even though some instantiation marks `T`, but it is an unused non-void
expression and therefore warns. `Envelope` is unmarked even though it stores
`Receipt`; the enclosing unused expression is the general warning, not must-use.
Must-use never substitutes for cleanup or completion; the receipt is still destroyed
normally.

## Unused-value diagnostics

```vero
fn compute() -> i64 { 7 }
fn fail() -> Result[i64, i64] { Err(7) }

@must_use
struct Receipt { number: i64 }

struct Envelope { receipt: Receipt }

fn make_receipt() -> Receipt { Receipt { number: 1 } }

fn main() -> i64 {
    compute();
    Some(fail());
    Envelope { receipt: make_receipt() };
    let _ = fail();
    compute()
}
```

Expected: accept with three unused-value warnings, for `compute();`,
`Some(fail());`, and the `Envelope` expression; `let _ = fail()` acknowledges its
value. `Some(fail())` is not must-use because `Option` is unmarked, but its unused
non-void value warns. `fail()` is an argument to `Some`, not an unused expression,
so it does not warn independently. `Envelope` is also unmarked; the warning is the
general unused-value rule, not must-use propagation. The receipt is still destroyed
normally.

Rejections: `fn main() -> i64 { make_receipt(); 0 }` remains an error because the
direct value is marked, and `let _ = make_receipt()` acknowledges that discard. An
unused marked value inside an aggregate does not error; the general warning may
still fire on the enclosing expression.

## Disposal and retained guards

```vero
struct Guard[origin a] { counter: mut[a] i64 }
impl[origin a] Drop for Guard[origin a] {
    fn drop(self: mut Guard[origin a]) -> void {
        deref self.counter = deref self.counter + 1
    }
}
fn main() -> i64 {
    var count = 0
    let _ = Guard { counter: mut count }
    count
}
```

Expected: return 1. `_` is deliberate disposal at the full-expression boundary,
not hidden lexical ownership. Changing it to `_guard` retains the guard and makes
the count read before scope exit conflict with its later cleanup. An empty Drop
body does not waive the declared destructor access contract. Named owners preserve
lexical cleanup; last explicit use does not run destruction early.

Consuming pattern `_`/`..` disposal runs before the arm body. Named payload bindings
remain until their lexical cleanup. This intentionally differs from the old compiler.
Preserve field-order disposal and reject an ignored guard whose cleanup conflicts
with a surviving result/field borrow; do not skip the destructor to accept the code.

## Temporary regions and control heads

```vero
struct TempGuard[origin a] { count: mut[a] i64, value: i64 }

impl[origin a] Drop for TempGuard[origin a] {
    fn drop(self: mut Self) -> void { deref self.count = deref self.count + 1 }
}

impl[origin a] TempGuard[origin a] {
    fn peek(self: ref Self, present: bool) -> Option[ref i64] {
        if present { Some(ref self.value) } else { None }
    }

    fn checked(self: ref Self) -> Result[ref i64, void] { Ok(ref self.value) }

    fn ready(self: ref Self) -> bool { self.value == 7 }
}

fn temporary(count: mut i64) -> TempGuard {
    TempGuard { count, value: 7 }
}

fn read_optional(value: Option[ref i64]) -> i64 {
    match value {
        Some(view) => { deref view },
        Option.None => { 0 }
    }
}

fn through_call() -> i64 {
    var count: i64 = 0
    let value = read_optional(temporary(mut count).peek(true))
    value + count
}

fn through_match() -> i64 {
    var count: i64 = 0
    let value = match temporary(mut count).peek(true) {
        Some(view) => deref view,
        Option.None => 0,
    }
    value + count
}
fn read_ref(ref value: i64) -> i64 { value }
fn forwarding_match() -> i64 {
    var count: i64 = 0
    let value = read_ref(match temporary(mut count).peek(true) {
        Some(view) => view,
        Option.None => { return 0 },
    })
    value + count
}
fn through_if_let(present: bool) -> i64 {
    var count: i64 = 0
    let value = if let Some(view) = temporary(mut count).peek(present) {
        deref view
    } else { 0 }
    value + count
}
fn iteration_support() -> bool {
    var count: i64 = 0
    var iteration: int = 0
    while let Some(view) = temporary(mut count).peek(iteration < 1) {
        let _ = deref view
        iteration += 1
    }
    var sum: int = 0
    for ref value in ref [1, 2] { sum += value }
    count == 2 and sum == 3
}

fn named_region() -> i64 {
    var count: i64 = 0
    let value = {
        let owner = temporary(mut count)
        match owner.peek(true) {
            Some(view) => { deref view },
            Option.None => { 0 }
        }
    }
    value + count
}

fn success_payload() -> Result[i64, void] {
    var count: i64 = 0
    let value = deref temporary(mut count).checked()?
    Ok(value + count)
}
```

Expected: through_call, through_match, forwarding_match and named_region return 8;
through_if_let(true/false) returns 8/1; iteration_support returns true;
success_payload returns Ok(8).
The separate negative module `fn head_count(present: bool) -> i64 { var count: i64 = 0;
if let Some(_) = temporary(mut count).peek(present) { count } else { count } }` rejects:
on its public successful-pattern path,
the supporting Guard stays alive in the surrounding expression and its exclusive
cleanup loan prevents reading count. Do not change that expectation to zero or infer
that a particular peek call can only fail. The failed-pattern checkpoint alone would
clean before else, where count can be observed as one.

Changing the success arm to bind Some(view) and read deref view is positive: supporting
storage survives ordinary arm inspection, matching the helper route. A borrowed
match result may also reach an immediate outer consumer within that same full
expression. An owned arm-local payload still cannot export a reference past its own
cleanup. named_region remains a deliberate explicit bound; hoisting owner beyond
that block retains its cleanup borrow across the final count read and rejects.
`read_optional({ temporary(mut count).peek(true) })` still rejects at its explicit
block-tail boundary. Parentheses alone create none.

Matching `temporary(mut count).ready()` and reading count in either arm likewise
rejects because match support remains held; a boolean if condition cleans its short
region before the body. To request early release, first bind the scalar/bool in a
completed declaration. Lazy and/or operands also finish their own auxiliaries;
`temporary(mut count).ready() and count == 1` accepts with true. A skipped operand
constructs no guard. Formatting changes none of these syntactic regions.

Add an ordinary `inspect(value: ref TempGuard) -> bool` that calls ready. In
`let ready = inspect(ref temporary(mut count))`, the non-place borrow materializes
its Guard for the complete invocation, then runs its hook before the following
statement. With count initially zero, ready is true and count is 1. In contrast,
`let view = ref temporary(mut count)` followed by view.ready() rejects: a reference
binding does not retain that temporary owner. Borrowing a numeric literal likewise
supports an immediate call, not an escaping static reference. The numeric report's
borrowed operator with `ref Number.new(...)` uses this same temporary-owner rule.

Also use a supporting guard with an exclusive Option slot whose Drop clears it.
Selecting Some(_) through its borrowed view retains that support, so directly
matching the original slot inside the body rejects the still-live exclusive cleanup
loan; it must not observe a fabricated None or reuse a stale refinement. An explicitly
completed intermediate scalar/selection declaration can instead release the guard
before later slot inspection, which must then observe None. Cleanup never retests
an already selected pattern, and a payload reference invalidated by actual cleanup
must still reject.

Selecting Some(g) from `Some(temporary(mut count))` instead transfers the actual
Guard into g. It remains owned through the body; a count read before its ordinary
cleanup rejects. Selecting Some(_) destroys that owned Guard before the body.
For a hook-free pair temporary, moving its payload through an owned field edge
leaves ignored sibling cleanup at pattern completion before the body. The payload survives only if that
cleanup is compatible; a custom-Drop ancestor still prevents such extraction.

A temporary descriptor wrapper can supply a copied reference into independently
valid external data. An explicit `fn get[origin data](window: ref Window[origin data]) -> ref[data] i64`
relationship may survive that wrapper's cleanup; a result tied to window storage does
not. Check the actual data/storage dependencies rather than forbidding every
reference obtained from a temporary expression.

On a failing `?`, protect the actual outgoing error before crossed cleanup, cancelling
only abandoned call/construction reservations first. An error borrowing head-local storage must
not escape; an actual owner moved into the error must not be destroyed twice.
Ending a head or destroying an unknown resource may publish borrowing into surviving
storage, so neither establishes automatic release of its backing loans.

## Partial ownership and repair

```vero
struct Token { value: i64 }
struct Pair { left: Token, right: Token }
fn take(value: Token) -> i64 { value.value }
fn main() -> i64 {
    var pair = Pair { left: Token { value: 2 }, right: Token { value: 3 } }
    let left = pair.left
    let right_value = pair.right.value
    pair.left = Token { value: 5 }
    take(left) + right_value + pair.left.value
}
```

Expected: return 10. Initialized sibling places remain usable and exact repair
restores the whole. Reading/borrowing/transferring pair before repair rejects.
Moving the entire pair and then assigning pair.left rejects: the ancestor no longer
exists. A moved zero-field affine value does not become initialized vacuously.
Conditional extraction must destroy each actually present field once on overwrite,
error, or loop exit; extracting twice without restoration rejects.

A custom Drop ancestor prevents ownership-removing field extraction; copying a
Copy field leaves that ancestor initialized. A leaf's own Drop does not prevent
whole-leaf transfer. Fields reached through references, Box, indexes, or unknown
representation are not owned-record paths. Returning an extracted child must
remain compatible with a remaining guard's external accesses and destruction.

The [row-store program](specimens/row-store/README.md) compares two initialized
collection designs. Consuming an Array/List into its iterator transfers ownership
of unyielded elements; a generic peel returns the actual first Item and remaining
iterator. Dropping that remainder destroys only its still-owned elements, not the
returned item. In a continuing Array[Option[T],N], replace of one indexed Option
with None returns the actual selected owner without leaving an uninitialized slot.
Whole Drop-bearing elements may transfer through these operations; moving a non-Copy
field out of the Drop-bearing element still rejects. Array/slice patterns or indexed
partial-initialization exceptions are not required by this program.

## Call interruption and prepared storage

```vero
fn set(value: mut i64, amount: i64) -> void { deref value = amount }
fn interrupted(value: mut i64) -> i64 {
    set(mut deref value, { return 7 })
    0
}
fn main() -> i64 {
    var n = 1
    let result = interrupted(mut n)
    n + result
}
```

Expected: return 8; set is not invoked. Cancel the abandoned call reservation before
crossed cleanup, but retain real loans and owners. A nested control edge that leaves
an outer call still continuable must not cancel that outer reservation.

During continuing preparation, a write/move/replacement/destructor that conflicts
with the reserved target rejects. A pointer rebind must not change the frozen target.
A direct temporary shared scalar read may finish before activation. A returned or
stored reference cannot escape as an unactivated reservation. Disjoint reservations
may activate together; overlapping ones reject, even when the callee happens to be
harmless or is known concretely.

The same obligations apply to immediate constructions. Require these distinct
controls under [Core's preparation lifecycle](core-design.md#call-preparation-and-exclusive-activation):

- A retained shared metadata view containing an exclusive descriptor cannot coexist
  with an overlapping activated target child. Initialized pointer bytes alone do
  not establish that the completed aggregate's capabilities are jointly usable.
- A nested Some containing a target reference activates before the outer literal's
  later scalar read; a block/call-returning capture initializer is likewise already
  active. Neither tunnels an outer reservation.
- During continuing preparation, a nested receipt's Drop may publish a shared view
  into a surviving pool. Activation must reject while that view remains; ending
  the receipt is not release.
- After an acquired receipt, a reservation and a definitely noncontinuing later
  initializer, cancel the abandoned reservation before crossed cleanup. The receipt's
  published view and any protected outgoing error's loans survive cancellation;
  recovery cannot reuse the target exclusively while either is retained. An outer
  still-continuable boundary keeps its own reservations.
- For fields declared a,b,c, prepare observable guards 1,2 then propagate failure
  while evaluating c. A field literal, a direct constructor and a full-arity
  constructor pointer all clean 2,1, without calling the incomplete value's Drop.
  Changing written preparation order changes the failure trace; changing only the
  constructor spelling does not. Written capture entries 1,2 then failure also
  clean 2,1. Completed products/environments retain their own normal order.
  Auxiliary owners retain their ordinary regions.

## Assignment observes the complete old RHS

```vero
@derive(Copy)
struct Pair { left: i64, right: i64 }
fn main() -> i64 {
    var pair = Pair { left: 1, right: 2 }
    pair = Pair { left: pair.right, right: pair.left }
    pair.left * 10 + pair.right
}
```

Expected: return 21, not 22. Result-location optimization must not turn RHS reads
into reads of partially overwritten destination storage. If RHS exits early, the
target is not evaluated; completed RHS effects still occur. Replacement of an affine
old value runs its destruction only after RHS preparation, before installation.

## Indexed-place evaluation and tuple selectors

```vero
import std.alloc

fn indexed_base[origin a](items: mut[a] Array[i64, 1], trace: mut i64)
    -> mut[a] Array[i64, 1] {
    deref trace = deref trace * 10 + 1
    items
}
fn marked_index(trace: mut i64) -> int {
    deref trace = deref trace * 10 + 2
    0
}
fn append_index(items: mut List[i64]) -> Result[int, alloc.PushError[i64]] {
    items.push(8)?
    Ok(items.len() - 1)
}
fn main() -> Result[i64, alloc.PushError[i64]] {
    var items = [7]
    var trace = 0
    let copied = (deref indexed_base(mut items, mut trace))[marked_index(mut trace)]
    if copied != 7 or trace != 12 { return Ok(1) }
    (deref indexed_base(mut items, mut trace))[marked_index(mut trace)] = {
        trace = 3
        9
    }
    if items[0] != 9 or trace != 312 { return Ok(2) }

    var growing = List[i64].new()
    growing.push(7)?
    let appended = growing[append_index(mut growing)?]
    if appended != 8 or growing.len() != 2 { return Ok(4) }

    let other = [11]
    var view = items.view()
    let prepared = view.get({ view = other.view(); 0 }).unwrap()
    view = items.view()
    let selected = ref view[{ view = other.view(); 0 }]
    view = items.view()
    if deref prepared != 9 or deref selected != 11 or view[0] != 9 { return Ok(5) }

    let nested = ((7, 8), 9)
    Ok(if nested.0.1 == 8 { 0 } else { 3 })
}
```

Expected: Ok(0) after successful allocation; refusal propagates the actual uninserted
item. Reads evaluate the base before the index, exactly once each.
Assignment prepares its RHS before either destination component, so its trace is
312, not 123 or 321. If the RHS exits, neither destination component runs; if the
base exits, the index does not run. Completed effects remain and ordinary loans
still protect retained element references. Resolving the base does not consume the
container.

The List access uses the post-append length and allocation, including when push
moves its backing allocation. Reading a cached length would reject the new final
index; a stale pointer could access freed storage. The slice access likewise reads
the descriptor installed by its index expression, not the earlier items view.
Rebinding view afterward does not retarget selected or retain the descriptor slot;
selected still borrows other. By contrast, the value-receiver get call copies the
shared descriptor before its index argument changes that binding, so prepared
still borrows items and reads 9. Shared get and direct indexing preserve the same
data-origin relationship but are not interchangeable evaluation orders when the
index has these effects. Moving the base without repair, invalidating its
containing storage, or mutating backing storage through a conflicting live loan
must still reject. No new reservation or implicit reference argument is involved.

The tuple expression selects 8 without extra parentheses; its selectors are not
one `0.1` floating literal, and ordinary floating literals remain unchanged.
This is a design obligation, not current array/indexing/tuple compiler support.

## Pattern-local writability

```vero
trait Reset {
    fn reset(self: mut Self) -> void
}

fn reset_one[T: Reset](candidate: Option[T]) -> Option[T] {
    match candidate {
        Some(var item) => {
            item.reset()
            Some(item)
        },
        Option.None => { None }
    }
}

fn reset_all[T: Reset](items: List[T]) -> void {
    for var item in items {
        item.reset()
    }
}
```

Expected: accept without Copy/static bounds, mutate the actual acquired T, and
return or destroy it once. Removing `var` from the owned item makes reset reject
for local writability, not ownership or lifetime. `while let Some(var item) = ...`
and `if let Some(var item) = ...` provide the same leaf permission in their scopes.
Matching a shared Option instead yields shared payload descriptors; `var` cannot
turn them into exclusive access. Conversely an immutable mut T binding can mutate
T without becoming a writable descriptor slot.

Mixed binding permissions must not require a second binding. With affine resource
leaves in `let (var left, right) = pair`, locals are introduced left then right, so ordinary
local cleanup is right then left. Replacing it with `let (left, right) = pair`
followed by `var left = left` moves into a later identity: cleanup becomes left
then right. Use observable resource cleanup to distinguish these histories.
Pattern annotations must not perform that rebinding or an additional acquisition.

### Copy bindings under custom Drop

```vero
struct Tagged[origin a, T] { value: T, count: mut[a] int }

impl[origin a, T] Drop for Tagged[origin a, T] {
    fn drop(self: mut Self) -> void { deref self.count = deref self.count + 1 }
}

fn copy_then_observe(count: mut int) -> int {
    let Tagged { value, .. }: Tagged[int] =
        Tagged { value: 7, count: mut deref count }
    value + deref count
}
```

Expected: with count initially zero, return 8 and leave count at 1. The consuming
pattern acquires the Tagged owner, copies value without a hole, then destroys the
intact owner before the following statement. Its hook runs once before recursive
field cleanup; `..` does not discard count separately or suppress that hook.

The same rule applies to Copy payload bindings in a custom-Drop enum, including
guarded alternatives: failed candidates dispose no pattern owner; a selected
candidate copies its bindings before whole-owner cleanup. A named scrutinee's old
binding remains consumed. Copying a shared descriptor retains its actual loans and
must remain compatible with the hook and recursive cleanup.

A generic field with declared T:Copy also copies; without Copy evidence its frozen
transfer plan still rejects through a custom-Drop ancestor, even at a later Copy
instantiation. Moving an affine field remains invalid. Compare a field copy followed
by explicit whole-owner disposal: patterns must not add a blanket Drop restriction
to the same initialized operation.

## Alternative and range patterns

```vero
enum Token {
    Digit(u8),
    Letter(u8),
    Symbol(u8),
    End,
}

fn width(token: Token) -> i64 {
    match token {
        Token.Digit(0..=9) | Token.Letter(65..=90) => { 1 }
        Token.Digit(_) | Token.Letter(_) => { 2 }
        Token.Symbol(_) => { 3 }
        Token.End => { 4 }
    }
}

fn nibble(value: u8) -> u8 {
    match value {
        0..=9 => { value }
        10..=15 => { 10 }
        0..=255 => { 16 }
    }
}

fn first_bytes(left: Option[Bytes], right: Option[Bytes]) -> Option[Bytes] {
    match (left, right) {
        (Some(value), _) | (_, Some(value)) => { Some(value) }
        (Option.None, Option.None) => { Option.None }
    }
}

fn full_range(value: u8) -> u8 {
    let 0..=255 = value
    value
}

enum Side { Left(i64), Right(i64) }

fn side_value(side: Side) -> i64 {
    let Side.Left(value) | Side.Right(value) = side
    value
}

struct Peer { id: u64 }
enum Event { Received(Bytes, Peer), Sent(Peer, Bytes) }

fn has_message(event: Event) -> bool {
    match event {
        Event.Received(message, peer) | Event.Sent(peer, message) => {
            peer.id != 0 and message.len() > 0
        }
    }
}
```

Expected: accept. `width` selects by inclusive range; `Token.Digit(_) |
Token.Letter(_)` binds nothing. `nibble` is exhaustive because `0..=255` covers
the remaining u8 values; the overlap with earlier arms is first-match, not an
error. `full_range` accepts because its range covers every u8, making the `let`
pattern irrefutable. `side_value` accepts because the alternatives jointly cover
`Side` and bind `value` identically. `first_bytes` binds the same owned
`value: Bytes` in both alternatives and runs only the selected alternative's
acquisition and residual discard: with both
present the left owner is returned and the right is destroyed; with one present
that owner is returned; with neither, `None` is returned. No payload is copied to
make the alternatives agree. `has_message` also accepts: message and peer have the
same per-name contracts despite their different positions. Received initializes
message then peer and cleans peer before message; Sent uses the opposite order.
If those types carry cleanup effects, every selected order must remain compatible
with any held result. A common body does not impose the first alternative's order
on the others.

Rejections: `(Some(value), _) | (_, Some(other))` binds different names;
`Some(var value) | Some(value)` changes a binding permission; alternatives
whose `value` types differ; `0.0..=9.0` (no floating ranges); `0..=` (no open
ranges); a u8 match covering only `0..=9` (missing values); and `0..=256` on u8
(literal out of range). `5..=3` is an allowed empty range and contributes no
coverage. A nested alternative must be parenthesized, as in
`Entry { kind: (0 | 1) }`.

## Pattern binding diagnostics

Bare names remain bindings; named constants do not become implicit equality
patterns. The combined constant example below is design-only; the
[language reference](language.md#source-and-declarations) owns implemented warning
coverage:

```vero
const OP_READ: u8 = 1
fn binding_is_not_a_test(opcode: u8) -> bool {
    let OP_READ = opcode else { return false }
    OP_READ == opcode
}
```

Expected: one warning explaining both the constant-shadowing binding and the
irrefutable head. If executed, this body returns true even for opcode 2: the else
is never selected by a failed pattern. Do not silently change the program to test
against 1. An intentional test uses `if opcode != OP_READ { return false }`, or
`match opcode { value if value == OP_READ => { true }, _ => { false } }`.

Cover the same binding in a single-arm match, a nested record shorthand, a writable
leaf, a for pattern and an ordinary declaration without else. Warn whenever the
nearest visible declaration is a named constant or const parameter, regardless of
case; an intervening ordinary local hides that constant. Ordinary variable
shadowing does not trigger this warning. In a match on `Option`, a bare `None`
after `Some(_)` is still a binding and warns about the visible empty variant;
before `Some(_)` it also makes that arm unreachable. Neither `.None` nor
`Option.None` introduces a binding or triggers this warning. An imported empty
variant behaves like the prelude variant, not like a special keyword. Independently, irrefutable
if-let/while-let/let-else heads still warn, including jointly exhaustive alternatives
and fixed-integer full ranges. The irrefutable-head warning does not apply to
declarations without else, for patterns, or a proved-uninhabited scrutinee.
A refutable `.Case` or literal
head does not warn merely because a particular private body always produces it.

Warn from the generic definition's public facts, once per written source pattern,
not per loop replay, expanded alternative or later favorable instantiation. Preserve
head effects, acquisition, residual cleanup and source checking of an unreachable
else. These diagnostics change neither acceptance nor name resolution.

## Pattern guards

```vero
enum Token {
    Number(i64),
    Word(Bytes),
    End,
}

enum Shape { Circle(i64), Square(i64), Point }

fn classify(token: Token) -> i64 {
    match token {
        Token.Number(value) if value > 0 => { 1 }
        Token.Number(_) => { 2 }
        Token.Word(word) if word.len() > 0 => { 3 }
        Token.Word(_) => { 4 }
        Token.End => { 5 }
    }
}

fn first_radius(shape: Shape) -> i64 {
    match shape {
        Shape.Circle(radius) | Shape.Square(radius) if radius > 0 => { radius }
        Shape.Circle(_) | Shape.Square(_) => { 0 }
        Shape.Point => { 6 }
    }
}

fn first_nonempty(left: Option[Bytes], right: Option[Bytes]) -> Option[Bytes] {
    match (left, right) {
        (Some(value), _) if value.len() > 0 => { Some(value) }
        (_, Some(value)) if value.len() > 0 => { Some(value) }
        _ => { None }
    }
}
```

Expected: accept. A guard sees its bindings as shared places: `value` is read as
Copy data, `word` is receiver-borrowed for `len`, and the selected arm's body then
acquires the binding. `Number(0)` fails the first guard and the next arm still sees
the whole scrutinee. The or-pattern guard uses the first structurally matching
candidate's radius binding, once for that arm. Guarded arms do not cover their patterns: the
unguarded `Number(_)`, `Word(_)`, and `Circle(_) | Square(_)` arms are required for
exhaustiveness. The unguarded arms are not duplicate diagnostics; a guarded arm is
not a duplicate of the same unguarded pattern.

With empty left Bytes and nonempty right Bytes, first_nonempty returns the actual
right owner. Its first arm's false guard neither acquires nor discards the left
payload; the second arm gets a separate guard attempt. With both nonempty, the left
owner wins. Combining these arms into an or-pattern is not equivalent: its first
structural match binds the empty left value, the guard runs once, and false skips
the arm, returning None.

Overlapping alternatives do not replay user effects: P | P with a guard returning
false then true calls the guard once and falls through. Nested alternatives likewise
select one complete structural candidate before one guard evaluation, rather than
an implicit exponential effectful search. Use separate arms when repeated attempts
are intended. A guard may acquire an outer affine owner once, but a later reached
arm cannot reacquire that moved owner. Surviving guard loans and cleanup effects
still constrain later arms; guard failure does not restore outer state.

A design-only effect-count control makes the new arm boundary observable:

```vero
fn guard_once() -> bool {
    var calls: int = 0
    let result = match (1, 1) {
        (value, _) | (_, value) if { calls += 1; calls > 1 } => value,
        _ => 0,
    }
    let nested = match (1, 1) {
        ((1 | 1), (1 | 1)) if { calls += 1; false } => 1,
        _ => 0,
    }
    let selected = match (1, 2) {
        (value, _) | (_, value) if value == 1 => value,
        _ => 0,
    }
    result == 0 and nested == 0 and calls == 2 and selected == 1
}
```

Expected: true. Each arm's structural match is found before one guard execution;
neither overlapping binding alternatives nor nested literal alternatives replay it.

Rejections: a Word guard that transfers its affine Bytes binding to an owning
`consume(word)` call or mutates it (`if { word.push(65).unwrap(); true }`);
the explicit unwrap is a caller termination policy, not infallible allocation.
Other rejections: a `mut ` scrutinee guard that writes through an exclusive
binding; and a match whose only Number arm is guarded (non-exhaustive). Passing the Copy Number binding by value is allowed,
not a consuming rejection. Guards on let, for, if-let, or while-let are not part
of the surface.

Guard names retain the types planned for the body. In a shared reference match
of Option[i64], Some(value) supplies value: ref i64 in both guard and body; a predicate
taking ref i64 accepts value directly. In an exclusive reference match it supplies mut i64,
but guard access remains readonly: inspect with ref deref value or a shared receiver,
not by moving that affine descriptor into an ordinary argument.

```vero
fn remember_read[origin a](target: mut Option[ref[a] i64], value: ref[a] i64) -> bool {
    deref target = Some(value)
    false
}

fn inspect_after_rejection(value: mut Option[i64]) -> i64 {
    var remembered: Option[ref i64] = None
    match value {
        Some(item) if remember_read(mut remembered, ref deref item) => { 0 },
        _ => {
            match remembered {
                Some(view) => { deref view },
                Option.None => { 0 }
            }
        }
    }
}
```

Expected: Some(7) returns 7 and None returns 0. The remembered shared child points
to the caller's actual payload, not the provisional guard descriptor. The false
attempt acquires no payload binding; plain head-descriptor cleanup does not erase
that child's real owner/storage dependencies. The helper's private false result
is not a static permission: both guard outcomes must check. The true body does not
use remembered; making it do so rejects exclusive item acquisition while that shared
child is still needed, even when item would otherwise be unused.

Instead remember ref item in an appropriately typed Option[ref mut i64] and use it in
the fallback: reject, because it borrows guard-local provisional descriptor storage.
Do not promote that slot into the selected arm or reinterpret it as the caller's
payload. For an Option[mut i64] input, ref deref deref item still retains the actual Option's
stored-descriptor lease; direct dereference is not permission to export its longer
inner data origin. Shared descriptor copies keep their ordinary independent data
validity. An observing holder or guard temporary can add real cleanup uses; it
cannot be silently ended to make the selected acquisition work.

A failed guard's side effects remain, and its temporaries clean before the next
arm. The scrutinee was acquired once into the head; its components
are not transferred into pattern bindings or destroyed until an arm is selected. A guard failure is not a rollback. If a guard or its temporary cleanup
publishes a borrow of word into continuing storage, keep that loan on either guard
outcome. A later consuming binding or discard while that loan is still needed must
reject; the scrutinee being whole is not proof that its capabilities are usable.

## Reference matching and stored descriptors

```vero
enum Reading { Count(i64), Empty }
fn lend(value: ref Reading) -> Option[ref i64] {
    match value {
        Reading.Count(n) => { Some(n) },
        Reading.Empty => { None }
    }
}
```

Expected: accept and lend the original scalar payload, not an arm-local snapshot.
`match ref value` always binds shared payload references, including Copy leaves;
`match value` acquires. A reference to a stored ByteView slot retains its container;
copying the stored descriptor retains its external data instead. Copy does not
manufacture mutable access or prolong a temporary owner.

```vero
struct MatchHolder[origin data] { item: mut[data] i64 }

fn relay_slot[origin slot, origin data](value: mut[slot] mut[data] i64)
    -> mut[slot] mut[data] i64 {
    match value { slot => { slot } }
}

fn shared_slot[origin slot, origin data](value: ref[slot] MatchHolder[origin data])
    -> ref[slot] mut[data] i64 {
    let MatchHolder { item } = value
    item
}

fn exclusive_slot[origin slot, origin data](value: mut[slot] MatchHolder[origin data])
    -> mut[slot] mut[data] i64 {
    match value { MatchHolder { item } => { item } }
}

fn copy_shared[origin slot, origin data](value: ref[slot] ref[data] i64) -> ref[data] i64 {
    match value { descriptor => { deref descriptor } }
}
```

Expected: relay_slot preserves both reference layers and transfers the exclusive
outer descriptor once. shared_slot and exclusive_slot structurally inspect their
holder, then stop adjustment at item and lend its actual descriptor slot. var item
would only permit rebinding the new local, not flatten layers or upgrade access.
copy_shared explicitly copies the independently valid inner shared descriptor.
A generic identity using a whole-binding pattern likewise keeps T unchanged when
instantiated with a nested reference; specialization must not select another mode.

Reusing a non-Copy reference after match reference rejects as a move; use
match mut deref reference for an explicit reborrow when appropriate. Returning the
exclusive slot or a child of its stored exclusive descriptor for origin data rather than
origin slot rejects without a valid relation. Borrowing the original stored slot remains
different from copying a shared descriptor's data. Apply the same stopping rule to
let, if-let, while-let and iterator-item patterns; a whole binding never acquires an
extra automatic dereference merely because another construct admits decomposition.

## Early-exit declarations and contextual cases

The [owned-recovery program](specimens/error-composition/main.vro) replaces routine
forward-or-return initializer matches with let/var patterns carrying else. Success
bindings survive into the following block scope; a failed head disposes the acquired
whole value before else, whereas a selected ignored payload disposes before the next
statement. Separate ticket counters distinguish those paths. Borrowed optional
payloads keep their real slot loan and can mutate the actual value; else sees the
old outer name rather than a successful binding that was never acquired.

Compare the recovery drivers with finish's consuming matches. A matching Err payload
can itself be extracted by an early-exit declaration and repaired, but finish needs
both success and failure payloads and keeps its ordinary match. Deliberate error
disposal is legal affinity, not a proof of successful finalization or automatic
propagation. Reject a continuing else (including a possibly successful propagation alone),
using success names there, borrowing a dead head-local owner, a guard outside match,
or reusing the container while a lent payload/slot remains live. Or-pattern binding
contracts and selected-order cleanup stay unchanged.

A mutable edit-or-append operation must compose without caller-written bounds
scaffolding, cloning, or a Copy/static bound on the element. This is accepted-design
source, not current List/get_mut support:

```vero
import std.alloc

fn replace_or_append[T](items: mut List[T], index: int, incoming: T)
    -> Result[Option[T], alloc.PushError[T]] {
    let Some(slot) = items.get_mut(index) else {
        items.push(incoming)?
        return Ok(None)
    }
    Ok(Some(replace(slot, incoming)))
}
```

For a List[Bytes] containing payload A, replacing index 0 with B returns the actual
A in Ok(Some(A)) and leaves B in the list; it destroys neither payload inside the
operation. A missing index, including int.max, appends B and returns Ok(None).
Allocation refusal instead returns the actual B in PushError and leaves the list
unchanged. The caller owns any displaced/refused payload and its later cleanup.
On None, the failed getter leaves no element reference holding its receiver loan,
so insertion in else is legal. On Some, retaining slot across a conflicting growth
and then using it must reject. Extracting the getter into an ordinary helper whose
result has the same origin as its exclusive List receiver preserves these outcomes;
no private-body permission is needed. Other surviving loans and cleanup-published
dependencies still constrain both paths; failure is not a universal recovery promise.

Else association is independent of pattern selection. In
`let _ = if flag { () } else { return 1 }`, else belongs to the initializer's if;
a function continuing with 0 returns 1 when flag is false. In
`let _ = (if flag { () }) else { return 1 }`, else belongs to the declaration and
is unreachable: both flag values continue with 0, with the irrefutable-head warning.
Newlines do not change that association. An initializer match or block needs no
parentheses merely because it ends in a brace.

The same programs use `.Case` with a determined applied enum: patterns from their
scrutinees, named error construction from a Result signature, and constructor values
through generic map_err and propagation constraints. There is no adjacency or evaluation-order
requirement on type information. Reject an undetermined nominal identity, searching
all visible case names, an inaccessible case/alias bound, or a payload that cannot
fit the selected case; do not retry another enum or invent never. Borrowed patterns
retain ordinary reference adjustment, while expressions gain no reference coercion.

Mark[T=i64] distinguishes receiving an already-applied Mark[u8] context from creating
a separate qualified Mark.Item application. The former keeps u8 even for its
constructor function value; the latter infers typed payloads before using an eligible
default for an unresolved root. That fallback cannot discover a contextual case's
nominal identity or reopen an already inferred reference payload. A contextual
`.None` still cannot choose a missing element type. The whole examples remain uncompiled/unexecuted.

## Origin inference and explicit dependencies

Ordinary records/enums and transparent aliases must accept omitted origins in
function inputs/results while requiring their type/const arguments, just like
standard views. An origin-only declaration can omit the entire list. Each input
omission or `origin _` is a fresh invocation origin, not an explicit call slot. It does
not reuse a nearby named origin. Definitions of fields and aliases still need
named origins.

```vero
type Borrow[origin data] = ref[data] i64
type View[origin data] = ByteView[origin data]
struct Row[origin data] { value: i64, view: View[origin data] }
fn field(row: ref Row) -> Borrow { ref row.value }
fn forward(input: View) -> View { input }
fn nested[origin data](slot: mut mut[data] i64) -> mut mut[data] i64 { slot }
```

Qualify complete generic borrowed-record APIs with `Holder[T]`, explicit
`Holder[origin data,T]`, aliases, constructors and `Holder[T].method[U]`. A no-origin
application maps arguments only to type/const binders; any top-level origin selects
the full mixed vector. Interleave binder kinds and vary implementation order so
incorrect slot mapping cannot pass accidentally. Nested origins within type arguments
do not select mixed mode. Wrong-kind mixed prefixes reject rather than skipping
slots or pooling owner and method arguments. Qualify absent, empty and partial
local lists through calls, constructors, annotations and named function values;
unwritten suffix arguments infer only where that context permits. Named interfaces
still supply required types explicitly, and origin-binding positions name their
relationships. Preserve one substituted variable across repeated alias occurrences,
validate erased bounds, and reject unresolved phantom parameters. Static callable values retain declared type/const binders; monomorphic pointers
project one instantiation. Ordinary inferred bindings do not gain new universal
binders from incompatible uses. Defaults and const arguments need qualification.

Qualify equivalent getters, extracted helpers, generic forwarding, imported aliases,
and Result-wrapped outputs through real calls. All output-origin occurrences use
one rule: the outer borrow of their sole nonstatic-origin-bearing input, or otherwise
one distinct expanded nonstatic input origin. Reference versus carried-result spelling
must not change that selection. Preserve receiver-only borrowed-record getters without extra names,
including when they have scalar configuration arguments or independently static
labels. Filter proved-static origins from both outer-reference candidates and the
count of origin-bearing inputs. Treat named origins proved static, including
transitive proofs, like literal static; use only declared/input-implied facts.
The numeric report's required-field helper returns its document view and static
error label without an extra named document origin. Both required lookups still
finish before parsing: a missing right field must precede a malformed left value.
A borrowed shared view can explicitly return independent data past a metadata
local's destruction; a continuing Exclusive descriptor's storage lease
must not disappear. Keeping an actual reference to a dead local still rejects.

A by-value view plus an unrelated referenced limit makes either a reference or a
carried-view result ambiguous; an index reference plus a view search key is likewise
ambiguous. Require the intended
named relation in both, rather than guessing from matching types or body provenance.
Two independently elided views stay ambiguous even when a particular caller passes
the same backing owner twice. Multiple distinct outer references do not privilege self.
Adding an input can invalidate a default; APIs needing a fixed relation should name it.

The changed multi-input case must be exercised, not only sole-input getters. In a
separate design-only module:

```vero
struct Tag { value: i64 }
type Selected[origin a] = ref[a] i64
fn choose[origin a](ref[a] tag: Tag, key: ByteView) -> Result[Selected[origin a], void] {
    let _ = key
    Ok(ref tag.value)
}
fn selected_after_key() -> bool {
    let tag = Tag { value: 7 }
    let selected = {
        let key: Array[u8, 1] = [65]
        choose(ref tag, key.view()).unwrap()
    }
    deref selected == 7
}
```

Expected: true. The explicit relation survives alias/Result wrapping and the short
key's cleanup. With the same definitions, an omitted result origin in
`fn ambiguous(ref tag: Tag, key: ByteView) -> Selected { ref tag.value }` rejects:
the unrelated carried key origin competes with the tag's outer borrow. A reference
result cannot silently prefer that outer borrow while an equivalent carried-result
spelling requires a name. Expected callable contracts can complete anonymous origin
omissions, but not infer a stronger relationship from a private returned path.

Alias expansion must preserve correlations between repeated occurrences of one
omitted argument. Reference and carried occurrences share the same default rule;
an alias expanding only to a reference gains no preference over other result shapes. Retained validation terms and
phantom bounds remain checked, but erased alias arguments cannot create input
candidates. An inferred output origin required to be static must prove that fact from
input assumptions, not turn the requirement into an assumption.

Elision does not discover variance or forwarding intent. In nested's signature,
omitting the explicit inner data origin would select the outer slot origin twice;
invariance can then reject returning slot. Keep the named inner relationship instead
of retrying another default after body checking. Nested callable types establish
fresh invocation scopes: their inputs/results do not join the enclosing function's
candidate set. Erased static alias arguments do not supply an all-static fallback;
retained input requirements may prove a surviving candidate static. If every actual
candidate is static and there is no implicit borrowed receiver, use static. A pointer
with no candidate still has no source. For result-origin elision, a noncapturing
literal supplies no implicit environment candidate, whether explicitly empty or
inferred empty. An independently expected static-result pointer can also complete
the omitted origin inside a written view type; favorable body inspection cannot
manufacture that expectation. Require this annotation-preserving case:

```vero
let get: fnptr(ByteView[origin static]) -> ByteView[origin static] =
    fn [](data: ByteView[origin static]) -> ByteView { data }
```

The result contract is static whether the binding annotation is present or omitted,
and when the empty capture list is omitted too. Without any input candidate,
`fn []() -> ByteView { b"ok" }` requires a named result origin even though the
body returns literal backing. A shared callable bound still has an environment
receiver candidate; do not treat an arbitrary `F: fn(...)` as a pointer. A local
descriptor containing static data, or a local T satisfying T: origin static, does not make
its outer storage reference static.

Static filtering can weaken an inferred contract: a sole static outer reference
plus a nonstatic by-value view now selects the view's origin, not static. Write the
static result explicitly when it must survive that view, including through a function
value interface. Reject incompatible bodies rather than retrying the old default.
Do not infer a common origin from general nonstatic outlives relations. Hidden
captures do not become elision candidates. Within its own callable scope, an implicit
shared/exclusive receiver supplies the output default only when expanded explicit
inputs contribute no nonstatic candidates; an explicitly written receiver
participates in ordinary input-origin selection. Function pointers and
owned invocation have no receiver-origin fallback.

## Shared-view results and descriptor storage

Slice accessors borrow the sequence referent, not an independent local reference
slot. Checked lookup must compose without manual bounds scaffolding, a consuming
lookup variant, or a Copy/static requirement on T:

```vero
fn element[origin data, T](data: ref[data] Slice[T], index: int) -> Option[ref[data] T] {
    data.get(index)
}

fn indirect_element[origin data, T](data: ref[data] Slice[T], index: int)
    -> Option[ref[data] T] {
    let get: fnptr(ref[data] Slice[T], int) -> Option[ref[data] T] = Slice[T].get
    get(data, index)
}

fn window[origin data, T](data: ref[data] Slice[T], start: int, end: int)
    -> Result[ref[data] Slice[T], SliceError] {
    data.try_slice(start, end)
}

fn shared_view_demo() -> (i64, i64) {
    let owner: Array[i64, 2] = [7, 9]
    let direct = {
        let local = owner.view()
        local.get(0).unwrap()
    }
    let wrapped = {
        let local = owner.view()
        let tail = match window(local, 1, 2) {
            Ok(part) => { part },
            Err(_) => { return (0, 0) }
        }
        indirect_element(tail, 0).unwrap()
    }
    (deref direct, deref wrapped)
}
```

Expected: (7, 9). The reference bindings end before the element references are
read; owner remains alive. Direct, qualified and function-value calls preserve the
same data relationship. ByteView is the identical shared slice-reference alias.
TextView.slice/try_slice/as_bytes likewise preserve independently carried data
across intermediate descriptors. Repeat lookup with affine T such as Bytes:
only an indexed value read, which returns an owned copy of T, needs T:Copy.

The safety controls distinguish reference storage from its actual backing:

- Mutating, moving or destroying owner while a returned reference/subslice is needed
  rejects. Copying metadata cannot release its data loan or retarget a result.
- Returning a reference/subslice of make_owner().view() past that full expression
  rejects; the temporary backing owner is not extended. Literal views retain their
  specified static backing.
- Copying a shared reference from a shared slot may preserve its independent data
  origin. Access through continuing exclusive-reference storage instead retains
  that actual storage lease. Copy never erases inherited ancestry.
- Starting from a short reborrow and then obtaining shared references preserves the
  short origin and real parent lease; shared access cannot recover a longer origin.
- get(index >= len) returns None; try_slice rejects reversed/outside ranges with
  nonborrowing Bounds. Failure leaves no successful element/subslice loan. Empty
  success grants no element permission or evidence that T is inhabited.

### Checked mutable lookup

These wrappers use the accepted slice-reference interface, not current compiler
support. An immutable parameter binding suffices:

```vero
fn element_mut[origin data, T](data: mut[data] Slice[T], index: int)
    -> Option[mut[data] T] {
    data.get_mut(index)
}
fn indirect_element_mut[origin data, T](data: mut[data] Slice[T], index: int)
    -> Option[mut[data] T] {
    let get: fnptr(mut[data] Slice[T], int) -> Option[mut[data] T]
        = Slice[T].get_mut
    get(data, index)
}
fn invalid_stored_get[origin slot, origin data, T](data: mut[slot] mut[data] Slice[T])
    -> Option[mut[data] T] {
    data.get_mut(0)
}
```

The first two wrappers preserve the actual referent origin for affine T too.
The last rejects for its continuing storage lease, not an immutable local binding.
A longer-lived backing does not eliminate the outer origin slot borrow.

- An in-bounds result permits mutation after the helper's local reference slot ends.
  The backing owner remains borrowed through the actual reference and descendants;
  moving, growing or destroying it while needed rejects.
- Empty views, index == len and int.max return None without forming an element
  address or destroying T. Borrowed dot receivers adjust ergonomically; free calls
  need explicit mut deref parent children to reuse the parent after None. Plain
  descriptor arguments transfer in both concrete and generic owning inputs.
- A short reference passed into either wrapper retains its short origin and every
  incoming lease. Neither get_mut nor consuming an argument extends it.
- Obtain two children at unrelated dynamic indexes and retain both: reject.
  split_at_mut supplies checked disjoint regions instead; immutable reference
  bindings can use it without writable metadata slots.
- Prepare the method receiver before evaluating index effects. Place indexing reads
  current metadata after those effects instead. Where ordinary borrowing permits
  rebinding the source reference, an already prepared receiver/result is not retargeted.

### Generic borrowing without a Sized opt-out

`fn identity_ref[T](value: ref T) -> ref T { value }` must accept T = Slice[u8].
Adding an owned T parameter/result or forming List[T] in the written interface
publishes the intrinsic Sized requirement. In particular
`fn empty[T]() -> List[T] { List[T].new() }` needs no redundant written bound.
A reference-only body cannot assume Sized merely to create a local List[T]; name
that requirement if the public interface does not entail it.

Reject a bare owned Slice[T] parameter/result or inline field, not a shared or
exclusive reference to it. A borrow-only trait may admit slice referents; a
method-local Self:Sized condition must not restrict its other methods. A by-value
associated item/family remains Sized throughout its declared domain. A by-value
opaque result exposes Sized without imposing it on unrelated borrowed captures.
These are layout-kind requirements, not permission to infer outlives or other
trait assumptions from an output or a favorable body.

## Bulk copying and reservation

List.extend_from_slice duplicates Copy elements under the
[container contract](core-design.md#4-nominal-data-and-ordinary-containers), not an
affine transport exception. Source-composable generic use must retain the copied
values' real dependencies, not the temporary descriptor/element slots:

```vero
fn copied_loans() -> Result[i64, alloc.AllocationError] {
    let backing: i64 = 7
    var destination = List[ref i64].new()
    {
        let source = [ref backing]
        destination.extend_from_slice(source.view())?
    }
    Ok(deref destination[0])
}
```

Import std.alloc for that snippet. Expected after successful reservation: Ok(7),
after source storage ends; refusal propagates AllocationError with no copied suffix.
A later mutation/destruction of backing while a copied reference is still needed
rejects. Copying a view or nested shared-reference value preserves any real earlier
exclusive-storage lease; Copy is not permission to detach that lease.

- Append [3,4] to [1,2]: success leaves [1,2,3,4]. Refuse the full preflight
  reservation: length, contents, and capacity remain unchanged, with no partial
  suffix. Argument effects are not rolled back and errors need no new allocation.
- Empty input allocates nothing. A covered sequence of pushes allocates nothing
  further. Check length/metadata overflow before mutation, including Copy zero-sized
  elements whose logical count can overflow without payload allocation.
- Append from a destination-backed view: reject the overlapping arguments, rather
  than snapshotting or treating metadata Copy as independent data. Scalar-offset
  copying requires a separate checked algorithm or explicit independent owner.
- A shared slice of affine Bytes cannot use this copying API. Moving an owned
  iterator's elements is a different ordinary operation, not a reason to weaken
  the Copy bound or clone them implicitly.

Driver ingress and pipeline row copy use this API; fixed-buffer output remains
explicit. Text's validated append has its own UTF-8-preserving contract. Replacing
incremental push growth with one preflight reservation can change allocation/refusal timing; claim the
specified success/state guarantees, not identical allocator traces. Under
[hosted-storage optimization](core-design.md#optimization-effects-and-hosted-storage),
observe success after reservation, then perform covered insertions: escaping or
materializing the owner must not introduce a new backing refusal inside those pushes.
Count/layout refusal retains its meaning even if storage is virtualized; contingent
OOM counts are not a fixed trace. A failure tag is not a new borrowing-effect
annotation for arbitrary generic wrappers.

## Continuing slots and origin adaptation

An inspector taking ref T accepts an existing shared descriptor directly; asking the
caller to borrow that descriptor instead yields ref ref T and is a different contract.
Contrast inspecting T with inspecting its descriptor slot, and redirecting a
caller-owned reference through mut ref T. Copy view inputs need no enclosing borrow
merely to avoid duplicating their referents. A generic nonconsuming predicate taking
ref Item must still work for both owned non-Copy Item and Item = ref T; test explicit
referent adapters without silently flattening the generic contract or adding Copy.
These are authoring obligations, not evidence of implemented iterator/callback APIs.

An exclusive child derived from `mut[slot] mut[data] T` must not outlive the
outer slot loan. A shared descriptor copied from a slot may retain its own data
origin. Replacing the stored exclusive descriptor with an initialized replacement
can return the displaced whole descriptor; old children still refer to the old
referent, never the replacement.

Transferring an entire List[ByteView[origin long]] to a shorter valid origin accepts;
reinterpreting a continuing `mut List[ByteView[origin long]]` as a short-element slot
rejects. Unknown mutable calls invalidate refinements without erasing actual loans.
Origin equality is neither actual presence nor peer disjointness.

A higher-ranked source callback relying on `origin short: call` implied by its input
must not adapt to a destination that admits calls with only `origin long: call`.
Endpoint well-formedness and ordinary variance polarity alone are insufficient.

## Uniform acquisition and retained borrowing

```vero
struct Pair[origin a] { left: mut[a] i64, right: mut[a] i64 }
fn update[origin a](pair: mut Pair[origin a]) -> void {
    deref pair.left = deref pair.left + 1
    deref pair.right = deref pair.right + 1
}
```

Repeated calls with independently borrowed fields accept, including a swap-only
implementation. Same-typed suppliers remain correlated affine permutations, not
independent choices that duplicate one input. Replacement and optional extraction
are ordinary operations, but none permits reacquiring a suspended descriptor.

This function rejects at the assignment acquiring parent, not at a later destructor
or an uninitialized empty field:

```vero
struct Node { value: i64 }
struct State[origin a] {
    parent: mut[a] Node,
    child: Option[mut[a] i64],
}
fn suspend[origin a](state: mut State[origin a], replacement: mut[a] Node) -> void {
    let parent = replace(mut state.parent, replacement)
    let child = mut parent.value
    state.parent = parent
    state.child = Some(child)
}
```

Parking parent in a local, aggregate, closure, consuming pattern, or storage-only
swap must not bypass that rejection. Calling it from Drop gives no exception.
Removing the parent assignment instead permits publication: current State contains
the ready replacement and a ready child of displaced storage. The old backing stays
borrowed; it was not promised to be independently usable. Plain implicit parent
cleanup reads no referent. The
[bounded slot model](../tests/core_model/slots.rs) checks these competing readiness
outcomes with initialized parent/child descriptor fields, including carrier cleanup
before and after child installation. It supplies resolved dependencies rather than
checking this source or its Option/origin rules; [conformance](conformance.md#bounded-ownership-model)
owns that evidence boundary.

A child derived directly through borrowed current storage retains the receiver/
slot lease. It cannot enter a fixed longer slot without the declared origin relation.
If an explicitly related continuing slot does retain it, void return and destruction
of its first wrapper must not permit source reuse. Retain descendants through copied
carriers, overwrite, nested reborrows, and complete field cleanup. Ending all actual
retainers permits reuse; changing a tag or ending one carrier does not.

The complete [Pool/Lease implementation](specimens/streaming-pipeline/pool/lib.vro) must
return a ready borrowed T to the surviving pool from Drop, then check it out again
with mutations preserved. Neither T:Copy/static nor a global release marker is
permitted. The backing remains borrowed while the pool retains it. Replacing the
buffer with an owned allocation changes the test, and a detached lease need not
leave the pool nonempty.

A shared borrow of a container holding an exclusive descriptor requires readable
nested data, not that descriptor's exclusive authority. A shared child allows the
read; an exclusive child prevents it. Merely knowing descriptor bytes are initialized
is insufficient. Deferred exclusive references check this full promise at activation,
not reservation formation.

## Ordinary iteration versus lending

An ordinary mutable iterator must support retaining two successive disjoint items.
Use owned remainder state plus checked splitting; different runtime indexes alone
do not prove disjointness. Its Item is independent of this invocation's self loan. The complete
[row-store cursor and caller](specimens/row-store/README.md) require this through
generic Iterator-only wrappers, not just a direct concrete next call. Dispose the
iterator and continue using its first two references; the backing owner must remain
borrowed until those actual retainers end. Borrowed iterator cleanup destroys no
referent element.

The cursor takes its ready exclusive slice reference out of the remainder slot,
uses split_at_mut and head.get_mut, and reinstalls only the disjoint tail.
Equivalent indexing and a free helper with the explicitly long output preserve
that data origin. Suspended plain references may undergo implicit cleanup;
acquiring the head or old whole reference while its child is needed rejects.
Splitting through continuing stored-reference access instead retains that actual
storage lease. No method or free helper lengthens an incoming short reborrow.
Checked separation includes empty endpoints and logical zero-sized elements;
unequal dynamic indexes or numeric addresses are not the proof.

A buffer-reusing lender must instead keep each result tied to that invocation.
The following generic filter is an accepted relationship, including cleanup of
non-Copy rejected items:

```vero
trait Piece {
    fn is_empty(self: ref Self) -> bool
}
trait PieceSource {
    type Item[origin a]: Piece where Self: origin a
    fn next[origin a](self: mut[a] Self) -> Option[Self.Item[origin a]]
}
fn nonempty[origin s, S: PieceSource](source: mut[s] S)
    -> Option[S.Item[origin s]] {
    while let Some(item) = source.next() {
        if not item.is_empty() { return Some(item) }
    }

    None
}
```

A concrete implementation borrowing nonstatic external storage must satisfy this
interface without being forced to static. Rejected complete cleanup leaves no
receiver-dependent retainer before retry; any legitimate independent data publication
keeps its actual loan. The accepted branch transfers the actual opaque Item[origin s],
after inspection loans end, without shorten/widen covariance. A count-only loop or
concrete Frame cannot establish this generic contract. Calling next while a retained
result still borrows reusable storage rejects. Preserve the full Self: origin a domain;
coincident call origins do not establish an inverse bound or family covariance.

### Selection and lazy adapters

The [complete iterable algorithms and callers](specimens/stdlib/README.md#iterator-adapters-and-lending-selection)
combine lazy map/filter with first-match selection. All ordinary adapters/selectors
acquire iterator instances by value; mut I forwarding retains the caller's cursor
without a second API. A complete owning pipeline needs no writable temporary solely
for its terminal selector. Dispose its adapters inside that selector, then use a
selected mut element and resume a retained cursor, keeping two disjoint results.
A direct next through an immutable mut I binding must not require a writable metadata
slot merely because forwarding exists. Generic bodies still resolve under their
written bounds before substitution.

For custom-Drop items, return an actual selected owner or an actual owner in E.
An owned source and callback must finish cleanup before delivery while protecting
that value. The source's observing hook and callback guard each report one drop
while the returned item's count is still zero, on success and error. Passing mut I
instead preserves the remainder: its source hook stays at zero until caller disposal,
even while an error item survives and next yields another owner. Rejected, retained,
and unrequested tail owners each drop once; tail disposal must not invoke map.
Direct Copy Count input leaves the original position unchanged; mut advances that
same cursor. Do not read a parent counter while any retainer could still borrow it.

The numeric report's [`visit_lending`](specimens/numeric-report/application/lending.vro)
acquires `mut L` as its loop source. The forwarding implementation yields precisely
`L.Item[origin call]` for each fresh borrow; an item retaining that borrow blocks the
next call just as it does on `L` directly. Ending the loop on a callback error drops
the forwarding descriptor, not the caller's lender. The caller may resume the
same lender once the exclusive access has ended.

The lending selector returns a non-Copy invariant family item after rejecting and
completely cleaning earlier candidates. Its short-lived predicate/configuration can
end before that result; the source cannot. Preserve the predicate's fresh-family
L: origin call domain. Reject a mutable predicate that stores a new source view on false;
cleanup of the original candidate does not end that retained loan. Predicate error
returns the actual cause and candidate. A caller can copy independent shared data
from that item and keep reuse blocked after candidate/predicate cleanup. It must
not borrow the candidate's local slot. Conversely, inspection of an exclusive-inner
Loan through ref Loan cannot export its longer data origin through that short storage
borrow. Reject source reuse/destruction before the selected item/error's last use,
local-slot escape, family shorten/widen, and unconditional/static domain shortcuts.
The existing PieceSource case separately requires its associated Piece bound.

### Lending conversion and collection

The [collection recovery caller](specimens/streaming-pipeline/README.md#collection-recovery-policy)
borrows its producer rather than returning an owned source beside a source-borrowing
candidate. Decode/copy failure carries the actual Item[origin s] and cause. Preserve
that invariant family, source loan and candidate through insertion-environment cleanup;
no Copy/static bound, local-slot view or reconstructed frame qualifies this outcome.
Lexical recovery must not eagerly acquire an item still borrowed by decode success.

On the malformed second frame, require WrongLength, one inserted prefix row 10,
callback guard count 1 and insertion calls 1 while the candidate survives. Do not
inspect/reenter the whole source until disposing that candidate. Then continue only
the tail, yielding owned rows 10/30 with frame counts 2 before and 3 after continuation.

On insertion refusal instead, consume Insert and recover actual independent row 20.
No candidate payload remains; source access is permitted while the row survives.
Edit it to 21, transfer the existing List out of its policy wrapper, reserve two
outer places, insert it and continue to row 30. Require values/payloads 10/21/30 even
after recycled scratch is overwritten. The callback takes a closed owned Row, not
a fresh lending-family input; its generic E retains only what that callback promises.
No rollback or implicit recovery of owned F is required.

Outer reservation does not cover later payload-copy allocation. Inject that native
refusal before claiming Own qualification: preserve the current candidate and target
prefix, and retry copying the same frame or explicitly abandon it. Deterministic
Parse/Policy paths and reference schedules do not qualify this branch. Read errors
carry no candidate and no protocol retry promise, even when source access is ready.

## No-data results and declaration boundaries

An omitted result on an ordinary declaration fixes void before body checking.
The same omission on an implementation method inherits the selected requirement,
including a meaningful result. This accepted-design program must exit zero:

```vero
trait Step {
    fn step(self: ref Self) -> i64
    fn reset(self: mut Self)
}
struct Counter { count: i64 }
impl Step for Counter {
    fn step(self) { self.count }
    fn reset(self) { self.count = 0 }
}
fn action() {}
fn main() -> i64 {
    let run: fnptr() -> void = action
    run()
    var counter = Counter { count: 7 }
    let first = counter.step()
    counter.reset()
    if first == 7 and counter.step() == 0 { 0 } else { 1 }
}
```

Replacing action's body with an i64 tail or return must reject rather than infer
an i64 interface from the body or a caller. Giving reset a meaningful result
must reject its requirement. Explicit `-> void` on step must reject, not inherit
i64; formatting must preserve that annotation and the resulting rejection.
Void and `()` are one zero-sized Copy type in generic arguments, references and
Results. A `fnptr(void) -> void` still takes exactly one argument, not zero, and
void cannot satisfy never. The runnable imported
[void fixture](../tests/fixtures/void/main.vro) combines the supported function,
method, Drop, pointer, generic-container and interrupted-preparation cases.
It does not qualify general trait signature inheritance in the program above.

## Generic inference and declared defaults

```vero
struct Basic {}
struct Other {}

fn defaulted[T = i64](value: T) -> T { value }
fn identity[T](value: T) -> T { value }
fn policy[T, P = Basic](value: T) -> T { value }

struct Packet[T, const N: int = 2] { pub data: Array[T, N] }

fn inference_demo() -> (i64, u8, u8) {
    let fixed = defaulted(7)
    let pending = defaulted[](7)
    let byte: u8 = pending
    let pointer: fnptr(u8) -> u8 = defaulted
    (fixed, byte, pointer(byte))
}
```

Expected: (7, 7, 7), with one type per binding. The tuple result supplies the first
i64 context; the later byte annotation and pointer contract supply u8 before any
fallback. They resolve holes, not retype bindings. With `byte: u8`:

| Application | Expected outcome |
|---|---|
| `defaulted(byte)` / `defaulted[](byte)` / `defaulted[_](byte)` | Infer T = u8 before the unused i64 default |
| `defaulted[u8](byte)` | Explicitly fix T = u8 |
| `defaulted[i64](byte)` | Reject: a typed u8 does not implicitly convert to i64 |
| `identity(byte)` / `identity[](byte)` | Infer the required T as u8 |
| `policy(byte)` / `policy[u8](byte)` / `policy[u8, _](byte)` | Infer/supply T and fall back to Basic for P |
| `policy[_, Other](byte)` | Infer T, explicitly fix Other |

The complete [error-composition caller](specimens/error-composition/main.vro) forwards
an arbitrary affine T through offer's i64 default, returns its actual refused owner
and retries it. Its ticket is live on return and drops once after deliberate disposal.
No Copy/static bound or explicit inference escape is permitted as a workaround.
Conversely `fn duplicate[T = i64](value: T) -> (T, T) { (value, value) }` rejects
without Copy evidence: a default supplies no facts to the symbolic body.

An absent, empty or partial Packet constructor infers T and N from its array field.
Both `Packet { data: [byte; 4] }` and `Packet[u8] { data: [byte; 4] }` select N=4,
not its unused default 2; `Packet[u8,2]` rejects that initializer. Local annotations
may infer required arguments, but named `fn bad(value: Packet) -> void` and
`fn bad(value: Packet[_]) -> void` cannot outsource their T to a body/caller.
A default U=T constrains U only when U is otherwise unbound; a typed independent U
does not acquire that equality. A selected dependency that remains unresolved
diagnoses rather than repeatedly installing the same fallback.

For a declaration with two origins followed by T, a value application containing
only its first explicit origin may infer the unwritten suffix. Writing that first
origin and then a type without an intervening `origin _` rejects the wrong kind;
mapping cannot skip an interior origin. Named fields/aliases/implementation heads
still cannot invent origin relationships.

### Fallback arbitration and newly exposed context

```vero
fn wide[T = i64](value: T) -> T { value }
fn narrow[T = u8](value: T) -> T { value }

fn conflicting_defaults() -> void {
    let number = 1
    let _ = wide(number)
    let _ = narrow(number)
}
```

Reject the incompatible i64/u8 defaults on one unresolved numeric root in either
call order. The same pair with an independently annotated u64 number accepts:
both defaults are unused. A single narrow(300) rejects the selected u8's range;
it does not retry int. Generic defaults precede numeric literal defaults.

```vero
fn keep[T = Option[i64]](value: T) -> T { value }

fn partial_shape() -> void {
    let saved = keep(Option.None)
    let _ = saved
}
```

Reject the unresolved element type. T is already the determined structure Option[X],
not an unbound root; the whole default cannot act as a matching template to fill X.
Likewise a rigid outer T or associated projection is not an inference hole, and an
unconstrained Result error cannot become never merely to complete an application.

The complete contextual_defaults driver also separates two staging paths.
Direct `keep(.Item(number))` rejects: the outer keep default Mark[i64] cannot
supply the nominal case identity. The explicit `let item: Mark[i64] = .Item(number)`
fixes that identity and the scalar payload snapshots 7; writing number to 8 afterward
is legal. Changing that typed payload to `ref number` rejects. In
`keep(Mark.Item(ref number))`, the independently qualified constructor supplies
its identity immediately and infers a reference payload before fallback; that
descriptor observes 8 and must retain its real loan. Moving the write after this
second construction while retaining its result must reject. Do not reopen its
descriptor instantiation or apply a nominal default again. Without independent
type context, the separate `Mark.Item(1)` must show T=i64 in its checked application;
the numeric value alone does not establish fallback. An independent Mark[i64]
annotation must make either constructor spelling use the same scalar input contract.
A cached unapplied keep function item preserves its E binder, so its separate calls
can select both instantiations. A monomorphic fnptr projection instead fixes E.

Static function-item contexts preserve declared binders: let apply = defaulted may
accept separate u8/u64 calls without rechecking the definition. Ordinary bindings
still have one type; this is not arbitrary let-generalization. A monomorphic expected
fnptr projects one instantiation and rejects incompatible u8/u64 calls. That pointer
has no declaration binders to specialize with brackets.
A declaration-origin-generic borrowing function may still supply a compatible
higher-ranked pointer; fixing identity to one reference type cannot manufacture
that quantification. Exact Self comes from a method's receiver contract, never
reverse normalization of Output. Qualified trait values infer their arguments
before defaults, but dot lookup with multiple receiver-matching instances still
requires qualification. All forms retain frozen Copy-or-Move acquisition and readiness.

A generic literal follows the same check-once contract, not a named-function
privilege: let preserve = for[T] fn(value: T) -> T { value } admits independent
u8/u64 calls. An ordinary monomorphic literal without declared/expected universal
binders cannot acquire polymorphism merely from conflicting calls. Captures are
constructed outside invocation binders and preserve their actual types and loans.

## Default preparation, callable shapes and everyday output

The [complete application](specimens/numeric-report/application/README.md) owns the
report, counter, producer-result and cache observations, including exact cleanup
traces. Those programs join declaration-owned defaults, full-arity callable forwarding,
public result-family equality and guarded Copy with actual affine owners. Reuse their
expected outcomes rather than maintaining a second installation narrative here.

The [configured report flow](specimens/numeric-report/application/README.md#loading-computation-and-output-are-separate-operations)
also separates actual computation from writing and completion. Replacing output of
the computed Summary with a path/threshold report must not silently reparse or rerun
policy. Construction refusal must not run installation policy or replace continuing
state; output/completion failure must preserve only the owners its typed error
promises. The guide owns the combined traces, including no output on summary failure.

Distinct interface negatives remain required: a compatible signature does not prove
producer-family equality; hidden duplicable captures do not publish Copy; an
input-Copy-only producer does not cover affine inputs; and an unlisted receiver-origin
dependency cannot implement a family with no receiver-origin index. Access through
a borrowed callback must retain its real frame and descriptor leases. A mut-Self call does not publicly certify
release of earlier dependencies. No Copy/static/environment-boxing workaround may
replace the required program.

Complete-output queries require applied invocation type/const binders even when
those binders do not affect the result. The [distinct query controls](#fully-applied-query-controls)
include a rigid outer T, which applies a binder rather than leaving it unresolved.
Known-invalid applications, alias/phantom requirements and result-relevant origins
still reject. Empty domains, recursive goals and implementation search cannot
manufacture equality or a hidden output bound. Public labels and full arity select
one interface before solving holes; access failure cannot retry a different one.

Required default-region outcomes, under
[Core's ordered rules](core-design.md#value-defaults-and-call-shape-contracts):

- A default ref Owner = ref Owner { ... } remains usable through the body. A later
  parameter with Drop borrowing it ends before that backing Owner.
- A later default auxiliary Watch may copy an earlier shared descriptor of
  default-local backing. Its cleanup ends before that earlier backing owner;
  preserve per-parameter interleaving, not all auxiliaries first or last. An
  invocation-lived Watch borrowing an earlier owned parameter instead rejects
  the declaration: cleanup order cannot restore its promised body-entry access.
- forward(first:Bytes, second:Bytes=first) rejects: moving first into second leaves
  the promised first slot unavailable at full-arity body entry. Use a separate
  forwarding operation or a valid borrowed second input, not a body-use heuristic.
- Moving a later borrowing carrier into earlier parameter storage rejects if its
  destructor would run after the later default's backing owner. Moving a carrier
  does not move its backing auxiliary region.
- A refusing initializer preserves completed effects and available actual inputs.
  Already supplied later owners still clean up; later omitted initializers never
  run. Default-local backing still borrowed by cleanup cannot move out.
- A returned view of default-local backing rejects even if discarded by the caller;
  an externally borrowed source may supply a returned external view. Nested explicit
  blocks and short boolean/guard regions are not hoisted into the root default region.
  Match support belongs to its containing region, including an invocation-duration
  root default: it may support that default argument through the invocation, not a
  returned view after the argument/default backing is destroyed.
- Written arguments evaluate before default prologue work, including named operands
  out of declaration order. Direct exclusive reservations activate before defaults.
  Supplied arguments preserve the one declared return schema and receiver access;
  ordinary type instantiation can still determine a different T or writer error.
- A checked canonical declaration identity retains its defaults through exact-item
  bindings, fields, tuples, identity helpers and static application. Concrete nominal
  call syntax and its public call method select the same initializer. Abstract
  bounds, pointers and opaque interfaces remain full-arity; specialization or
  runtime target selection cannot recover defaults. Anonymous literals declare none.
  The application's [default callers](specimens/numeric-report/application/README.md#canonical-defaults-and-full-arity-projections)
  own complete transport, effect and prologue-refusal observations.

Typed-default applicability must compose with those same rules:

- default_identity[T](value:T=7u8) selects u8 on omission and the actual supplied
  type otherwise. A generic fallback T=u64 cannot override the omitted value's u8
  constraint; direct Array matching similarly precedes a const-length fallback.
- Explicit default_identity[u64]() rejects. A desired result/error cannot retarget
  a fixed default or reverse-infer a writer from its associated Error.
- Shared type binders do not require a type join: incompatible omitted defaults
  reject jointly. A typed earlier u8 cannot satisfy a later omitted i64 default.
  Supplying that later slot activates neither its initializer nor its constraints.
- Each default is checked under only its own matching equalities. A second default
  cannot use the first's W=Stdout fact to propagate IoError into arbitrary W.Error.
- A selected default must independently satisfy the affected public bounds:
  W:Write does not itself certify a non-Write default type. Missing Copy evidence
  cannot become an inferred omission-only requirement.
- Full bodies cannot copy unknown T merely because one omitted path selects u8.
  Existing earlier-parameter readiness and default-local-backing escape rejections
  still apply. A handle to process-owned storage is not a static borrow of its
  invocation-local descriptor slot.
- Exact-item transport retains default applicability; full-arity pointers and
  abstract bounds do not activate it. Fully applied invocation-result queries do
  not execute or select omitted initializers or expose default-type reflection.
- Changing an initializer's u8 default to u64 changes inspect/API applicability
  facts even with an unchanged written T parameter. Source-less clients require
  its checked implementation as well as that interface metadata.

The application default_type_inference and default_factory_effects controls own
complete selected-type, supplied-affine-owner, factory/refusal and cleanup traces.
Their supplied path must not run the default factory, even when that factory would
refuse. Returning an ordinary state/error does not erase its actual dependencies.

Printing uses ordinary mapped shared-reference packs. Affine reports and managed
Text stay caller-owned without per-argument ref; presentation does not acquire a
managed claim merely to read it. Empty print writes a newline; sep/end have concrete
TextView defaults. print returns Result; print_or_exit is the explicitly fatal
convenience. Both select stdout through the ordinary to default; an explicit
Write-only sink keeps its actual error type and constructs no stdout handle.
Written operands finish before rendering, but earlier shared inputs already
constrain later writes. There is no print-only borrowing or implicit error lifting.
The [Write-only workflow](specimens/numeric-report/application/workflow.vro) renders
the same Summary through a generic forwarding helper into a sink with no Output
implementation. Neither printing operation has a flush flag; flushing is an explicit
Output operation. Requiring Output of that nonflushing helper, or adding an
unconditional flush, breaks this control. Qualifying io.Output.flush selects the
public trait operation without relying on a module import to activate its methods.

Recoverable output retains the actual writer error and computed Summary. A partial
write's local progress is not a whole-message cursor; rerendering can duplicate bytes.
Normal hosted exit flushes stdout then stderr after main/error cleanup; both are
attempted on ordinary refusal. Late failure changes zero to one and preserves an
already nonzero status. Traps acquire no flush/unwind promise. Display accepts valid
text fragments; allocation refusal must not leave invalid Text, while byte IO failure
may accept a prefix inside a scalar. Stored interpolation owns a snapshot, releases
source loans, renders fields left-to-right with per-field cleanup, and may allocate.
If formatting the first field in `f"{first()}{second()}"` refuses, `second()` does not
run. In `print(first(), second(), sep: "")`, both arguments are prepared before
any formatting; refusal from the writer can also leave a visible prefix. The
[`print_count` route](specimens/numeric-report/application/calls.vro) needs no owned
snapshot, unlike the resumable text report. These are distinct contracts, not
interchangeable lowerings.

Range controls include inverted ascending bounds (empty), inclusive primitive maximum
(no maximum+1), a full-domain traversal without an int-sized exact-length promise,
negative/boundary slicing and explicit reversal. For over a lender uses the public
protocol and retains actual loans; a surviving child can reject the next iteration.

## Closures and opaque adapters

The [standalone closure API program](specimens/closures/README.md) combines local,
returned, stateful, consuming and lending callbacks. It is design-only, not
frontend/native qualification. The examples below isolate its contracts and
additional adaptation risks.

```vero
fn above(limit: i64) -> opaque fn(value: i64) -> bool {
    fn [limit](value) { value > limit }
}

fn once[T](value: T) -> opaque[T] consume fn() -> T {
    fn [value]() -> T { value }
}

fn viewer(data: Bytes) -> opaque fn() -> ByteView {
    fn [data]() -> ByteView { data.view() }
}

fn counter(start: int) -> opaque mut fn() -> int {
    fn [var start]() -> int {
        start = start + 1
        start
    }
}

fn lending_counter(start: i64) -> opaque mut fn() -> ref i64 {
    fn [var start]() -> ref i64 {
        start = start + 1
        ref start
    }
}

fn tick[F](counter: mut F) -> ref i64
where F: mut fn() -> ref i64 {
    counter()
}

fn take[T, F](callback: F) -> T
where F: consume fn() -> T {
    callback()
}

fn forward_counter[T, C, O](counter: mut C, once: O) -> (i64, T)
where C: mut fn() -> ref i64,
      O: consume fn() -> T {
    let first = deref tick(mut deref counter)
    let second = deref tick(mut deref counter)
    (first + second, take(once))
}

fn demo() -> (i64, i64) {
    var count = lending_counter(0)
    forward_counter(mut count, once(42))
}

fn invoke_twice[F](var callback: F) -> (int, int)
where F: mut fn() -> int {
    (callback(), callback())
}

fn forward_borrowed[F](callback: mut F) -> (int, int)
where F: mut fn() -> int {
    invoke_twice(mut deref callback)
}

fn borrowed_counter_demo() -> (int, int, int) {
    var next = counter(0)
    let (first, second) = forward_borrowed(mut next)
    (first, second, next())
}
```

Expected: explicit scalar snapshot, owned unknown-T capture, actual-environment
lending, and repeated writable capture all work without heap promotion. Dropping an
uncalled once environment runs T's real cleanup. Consuming invocation cannot lend
its destroyed buffer. Ownership construction and invocation access are independent:
a plain fn body infers shared/exclusive/owning invocation from capture operations,
while construction independently duplicates or transfers its selected captures.
Body demand cannot silently substitute a borrow or make an inferred owned slot writable.

Expected demo result: (3, 42); borrowed_counter_demo returns (1, 2, 3).
The latter fixes F to an exclusive reference at invoke_twice's boundary: callable
bound satisfaction must forward through that reference, not just special-case the
surface call expression. The descriptor is acquired by value; its cleanup does not
destroy next's environment. Passing ref next instead rejects exclusive invocation.
Passing an owned affine counter deliberately transfers it and changes its destruction
point. Copy function pointers can instead be supplied directly, without caller var
slots. Generic forwarding uses only the published contracts.
The two tick calls explicitly reborrow the counter descriptor. Copying the first
i64 before the second call permits reuse; keeping the first returned reference
needed across the second exclusive call rejects. If a helper owns a local
`var view: mut[data] C` for a lending callable C, returning tick(mut view) for
data must also reject:
the reference-callable subject's environment is that local descriptor slot. Its
lending result cannot shed the real outer lease merely because C lives longer. A nominal public inherent call
method with the same receiver/result contract supplies the same bound. An explicit
self freezes a literal's receiver; mut fn is a bound, not a literal prefix.
`consume fn(self: Env)` rejects duplicate invocation-access declarations.

Omitting above's capture list borrows the dying parameter and rejects its escape;
explicit [limit] or [..] selects the owned scalar snapshot. A local predicate without
a list borrows its required path rather than silently snapshotting it.
The standalone local_predicate explicitly uses [..] to snapshot its whole array before deferred
indexing: changing the caller's third element to zero must not change that callback. [var x] permits writable owned
storage even from an immutable source binding, but modification also requires
exclusive or owning invocation. A plain fn infers invocation access from checked capture operations, including
ownership when it must move an owned affine capture. Consume fn forces owning
invocation and cleanup even when the body only reads its captures. Exclusive/owning invocation alone
cannot reassign immutable [x], and owning invocation cannot move out a borrowed
capture. An explicit empty list rejects any free runtime capture. A single final `..`
instead admits remaining ordinary value-acquired free-place captures, including with no
explicit entries. Removing the last override leaves valid `fn[..]`, not `fn[]`.

The standalone capture_initializers must observe sequence 12 and captured values
(1,12), then (1,7) in its name-resolution control: a later initializer reads the
enclosing first, not the new capture alias. Distinct names may copy the same source;
repeating an affine transfer rejects. A field initializer follows ordinary partial
move and custom-Drop restrictions. Initializer effects run even for a zero-call
helper, at the selected argument's normal position; later arguments see those
effects and ordinary capture loans. An initializer's failing propagation targets the
constructing scope, not the deferred callback. Refactoring acquisition into an
earlier let is not effect-equivalent when intervening arguments have effects.
The explicit `for[origin call] fn[...]` case constructs its ticket once, then accepts
views of two separately scoped arrays. It must not reconstruct the environment on
each invocation or retain either input beyond its call. Fresh invocation origins
are outside initializer scope; an initializer annotation using origin call rejects when
no outer origin of that name exists. If an enclosing origin has the same spelling,
the initializer resolves that outer identity while parameters/body resolve the
fresh invocation identity. Invocation-domain predicates likewise remain local;
they cannot become unconditional assumptions of the constructor or enclosing helper.

The mixed capture_remainder driver duplicates the shared pointer descriptor after
its explicit initializer retargets it to second. Rebinding and moving away the
outer descriptor permits changing first.end to 1, while the callback still reads
second.end=7. This copies a reference, not its referent or a borrowed pointer slot.
Its explicit unused guard drops once. An exclusive descriptor instead transfers;
borrowing descriptor storage retains its actual slot lease and cannot authorize
replacement while a child still needs that storage.

The iterator borrowed_chain uses `fn[mut calls, ..]` to count three filter candidates and
snapshot only settings.minimum; changing settings.unrelated to 9 remains legal, and
the accepted actual 7 is written to 70. The explicit calls binding must not also be
inferred as a conflicting shared capture. Replacing it with an unlisted write under
`fn[..]` rejects: the inferred scalar slot is immutable. Acquiring an existing
exclusive descriptor is a different case; it transfers that capability rather
than inventing an exclusive borrow of the outer binding. Omitting the
marker rejects unlisted free runtime uses. An explicit whole `[ref settings]` remains
a whole borrow even if only minimum is read. Aliasing an owned data transfer to
another name cannot make the moved outer data available to the remainder; reject
at capture construction, without redirecting its use into the new owned slot.
Reject a nonfinal or repeated `..`. Initializer failure cleans completed captures
and applicable temporaries before leaving; no remainder is constructed or effect
rolled back. Existing unused-owned and zero-invocation cleanup requirements remain.

A Copy environment lending through either receiver spelling borrows its actual
slot, never a temporary snapshot. A named origin-generic function can supply a compatible pointer/
callback; an explicitly fixed-origin instance cannot become universal afterward.
Omitted callable input origins are independent invocation binders, not captured
origins or an implicit correlation. Keep published labels when abbreviating bounds.

### Borrowed descriptor capture controls

The [complete descriptor callback](specimens/closures/README.md) exercises a joined
unique-immutable capture and a disjoint writable field capture. Its exact observations
belong to that guide. These separate negative modules, with their helpers, must
reject for the named access/lifetime conflict, not unsupported syntax:

```vero
fn bump(mut value: int) { value += 1 }
fn needs_metadata(mut slot: mut int) {}

fn metadata_write() {
    var value: int = 0
    let parent = mut value
    var callback = fn() { needs_metadata(mut parent) }
    callback()
}

fn shared_shell(parent: ref mut int) {
    var callback = fn() { bump(mut deref deref parent) }
    callback()
}

fn escape_descriptor[origin data](parent: mut[data] int)
    -> opaque[origin data] mut fn() -> void {
    fn() { bump(mut deref parent) }
}

fn retained_child() {
    var value: int = 0
    let parent = mut value
    var lend = fn() -> mut int { mut deref parent }
    let first = lend()
    let second = lend()
    let _ = (deref first, deref second)
}
```

metadata_write cannot make the immutable descriptor slot writable, even when the
callee's private body is harmless. shared_shell cannot recover authority across its
shared shell. escape_descriptor retains its actual parameter-storage lease, not just
the longer data origin. An explicit owned descriptor or valid target capture is a
different plan, not escape-driven fallback. retained_child cannot invoke the same
environment exclusively while the first result remains needed, including after its
carrier transfers that result into another owner.

Unique-immutable capture also must not make the environment Copy, permit moving an
affine descriptor out of borrowed capture storage, or change explicit [parent],
[move parent], borrowed-target entries and [..] into inferred borrowing. Inferred
captures acquire after explicit initializers and do not reserve. Genuinely disjoint
source regions may coexist; different field names or equal origin labels alone do
not establish disjoint referents.

### Whole-environment retry

The standalone admitted/admission_retry pair rejects a two-byte job at budget zero
by returning its actual anonymous environment, then accepts the same job at budget
two. It retains an affine captured work callback with a Drop guard across refusal.
After success, the count is two and the guard's parent drop counter is one; do not
read that parent while the pending environment still retains its exclusive loan.

This case uses an explicit owning self because the body returns the whole callback.
An ordinary consume fn needs no receiver binding when it only extracts captures or
runs cleanup. Captured bindings and self refer to one owner: after transferring
work or data, acquiring the incomplete self rejects. Refusal must not clone,
rebuild a new literal type, invoke work, or discard its original captures.
Returning the environment in Result does not require allocation.

### Callback scope and resource composition

[scoped.vro](specimens/closures/scoped/lib.vro) uses ordinary nested callbacks for
scratch/output composition. Success writes AB, flushes once and returns the actual
receipt. Body refusal discards pending A and drops the receipt; completion refusal
has already written AB, drops produced U and returns the actual failed buffer.
Parent storage/counters are read only after relevant owners and loans end. Fixed
U/E cannot retain the fresh scratch loan. These are design-only memory-writer
outcomes, not OS release or native qualification.

A literal is constructed at its ordinary argument position. Captures acquire values
or explicitly borrow, while body uses determine environment invocation access.
The skip case never invokes the consuming body but destroys its receipt once.
repeat returns snapshots 1,2 from one mutable callback. twice_owned requires Copy
and invokes two acquired copies of an empty consuming environment; its caller can
then force-move the original for a final call. Reuse after that move rejects.
An affine receipt callback cannot satisfy the Copy bound. For a cleanup-order
mutation of `skipped`, let two independent owned guards append `A` and `B`,
respectively, on destruction. Construct them in that order, then add a third
initializer that can refuse. Both skip and interrupted construction log `BA`.
If a consuming invocation returns the actual `A` guard, only `B` drops inside
that invocation. A record captured as one guard still drops its fields in declaration
order.

A callback return or ? targets that callback's WorkError result; the outer helper
then wraps OutputError. Neither lexical Result recovery nor visual nesting adds
nonlocal return. There is no use-fn remainder surface or callback-slot marker grammar.
Name the helper result to continue afterward in the caller. Retaining scratch,
breaking to an outer loop, acquiring an affine capture also needed by a later
argument, or writing an inferred immutable scalar capture rejects. Explicit
mut-target capture is not acquisition of its affine referent.

### Receiver-result defaults and refactoring

With no nonstatic expanded input candidates, shared/exclusive callables default omitted
result origins to their existing fresh receiver origin. Apply this in callable
bounds, opaque bounds and literals without a contextual relationship, including
through written wrappers and transparent aliases. Do not infer private result fields. A
standalone function-pointer type has no environment and gets no such default.

Qualify `viewer` and `lending_counter` through `ref F`/`mut F` helpers, not only direct
calls. The shared viewer's result retains its actual callback borrow; the counter's
retained reference prevents another exclusive call until its last use. A helper
owning a callback cannot return a receiver-lent value beyond environment destruction.
A consuming adaptation must likewise reject exporting that loan, even for a Copy
environment; an explicit external-data result may permit the adaptation instead.

A captured shared view explicitly returning `ByteView[origin data]` remains independent
of callback metadata and can outlive it while its backing survives. Without a
contextual relationship, an omitted result origin promises the conservative receiver
relationship, not body-derived provenance. Captured origins are never freshened.

In the standalone external_view and external_labeled, both wholly omitted types and
written ByteView annotations take their omitted origins from the expected callable
interface. Adding annotations must preserve fixed origin data and label/result correlation.
The bounded_viewer literal similarly receives its receiver/result relationship from
the public factory bound despite an unrelated Limits borrow. Explicit conflicting
origins still reject; context cannot overwrite them, narrow a fresh binder's domain,
or make a captured data origin universal. Repeat through transparent aliases and a
generic fresh `fn(item: ref T) -> ref T` forwarding contract. Keep distinct input binders
distinct unless the public interface correlates them. No expected interface may be
manufactured from the body's returned provenance.

A scalar argument such as `end: int` or a static label does not disable the
receiver default. The standalone labeled_viewer/peek_labeled pair must retain the
actual owned buffer through the returned view, not infer static backing from the
label. Without an expected relationship, adding `limits: ref Limits` disables it:
ordinary selection chooses that input origin for an otherwise unannotated view
result. An owned-buffer body generally rejects that contract. If several explicit inputs are ambiguous, reject rather than
retrying with the receiver. Preserve the intended relationship with an explicit
receiver and named result origin, not a favorable body or same-type heuristic.
The standalone `bounded_viewer`/`peek_bounded` pair writes that relationship and
returns a view past its temporary Limits while the owning callback stays alive.

Defaulted output bounds remain obligations. An erased alias or phantom nominal
requiring its output origin to be static must not turn the receiver's fresh origin
into a static assumption or narrow the callable's domain. An exclusive callback
returning `mut ByteView` defaults both omissions to its receiver; if the stored
view has a different fixed data origin, invariance still requires writing it:
`mut ByteView[origin data]`. The receiver default does not invent a correlation.

For a known covariant borrowed Record and a bool result, compare tied and independent
record-slot/data signatures in both directions. Do the same for mut Stats and
ref Config with void output and no borrowing fields. A public signature-adaptation
proof must work through generic forwarding as through function values; an explicit
forwarding lambda's success alone is not that evidence. Do not generalize this result
to mut referent types containing invariant origins or an opaque Item family.

General opaque return tests also cover a noncallable adapter and an opaque leaf in
Result. Each position keeps one concrete hidden type; two closure literals do not
unify by signature. Dependency permission, validity, Copy exposure, and variance are
distinct. Fixed captured origins cannot turn into fresh invocation binders.

### Trait factory boundaries

The [factory library](specimens/closures/factory/lib.vro) and
[separate generic consumer](specimens/closures/factory_calls/lib.vro) require anonymous
trait-method outputs, not a concrete-return refinement or private body privilege.
Probe threshold 4 at 3/4 and interval [4,8) at 3/7: both yield false/true. The
inherited both[G] conjunction accepts 4 and 5, not 3 or 6. Its two captured outputs
need no Copy bound. The inherited borrowed factory preserves a live shared Self
reference; the caller may change the threshold to 8 after disposing the selector,
then observe rejection at 7 and acceptance at 8. Predicate stays reference-only;
SelectorFactory's owning Self positions impose its separate Sized requirement.

Required controls:

- Branching between two calls to the same implementation and applied arguments
  accepts, even with different runtime limits. Mixing threshold and interval outputs
  rejects distinct identities, not different call signatures. Different closure
  literals on producing paths inside one implementation also reject.
- The method-generic G indexes both's result family; changing G cannot be erased
  merely because the visible call signature stays the same. Invocation-origin
  arguments substitute normally, without fresh hidden identities per call.
- Threshold explicitly publishes Copy on make; a selected concrete call may use it.
  Moving an Interval output then reusing it rejects despite private scalar captures.
  The same reuse in generic F:SelectorFactory rejects: the trait promises only fn.
  An inherited default cannot acquire extra public Copy from its body.
- Mutating or destroying the borrowed source while its selector is still needed
  rejects for the retained loan. Escaping it beyond that source rejects. Copying its
  shared input descriptor must neither borrow the dead parameter slot nor erase any
  real inherited ancestry.
- Widening an implementation's dependency permissions, requiring static in place of
  its declared receiver domain, or adding a stronger input bound rejects. A hidden
  non-Copy capture cannot satisfy an explicit Copy output promise. Narrower dependency
  permissions and stronger checked published outputs may conform; generic clients
  still use the requirement's contract. Unknown-Self projections stay invariant.
- An implementation's corresponding opaque position belongs to the requirement's
  family, not an unrelated free-function identity. Replacing it by a concrete return
  annotation must not expose its representation. Recursive family normalization
  cannot prove an otherwise unsupported hidden type or obligation.

### Public result families and applied origins

The consumer's Made[F] names the existing make result. Saved retains an Interval
predicate; generic fork requires Made[F]:Copy and returns two owned Threshold
copies. Passing Interval to fork rejects for missing public Copy, not inaccessible
spelling or a private-body decision. combine_exact names both[G]'s existing output;
repeated applied calls do not mint identities. Projection of a whole Result with
opaque leaves must preserve its shape and leaves, rather than accept only direct
opaque results.

The stored Live predicate retains the actual source borrow and ends before the
threshold mutation. FieldView explicitly applies ref[a] F to an unbound method
whose input/result origin is elided. Its result is ref[a] i64. View instead applies
self:ref[a] Env to a callable environment; HeldView must end before its Bytes owner.
Do not rerun the method's result elision against the declaration item's invocation
receiver. A bare method.Output with an unresolved result-relevant origin rejects;
method brackets cannot apply an origin slot the declaration never exposed.

The application's SnapshotMaker.call[origin a,T] returns opaque[T], so its checked
public identity H[SnapshotMaker,T] excludes the fresh receiver origin. snapshot_results
stores two callbacks created under different local maker scopes/configurations in
one scalar array. Construction snapshots the maker's scalar adjustment, not a
reference to its slot; thresholds 20 and 40+10 remain distinct runtime behavior
without becoming different types. The affine minimum also survives its local maker, but retains its own actual counter
loan and drops exactly once. Changing the return to opaque[origin a,T] publishes
H[a,T] and cannot implement Maker.Selection[T] when a varies independently.
Neither absent runtime borrowing nor covariance then proves H[a,T]=H[b,T]. A
separately declared origin-indexed named family can preserve that distinction;
it is not the same Maker contract.

Reject a hidden Stamp[origin a] phantom or callable typed-body/domain dependency
on a when a is unlisted, even with no stored reference. Reject an unlisted T in a
borrowed target, signature or phantom index. The borrowed Predicate factory lists
both origin view and Self: context identity alone does not authorize hidden Self
use. Reject an escaping factory-local borrow; permit an origin bound entirely inside
the returned callable's own invocation. Check every admissible assignment at the
same indices, not a static invocation excluded by the domain.

SnapshotMaker explicitly publishes `(T:Copy => Copy)` on its opaque result;
Maker.Selection[T] carries that guarantee through an unknown producer. Scalar
copying works without restricting affine inputs. Adding a non-Copy hidden capture invalidates the
promise; an unconditional Copy promise for an owned unknown T also rejects.
Unpromised hidden_selector remains non-Copy to clients even at u64. The guard is
proved against the representation under T:Copy, never by assuming its own public
consequent. A separate weaker named interface omitting that implication must not
recover it from eventual implementation selection. A different provider may return
a Copy callback even for affine T; there is no converse implication.

Metadata projection must execute no constructor, producer, default or destructor,
acquire no receiver, and grant no private construction/field rights. Equivalent
views preserve their checked call plan; input types or an expected result cannot
select an otherwise ambiguous plan. Reject unsupported cyclic equations rather
than prove their own bounds, and do not infer provider/input equality from equal
outputs. Origins carried in subject/index types, phantom validation requirements,
unknown-family invariance and actual cleanup remain intact. These controls specify
semantics, not execution, an allocation guarantee or a soundness proof.


### Named first-order family controls

These standalone design controls exercise the [family rules](core-design.md#traits-and-associated-families),
not compiler support. The domains are public requirements, not restrictions added
by an implementation:

```vero
trait Families {
    type View[origin a] where Self: origin a
    type Owned[T: Sized]: Sized
    type Block[T: Sized, const N: int]: Sized where Array[T, N]: Sized
}
struct FamilyProvider[origin data] { data: ByteView[origin data] }
impl[origin data] Families for FamilyProvider[origin data] {
    type View[origin a] = ByteView[origin a] where Self: origin a
    type Owned[T: Sized] = Option[T]
    type Block[T: Sized, const N: int] = Array[T, N] where Array[T, N]: Sized
}
```

- **Origin positive:** apply View[origin a] when the provider outlives a; a
  nonstatic provider need not support origin static. **Negative:** apply outside
  that domain, erase the retained view's backing loan, or add Self:origin static
  only in the implementation. Each rejects for a distinct validity/domain failure.
- **Type positive:** Owned[u64] normalizes to Option[u64], and Owned[CounterEntry]
  retains the actual affine element and its counter loan. **Negative:** apply
  Owned[Slice[u8]] or implement it as List[T] after removing Sized from the public
  domain. A family binder is not an owning position that silently supplies Sized.
  An implementation cannot add Copy or borrow-free requirements for its convenience.
- **Const positive:** Block[u8,2] normalizes to Array[u8,2]; Block[T,N] may remain
  symbolic with its public formation obligations. **Negative:** Block[u8,-1] and
  Block[u64,int.max] fail array length/extent formation. The Array[T,N]:Sized domain
  explicitly carries those obligations; it does not assert all int N are valid or
  introduce symbolic inequality syntax. Removing that public domain while keeping
  the array equation must reject the implementation's narrower domain.
- Fully apply every family head. Reject a constructor parameter, an unapplied
  Families.Owned argument, an arbitrary type function or reverse inference from
  equal outputs to equal inputs. Checked conforming defaults and equations
  substitute under rigid heads; cyclic or growing normalization must terminate
  with the shared limit diagnostic rather than prove itself.


### Fully applied query controls

```vero
fn query_discard[T](value: T) {}
fn query_const[const N: int]() {}
type DiscardAt[T: Sized] = type[query_discard as fn(value: T) -> _].Output
type ConstAt[const N: int] = type[query_const[N] as fn() -> _].Output
struct AppliedField {
    result: DiscardAt[u8],
    selected: type[make_selector as fn(minimum: u64) -> _].Output,
}
fn copy_applied(value: DirectSelection[u64]) -> (DirectSelection[u64], DirectSelection[u64])
where type[make_selector as fn(minimum: u64) -> _].Output: Copy {
    (value, value)
}
```

- **Positive:** DiscardAt[u8], DiscardAt[T] under rigid outer T:Sized, ConstAt[2]
  and ConstAt[N] under a rigid outer int const all name void. The invocation
  binders are applied in each, even when their arguments are symbolic. AppliedField
  stores void and an anonymous public output; copy_applied uses a fully applied
  query in a bound. The application's DirectSelection alias and Saved[F] retain
  ordinary fixed-T storage without requiring a universal producer.
- **Negative:** query_discard with fn(value:_)->_ and no independent type constraint,
  or query_const with no const application, rejects an unresolved invocation binder
  even though the output is void. A declared fallback may resolve a hole; an
  output-independence proof may not. Do not resurrect the old residual-uniform query.
- **Origin positive:** SnapshotMaker's fully type-applied query may leave its fresh
  receiver origin because opaque[T] is publicly structurally independent of it.
  FieldView and View above fix result-relevant origins. **Negative:** leave those
  origins unresolved, or change SnapshotMaker to opaque[origin a,T] and omit a.
  A phantom index counts even with identical layout and no stored reference.
- Query a function with an invalid applied Array length or unmet public bound:
  reject even if its output is void. Query a private constructor or ambiguous call
  shape: reject rather than using a desired output to select it. Whole Result
  outputs, fixed callback success shapes, canonical defaults and ordinary numeric
  fallback retain their existing contracts. No query executes an operation or
  strengthens opacity, Copy, cleanup or readiness.

### Capture places and helper boundaries

```vero
struct CaptureStats { sum: i64, limit: i64 }
struct CaptureContext { stats: CaptureStats, buffer: Array[u8, 1] }

fn read_sum(sum: ref i64) -> i64 { deref sum }
fn read_stats(stats: ref CaptureStats) -> i64 { stats.sum }
fn read_context(context: ref CaptureContext) -> i64 { context.stats.sum }

fn capture_parts() -> (i64, u8, i64) {
    var context = CaptureContext {
        stats: CaptureStats { sum: 42, limit: 0 }, buffer: [0]
    }
    let callback = fn[..]() { read_sum(ref context.stats.sum) }
    context.stats.sum = 100
    context.buffer[0] = 1
    context.stats.limit = 9
    (callback(), context.buffer[0], context.stats.limit)
}

fn borrowed_capture_parts() -> (i64, i64) {
    var context = CaptureContext {
        stats: CaptureStats { sum: 42, limit: 0 }, buffer: [0]
    }
    let callback = fn() { read_stats(context.stats) }
    context.buffer[0] = 1
    let first = callback()
    context.stats.sum = 100
    (first, context.stats.sum)
}

fn frozen_capture_target() -> (i64, i64) {
    let first = CaptureStats { sum: 7, limit: 0 }
    let second = CaptureStats { sum: 11, limit: 0 }
    var current = ref first
    let callback = fn[current]() { current.sum }
    current = ref second
    (callback(), current.sum)
}
```

Expected: capture_parts returns (42,1,9), even after the caller changes sum to 100.
The callback captures the owned scalar field's value, not a shared borrow of that
field. Reading it directly or passing ref to read_sum has the same acquisition.
Changing the body to read_stats(ref context.stats) captures the whole affine stats
field instead: buffer remains available, but later stats use rejects because it
was transferred. read_context(ref context) acquires the whole affine context.
That is the explicitly selected value-capture behavior, not the omitted-list default.
Without a list, all three read-only bodies borrow their required paths. Widening the
helper's declared input can restrict more caller mutation, but does not move stats
or change its destruction point. After the callback's final use its plain captured
borrow can end while the caller retains its owner. No private helper body supplies
narrower permission than its declared input. borrowed_capture_parts returns (42,100):
the helper's whole-stats shared input borrows rather than transfers, the disjoint
buffer remains writable, and after callback's last use the caller can update stats.
Moving the stats update before that call rejects its actual conflicting borrow.

Expected: frozen_capture_target returns (7,11). Explicit [current] duplicates the
owned shared descriptor current; field lookup runs through that captured descriptor
at invocation. Rebinding the outer slot does not retarget it. An explicit
[ref current] instead borrows that slot and rejects replacement while needed.
An affine exclusive descriptor transfers, and references obtained through borrowed
descriptor storage keep their real inherited leases.

Combine these cases with distinct failure and lifecycle risks:

- Writing an outer writable scalar with no list infers an exclusive borrowed capture;
  an immutable outer slot still rejects. Explicit var instead creates private writable
  owned state, distinct from borrowed caller mutation.
  An owned affine buffer can transfer into an environment and later move out through
  consuming invocation. It cannot move from a borrowed target or custom-Drop field.
- Two selected field paths form two captures; a whole-root use subsumes descendants.
  Join shared/exclusive/owned demands before construction. Apply the selected borrow
  or value acquisition and joint readiness once in stable declaration/path order.
  Distinct path spellings do not establish disjointness through reference aliases.
- Indexing captures its base path and free operands under the selected access policy,
  not a dynamic selected element.
  Bounds checks and index calls run at invocation, not for a skipped callback.
  A conditional body cannot rescue unavailable construction-time input. Valid
  initialized fields of a partial record remain capturable.
- Nested literals acquire their free outer values under the same rules. Parameters,
  locals and shadowing bindings are not free captures. Moving an affine outer
  capture into an inner environment requires consuming the outer environment;
  borrowing an outer slot cannot let the child escape that slot's cleanup.
- Explicit [owner] acquires the entire owner, including unused fields. Uncalled
  environments still run that owner's normal field cleanup. Its capture slot is
  destroyed in reverse order relative to the other captures.
  Captured owning fields change their destruction point; do not describe transfer
  as a cleanup-neutral shared borrow. Ancestor Drop and held-result rules still apply.

## Named callback requirements

```vero
pub struct Probe[origin data] { data: ref[data] i64 }

pub trait Predicate where Self: fn(value: ref Probe) -> bool {}

impl[F] Predicate for F where F: fn(value: ref Probe) -> bool {}

pub fn invoke[F: Predicate](test: ref F, value: ref Probe) -> bool {
    test(value)
}

pub fn forward_predicate[F: Predicate](test: ref F, value: ref Probe) -> bool {
    invoke(test, value)
}

fn positive(value: ref Probe) -> bool { deref value.data > 0 }

struct Above { minimum: i64 }

impl Above {
    pub fn call(self: ref Self, value: ref Probe) -> bool {
        deref value.data > self.minimum
    }
}

fn callback_demo() -> bool {
    let number: i64 = 7
    let probe = Probe { data: ref number }
    let minimum: i64 = 3
    let closure = fn [minimum](value: ref Probe) -> bool { deref value.data > minimum }
    let named: fnptr(value: ref Probe) -> bool = positive
    let nominal = Above { minimum }

    (forward_predicate(ref closure, ref probe)
        and forward_predicate(ref named, ref probe)
        and forward_predicate(ref nominal, ref probe))
}
```

Expected: true, using only public requirement entailment in both generic bodies.
Moving invoke/forward_predicate to another module with qualified public paths must
preserve acceptance; they need no access to Probe's private field. No wrapper
object, heap promotion, Copy bound on F, or private-body knowledge is needed. The blanket implementation must establish its callable Self requirement;
an overlapping manual implementation for Above rejects. Predicate names an ordinary
trait, not a capturing function-pointer alias. Its fresh slot/data/environment
origins and published labels retain the underlying callable contract. In contrast,
`let wrong: fnptr(i64) -> bool = above(3)` rejects: a callable requirement does not
erase a captured environment into a pointer. Use a generic field or explicit owning
representation when the stored callback can carry state.

Stateful free functions still require their state arguments. A named accounting
function taking an extra Audit reference is not the pipeline's four-argument
callback until a closure or nominal handle explicitly binds that state. A stateless
predicate fixed at minimum 10 is not a behavior-preserving substitute for arbitrary
configured thresholds. Naming a protocol must not hide either change.

The same technique can name the exact opaque-family domain. Using PieceSource from
the lending witness:

```vero
trait Visit[S: PieceSource]
where Self: for[origin a where S: origin a] fn(item: ref S.Item[origin a]) -> void {}

impl[S: PieceSource, F] Visit[S] for F
where F: for[origin a where S: origin a] fn(item: ref S.Item[origin a]) -> void {}

fn visit_one[S: PieceSource, V: Visit[S]](source: mut S, visit: ref V) -> void {
    if let Some(item) = source.next() {
        visit(ref item)
    }
}
```

Expected: accept with nonstatic S and the exact potentially invariant Item index.
The outer reference origin remains independently fresh; tying it to origin a is not an
equivalent shortening for an opaque family. S: origin a delimits each invocation's domain,
not an unconditional static requirement. Naming Visit neither exports that predicate
as an outer assumption nor supplies recovery, purity, or universal release after
item cleanup. Keep direct bounds where introducing traits/blanket implementations
would add more indirection than the actual reuse earns.

## Fallible collection ownership

Default push success puts the one prepared item into the list; refusal puts that same
item into the error. Recover a non-Copy item with Drop and borrowed dependencies
without requiring Copy/static, allocating an error message, or running the item's
destructor inside refusal reporting. Existing owner/content/capacity remain unchanged.
Metadata allocation failure must have the same publication discipline as payload
failure. Later ordinary error disposal runs the item's actual destructor.

Array.try_from_fn in the [row-store source](specimens/row-store/main.vro) builds
Drop-bearing elements with disjoint borrowed counters, then returns an actual
refused element as E. Destroy the initialized prefix in increasing index order,
then clean up the factory environment while protecting E. Do not dispose or replace
that actual error payload merely to make cleanup type-check. The refused element
remains live until its caller's disposal. Parent counters remain inaccessible while
retained; observing through the held element's shared receiver is distinct.
At N=0, no element factory call occurs, but acquisition and cleanup of an owning
capture still occur once. A zero-sized Drop-bearing T likewise has logical yield/
destruction counts even when no distinct element addresses can be observed.
Apply these same callback, selected-error and cleanup checks when backing storage
is eliminated or initialization is fused: storage optimization cannot run a later
observable factory after the first Err, change prefix/environment cleanup order,
or lose the actual E. Absence of memory writes alone does not prove safe speculation.

The [owned collection continuation](specimens/row-store/README.md#fallible-collection-and-continuation)
uses the same generic fold with a named insertion step. Accept row 10, refuse actual
row 20 under the bounded policy, and return prefix/error/tail 30 as jointly owned
parts. Abandonment destroys all three once. Alternatively transfer the actual List,
edit the refused row/payload to 21, reserve two places and retry it before resuming
only the remaining iterator. Require final order 10/21/30, one resumed step and live
per-owner counters 0 until disposal, then all parent counters 1. Temporary inspection
references must end before growth. Do not infer which parent counter is free from
numeric tags or a private helper body.

Before the full fold, qualify the refactor of the [native borrowed-row caller](../tests/fixtures/result_recovery/row_step/borrowed_callback.vro)
that changes only its forwarding helper to the following shape. The
[imported outcome fixture](../tests/fixtures/result_recovery/row_step/generic_outcome_main.vro)
exercises both arms through the generic helper.

```vero
fn advance[T](callback: fnptr(T) -> Result[T, T], row: T) -> Result[T, T] {
    callback(row)
}
```

Keep the runtime choice of accept/refuse. Move the helper into the imported
library so its definition checks without either target body. The pointer is an ordinary callable type, not a promise to return its input. The result must permit mutation
through the returned row and still reject a direct write to its backing storage
before that row ends. The original row must not be usable after delivery. Run
both branches with the original Drop trace. Then repeat with two separately
borrowed `T` arguments and a callback that can select either and dispose the other:
keep both possibilities until the public result distinguishes them, rather than
assuming that the first input is returned. A callback that actually promises to
return its refused input does so by its API's behavior, not by type equality.
The [concrete replacement control](../tests/fixtures/result_recovery/row_step/callback_replacement.vro)
must still run unchanged. Extend the generic helper with a second argument
of independent type U, then pass the replacement-capable pointer through it.
Retain the loan from the separate argument while the result is held, and preserve
the replacement's label and the Drop trace. The generic helper must not require
T and U to coincide or the callback to return its original row.

This deliberate owned handoff is not mandatory collection syntax. Borrowing source
and target can leave them caller-owned while returning just the refusal. A general
stateful step also needs an explicit continuation policy: this fold returns I/S/E,
not its owned F. Policy refusal is not allocator injection or evidence of execution.

Box.new and Shared.new likewise return Result with the actual uninserted T, not
an AllocError after silently destroying T. The [constructor controls](specimens/error-composition/main.vro)
forward an affine AllocationTicket with a borrowed drop counter through separately
authored helpers. On refusal, recovery receives that actual item, verifies it is
live, edits it and disposes it once; no Copy/static bound or reconstruction is
allowed. On success, extraction returns the actual item and cleanup still occurs
once. These branches specify outcomes but do not force native refusal. No production
failpoint API is introduced. Text.from_bytes must separately return its actual Bytes
on UTF-8 or freeze-metadata refusal, and freeze must return its actual builder.
The [text constructor control](specimens/text-records/main.vro) repairs the UTF-8
error's actual bytes through a helper, then either publishes valid Text or recovers
and edits those same bytes on metadata refusal; that latter branch is not forced.

Reserve must cover all promised insertions, including metadata and zero-sized
logical elements. A native injected allocator refusal, not only capacity overflow,
is necessary before declaring the native OOM path qualified.

## Error composition and infallible extraction

The [read/validate/parse program](specimens/error-composition/README.md) combines
explicit error wrapping with actual input/state recovery. It is design-only, not
execution evidence. Its consuming reader can return either Input[T] or E; the
loader wraps E without inventing retained input. UTF-8 and decimal failures return
the actual input plus their cause; limit failure retains the already parsed document.
Repair retries revalidate modified bytes; policy retry neither rereads nor reparses.
Each path preserves actual affine state, and final disposal runs the ticket hook once.
The private document backing is TextBuilder, validated from the actual Bytes without
a copy or managed freeze. Parse rejection recovers that buffer directly; changing
it to shared Text would require a different fallible recovery contract.

Constructor function values keep ordinary wrapping short: `map_err(LoadError.Read)`
selects an operation's error variant without a capturing callback or new conversion
rule. When an owner is needed on both outcomes, a consuming match or lexical catch
keeps the actual owner available until the selected path. Replacing it with an owning map_err capture must reject later use
on success, not postpone capture acquisition until Err. Library-owned ingress can
hide this branching behind an ordinary consuming API; callers need not reproduce
its implementation. Error unions and type-directed conversions do not themselves
choose operation context or preserve an input absent from their payload.

The numeric report converts a missing field explicitly with
`doc.find(name).ok_or(ReadError.Missing(name))?`. Keep the error's policy visible,
without Option-to-Result propagation or implicit conversion. The error-composition program's
optional_adapter compares eager conversion with a local deferred-body helper over
affine input/error tickets. Some retains the input and destroys the unused error or
callback captures before returning; None returns the actual error for later disposal.
The eager path builds an error on both branches; the deferred body runs once only
on None, but acquires its ticket on both. No Copy/static bound or caller-side
reconstruction is justified. Observe retained counters through their ticket; disposal
of these tickets has no publication destination, unlike a lease returning to a pool.

The [combined diagnostic/recovery caller](specimens/error-composition/README.md#diagnostics-recovery-and-retained-completion)
then preserves an actual load failure alongside a diagnostic-write refusal, repairs
its input, and passes the resulting document through retained completion. Distinguish
Body(E), whose E must own any retained document, from Incomplete, which owns the
successful value and actual failed buffer. Message-prefix progress does not become
whole-body progress or a retry receipt. Completion-only retry never reruns loading,
formatting or the body; explicit abandonment still releases actual owners. The guide
owns exact bytes, counters and retry observations.

Qualify the following independent boundaries:

- Extract `Result[T,never]` and a result with a proved empty nominal error in plain
  T/void-returning code, including the generic `read_infallible` and text-records
  sort wrapper. Preserve the actual T and its loans; do not add an outer Result or
  a fictitious error value. Changing the error to an inhabited type must reject
  this caller, whereas ordinary unwrap still admits its trap path.
- Unknown generic E, an opaque error, or an associated projection without a public
  emptiness proof must not gain this permission from one favorable implementation
  or a later never instantiation. A public equality to never can supply that proof.
- `List[never]` and a zero-length array of never can be inhabited. Do not mistake
  their empty-element type for an impossible error. A possibly inhabited E still
  needs an error destination even when success is impossible or the operand is
  locally known Ok.
- In a plain-returning function, `Ok(7)?` with an otherwise unconstrained error type
  must diagnose missing inference, not default E to never. Validate retained alias
  requirements before using an expanded empty type to eliminate the failure edge.
- Transfer a covariant error/view from a longer origin to a permitted shorter one
  without a conversion callback. Reject the reverse without the needed bound,
  changes inside invariant referents, distinct nominal errors and numeric widening.
  An exclusive reference's own origin may still shorten without changing its
  referent type. Error propagation is not a general conversion mechanism.
- Change an eager error expression to fallible construction with propagation or a trapping
  constructor. Its evaluation can abandon the prepared Some payload before ok_or
  runs; it is not conditional on None. Preserve ordinary preparation cleanup.
- Replace a branch-specific consuming match with an eager error or an owned deferred
  capture of an affine owner needed on success. Reject the later use; neither method
  defers acquisition. For a deferred callback, reject a result borrowing its destroyed
  Env; an externally backed result still needs ordinary full-domain/cleanup validity.
- Keep unused-error cleanup compatible with the protected Some payload and preserve
  any borrowing published to continuing storage by Drop. Do not use a private harmless
  destructor body or the adapter's standard-library identity to relax acquisition.
- Return the actual owned error before cleanup. Reject an error borrowing a local
  owner destroyed on return, and keep the backing loan of a retained ticket/error
  until its actual disposal or transfer. No harmless-Drop assumption for unknown T.
- Preserve successful `?` in its surrounding expression region, including temporary
  backing owners needed by an outer call. The existing control-head witnesses still
  distinguish that behavior from a literal match expansion.

### Lexical handler boundaries

The [handler controls](specimens/error-composition/handlers/lib.vro) require
failure-checkpoint cleanup and success-transparent expression-local forwarding.
error_head_cleanup returns 2 using Result[never,void], not a private prediction that
an inhabited success never occurs. successful_view returns Ok(8): read 7 through a
borrowed success in the initializer, clean its Guard once, then observe counter 1.
successful_arguments retains both the borrowed temporary success and the outer
call's earlier Guard until their ordinary completion points. nested_head retains
that earlier outer argument while only the failed operand is cleaned: answer 1,
both counters 1 afterward. A continuing handler cannot mutate an earlier reserved
place; an exit abandoning the call cancels its reservations before crossed cleanup.

The [temporary Guard](#temporary-regions-and-control-heads) supplies both positive
spellings: `deref temporary(mut count).checked()?` and
`deref (temporary(mut count).checked() catch _ => { return Err(()) })` can read in
the surrounding expression region. A successful checkpoint preserves original
temporary completion order; it cannot revive an owner from an ended nested block,
callee or control head. Cleanup publication still retains its actual loans.

Using the handler specimen's Guard definitions, each following function is a separate
negative module, not part of its runnable driver:

```vero
fn counter_conflict(fail: bool) -> int {
    var cleaned: int = 0
    observe((Guard { count: mut cleaned, value: 7 }).attempt(fail)
        catch _ => { cleaned }, ref cleaned)
}
fn escaping_binding() -> Result[int, void] {
    var cleaned: int = 0
    let view = (Guard { count: mut cleaned, value: 7 }).checked()
        catch _ => { return Err(()) }
    Ok(deref view)
}
fn escaping_return[origin a](count: mut[a] int) -> Result[ref[a] int, void] {
    Ok((Guard { count, value: 7 }).checked() catch _ => { return Err(()) })
}
```

counter_conflict retains an exclusive counter loan on the public success edge;
escaping_binding uses a view after its initializer owner ends; escaping_return tries
to return a reference to destroyed Guard storage. Reject each for its real conflict,
not unsupported syntax, and do not restore the old both-path early-cleanup behavior.

Also reject a borrowed error from an operand-local owner, even if its handler would
immediately inspect it. Using the same Guard definitions in a separate negative module:

```vero
fn rejected_view(ref guard: Guard) -> Result[never, ref int] { Err(ref guard.value) }
fn error_view_conflict() -> int {
    var cleaned: int = 0
    rejected_view(Guard { count: mut cleaned, value: 7 }) catch view => { deref view }
}
```

Err checkpoint cleanup precedes the handler, so the protected view would conflict
with destruction of its backing Guard. Do not incorrectly retain both paths merely
because Ok is now transparent. Conversely, nested_checkpoints first retains an inner
successful borrowed view, then the enclosing operation returns Err; the outer
checkpoint cleans that Guard once before recovery and returns Ok(2). Earlier outer
prepared arguments remain outside either checkpoint, as nested_head protects.


Required controls:

- Preserve the actual arbitrary T/E, borrowed fields, Drop obligations and partial
  progress without Copy/static bounds. The loader retains its original state on
  exactly the chosen path. An eager owning map_err capture remains invalid.
- The error pattern must cover E under public type facts. Reject a lone variant of
  an inhabited multi-variant E or a pattern guard; an inner match expresses selective
  recovery. Wrong reference inputs, inaccessible fields and forbidden custom-Drop
  decomposition reject under ordinary pattern rules. Ignored components are
  destroyed before failed-operand auxiliaries and handler code.
- Handler return/propagation/continue/break keep ordinary lexical destinations.
  An ordinary callback remains its own return/propagation boundary; no flat callback
  surface is implied. lexical_exits requires two loop attempts.
  propagated returns Err(5), not fallback 9: ? inside the operand exits before
  catch selects a Result. Neither another catch nor a grouping block intercepts it.
- Both possible continuing branch results must agree under ordinary result
  preparation. A public Result[never,E] permits handler-only recovery to i64;
  only_error requires 7. A fixed Result[Empty,E] with a publicly empty nominal
  success type has the same property. Merely unknown T, a known Err tag or a
  favorable specialization does not supply that proof. Source-check malformed
  impossible handlers, and never infer an unresolved E as never because it is ignored.
- Handle a whole piped Result with `input |> parse(_) catch error => { fallback }`.
  To consume the recovered result, group it before the next pipe, operator, call or
  projection. A second catch needs a returned Result; it is not a handler for exits
  from the first body. Parentheses add no lifetime extension. Pipe markers cannot
  cross a catch boundary, even if its operand is always evaluated.

The generic [fold](specimens/numeric-report/fold/lib.vro) returns the actual post-step
state and remaining iterator. Its existing mutated-state case requires state 1 and
failed item 1 in the error, leaving item 2 next; no retry or rollback is implicit.
The separate fold_recovers_item_in_state case puts item 1 in Option state before
returning integer error 7: the saved item and next item 2 stay live, then each is
destroyed once. Failure recovery must not require the item to be inside E or discard
it from actual progressed state. The buffered writer retains match for two-sided count validation/updates. These
controls require semantics, not Vero parsing, execution or a soundness proof.

## Buffered completion and external state

For an outer eight-byte buffer, inner acceptance of six followed by error leaves
two unaccepted bytes in the outer buffer. Accepted pending bytes belong to the inner
writer. Retrying must not resubmit those six. A later flush retries an inner flush
failure even when the outer buffer is empty. Counts are bounded by each invocation's
input and include live buffered acceptance; NoProgress prevents an infinite loop.

After callback success, failed finish ordinarily destroys the success value unless
the error explicitly returns it. Its destructor and external loans remain real.
After callback failure, a scoped helper does not initiate flush/commit; earlier
emission is not rolled back. Preserve primary cause and separately observed release
failure without requiring allocation. A returned released handle is not retryable.
For the owned-file helper, a primary Release error has no secondary-release field;
Body/Drain/Flush can retain a separately observed release failure. The schema cannot
prove release happened: consuming the handle must disarm later automatic release,
including after an error, so the helper does not close it twice.

Keep each progress coordinate distinct. An Err may accept a prefix in its own call;
a failed drain of old buffered bytes accepts zero of a new input. Completion-drain
counts refer to that attempt's pending input, not the whole callback's production.
Retry uses the already-retained suffix and does not reapply an old accepted count.
A nested flush/drain error keeps its own layer's coordinate.

The specimen's with_buffer can propagate both stages with ordinary map_err and ?.
A Body error protects E while parameter cleanup discards output without calling
flush. User-defined U/W cleanup still has its ordinary effects; neither policy
promises an absence of external I/O. A Completion error owns the live failed buffer
while local cleanup destroys the held U once before delivery. On success, U and W transfer into Completed. Adding
explicit success/error matches must preserve those owner transfers and cleanup;
no Copy/static bound or special error effect is needed.

### Completion-only retry with a retained result

with_buffer intentionally destroys U on completion failure. Retrying its live buffer
cannot recover U; rerunning the body would repeat input consumption, insertion,
audit and output effects. If an application needs to preserve the actual value,
ordinary owned records express that different policy. The complete
[retained-result library](specimens/streaming-pipeline/retained/lib.vro) owns Pending,
RunError, run and retry; the [existing driver](specimens/streaming-pipeline/main.vro)
now exercises both repeated failure and abandonment. finish's lexical handler
packages the actual value and failed buffer only on failure; a consuming match is
an equivalent ownership choice. This is application policy, not another standard
buffer API or a change to with_buffer.

Expected: after one body invocation and a failed flush, Pending owns the actual U
and failed buffer. Retry invokes no body, retransmits no accepted prefix, and retries
flush even with zero pending bytes. Success returns that same U; another failure
retains it again. Abandoning Pending destroys U then its failed buffer without
initiating flush. The complete caller requires one body call, two failed flushes
then a third successful flush, and one emitted byte 9. Its guard stays live through
both failures and is destroyed once after delivery. The abandonment path instead
refuses the first drain with zero acceptance; dropping Pending must leave byte zero,
although the sink would accept another write. That detects accidental emission on
Drop rather than relying only on an internal counter. If U observes a counter on
Drop, that borrowing persists while Pending owns it; reading the parent counter early must reject. Track actual cleanup
and retained borrowing, not a universal release property.

retained.retry deliberately discards the previous diagnostic. A caller needing history
must preserve it explicitly; old counts remain historical, not a mutable receipt.
A map_err closure that owns value to package failure would consume it at callback
construction even on success, so later use of that value in Completed must reject.
The lexical handler in retained.finish transfers it into exactly the selected outcome.
Keep this application-level choice separate from the standard success-gating helper;
a new standard retry helper requires real reuse, not another language mechanism.
U/E remaining outside fresh origin w excludes that writer loan, not all dependencies on
cleanup or completion effects. These must still be checked in either policy.

### Parallel and device boundary compatibility

These are admission checks for CPU parallelism, GPUs, TPU-class tensor accelerators
and later external-memory APIs, not adopted accelerator syntax, implemented support,
or prerequisites for independent CPU migration. They
check the [ordinary-code authoring goal](constitution.md#source-and-abstraction)
against the existing core before affected interfaces stabilize:

- **Map and reduction through ordinary helpers.** Read two arrays, validate their
  lengths, compute owned output `out[i] = scale(x[i], alpha) + y[i]`, reduce its
  squared elements, then print the scalar and write the output. For `x=[1,2,3]`,
  `y=[10,20,30]`, and `alpha=2`, require `[12,24,36]` and `2016`. Extract scale,
  forward it generically, and move it across modules without changing acquisition,
  captures, or permission. Device eligibility and transitive operation requirements
  must be public checked facts, not favorable specialized-body permission. A
  sequential fold keeps its order and failures; a parallel reduction needs its own
  specified grouping/numeric policy. Parallel error selection, partial work and
  cleanup cannot silently inherit sequential first-error behavior.
- **Double-buffered stencil.** With zero beyond either end, sum each cell and its
  two neighbors from the previous buffer. `[1,2,4,8]` must produce `[3,7,14,12]`,
  then `[10,24,33,26]` on the next step. Share input reads, partition output writes,
  finish every worker and retained derivative, then exchange buffer roles. The
  left-to-right in-place version instead produces `[3,9,21,29]` on its first step;
  offloading cannot silently substitute the parallel algorithm. Different dynamic
  indexes or one exclusive host borrow do not prove worker independence.
- **Tensor composition, shape and numerical policy.** Compose ordinary helpers for
  matrix multiplication, then extract and generically forward the elementwise
  postprocessing. With `A=[[1,2],[3,4]]` and `B=[[5,6],[7,8]]`, exact integer output
  is `[[19,22],[43,50]]`. Reject incompatible admitted shapes before unsafe access;
  distinguish static shape rejection from a checked dynamic refusal. Compare host
  and device residency, transfer, layout and supported element/accumulator types.
  Floating-point variants need their specified precision, accumulation and grouping
  policy rather than an assumption of bitwise equivalence across targets. No silent
  copying, arithmetic relaxation or specialized-body permission repairs an illegal
  generic helper. This is a boundary obligation, not a tensor API or backend choice.
- **Task captures and callback cleanup.** Compare shared inputs, disjoint mutable
  parts, and transferred owned state. Shared invocation is not a concurrent-sharing
  or purity promise, and distinct capture names do not prove disjoint referents.
  A consuming callback destroys remaining captures before returning: a helper
  cannot wait until afterward to join tasks borrowing those captures. Keep the
  environment alive through joining, transfer owners into task storage, or complete
  those borrows before consuming invocation ends. Ordinary capture defaults and
  whole-value readiness still apply.
- **Submission, failure and actual completion.** Compare runtime-owned submission
  with scope-bounded borrowing. Transfer ready owners into the runtime before
  establishing external accesses; refusal before submission can return the actual
  unsubmitted owners. After submission, errors cannot return usable buffers without
  proving quiescence or retaining the pending protection. A movable ticket need not
  be the storage owner; putting a suspended `mut ` in an ordinary guard does not
  make that descriptor ready. A borrowed scope must not return normally while
  external accesses remain possible, even after completion reports an error.

Add these discriminating refactors before adopting a compute API, not as new source
syntax or evidence that one execution model works everywhere:

- **Placement versus repeated work.** Produce p(x,y)=x*y for x/y in 0..5, then a
  4x4 output summing each 2x2 producer window. Expected rows are [1,3,5,7],
  [3,9,15,21], [5,15,25,35], [7,21,35,49]. Compare 64 producer evaluations without
  intermediate storage with 25 evaluations/25 stored producer values, excluding the
  common output. These are algorithm counts, not speed or physical-allocation claims.
  A schedule may choose between them only under an operation contract admitting that
  computation. Substituting an observable logging/counter callback, a checked failure
  with specified priority, or resource-consuming work must not silently preserve
  admission to the same recomputing/reordering schedule. A documented sequential
  once-per-element policy can still handle such work. Non-I/O alone does not establish repeatability.
- **No trace-only effects or automatic promotion.** Invoke an ordinary callback twice
  whose checked source writes once per invocation: tracing cannot move those writes
  solely to compilation. An empty traversal still acquires/cleans its owned callback.
  A per-call value default cannot become per-element work by implicit promotion;
  explicit map invokes a default-bearing function per element under its normal rules.
- **Failure before publication.** Compare `replacement = compute(input)?` followed by
  publication with an explicitly pending/materialized operation. A blocking contract
  must not report success then surface an execution failure after publication. A
  pending API may defer failure only under its advertised ownership/cost protocol.
  Quiescence without valid output is not a successful materialization. Earlier effects
  are not rolled back, and no wait for unrelated device work is implied.
- **Owned values with stack loans.** Detach a pool item whose T is mut[stack] Slice,
  or transfer an owning closure environment that captures a local borrow. A detached
  job cannot outlive that backing merely because its descriptor/environment is owned.
  Either retain independently valid owners/borrowing, or use a scope whose normal and
  Result-error exits wait for quiescence even if its child ticket is discarded. The
  latter must admit nonstatic borrowing without weakening ordinary generic ownership.
- **Aliased output and configuration.** Distinct iteration indexes and capture names
  do not prove independent referents. Repeated destination indexes require explicit
  conflict handling; overlapping input/output stencil views cannot masquerade as an
  independent snapshot. Keep ordinary capture semantics, pass disjoint output regions
  as parameters, and make any task-private state/count-dependent cleanup explicit.

Later external-memory APIs must prevent storage reuse until actual completion even
when the user-visible operation handle is dropped or forgotten. A cancellation
request is not a quiescence proof; pinning is not completion either. Leaking a ticket
alone cannot retain arbitrary caller-owned stack storage. No universal blocking
Drop or compulsory completion for all affine values follows.

Repeat the composition pressure with structured records and variable/skewed work,
not only dense tensors. Address spaces, transfer/layout, sharing, target capability,
and reduction/error policies remain contracts to choose before their interfaces
stabilize. A device Result payload must itself have a legal representation and
cleanup; arbitrary host resources do not become portable by appearing in Err.
Define an explicit reporting/completion boundary for failures observed later by
the host. Keep submission refusal, execution failure and synchronization failure
distinct when they permit different resource recovery. The strict CPU arithmetic and ordinary ownership rules are not relaxed
by a target choice; unsupported routes diagnose rather than silently change meaning.
For f32, (16_777_216 + 1) + (-16_777_216) yields 0 while
16_777_216 + (1 + (-16_777_216)) yields 1. A target reduction policy must name its
grouping; strict source cannot inherit an arbitrary device tree. Copy and atomic
root-counting separately prove neither payload sharing nor cleanup executor legality.
A restricted operation must account for the unused callback's Drop even on an
empty input. These are distinct admission obligations, not an implicit marker
trait or an accepted effect-signature syntax.
These bounded scenarios identify no required CPU-core rewrite, not a proof of a
complete GPU design, race freedom, or performance portability.

## Owned text and byte ranges

The [UTF-8 document/report program](specimens/text-records/README.md) owns a private
affine TextBuilder and numeric line offsets, never stored views into itself. Its
public read-only API does not require managed backing: exact Bytes recovery remains
part of the document contract. Lookup's output origin names the document,
independently of the Copy key view. Materialize the generic-origin
function value, pass a temporary owned key, and use the result after that key ends.
Keep the document borrowed through every copied descendant; disposing one view does
not release others. The rendered owned report remains usable after Document cleanup.

UTF-8 and syntax rejection return the actual input Bytes. Hold a selected pure error
while repairing those bytes, then load again; no replacement decoding or copied
placeholder repairs ownership. An unrefined validation Result can still hold a view;
selecting Err exposes its nonborrowing scalar error. Offsets refer to the checked
input/view, not an inferred enclosing document coordinate. This program validates
UTF-8 before grammar, then allocates rows as encountered: a global syntax-before-
allocation guarantee is not implied by Result or by the ordinary parser interface.

The renderer uses fallible TextBuilder.append and reuses the independent document
view for both copies. Observe valid growing prefixes through a higher-ranked callback;
the [specimen guide](specimens/text-records/README.md) owns exact prefix bytes,
scalar totals and invocation counts. Retain those totals, not borrowed views. The
no-op observer keeps ordinary rendering.
A callback may retain independent copies or counts, not an invocation prefix in
continuing state, fixed error E or delayed cleanup. Invocation-local guards still
clean before mutation resumes. Prefix views need no revalidation; requested scalar
counts scan. After editing, freeze publishes immutable Text without a final
validation scan. Metadata refusal preserves both observer effects; this renderer
discards the returned actual builder and reports its allocation cause, not a retry
owner or implicit rollback.

Empty interior-codepoint slices still fail Boundary after bounds checking; selected
pure errors survive append. The independent builder-copy control retains its explicit
temporary/two-copy cost. The [generated-output change](specimens/text-records/README.md#generated-output-reuse)
instead needs a transformed range after one effectful formatter invocation. Use
append_within's checked offsets without an overlapping view; do not rerun the
formatter or reinterpret offsets as stable owner identities. Live prefix views still
block exclusive activation, even with spare capacity. On append refusal, receiver
contents/capacity are unchanged. On later render failure,
earlier observer effects remain but local output/acquired callback clean normally;
partial output is not returned. A fallible observer returns its actual E through
RenderError.Observe. Transfer a watched error from an Option capture with initialized
replace: its separate observer guard drops while that error survives, then the error
drops once. Missing name invokes nothing but still destroys both captured owners.
The default E=never eliminates only Observe, not Missing/Allocation.

The preview writer accepts the first snapshot's 6 bytes and 5 of the next snapshot's
13 before refusal: retain accepted=5, physical total=11 and no flush, not a report
cursor. Earlier bytes remain even though the local builder was destroyed. Raw output may
end inside a scalar; writer availability does not certify valid text or resumability.
No final InvalidText branch, unchecked constructor, temporary-invalid Text exception,
transaction or owner-identity token is required.

Two independently copied and recoverably frozen Text caches retain only the selected
seven payload bytes, not a claim on the old 8192-byte document input. Failed reload
returns its actual refused Bytes without changing either cache or current document.
After successful replacement, recover, mutate and dispose the old actual buffer
before reading both caches. An owning shared range would not establish that storage
guarantee. Dispose each named Copy cache with explicit move; duplicating it into a
discard pattern would leave the original claim alive.

The same rendered Text then crosses the [byte-output boundary](specimens/text-records/README.md#resumable-text-delivery).
Retain the owned text and byte cursor after acceptance stops inside a scalar, move
both, and resume only its byte suffix against the continuing live buffered output.
Text slicing at that cursor must fail Boundary; rounding or replacement is not an
ownership repair. A subsequent downstream flush failure returns the actual buffer;
retry completion without rerendering, replaying accepted bytes or treating empty
pending storage as a successful flush. The whole Text remains valid throughout.

The [bounded stable metadata index](specimens/text-records/README.md#stable-metadata-index)
extends that same document with ordinary row iteration. Retain two document-backed
rows across next/iterator cleanup, sort only their descriptors, and find the first
original duplicate using a temporary owned key. Copying a selected RowView ends the
index-slot dependency, not the document dependency; a retained generic ref RowView
still requires its index. The standard Iterator self-conversion is an ordinary
IntoIterator blanket, not a per-type exception or another conversion implementation.

Sort affine Drop-bearing elements through shared comparison and disjoint initialized
exchange, without Copy or indexed holes. Slice.swap uses ordinary split-based
separation internally; unequal dynamic indexes alone grant no borrowing privilege. Fallible comparison can
stop after earlier swaps: preserve the actual permutation and E, not rollback.
Unordered pairs not visited are not certified absent. Inconsistent/stateful callbacks
must not justify unchecked accesses or implicit compiler laws; ordering/search result
guarantees require an appropriate consistent comparison policy. Plain Ordering
callbacks use insertion_sort; Result[Ordering,E] callbacks use try_insertion_sort.
Their explicit normalizer shares the Result engine without a fabricated failure.

## Slice algorithms

The [stdlib specimen](specimens/stdlib/README.md) shares complete lower-bound and
stable insertion-sort bodies with the text index above. Check empty/end/singleton
and duplicate-first search, sorted/reverse sort paths, and heterogeneous lookup of
non-Copy borrowed records. Lower-bound returns an insertion position; exact lookup
must separately establish equality. The scalar position can outlive either input;
it is not an owner-identity token. A subsequently selected element reference can
outlive query-key cleanup, not backing-array destruction.

Use Slice.swap for adjacent exchange and preserve its ordinary split-based source
implementation; no index-inequality borrowing privilege or indexed hole is needed. Substitute a
retained stateful fallible callback for a named comparator: failure after one swap
must return the actual error, preserve the current permutation and callback count,
and permit retry. Equal-key serials retain original order. Element Drop counts
remain zero during sorting and become one each after owner disposal; borrowed
backing must remain valid through actual cleanup. Algorithmic interval/increment
bounds must hold at maximum int without relying on build-mode overflow behavior.
These are design obligations, not evidence that the source has run.

The same records caller's container_ownership uses affine Watched rows with borrowed
keys. A valid same-index swap changes nothing; swapping 0/1 then popping returns
serials 0/1. Both returned owners remain usable after disposing the empty List,
with Drop counts zero; disposing them gives each original counter one and permits
backing mutation. Initially empty scalar List.pop and pop after draining return None.
Keep both popped owners' actual dependencies until disposal, without guessing which
parent counter a generic result retains. Separate future trap modules, not invalid-source rejections or part of the success
driver, include these named controls:

```vero
fn empty_equal_swap() {
    var values: Array[int, 0] = []
    values.view_mut().swap(0, 0)
}
fn negative_equal_swap() {
    var values: Array[int, 1] = [7]
    values.view_mut().swap(-1, -1)
}
fn end_equal_swap() {
    var values: Array[int, 1] = [7]
    values.view_mut().swap(1, 1)
}
```

Each traps before any mutation despite equal indexes. A failed swap must not lose,
duplicate or destroy an element; no execution of these design controls is claimed.

### Plain and fallible algorithm refactors

The stdlib callback_outcomes caller uses insertion_sort for a contextual Ordering
callback and try_insertion_sort for Result with integer-literal error 7. The latter
infers int, not never. The plain contextual .Less/.Greater/.Equal has an independently
known Ordering output; the fallible interface supplies a Result shape. An all-Ok
callback with no error constraint still diagnoses a missing E. Neither a callback
body nor a desired completion changes the selected entry point.

The ordinary search_and_sort caller stays free of instrumentation machinery. The
separate composed_sort_and_search and fallible_sort_and_search controls use the
generic ordered module and a separately authored audit.call. Sort then search
borrow the same actual comparator; on [9,4,2,7,4], sort takes eight comparisons and
lower-bound for 4 takes three more, yielding 1. Failure at comparison 10 retains
the sorted values and actual error, with no second-phase reconstruction or replay.
The audit's arbitrary R is stored, its completion count incremented, then returned;
both success and Err record started/completed = 1/1. Propagating before the second
record is a regression, not an equivalent logging wrapper.

The callback_outcomes caller selects Some(Ok(7)) through plain find_map. The separate
terminal_callbacks control preserves Some(Err(7)) as data and
Ok(Some(Err(7))) through try_find_map; only the outer Result is interpreted.
Named items and generic forwarding must preserve that same output contract without
body specialization. A try_find refusal on call 3 leaves the source ready to yield
3 through plain find; an exhausted source must not invoke its predicate.

The records caller's plain_fold_ownership supplies a void-returning named step and
receives its affine Watched state directly, with value 3 and Drop count zero. It
disposes that actual state once, then observes the parent count one. This requires
public structural emptiness of the normalizer's FoldError[I,S,never], not Copy on S
or a fake error. Fallible row-store folds still return actual progressed
iterator/state/error; lending refusal keeps its actual selected candidate. Keep
callback-before-source cleanup through the plain facade as well as the Result engine.

The affine records also pass through the generic ordered helper and audit: failure
on comparison 2 preserves serials 1,0,2 and count 2; retry produces 1,2,0 and position
0. Each temporary query owner is destroyed once before its scalar result is used,
without destroying any stored element. All three elements remain live until array
disposal, then each original drop counter becomes one. No custom completion carrier
or favorable associated-type equation is needed for this generic sequencing.

## Pipe argument slots

These are accepted-design obligations, not current compiler execution evidence.
Ordinary calls and named steps use the same APIs; no library must reorder parameters
or add adapters just to offer a piped spelling.

```vero
fn tag(tag: i64, value: i64) -> i64 { tag * 10 + value }
fn increment(value: i64) -> i64 { value + 1 }
fn slot_forms() -> bool {
    let positional = 7 |> tag(2, _)
    let named = 7 |> tag(value: _, tag: 2)
    let nested = 7 |> tag(2, increment(_))
    let arithmetic = 7 |> increment(_) + 2
    let choices = [10, 20]
    let selected = 0 |> choices[increment(_)]
    let nested_stage = 7 |> tag(tag: (2 |> increment(_)), value: _)
    (positional == 27 and named == 27 and nested == 28 and arithmetic == 10
        and selected == 20 and nested_stage == 37)
}
```

Expected: true. The input is prepared once before any RHS evaluation. A slot fills
its actual positional or public named parameter. It may select an eager nested
call, including one in an index selector; the enclosing operation then uses that
call's normal result. Nested stages bind only their own RHS markers. Parentheses
around an argument or receiver cannot retarget the input.

The complete numeric specimen's `pipe_argument_slots` additionally requires computed
callables and receivers, a non-first parameter followed by ordinary map_err, and the
same result through a nonpiped call. Its nested-call trace is 1/2/3/4: input, outer
callable, outer earlier argument, inner later argument. Splitting that stage changes
these effects and is not an automatic semantics-preserving repair.

The following forms reject before any insertion guess or hidden closure construction:

- `x |> f()` and `x |> f(_, _)`: missing or multiple input slots, even for Copy x.
- `x |> _.method()`, `x |> f(ref _)`, and `x |> _ + 1`: the marker is not a complete
  ordinary call argument. Borrow explicitly on the LHS when needed.
- `x |> f(flag and g(_))`, `x |> if flag { f(_) } else { other }`, and a marker in
  a loop, block body, or function body: delivery is outside the admitted eager
  expression positions. A single textual occurrence is not permission to defer,
  repeat, or conditionally omit the selected invocation.
- `f(_, value)` outside a stage: no implicit partial application. Existing pattern
  wildcards and type/const inference holes are not pipe markers.

Shared input preparation borrows the original place before RHS evaluation. With
`inspect_after(ref value: int, after: int) -> int { value + after }`, the separate
negative module `value |> inspect_after(_, { value = 2; 0 })` rejects for the
intervening write to its prepared shared input, not for a missing explicit ref.
Do not make it succeed by copying value into an artificial scalar snapshot.
For an affine Bytes owner, `owner |> inspect_owner(_)` with a known shared input
must permit subsequent owner.len(): preparation borrowed rather than consumed it.
The sequence-view controls exercise the same parity for arrays and lists.

Input-first evaluation is consequential. This direct-call control must accept:

```vero
fn inspect_owner(ref owner: Bytes) -> bool { owner.len() > 0 }
fn save(pre: bool, owner: Bytes) -> bool { pre and owner.len() > 0 }
fn direct(owner: Bytes) -> bool { save(inspect_owner(ref owner), owner) }
```

With the same declarations, this separate negative module must reject the inspection
of the already-transferred owner, not the reference input or ordinary owning call:

```vero
fn inspect_owner(ref owner: Bytes) -> bool { owner.len() > 0 }
fn save(pre: bool, owner: Bytes) -> bool { pre and owner.len() > 0 }
fn piped(owner: Bytes) -> bool { owner |> save(inspect_owner(ref owner), _) }
```

The direct call finishes its temporary inspection before acquiring the last argument.
The pipe prepares that argument first; its last-parameter slot does not delay the
transfer. These spellings are not behavior-preserving refactors when another RHS
operand uses the input. A copied descriptor likewise preserves its actual loans.
For `mut buf |> append(_, buf.len())`, allow a temporary shared read before the
selected call activates, but reject a conflicting write or shared loan surviving
activation. A stored or returned exclusive descriptor is active, not a new reservation.

`input |> parse(_).map_err(Error.Parse)?` receives input at parse, explicitly maps
the error, and propagates exactly the enclosing error type. The method chain does
not search for a target or lift Result. `mapper |> read_record().map_err(_)` is also
valid when its ordinary signatures match: a computed receiver is not a syntax error.
A loan-bearing wrapper returned by a marked call keeps its public dependencies;
subsequent RHS failure cannot retroactively cancel them.

Failure before delivery destroys the already-acquired operand once in its existing
region/order, after cancelling its abandoned reservation if any. Failure after
delivery cannot restore the source or destroy that operand again. Ordinary cleanup
still accounts for publication into continuing storage. Binding
`make_owner().view() |> identity(_)` cannot extend the temporary backing owner's
lifetime; naming or blocking intermediates requires a separate lifetime/order check.

## Checked-interface inspection

The [required helper's expected view](specimens/numeric-report/README.md#contextual-error-cases-and-visible-inference)
distinguishes its implicit invocation origin from explicit declaration argument slots,
then shows the output relationship without private field paths. A node query resolves
.Missing/.Count/.Read to the same applied constructor identity as qualification.
Inspect named, pipe and operator arguments through their actual selected parameter
mapping; no body-specific permissions may appear. At a generic definition keep rigid
parameters and domain bounds rather than choosing a favorable caller instance.

Expose conditional Copy/Debug, variance, inhabitation and opaque bounds as published
facts even when they derive from private fields. Do not expose those fields or a
hidden opaque environment as caller-accessible representation. A local closure query
can show source captures/modes but must label them local, and neither view is a claim
that a runtime object is ready. Text and JSON project the same checked facts, not
independent inference. Check selector ambiguity, byte-span containment, no-node/error
paths, explicit/inferred/defaulted arguments and competing-fallback failures, erased alias requirements and
stable binder kinds/scopes; a successful query must not add an explicit origin slot
or print a solver/loan-ID protocol as a proposed source repair. This specifies the
unimplemented inspect command, not recorded execution evidence.

Artifact qualification additionally compares a same-module file split (identical
facts) with a canonical-directory rename behind a facade (changed identity). Add
or remove a public field, variant, member, blanket/generated implementation and
wildcard export; retain their client-relevant facts, not private field paths.
Select an exported type alias and its public method, preserving alias route and
canonical identity; reject module/wildcard selectors and dependency-private access.
Changing only a value-default initializer can leave interface facts identical:
api-diff exit 0 is not behavior equivalence. Target/semantic/schema mismatches
must diagnose rather than compare as equal. These are future artifact/selector
checks, not implemented goldens.

### Dependency-root export boundary

Use two explicitly declared, disjoint source roots, library and client, with the
dependency name lib mapped to library's stable root identity. These are separate
design-only files, not a claimed build command:

```vero
# library/api.vro (root module)
import "./detail" as detail
pub import detail.Api

# library/detail/lib.vro (implementation module)
pub struct Api { pub value: int }
pub fn diagnostic_only() -> int { 7 }

# client/main.vro
import lib.Api
fn use_api() -> int { Api { value: 42 }.value }
```

Accept use_api with result 42. Reject external import lib.detail.diagnostic_only:
detail is not an exported route. Also reject a quoted relative import from client
to library/detail; a known filesystem path cannot bypass the declared root boundary.
Within library, another module may import detail's pub diagnostic_only. Exporting
Api retains its canonical detail-module identity and public fields/constructors;
it does not export the module alias or grant private access/coherence rights.

Split library/api.vro into files in that same directory, relocate the checkout,
or rename the client's lib alias: canonical identities and otherwise identical API
facts stay fixed. Export detail deliberately and the reachable route changes.
Move Api to a different canonical module or change root membership and identity
changes. Overlapping/ambiguous root assignments diagnose before body checking;
neither source traversal order nor the process working directory selects an owner.
The existing specimen sibling imports instead cooperate inside one declared
docs/specimens source root; an entry module does not establish a new boundary.

### Expanding proof obligations

This separate design-only module requests a strictly growing obligation chain:

```vero
trait P {}
impl[T] P for T where List[T]: P {}
fn require[T: P]() {}
fn request() { require[i64]() }
```

Checking must terminate with a bounded diagnostic, not assume a recursive premise or
hang because no identical goal recurs: P(i64), P(List[i64]), P(List[List[i64]]) and so
on. When the ordinary solver exhausts its proof budget, report an implementation
limit with the originating request and growing chain, not an established missing
implementation. A solver that independently proves a contradiction may report that
proof instead. Equivalent requests through implied bounds, guards, family projections
and applied invocation-result queries must share the effective work bound rather
than reset it at subsystem handoffs. This specifies future qualification, not a measured latency
or a requirement to reject every recursive implementation declaration.

## Shared typed packs and recoverable presentation

The following separate design-only module exercises shared packs without a print
special case or Copy bound on its affine elements:

```vero
trait Score { fn score(ref self: Self) -> int }
impl Score for int { fn score(ref self: Self) -> int { self } }
struct Scored[origin d] { value: int, drops: mut[d] int }
impl[origin d] Score for Scored[origin d] {
    fn score(ref self: Self) -> int { self.value }
}
impl[origin d] Scored[origin d] {
    fn drop_count(ref self: Self) -> int { deref self.drops }
}
impl[origin d] Drop for Scored[origin d] {
    fn drop(mut self: Self) { deref self.drops += 1 }
}
fn scores[...T: Score](values: ...ref T) -> int {
    var total: int = 0
    for ...ref value in values { total += value.score() }
    total
}
fn forward_scores[...T: Score](values: ...ref T) -> int { scores(...values) }
fn through[F, ...T: Score](read: F, values: ...ref T) -> int
where F: fn(...ref T) -> int { read(...values) }
fn shared_pack_check() -> bool {
    var left: int = 0
    var right: int = 0
    let owners = (Scored { value: 7, drops: mut left }, Scored { value: 3, drops: mut right })
    let direct = scores(...owners)
    let forwarded = forward_scores(...owners)
    let indirect = through(scores, ...owners)
    let pointer: fnptr(ref int, ref int) -> int = scores
    let scalar = pointer(4, 6)
    let live = owners.0.drop_count() == 0 and owners.1.drop_count() == 0
    let _ = owners
    direct == 10 and forwarded == 10 and indirect == 10 and scalar == 10
        and live and left == 1 and right == 1
}
```

Expected: true. Source tuple fields are borrowed under the receiving plans, not
acquired by first transferring the affine tuple. Spreading forwarded descriptors
keeps their independent origins; a fixed pointer projection selects a finite pack.
`scores(owner, owner)` borrows twice without duplicating the Scored owner. Temporary
owners survive the existing full expression, not a later statement. Explicit
`...(move owners)` instead invalidates owners before borrowing its temporary fields.

Negative controls: a later argument mutating an earlier shared input rejects rather
than taking a scalar snapshot; unfixed owning ...T still transfers affine fields; shared
source tuples cannot grant exclusive use of descriptor fields to ...mut T. Spreading
a named descriptor tuple moves its affine fields. Construct explicit child tuples
to retain them; computed/moved tuples forward already acquired fields without
retroactive reservations. Neither ...owners nor ...(mut owners) infers borrow-each behavior.

The report application's show_twice forwards a shared pack twice. write_and_keep
returns the actual arbitrary affine T on either success or writer refusal, without
Copy/static bounds or an owned error callback capturing T early. Generic print
returns Result with the selected sink's actual error; ignored Results diagnose. print_or_exit deliberately chooses
fatal environmental-output policy and no unwind. A temporary formatter owner still
cleans exactly once at its normal boundary. None of these APIs supplies an atomic
whole-message retry guarantee; partial progress uses the existing owned encoder.

## Checked interior storage

This separate design-only module checks the published primitive protocol rather
than a private-record workaround:

```vero
import std.cell
struct Tracked[origin d] { value: int, drops: mut[d] int }
impl[origin d] Tracked[origin d] {
    fn drop_count(ref self: Self) -> int { deref self.drops }
}
impl[origin d] Drop for Tracked[origin d] {
    fn drop(mut self: Self) { deref self.drops += 1 }
}
fn interior_ownership() -> bool {
    var drops: int = 0
    let owner = cell.BorrowCell.new(Tracked { value: 1, drops: mut drops })
    let first = match owner.try_read() { Ok(guard) => guard, Err(_) => { return false } }
    let second = match owner.try_read() { Ok(guard) => guard, Err(_) => { return false } }
    let shared = first.get().value == 1 and second.get().value == 1
    let _ = second
    let _ = first
    var writer = match owner.try_write() { Ok(guard) => guard, Err(_) => { return false } }
    let mut payload = writer.get_mut()
    payload.value += 2
    let busy = match owner.try_read() {
        Err(.Busy) => true,
        _ => false,
    }
    payload.value += 4
    let changed = payload.value == 7
    let _ = writer
    let actual = owner.into_inner()
    let alive = actual.value == 7 and actual.drop_count() == 0
    let _ = actual
    shared and busy and changed and alive and drops == 1
}
fn shared_cell_release() -> bool {
    # Caller policy: terminate focused fixture setup on allocation refusal.
    let root = Shared.new(cell.BorrowCell.new(0)).unwrap()
    let owner = root.as_ref()
    var writer = match owner.try_write() { Ok(guard) => guard, Err(_) => { return false } }
    let mut payload = writer.get_mut()
    payload += 1
    let other = root
    let _ = move other
    let refused = match owner.try_read() { Err(.Busy) => true, _ => false }
    payload += 1
    let _ = writer
    match (move root).try_unwrap() {
        Ok(actual) => actual.into_inner() == 2 and refused,
        Err(_) => false,
    }
}
```

Both functions must return true. Busy-through-an-active-child must run and return
Busy, not fail a static payload-readiness check or take a snapshot. Other strong
claims copy/release without treating the writer's suspended payload as an acquired T.
No Drop/clone of Tracked occurs until the actual extracted owner is disposed.

Rejection controls: disposing/moving a guard while a returned slot reference is
still used; moving or destroying its cell while a guard remains needed; obtaining
mut T from a read guard; moving T out of a shared payload borrow; and changing
a BorrowCell's contained reference origin through covariance. A shortened or wrapped
child retains the actual guard-storage lease. ReadGuard's shared covariance may
shorten permitted data origins but never retag/expose its original invariant cell.
Copying an independently stored shared descriptor retains its own origin; obtaining
a child through an embedded exclusive descriptor does not shed the guard lease.

The [complete registry callers](specimens/stdlib/README.md#shared-registry-and-actual-owner-recovery)
exercise separately checked detachment and both displaced-owner destruction orders.
Reentry while its writer remains held observes Busy; release then destroy permits
reentry. Weak upgrade during final-root cleanup instead observes a closed root,
not resurrection. The guide owns exact event counts and the named-Copy recovery
helper's warning/refusal outcomes; an aliased try_unwrap call is runtime refusal,
not a static rejection. No cleanup or refusal rolls back earlier effects. Reader
count exhaustion refuses without changing state or allocating. Nested cell mutation
under an outer read guard remains explicit and legal, not evidence of deep purity.
Concurrent payload use requires a separate synchronization contract; atomic root
counts alone provide no permission. These are source obligations, not executed tests.

## Inherited implementation contracts

The [numeric operator/formatter library](specimens/numeric-report/operators/lib.vro)
inherits fixed trait contracts rather than discovering interfaces from its bodies.
Keep its borrowed sum, actual-owner overflow recovery and exact drop counts. Drop's
target-bound mut self and Add's owned var self have distinct ordinary bindings;
partial Equal annotations retain independent input origins. Number.debug explicitly
names Out for a local universal-origin fnptr but inherits the method's remaining
types. One selected type instantiation must still accept distinct invocation borrows.

The [sink](specimens/numeric-report/debug/lib.vro) binds bytes locally while its named
caller still uses the public input label. Keep its exact affine error and partial
formatting behavior. The [frame/source](specimens/streaming-pipeline/stream/lib.vro)
retains the declared Record/item relationships and family domains with omitted
results/binders; same-family lending must not become static or caller-specialized.
The [factory consumer](specimens/closures/factory_calls/lib.vro) still distinguishes
Threshold's explicitly stronger Copy output from Interval's inherited opaque output,
and uses the same default both/borrowed method contracts.

Alpha-rename trait binders without changing body lookup or checked acceptance.
With an omitted binder list, an outer same-spelled binder remains outer; without
such a binder the name is unbound. An explicit list names method binders by position
and kind. Repeating annotations must preserve expected origins; written type/const
applications retain named-interface rules. Reject mismatched shapes, stronger input
bounds/domains, hidden Copy assumptions, wrong public labels and missing required
bodies for their actual reasons. A written closed opaque result is not an omitted
result permission list. These specify contextual completion, not compiler execution.

## Scalar byte authoring

The complete [decimal parser/formatter](specimens/numeric-report/decimal/lib.vro) and
[document grammar](specimens/text-records/document/lib.vro) use byte-value spellings for
encoded ASCII, not for radix, positions or capacities. Preserve their exact accepted
input, error encounter order and report bytes; a literal refactor must not change
widths, validation, allocation or ownership. Numerical spelling remains useful for
non-encoding quantities and wider typed constants.

The [byte_literals driver](specimens/numeric-report/main.vro) combines a u8 const,
byte input through T = int fallback, mixed byte/numerical range bounds, a borrowed
pattern constraining a still-unresolved local to u8, and complete 00..FF coverage.
It checks escaped values against a byte-string fixture, u8 checked overflow, and
explicit wider arithmetic. The Debug fixture retains numeric `[65, 255]` output
when its input is `[b'A', b'\xff']`; notation does not create a new character type.

Reject byte patterns against selected int/u16 or rigid generic T without retyping
that input. Keep existing overlap/empty-range behavior and named-constant binding
rules; equivalent numerical/byte spellings do not create distinct pattern values.
A wider expected result cannot retarget a byte literal or its arithmetic. Conversion
calls remain outside bounded const evaluation, and a borrowed byte value gains no
static provenance. Invalid literal controls must diagnose their actual bad content:
raw non-ASCII, controls/newlines, empty/multiple contents, malformed escapes or a
suffix. In particular, reject raw `b'é'`, accept one byte `b'\xe9'`, and retain the
distinct two-byte UTF-8 view `b"é"`. These are design obligations, not lexer/checker
or native execution evidence.

## Numeric, layout, and authoring checks

The [decimal aggregation/report program](specimens/numeric-report/README.md) combines
strict encounter-order parsing, count-first checked totals, a concrete loop and a
generic callback alternative. Recover actual affine state, iterator remainder and
failed owned item where the callback returns it; do not add Copy/static bounds.
The callback may mutate before failure, its consumed environment still undergoes
cleanup, and the failed item is already absent from the remainder. Only the particular
preflight count/sum algorithm promises unchanged fields, not generic folding or propagation.

### Reusable constant calculations

The [digit formatter](specimens/numeric-report/decimal/lib.vro) derives its storage
bound with const fn digit_count(u64.max), while the
[driver](specimens/numeric-report/main.vro) calls the same function through an ordinary
runtime pointer. Preserve widths 1 for 0/9, 2 for 10 and 20 for u64-max, and the
52-byte report bound. This protects reuse, not merely the ability to name 20.

Require these separate design-only controls:

- A closed const call may skip a failing primitive operation in an unselected
  branch; executing division by zero or overflow instead diagnoses at the request.
  The runtime call has the ordinary trap contract.
- A const fn with host I/O, a user operator, owned Text, a reference, a floating
  computation or an indirect call in an unreachable branch is ineligible at its
  declaration. Actual constant arguments cannot rescue the definition.
- An ordinary scalar function is not eligible merely because its private body
  happens to fit. A function-pointer call is not an eligible direct const call.
- Reject a constant depending on a runtime local and symbolic digit_count(N).
  A generic declaration may use a fully closed call such as digit_count(u64.max);
  a later substitution cannot rescue a rejected symbolic call or supply an
  equality missing when its body was checked.
- Reject cyclic constant-value dependencies; a recursive eligible function is
  independently checked but an unbounded evaluation exhausts the shared request
  budget. Nested calls cannot reset that budget, nor can a warm cache change it.
- A source-less dependency supplies eligible checked bodies and transitive
  dependencies; missing/stale bodies diagnose. Changing an eligible helper's body
  invalidates dependent constant evaluations even if API signature facts agree.

These are source/compilation-artifact obligations, not current evaluator tests.

### Symbolic dimensions and explicit slicing

Closed arithmetic dimensions fold, but generic bodies cannot depend on later
specialization to supply an unproved symbolic equality. These separate design-only
controls preserve unknown affine T without a Copy requirement:

```vero
fn ground[T](value: Array[T, 2 * 20 + 12]) -> Array[T, 52] { value }
fn assumed[T, const N: int, const M: int](value: Array[T, N]) -> Array[T, M]
where N = M { value }
```

Both accept. The analogous generic conversion from Array[T,N+0] to Array[T,N]
rejects without an explicit equality, even if every present caller uses a closed
number. Neither (N+12)-12 nor reordered operands gain an algebraic proof. A stated
equality cannot erase overflow/validity obligations of its original expressions.
At closed formation Array[u8,-1], overflowing length arithmetic and a u16 array
whose byte extent exceeds int.max diagnose; zero-sized elements retain their
separate logical-count rules. These are type/instance checks, not rechecked bodies
or a runtime attempt to allocate the invalid type.

Range values iterate with their declared endpoint policy. data[1..] does not create
a slice, and standalone ..=1 is not a value expression. Use slice/try_slice with
explicit exclusive int bounds; existing text controls retain UTF-8/error ordering.
No implicit end+1 conversion or overloaded range-indexing surface is adopted.

Formatting owns initialized digit storage with a reusable computed twenty-byte bound
and a bounded report array;
views of temporary digit owners last through ordinary append calls. Keep whole data
values u64 and only resident cursors int. A checked shift/add rewrite must not replace
checked multiplication: shifts discard high bits even when their count is valid.
Conversion destinations do not choose source expression widths. Resume the same owned
report and live two-byte buffered writer after partial acceptance: two report bytes
accepted, one emitted, one retained. Completion retry with no pending bytes still
flushes downstream, without rerunning aggregation or resubmitting accepted bytes.
The source's cross-target size-error table is a requirement, not 32-bit execution.

The [operator caller](specimens/numeric-report/README.md#fixed-operator-interfaces)
uses the same report route with borrowed checked addition and actual affine owners.
A generic Add[R,Output=O] wrapper moves unknown operands once; it does not infer Copy,
assume Output=Self, borrow owners implicitly or lift Result. Borrowed overflow leaves
its Number usable after the temporary operand dies. Owning offset overflow instead
returns the actual unchanged Number, retryable without reconstructing its counter
resource. Protected numeric errors and owning errors retain different dependencies.
Compare through independent shared origins; materialize a method value from its
receiver contract, admitting the same shared-input adjustment as a direct call.
PartialOrder's public Equal
requirement supplies an operation, not checked laws. Overlapping intervals make
<, <=, > and >= all false; require one left-method invocation per operator rather
than equality fallback, reversed dispatch or negation. Typed mixed-width shift
operands remain distinct despite the ordinary Rhs=Self declaration default.

The [compound-update module](specimens/numeric-report/updates/lib.vro) uses every fixed
in-place family, including a u64 shift count for u8 and ordinary floating arithmetic.
Its generic accumulate requires only AddAssign[R], not Copy or Add; Counter has no
owning Add at all. The affine Number receiver stays initialized and keeps its
borrowed counter through +=, while an owned Number RHS is disposed once after use.
A separate checked method refuses MAX+1 without changing the target. No implicit
fallible operator, copying, sentinel, allocation or rollback is justified.

Distinguish place-first updates from replacement: the computed index precedes RHS
reads and runs once (trace 1,2). Rebinding an independent owned descriptor does not
retarget the frozen address; borrowed descriptor storage retains its actual leases.
Reject RHS writes, moves, growth or retained overlapping references uniformly for
primitives and user types. On RHS propagation failure, cancel before crossed cleanup, preserve
trace effects and destroy the prepared token once. The guard can then increment the
still-live target from 42 to 43; the operator implementation never runs. Reject a
Result-returning assignment-trait method and assignment used as a value expression.
These outcomes require the ordinary call lifecycle, not a new operator privilege.
The combined source remains uncompiled/unexecuted; a legacy-compiler at/set-method
control cannot qualify indexed-place or compound-operator lowering.

Checked numeric errors have fixed variants, not interchangeable range labels.
With `minimum: i8 = -128` and `one: u8 = 1`:

| Expression | Required result |
|---|---|
| minimum.try_neg() | Err(NumericError.Overflow) |
| minimum.try_div(-1) | Err(NumericError.Overflow) |
| minimum.try_rem(-1) | Ok(0) |
| one.try_neg() | Err(NumericError.Overflow) |
| one.try_div(0) | Err(NumericError.ZeroDivisor) |
| one.try_shl(8) | Err(NumericError.InvalidShift) |
| u8.try_from(-1) | Err(NumericError.OutOfRange) |

These pure numeric failures retain no operand borrowing. Wrapping/saturating members
and rotations use the fixed primitive interfaces in the core, not inferred user
overloads or a different count policy.

Resident lengths/indexes use int; wire/file quantities retain explicit fixed widths.
Cross-target conversion and capacity failure must not silently truncate. Keep checked
integer overflow in optimized builds, MIN%-1 zero, negative shifts invalid, exact
versus truncating float conversion order, direct f32 literal rounding, gradual
underflow, and explicit fused multiply-add. The text witness above preserves exact
encoding, checked boundaries and actual input loans without implicit normalization.

The [named/piped report callers](specimens/numeric-report/README.md#named-arguments-and-pipes)
prepare named expressions in written order, then map their public interface labels
to parameter positions independently of target-local names. Retain actual returned
owners and use the same report/writer retry path. A pipe's explicit slot chooses
its receiving argument before ordinary RHS evaluation, including for dot methods
and callable fields; it neither replaces a written receiver nor creates hidden
scope/lifetime extension. The [slot witnesses](#pipe-argument-slots) distinguish
nested receiving calls, argument positions, and invalid marker scopes.

A direct mut pipe input reserves before factory evaluation. Temporary shared scalar
reads can finish there; activation still waits for callable completion when there
are no remaining arguments. Stored or returned descriptors are actual values, not
transported reservations. On later propagation failure, protect the actual error and cancel
abandoned reservations before a guard's observing cleanup; destroy prepared owners
once without invoking the abandoned callee. Normal parameter cleanup follows reverse
position order, then a remaining consumed environment, not reverse named-argument
preparation. A caller auxiliary must not destroy that transferred environment again.

Formatter changes preserve tails,
explicit disposal, parentheses, and ownership. Unknown attributes fail closed.

For representative helper extraction, generic wrapping, and callback substitution,
compare acceptance from the same public contract and preserved ownership regions.
Inlining a call's internal match, adding a block around a borrowed temporary result,
or hoisting a named owner can change those regions and destruction timing; these
are not behavior-preserving refactors by syntax alone. Diagnostics must explain real
borrow/move/cleanup causes with related locations. A valid new API may require an
explicit reference or view; adding a clone, box, unsafe escape, or deleted behavior
is not an unacknowledged successful repair.

Extract a field-disjoint operation while retaining a genuinely independent sibling
borrow. A narrow-reference helper preserves the inline operation; a broader whole-
owner receiver is not equivalent. Different field addresses do not make overlapping
referents or cleanup independent. No private-body permission repairs that mismatch.

The processor with private pending input, accounting, and configuration uses one
factory returning split borrowed parts. The chosen generic/callback contract is:

```vero
trait Message {
    fn len(self: ref Self) -> int
}
trait PendingSource {
    type Item[origin a]: Message where Self: origin a
    fn next[origin a](self: mut[a] Self) -> Option[Self.Item[origin a]]
}
trait AccountingAccess {
    fn record(self: mut Self, amount: int) -> void
}
trait ConfigurationAccess {
    fn enabled(self: ref Self) -> bool
}
struct Parts[P, A, C] {
    pub pending: P,
    pub accounting: A,
    pub config: C,
}
trait Processor {
    type Pending[origin a]: PendingSource where Self: origin a
    type Accounting[origin a]: AccountingAccess where Self: origin a
    type Config[origin a]: ConfigurationAccess where Self: origin a
    fn parts[origin a](self: mut[a] Self)
        -> Parts[Self.Pending[origin a], Self.Accounting[origin a], Self.Config[origin a]]
}
fn process_one[origin s, P: Processor, F](owner: mut[s] P, var account: F)
    -> void
where F: for[origin call] mut fn(
    target: mut[call] P.Accounting[origin s],
    config: ref[call] P.Config[origin s],
    amount: int,
) -> void {
    var work = owner.parts()
    match work.pending.next() {
        Some(item) => {
            let amount = item.len()
            account(mut work.accounting, ref work.config, amount)
            account(mut work.accounting, ref work.config, amount)
            let _ = item.len()
        },
        Option.None => {}
    }
}
```

Expected: accept with nonstatic owner dependencies and non-Copy message/parts/callback
values. No Copy/static workaround, returned-context threading, per-call parts
reconstruction, hidden clone/allocation, or dispatch is permitted. The concrete
factory checks real separation, not associated-family names. A whole-Processor
callback is incompatible. After all actual item/parts/callback dependencies end,
the owner can be used again. Repeated narrow calls rely on ordinary acquisition
and retention, not a callback-specific recovery clause or a private harmless body.

The concrete flat-field and grouped-accounting factories are both valid controls;
regrouping is not required merely to satisfy this interface. Late whole-owner
splitting after an existing pending borrow still conflicts; callers acquire parts
upfront or explicitly retain a remainder handle. Public named access views and their
one-pointer representation are not baseline requirements. Measure the actual ordinary
parts representation and checking cost. When draining iteration is available, retain
message order, reuse the same buffer, and preserve cleanup; replacing the buffer,
popping in reverse order, or cloning messages changes the task.

For cleanup precision, compose CounterCleanup, whose only field is an exclusive
counter reference and whose Drop increments it, beside an unrelated ByteView in a
hook-free outer record. After actual byte-view uses end, mutating/disposing the byte
owner before outer cleanup accepts. The counter remains retained through lexical
CounterCleanup destruction. An outer whole-value hook retains both dependencies,
regardless of an empty or counter-only private body. Replacing the ByteView with an
observing guard or captured resource retains its later byte access. Unknown non-Copy
field destruction keeps its universal obligations. This is ordinary composition,
not a narrowed-hook mechanism or transport-only whole-value call.

For computed-access alternatives, compare editing an angle in degrees with storing
radians, and contrast it with a validated update whose commit can fail. Account for
partial modification followed by an early error: a three-statement read/edit/write
sequence may skip writeback, while an ordinary mutable referent retains prior writes.
State whether a scoped accessor writes back on that edge; do not hide a fallible
commit in a destructor or infer rollback. Compare source ceremony and representation
with an owned result, callback, and explicit guard before adopting projection syntax.

For human/agent authoring, check whether the reader can predict acquisition, remaining
usable storage, cleanup timing, and the cause of a rejected borrow from source and
public contracts. Separate necessary ownership constraints from inference/diagnostic
limitations and boilerplate. Compilation and passing tests establish neither that
these rules are learnable nor that the requested application behavior was preserved.
