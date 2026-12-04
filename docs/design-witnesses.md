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

Evaluate a surface change against the [shared invariants](spec/README.md#semantic-invariants),
not just its signature length. These existing complete programs connect the layers;
reuse their outcomes rather than creating a parallel example or test quota.

| Connected contract | Specimen or control | What the refactor must preserve |
|---|---|---|
| Descriptor acquisition and call-site reborrowing | [Reference controls](#reference-binding-and-access-controls) and [repeated exclusive inputs](#repeated-exclusive-call-inputs) | Direct, pointer and generic calls keep the same access plan for the same known input; a local type annotation cannot change value acquisition |
| Capture construction and invocation | [Closure program](specimens/closures/README.md), `capture_remainder` | Explicit construction precedes inferred acquisition; capture each body name once without upgrading permissions or pruning unused owners |
| Generic fallback and actual owner recovery | [Error composition](specimens/error-composition/README.md) | Defaults neither override determined arguments nor merge partial shapes; generic bodies stay symbolic and recovery returns the actual owner |
| Generic algorithms and ownership | [Shared search and mutable sort](specimens/stdlib/README.md#complete-callers-and-expected-outcomes) | Borrowed slice inputs admit unsized referents, preserve the comparator's ownership and domain, and permit explicit descriptor forwarding |
| Reference inspection and scalar access | [Iterator caller outcomes](specimens/stdlib/README.md#iterator-caller-outcomes) | Keep reference transport, shared clamps, slot leases, evaluation order and the selected generic interface |
| Stored descriptors and independent items | [Row-store cursor](specimens/row-store/README.md#why-the-iterator-owns-a-remainder) | Neither turn stored descriptors into place aliases nor treat metadata cleanup as release of data loans |
| Callback control and external completion | [Nested resource composition](specimens/closures/README.md#explicit-callback-boundaries) | Preserve return/propagation boundaries, writer capture loans and explicit flush/recovery policy |
| Public origins and abstraction | [Closure program](specimens/closures/README.md), `bounded_viewer` and `external_view`; [lending selection](specimens/stdlib/README.md#iterator-adapters-and-lending-selection) | Infer omissions from an independent expected contract, not private provenance, unconditional static or family covariance |
| Evaluation, errors and numbers | [Numeric report mutations](specimens/numeric-report/mutations.md) | Named slots, conversion abbreviations and error wrappers must not reorder effects, retype prior arithmetic or invent an error route |

These are preservation obligations when the operation and public contract are
intended to stay equivalent. A new owned parameter, capture, reference derivation,
or cleanup region can intentionally change them; record that semantic difference
instead of claiming a formatting-only refactor. Native and authoring qualification
remain distinct from reviewing the source.

### Reference binding and access controls

The [unified reference rules](spec/02-ownership-and-borrowing.md#unified-first-class-references)
distinguish lending the referent, borrowing descriptor storage, and transferring
the descriptor. Each of the following is a separate negative control:

```vero
fn unknown[T](var item: T) { let alias: mut int = mut item }
fn extract[T](value: mut T) -> T { deref value }
fn escape[origin slot, origin data, T](slot: mut[slot] mut[data] T)
    -> mut[data] T { mut deref deref slot }
```

The first rejects because symbolic T is not known to be int; using
`let alias: mut T = mut item` accepts. The second cannot extract unknown T
from borrowed storage; adding T: Copy permits a copy instead. The third lends
through continuing descriptor storage and cannot promise the longer inner
origin without the
required relation. Returning `mut[slot] T` accepts; initialized exchange with an
incoming `mut[data] T` can instead return the detached whole descriptor.

With `var parent: mut int = mut count`, `let child: mut int = mut deref parent`
lends the referent. `let slot: mut mut int = mut parent` lends the descriptor slot
and needs `var parent`; through it, `replace` exchanges descriptors.
`let child: mut int = parent` instead transfers the descriptor. A writable local
binding never upgrades a shared reference. Alternative patterns must agree on
the complete binding contract, including access and origins. Acquiring an affine
descriptor field through an owned custom-Drop ancestor rejects; a borrowed
pattern may lend its actual slot without extracting it.

A failed guard must not erase a loan retained by an ordinary assignment:

```vero
fn retained_guard() -> i64 {
    var input = Some(3)
    var retained: Option[ref i64] = None
    match mut input {
        Some(item) if { retained = Some(ref deref item); false } => {},
        Some(item) => { deref item += 1 },
        Option.None => {},
    }
    match retained {
        Some(value) => { deref value },
        Option.None => { 0 },
    }
}
```

Reject because the retained payload view conflicts with the next exclusive
acquisition, not because the payload is a provisional descriptor slot. A
nonescaping guard inspection accepts. Consuming a closure that captures a
reference still cannot extract an affine referent; lending through a borrowed
environment retains its actual receiver/storage lease.

### Reference-inspection controls

The [call-site borrowing contract](spec/02-ownership-and-borrowing.md#borrowing-at-call-sites-and-implicit-exclusive-reborrowing)
distinguishes descriptor transport, target reads, bounded shared-input borrowing
and exclusive children. Exercise an explicit shared borrow through
three reference layers, then pass the resulting descriptor through direct,
pointer, generic and pipe shared inputs. Each requires ref i64 and reads 4
without moving any exclusive descriptor. Both scalar addition orders using
explicit target reads produce 5; a borrowed u8 shift count read as 9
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

fn bump(value: mut i64) { deref value += 1 }
fn reuse_moved(parent: mut i64) { bump(move parent); bump(parent) }
fn wrong_layer(var parent: mut i64) { bump(mut parent) }

fn escape_slot[origin slot, origin data](value: ref[slot] mut[data] i64)
    -> ref[data] i64 { ref deref deref value }
```

`write_shared` rejects the shared clamp even after explicitly selecting the
integer. Replacing its write by a scalar read accepts. The explicit move in
`reuse_moved` transfers its descriptor; the second `bump` reuses
a moved value. Without `move`, a known `mut i64` input implicitly reborrows
and repetition accepts. `wrong_layer` borrows metadata storage, not the mut
i64 bump requires.
escape_slot cannot export data beyond its real continuing descriptor-storage lease
without origin slot: data.

Positive controls:

```vero
fn bump(value: mut i64) { deref value += 1 }
fn inspect_owner(value: ref Bytes) { let _ = value.len() }
fn owner_borrow(bytes: Bytes) {
    inspect_owner(bytes)
    let _ = bytes.len()
}
fn reborrow_twice(parent: mut i64) {
    bump(parent)
    bump(parent)
}
fn copy_out[T: Copy](value: ref T) -> T { deref value }
```

A borrowed target may duplicate T under public Copy evidence. This does not apply
to affine managed handles. Copying a stored shared descriptor preserves independent
data validity and all real inherited ancestry; it does not create a lease to the
dead parameter slot or erase other live loans and observing cleanup.

For `observe[T](a:ref T,b:ref T)`, ref int and ref ref int conflict in either argument
order when T has no independent constraint: each supplies its immediate target,
int versus ref int. Do not let the first operand choose the second's projection.
Call `observe(p, deref q)` when `p: ref int` and `q: ref ref int`: this
supplies matching reference types without copying an int. Fixing T to int or
using a monomorphic pointer does not remove that explicit descriptor read.
Likewise `add[int](p,p)` and an expected int output
do not peel p into owning int inputs; use explicit target reads. A failed
reference Add bound cannot retry a primitive implementation.

compound_target keeps a=16 and b=9 when rebinding an independent owned descriptor
during RHS preparation. Through continuing borrowed descriptor storage, replacing
that storage while its traversed lease remains live rejects. Abandonment cancels
only the operation's reservation, not completed effects, moves or real loans.

### Sequence-input view controls

Known slice inputs share one bounded view plan through direct, pointer, generic and
piped calls. This design-only program must return true:

```vero
fn size(values: ref Slice[int]) -> int { values.len() }
fn first[origin a, T](values: ref[a] Slice[T]) -> Option[ref[a] T] { values.get(0) }
fn call_size[F](values: ref Slice[int], read: F) -> int
where F: fn(ref Slice[int]) -> int { read(values) }
fn fill(values: mut Slice[int], count: int) {
    for index in 0..count { values[index] = index }
}
fn sequence_views() -> bool {
    var values: Array[int, 3] = [7, 8, 9]
    let inspect: fnptr(ref Slice[int]) -> int = size
    let lengths = size(values) + inspect(values) + call_size(values, size)
    let piped = values |> size(_)
    let parent = values.view_mut()
    fill(parent, parent.len())
    fill(parent, 3)
    let last = parent[2]
    var owned = List[int].new()
    owned.push(4)
    let length = size(owned)
    lengths == 9 and piped == 3 and last == 2 and length == 1
}
```

No owner/element Copy bound is introduced by either view. A Slice element hole may
infer from an Array/List, but unrelated unknown value T still preserves its original
type and acquisition; explicit identity[ref Slice[int]] requests a view. Jointly
inferred shared inputs must not let argument order choose a sequence projection.
Alias and phantom validity requirements remain checked. The explicit
`values.view_mut()` forms an active view; `fill(parent, parent.len())` reserves
its call-site child before the scalar read.

Separate negative controls: passing `mut parent` from a writable descriptor
slot lends that slot, not the slice. `fill(move parent, 3)` instead transfers
the slice descriptor and rejects later parent reuse. Also reject a later
argument retaining an overlapping shared element through activation.
A shared route cannot yield an exclusive slice. Returning a data-long slice through `mut[slot] mut[data] List[int]`
cannot erase slot; an explicit target borrow still retains that outer lease.
`let item = first[int]([1, 2]).unwrap()` followed by using item rejects when first returns
a reference to its slice input: the array's initializer lifetime was not extended.
Keep ordinary explicit view methods for independent stored-descriptor use.

### Native counts and refusal boundaries

The [slice driver](specimens/stdlib/main.vro) must return None for -1, int.min and
int.max optional lookups into its two-element array, including exclusive lookups;
negative slicing returns Bounds. Empty reverse traversal starts at len-1 = -1 and
performs no indexing. Direct negative indexing and negative split positions trap.
These are signed-domain obligations, not permission to omit bounds checks.

At a valid List[void] logical length int.max, `try_push(())` and
`try_reserve(1)` return `.CapacityOverflow` before overflowing length arithmetic.
The equivalent hosted `push` and `reserve` trap after the same preflight.
Separately, a representable positive count whose byte layout exceeds int.max
must fail preflight; recoverable insertion preserves the actual uninserted
affine item and all existing owners. Negative capacity requests trap on either
route rather than returning an allocation error. A bounded valid runtime fixture or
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
Explicitly fixing `identity[mut i64]` or selecting a monomorphic
`fnptr(mut i64) -> mut i64` instead selects call-site reborrowing. A live
returned child suspends overlapping parent use. A block result `{ parent }`
owns its value before delivery, as do tuple/field construction and the return
in identity's body. `move parent` forces transfer without changing the input
type. A static generic identity item chooses its instantiation per call. A void
result does not imply release: an ordinary callee may store its input descriptor
in a continuing writable slot. Identity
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

- With a ready `parent: mut int`, `identity(parent)` and `generic(parent)`
  transfer: their input type is inferred from the operand. `identity[mut int](parent)`,
  `concrete(parent)`, and a `fnptr(mut int) -> mut int` call reborrow: their
  exclusive input is independently known. Explicit `move parent` transfers on
  all routes. Inside each body, the plain typed local, field, result or assignment
  RHS still transfers a descriptor. Removing saved's redundant annotation
  preserves that acquisition.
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
finish before each reserved child activates. The generic invoke body can lend
a child through the declared exclusive input, without rechecking a concrete body. forward transfers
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

The [iterator's storage controls](specimens/stdlib/README.md#iterator-caller-outcomes)
and [closure construction callers](specimens/closures/README.md) give the exact
observations. Explicit child requests must not consume the parent, including in a
field literal, through a constructor pointer, or in an Array-to-Slice view. An
immediate literal can share the preparation opportunity but activates before
outer delivery. A plain local view activates immediately; a completed RHS
cannot delay activation until the assignment destination is evaluated.

Important separate controls: let child=parent and let child:mut T=parent both move;
`let child: mut T = mut deref parent` explicitly requests a child. Returning an owned parameter
or arm-local descriptor transfers; explicitly borrowing its external target is also
allowed. Returning metadata/owned local backing still rejects. A child through
borrowed mut[slot]mut[data]T cannot escape for data without the required relation.
A captured descriptor's plain return consumes its owned environment in concrete and
generic code. Explicit mut deref capture instead lends through its environment and
retains the real invocation lease. An annotation cannot choose between those plans;
a lifetime failure cannot silently retry as consuming invocation. No owner cleanup
or held-result dependency is bypassed.

## Named regions and partial-self access

Use [named regions](spec/02-ownership-and-borrowing.md#named-disjoint-regions-partial-self-borrowing)
to support a lender and sibling work without exposing fields. In a library
module:

```vero
pub struct Processor {
    pending: int,
    accepted: int,
    enabled: bool,
    cache: BorrowCell[int],

    pub region input { pending }
    pub region accounting { accepted }
    pub region policy { enabled }
}
pub fn processor() -> Processor {
    Processor { pending: 7, accepted: 0, enabled: true, cache: BorrowCell.new(0) }
}
impl Processor {
    pub fn item[origin a](self: mut[a](input) Self) -> mut[a] int {
        mut self.pending
    }
    pub fn record(self: mut(accounting) + ref(policy) Self) {
        if self.enabled { self.accepted += 1 }
    }
    pub fn count(self: ref(accounting) Self) -> int { self.accepted }
    pub fn total(self: ref Self) -> int { self.pending + self.accepted }
}
```

A separate caller imports only `Processor` and `processor`:

```vero
fn process(p: mut Processor) -> int {
    let item = p.item()
    p.record()
    deref item += 2
    p.count()
}
fn region_control() -> (int, int, int) {
    var p = processor()
    let count = process(mut p)
    let a = fn() { p.count() }
    let b = fn() { p.count() }
    (count, a() + b(), p.total())
}
```

Expected: (1, 2, 10). The input loan stays live across record. The two shared
accounting captures coexist, as does a whole shared read while those captures
remain live (move the total call before a and b). The item/record sequence
also accepts directly on an owned writable p. Neither route can access private
fields by importing a region name.

- Insert another `p.item()`, `p.total()`, or a whole-owner move, replacement,
  or disposal before `deref item += 2`: reject overlapping access. Replace
  record's declared receiver by whole `mut Self` without changing its body:
  the caller still rejects, even though the body accesses the same fields.
- Inside record, attempting to write enabled, read pending, or pass self to a
  helper taking whole `ref Processor` rejects. Wrapping the access in a closure
  does not widen its authority. A helper receiving only the actual permitted
  fields accepts. Listing accounting twice in a receiver or assigning accepted
  to both accounting and input rejects at the declaration.
- Reorganizing private fields without changing region names, behavior, or
  published marker facts preserves the caller. An inferred capture of
  `p.count()` borrows only accounting, not cache; a whole-self receiver instead
  captures the entire footprint. The [scoped spawn controls](#thread-transfer-and-scoped-spawn)
  also distinguish those footprints through their Send/Share properties.

Use the [split-parts control](#numeric-layout-and-authoring-checks) at a
trait boundary; a region-qualified inherent receiver is not a first-class
stored reference type or a trait-level effect set.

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

### Dropping named Copy values

Given `let n = 7`, `drop(n)` warns and leaves `n` usable;
`drop(move n)` transfers it. Check the resolved standard identity, not the
written name. Neither `drop(handle)` nor `let _ = handle` implicitly shares
an affine handle. The registry witness below distinguishes actual independent
claims from ordinary ownership transfer.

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

Expected: return 2. `@derive(Equal)` publishes one field-wise equality implementation;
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
or equality between different operand types.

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

## Closed derive controls

Use [closed derives](spec/05-generics-and-traits.md#closed-structural-derives)
on the same key, not unrelated hand-written operations:

```vero
@derive(Copy, Clone, Equal, Order, Hash, Debug)
enum Key { Vacant, Live(u8, u8) }

@derive(Clone)
struct Samples { data: List[int] }
```

- Compare Vacant with Live(0, 0), then Live(1, 9) with Live(2, 0) and
  Live(1, 8) with Live(1, 9). Tag order comes first, then lexicographic field
  order; the generated PartialOrder agrees. Replace the fields by manually
  comparable probes that record calls: a first-field mismatch must not call
  the second field's comparator, and different variants compare no fields.
- Feed derived Hash into an erased `mut dyn Hasher` that records bytes.
  Vacant writes the eight-byte little-endian zero ordinal; Live starts
  with the eight-byte little-endian ordinal one, then hashes its active
  fields in declaration order. Independently constructed equal Live keys
  produce identical streams. Instrument the writer or field implementations,
  not the final digest alone.
- Clone Samples and mutate the clone's first element: the original stays
  unchanged and remains usable. Plain acquisition of Samples still moves,
  and deriving Copy on it rejects. On forced allocation refusal this standard
  List clone aborts without unwinding. List's `try_clone` reports refusal;
  Samples gains no derived TryClone. Cloning Text instead shares immutable
  backing in O(1), not a deep copy.
- Separately remove Equal but keep Order, or remove Equal but keep Hash:
  reject even if a manual Equal impl exists. Substitute a float field:
  deriving Order and Hash rejects (the type may still use PartialOrder).
  Adding custom Drop to a nominal Copy or Clone derive rejects. Derive
  entries Default and TryClone reject; a user trait named Clone cannot
  redirect the generated prelude Clone implementation.
- Derive Debug for a struct with a private field and format it into a
  bounded, allocation-free `io.Write` sink with no flush method. The
  field appears in the output; Debug does not redact it or expose it
  for direct field access. Make the sink refuse after a prefix: preserve
  the actual writer error without promising a resumable formatter cursor.

## Shared diagnostic derivation

The [diagnostic specimen](specimens/numeric-report/README.md#diagnostic-formatting-is-not-the-report-encoder)
owns the format and refusal traces. Derived Debug borrows the type's fields, including private ones, and
uses their Debug implementations without acquiring them or exposing their
layout to callers. Conditional bounds follow actual fields, not phantom arguments or Copy;
they do not restrict construction. Unsupported fields, overlapping impls and
exposed private identities still diagnose.

A write's accepted count is not a format cursor: generated fragment boundaries
are unspecified, and retrying the formatter can duplicate bytes. A returned error
can keep its actual Number alive after the sink dies. Sink cleanup does not erase
that owner's loans. Byte output can fail inside a scalar even when the offered
fragment is valid.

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

## Non-publishing Drop and explicit release

Use the [cleanup contract](spec/04-control-and-errors.md#cleanup-non-publishing-drop-and-explicit-completion)
to distinguish an allowed counter effect, explicit transfer, and a forbidden
write into a surviving slot:

```vero
struct Pool[T] { free: Option[T] }

@must_use
struct Lease[origin p, T] { pool: mut[p] Pool[T], item: T }
impl[origin p, T] Lease[origin p, T] {
    fn release(self: Self) {
        let Lease { pool, item } = move self
        pool.free = Some(item)
    }
}

fn released() -> int {
    var backing = 7
    {
        var pool: Pool[mut int] = Pool { free: None }
        let lease = Lease { pool: mut pool, item: mut backing }
        deref lease.item += 2
        lease.release()
        let item = replace(mut pool.free, None).unwrap()
        deref item += 3
    }
    backing
}
```

Expected: 12. Release consumes the actual lease and ends its exclusive pool
loan, but the pool now retains the backing loan. A direct write to backing
between release and checkout rejects, even though release returns void.
Omitting release and explicitly dropping the lease leaves this pool empty;
there is no automatic return. Silently discarding a bare Lease expression
violates must-use, which is not a compulsory release guarantee.

Compare this separate negative declaration using the same Pool:

```vero
struct AutoReturn[origin p, T] {
    pool: mut[p] Pool[T],
    item: Option[T],
}
impl[origin p, T] Drop for AutoReturn[origin p, T] {
    fn drop(self) {
        self.pool.free = replace(mut self.item, None)
    }
}
```

Reject at the generic hook: the prepared Option may hold a loan and the pool
survives. Initialized exchange in the dying subtree is not the problem.
The rejection survives moving the write into a helper, including one that
takes an owned envelope with an embedded exclusive reference to the pool.
Also reject these distinct publication routes:

- Copy a shared view into an external `BorrowCell[Option[ref int]]` or a
  synchronized slot through a handle: interior mutability does not hide
  surviving writable reach.
- Invoke a closure or erased interface that can write a surviving
  reference-bearing slot. Without a static bound limiting that reach to
  borrow-free storage, reject even if the particular target body is harmless.

Positive controls: [counter cleanup](#generic-destruction-is-ordinary)
still runs once, including via a helper taking `mut int`. A hook can form
and use a view in local storage or its own dying subtree, and can read
external storage. Non-publication does not mean side-effect-free cleanup.
Calling `Drop.drop` directly or taking it as a function value rejects;
`drop(move owner)` is ordinary consuming disposal.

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
fn read_ref(value: ref i64) -> i64 { deref value }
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
    for value in ref [1, 2] { sum += deref value }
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

Also use a supporting guard whose Drop clears a borrow-free `Option[i64]` slot.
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
Ending a head or destroying an unknown resource cannot create a new surviving
loan through Drop. Neither ends loans already held by surviving values or
installed by an ordinary call.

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
controls under [Core's preparation lifecycle](spec/02-ownership-and-borrowing.md#call-preparation-and-exclusive-reservations):

- A retained shared metadata view containing an exclusive descriptor cannot coexist
  with an overlapping activated target child. Initialized pointer bytes alone do
  not establish that the completed aggregate's capabilities are jointly usable.
- A nested Some containing a target reference activates before the outer literal's
  later scalar read; a block/call-returning capture initializer is likewise already
  active. Neither tunnels an outer reservation.
- While a target is reserved, let a later initializer call an ordinary helper
  that stores a shared view of that target in a surviving slot. Activation
  rejects while the view remains, even if that helper returned void. A variant
  that attempts the store from Drop rejects at the hook itself.
- After a reservation, let a later initializer exit with a protected error
  holding a shared view of the reserved target. Cancel only the abandoned
  reservation before crossed cleanup; recovery cannot reuse the target
  exclusively while the error retains its view. An outer still-continuable
  boundary keeps its own reservations. The separate interruption controls
  distinguish legal counter effects of cleanup from forbidden loan publication.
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
    items.try_push(8)?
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
    growing.try_push(7)?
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

The List access uses the post-append length and allocation, including when try_push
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
variant behaves like the prelude variant, not like a special keyword. For
`enum Color { Red, Green, Blue }`, a bare final `Green` after `.Red` warns even
without a bare constructor in scope: the binding still covers both Green and
Blue. Replacing it with `.Green` alone is nonexhaustive; `.Green | .Blue` tests
both cases without warning. Independently, irrefutable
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
`consume(word)` call or mutates it (`if { word.push(65); true }`).
Other rejections: a `mut` scrutinee guard that writes through an exclusive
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
are not transferred into pattern bindings or destroyed until an arm is selected.
Guard failure is not a rollback. If ordinary guard code stores a borrow of word
in continuing storage, keep that loan on either outcome. A later consuming
binding or discard while that loan is still needed must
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
A structural match on a shared reference binds shared payload descriptors,
including for Copy leaves. Matching the owned value instead acquires payloads. A reference to a stored ByteView slot retains its container;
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

The [owned-recovery specimen](specimens/error-composition/README.md#flat-extraction-without-losing-recovery)
compares early-exit bindings and consuming matches. Failed heads and ignored
successful payloads have different cleanup boundaries; neither implies propagation
or successful finalization. Borrowed payloads retain their slot loans. The else
branch sees the outer name, not the unacquired successful binding.

Reject a continuing else (including a possibly successful `?` alone), using
success names there, escaping a head-local borrow, or adding a guard outside
match. Or-pattern binding and selected-order cleanup rules still apply.

A mutable edit-or-append operation must compose without caller-written bounds
scaffolding, cloning, or a Copy/static bound on the element. This is accepted-design
source, not current List/get_mut support:

```vero
import std.alloc

fn replace_or_append[T](items: mut List[T], index: int, incoming: T)
    -> Result[Option[T], alloc.PushError[T]] {
    let Some(slot) = items.get_mut(index) else {
        items.try_push(incoming)?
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
no private-body permission is needed. Other surviving loans and later cleanup
uses still constrain both paths; failure is not a universal recovery promise.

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
fn choose[origin a](tag: ref[a] Tag, key: ByteView) -> Result[Selected[origin a], void] {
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
`fn ambiguous(tag: ref Tag, key: ByteView) -> Selected { ref tag.value }` rejects:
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
  address or destroying T. Direct, method and indirect calls reborrow an
  existing descriptor place when the exclusive input is independently known;
  after None there is no returned loan. An unfixed owning T input still
  transfers an affine descriptor.
- A short reference passed into either wrapper retains its short origin and every
  incoming lease. Neither get_mut nor consuming an argument extends it.
- Obtain two children at unrelated dynamic indexes and retain both: reject.
  split_at_mut supplies checked disjoint regions instead; immutable reference
  bindings can use it without writable metadata slots.
- Prepare the method receiver before evaluating index effects. Place indexing reads
  current metadata after those effects instead. Where ordinary borrowing permits
  rebinding the source reference, an already prepared receiver/result is not retargeted.

### Generic borrowing and explicit unsized domains

`fn identity_ref[T: ?Sized](value: ref T) -> ref T { value }` accepts
T = Slice[u8]. The unrelaxed `[T]` defaults to Sized and does not admit that
call. This restriction is independent of the reference descriptor's own size.
`fn empty[T]() -> List[T] { List[T].new() }` needs no redundant Sized bound;
a body checked with `T: ?Sized` instead cannot form List[T] or return T by
value without evidence of Sized.

Reject a bare owned Slice[T] parameter/result or inline field, not a shared or
exclusive reference to it. A borrow-only trait may admit slice referents; a
method-local Self:Sized condition must not restrict its other methods. A by-value
associated item/family remains Sized throughout its declared domain. A by-value
opaque result exposes Sized without imposing it on unrelated borrowed captures.
These are layout-kind requirements, not permission to infer outlives or other
trait assumptions from an output or a favorable body.

## Bulk copying and reservation

Both `List.extend_from_slice` and `List.try_extend_from_slice` duplicate Copy elements
under the [container contract](spec/03-data-and-containers.md), not an
affine transport exception. Source-composable generic use must retain the copied
values' real dependencies, not the temporary descriptor/element slots:

```vero
fn copied_loans() -> Result[i64, alloc.AllocationError] {
    let backing: i64 = 7
    var destination = List[ref i64].new()
    {
        let source = [ref backing]
        destination.try_extend_from_slice(source.view())?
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
  suffix on `try_extend_from_slice`. The hosted form instead aborts on OOM
  without unwinding. Argument effects are not rolled back and recoverable errors
  need no new allocation.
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
incremental `try_push` growth with a single preflight reservation can change
when refusal occurs. Preserve the specified state guarantees, not allocator
traces. Under
[hosted-storage optimization](spec/09-representation-and-tooling.md#operational-aliasing-and-optimization-boundaries),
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

The [projected job queue](specimens/stdlib/README.md#generalize-the-projection-not-the-keys-lifetime)
places an unrelated result type's `K: origin a` requirement on the callback
binder. Removing it from `for[origin a where K: origin a] fnptr(ref[a] T) -> ref[a] K`
must reject: input formation establishes the corresponding fact for `T`, not
for arbitrary `K`. For the well-formed type, the sorter can use the public
`K: origin data` bound at a shorter element borrow. Keeping a projected key
in use across a swap of its row must still reject. The type validity fact
is not permission to move borrowed storage.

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
swap must not bypass that rejection. In an ordinary function, removing the
parent assignment permits the store: continuing State contains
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

The [explicit release control](#non-publishing-drop-and-explicit-release) tests
the same retention boundary through a consuming interface. Replacing its borrowed
item with an owned allocation changes the test. Abandoning an unreturned lease
need not leave the pool nonempty.

A shared borrow of a container holding an exclusive descriptor requires readable
nested data, not that descriptor's exclusive authority. A shared child allows the
read; an exclusive child prevents it. Merely knowing descriptor bytes are initialized
is insufficient. Deferred exclusive references check this full promise at activation,
not reservation formation.

## Ordinary iteration versus lending

The [row-store cursor](specimens/row-store/README.md#why-the-iterator-owns-a-remainder)
and its [mutations](specimens/row-store/mutations.md) exercise two disjoint
exclusive items through generic Iterator-only wrappers. The items must remain
usable after iterator disposal: they borrow the backing data, not the current
invocation's self or local descriptor slots. Disposing the borrowed cursor does
not destroy referent elements or end the returned items' loans.

A generic loop need not put the iteration item in its public signature:

```vero
import std.iter.Iterator

fn count[I: Iterator](iterator: I) -> int {
    var n = 0
    for _ in iterator { n += 1 }
    n
}
```

The bound supplies the local item type. The wildcard disposes each actual
item before the next call; it does not impose `Copy` on `I.Item`.

Taking out the ready remainder enables a checked split; splitting through a
continuing slot keeps that slot's lease. Neither helper extraction nor indexing
can lengthen a short reborrow. Implicit cleanup of a suspended plain reference
is not ordinary acquisition of it. The separation proof must cover empty
endpoints and logical zero-sized elements, not rely on unequal indexes or
addresses.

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
interface without being forced to static. Clean up each rejected candidate before
retry. Its Drop cannot install a new retainer; a surviving loan previously placed
by ordinary code still constrains a later iteration. The accepted branch transfers the actual opaque Item[origin s],
after inspection loans end, without shorten/widen covariance. A count-only loop or
concrete Frame cannot establish this generic contract. Calling next while a retained
result still borrows reusable storage rejects. Preserve the full Self: origin a domain;
coincident call origins do not establish an inverse bound or family covariance.

### Selection and lazy adapters

The [iterator caller outcomes](specimens/stdlib/README.md#iterator-caller-outcomes)
cover owned pipelines, borrowed forwarding and Copy snapshots. A by-value adapter
must not tie a returned ordinary item to its local metadata. Forwarding `mut I`
keeps the actual cursor and remainder with the caller; direct next through an
immutable reference binding does not require a writable descriptor slot.

Replacing borrowed forwarding with an owned pipeline can change cleanup timing
on both success and refusal. Protect the selected or refused owner through
source and callback cleanup. Disposing the unrequested tail must not run the map
callback, and disposing a wrapper is not proof that every backing loan has ended.

The numeric report's [`visit_lending`](specimens/numeric-report/application/lending.vro)
acquires `mut L` as its loop source. The forwarding implementation yields precisely
`L.Item[origin call]` for each fresh borrow; an item retaining that borrow blocks the
next call just as it does on `L` directly. Instantiate the callback's `call` from
the actual symbolic Item index, not from the inferred lifetime of the callback
receiver. For the selector's `ref Item` predicate, the inspection borrow is a
separate origin. If a family ignores an index, its normalized output alone gives
no evidence for that index. Ending the loop on a callback error drops
the forwarding descriptor, not the caller's lender. The caller may resume the
same lender once the exclusive access has ended.

The [lending selector](specimens/stdlib/README.md#iterator-adapters-and-lending-selection)
must keep the full fresh-family `L: origin call` predicate domain. A short inspection
borrow alone does not stop a predicate from saving carried source data and returning
false. A selected item can outlive the predicate's configuration, not the source
storage it borrows. Copying independent shared data from that item can keep reuse
blocked after candidate disposal; borrowing the candidate's local slot cannot
escape, and inspection through `ref Loan` cannot export longer exclusive-inner
access. Neither shortening nor widening an invariant family index repairs these
cases. The PieceSource control separately requires its associated Piece bound.

### Lending conversion and collection

The [collection recovery caller](specimens/streaming-pipeline/README.md#collection-recovery-policy)
borrows its producer rather than returning an owned source beside a source-borrowing
candidate. Decode/copy failure carries the actual Item[origin s] and cause. Preserve
that invariant family, source loan and candidate through insertion-environment cleanup;
no Copy/static bound, local-slot view or reconstructed frame qualifies this outcome.
Lexical recovery must not eagerly acquire an item still borrowed by decode success.

Parse and Own errors retain the current candidate. That loan blocks reuse of
the producer even after the insertion callback has cleaned up. Insert carries
only the fixed E from a callback on an independent owned Row: once that variant
is selected, there is no candidate loan, but any dependencies in E still count.
Read carries no candidate and does not promise retry from the same position.

Reserving outer List slots does not reserve the payload's storage. The specimen's
Parse and Policy paths do not qualify Own: native allocation refusal must preserve
the candidate and accepted prefix so the caller can retry copying the same frame
or abandon it without another `next`.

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
The separate [inherited signature fixture](../tests/fixtures/traits/inherited_signature.vro)
exercises the counter program above.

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
reverse normalization of an associated type. Qualified trait values infer their arguments
before defaults, but dot lookup with multiple receiver-matching instances still
requires qualification. All forms retain frozen Copy-or-Move acquisition and readiness.

A generic literal follows the same check-once contract, not a named-function
privilege: let preserve = for[T] fn(value: T) -> T { value } admits independent
u8/u64 calls. An ordinary monomorphic literal without declared/expected universal
binders cannot acquire polymorphism merely from conflicting calls. Captures are
constructed outside invocation binders and preserve their actual types and loans.

## Default preparation, callable shapes and everyday output

The [complete application](specimens/numeric-report/application/README.md) owns the
report, counter and cache observations, including exact cleanup traces. Keep
declaration-owned defaults and full-arity callable forwarding distinct from
allocation choice, opaque result identity, and runtime dispatch.

The [configured report flow](specimens/numeric-report/application/README.md#loading-computation-and-output-are-separate-operations)
also separates actual computation from writing and completion. Replacing output of
the computed Summary with a path/threshold report must not silently reparse or rerun
policy. Construction refusal must not run installation policy or replace continuing
state; output/completion failure must preserve only the owners its typed error
promises. The guide owns the combined traces, including no output on summary failure.

Matching call signatures do not equate distinct opaque result identities.
Hidden duplicable captures do not expose Copy, and an input-Copy-only adapter
does not cover affine inputs. Access through a borrowed callback retains its
actual frame and descriptor leases; invoking it through `mut` does not certify
release of earlier dependencies. Use ordinary generic storage when one concrete
callable type suffices and explicit erasure when heterogeneous runtime storage
is required. Neither path may silently clone, box, or require static.

The [default callers](specimens/numeric-report/application/README.md#canonical-defaults-and-full-arity-projections)
distinguish exact-item omission from full-arity projection. Replacing the constant
scale with an earlier parameter, a runtime call, or a borrow of a local rejects
at the declaration. A declaration `fn choose[T](value: T = 7u8) -> T` also rejects:
a default cannot fix T, even if all current callers supply u8. A checked default
outside the fixed scalar or literal-view types cannot be used to construct owners
or hold loans. Changing the normalized value is an interface change.

The prepared-call route acquires the written owner before fallible work starts,
then destroys it on refusal without running later preparation. Moving preparation
into an earlier written argument could instead refuse before the owner exists.
That refactor changes behavior; it is not a mechanical rewrite of omission.

The [printing contract](spec/07-numerics-and-text.md#io-and-formatting)
owns defaults, sink requirements and hosted exit. In the
[Write-only workflow](specimens/numeric-report/application/workflow.vro), generic
forwarding must preserve the sink's error type and the caller's Summary without
requiring Output, creating a stdout handle or adding a flush. Calling
`io.Output.flush` explicitly selects the public trait operation; importing its
module does not activate methods.

Presentation borrows affine and managed inputs without acquiring another owner.
Those shared loans can already conflict with writes in later arguments.
`print(first(), second(), sep: "")` completes both arguments before rendering;
in `f"{first()}{second()}"`, OOM while formatting the first field aborts without
unwinding or running the second. Use `text.try_build` with explicit fallible
appends when the caller must handle allocation refusal. The [direct count output](specimens/numeric-report/application/calls.vro)
needs no owned snapshot. The [image report](specimens/numeric-report/application/README.md#exact-text-on-an-ordinary-writer)
keeps punctuation exact through a custom `Display`, and the refusal control
prepares even reordered named options before reporting the first fragment error. The [resumable text report](specimens/text-records/README.md#resumable-text-delivery)
instead retains the encoded owner and byte cursor: rerendering after a partial
write can duplicate accepted bytes, and the cursor need not be a scalar boundary.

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

For the stateful callback program, compare `counter.call(inspect(ref counter))`
with the body of an extracted helper taking `callback: mut F`, `F: mut fn(int) -> int`
and `inspect: fnptr(ref F) -> int`: `callback(inspect(ref callback))`. Both reserve
the actual receiver, let the scalar inspection finish, then invoke it once. If a
second argument retains a shared view into that receiver through invocation, reject
at activation. Nothing borrows a Copy snapshot or transfers the environment.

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
fn bump(value: mut int) { deref value += 1 }
fn needs_metadata(slot: mut mut int) {}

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

The [admission retry caller](specimens/closures/main.vro) returns the actual
anonymous environment on refusal. Its captured work holds an exclusive counter
loan; the caller cannot read the counter while pending work still holds it.

This case uses an explicit owning self because the body returns the whole callback.
An ordinary consume fn needs no receiver binding when it only extracts captures or
runs cleanup. Captured bindings and self refer to one owner: after transferring
work or data, acquiring the incomplete self rejects. Refusal must not clone,
rebuild a new literal type, invoke work, or discard its original captures.
Returning the environment in Result does not require allocation.

### Callback scope and resource composition

The [scoped callback specimen](specimens/closures/README.md#explicit-callback-boundaries)
owns the write, completion and invocation traces. A skipped body still cleans
up the captures it acquired. Copy permits repeated consuming calls on acquired
copies, not reuse after a forced move of the original or duplication of an
affine receipt.

For a cleanup-order
mutation of `skipped`, let two independent owned guards append `A` and `B`,
respectively, on destruction. Construct them in that order, then add a third
initializer that can refuse. Both skip and interrupted construction log `BA`.
If a consuming invocation returns the actual `A` guard, only `B` drops inside
that invocation. A record captured as one guard still drops its fields in declaration
order.

The fresh scratch loan cannot escape through fixed U/E. Return and `?` target
the callback; a loop break cannot cross that function boundary. Ordinary
argument ordering still rejects acquiring an affine capture needed by a later
operand. An explicit mut-target capture instead reborrows its target without
acquiring the referent; inference cannot make an immutable scalar capture writable.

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

In the report's [stored producer](specimens/numeric-report/application/results.vro),
`fn(minimum: u64) { make_selector(minimum) }` infers the public result type of
that call. Adding a return of the same selection type on another branch preserves
the result and its ownership; returning a bool on that branch conflicts. The
generic storage helper does not supply the selection type. In contrast, removing
the result annotation from a literal returning a captured ByteView without an
expected interface must request a result type rather than silently export the
captured origin. Writing `-> ByteView` uses normal elision; writing its origin
can preserve the intended independent data relationship.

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

Check the generic consumer against only the factory requirement's opaque bounds.
A trait-method result may depend on enclosing trait parameters and method origins,
not method type/const binders. Move a combinator that needs such a binder to an
ordinary generic helper. For example, this helper can keep both actual predicate
environments without claiming their types are equal:

```vero
fn both[F, G](first: F, second: G) -> opaque[F, G] fn(int) -> bool
where F: fn(int) -> bool, G: fn(int) -> bool {
    fn[first, second](value: int) { first(value) and second(value) }
}
```

Require these distinctions:

- Branching between two calls to the same implementation at the same indices
  accepts even with different runtime limits. Mixing outputs of two
  implementations rejects distinct opaque identities, not incompatible call
  signatures. Different closure literals on separate paths in one factory also
  reject. Erasure below supplies an explicit heterogeneous alternative.
- Changing G in the helper can change the hidden type. Moving that dependency
  into an opaque result index on a trait method that declares G itself rejects.
  Method origins, in contrast, substitute normally without introducing a new
  identity per call site at the same applied origins.
- A factory implementation that explicitly exposes a checked Copy result lets
  a statically selected call use it; private scalar captures alone do not. A
  generic consumer checked against a weaker trait requirement cannot acquire
  Copy from either an eventual implementation or an inherited default body.
- A selector borrowed from its source prevents conflicting mutation/destruction
  and cannot escape its source. Copying a shared input descriptor neither
  borrows the dead parameter slot nor erases inherited loans. Requiring static
  instead of the declared receiver domain or adding an input bound rejects.
  Narrower hidden dependencies and stronger checked outputs may conform,
  without strengthening the generic caller's view.

### Opaque dependencies and guarded Copy

```vero
fn snapshot[T](value: T) -> opaque[T] (fn() -> void + (T: Copy => Copy)) {
    fn[value]() { let _ = ref value }
}
fn keep[F](callback: F) -> (F, bool) where F: fn() -> void {
    callback()
    (callback, true)
}
fn snapshot_twice(value: int) -> bool {
    let first = snapshot(value)
    let second = first
    first()
    second()
    true
}
```

Expected: the scalar callback copies. An affine T can still pass through
`snapshot` and `keep`, but copying its callback is not promised. In the
scalar case a version of the factory omitting the implication must reject
the second acquisition of the original. A hidden non-Copy capture invalidates
the implication; an unconditional Copy promise for unknown owned T also rejects.
Prove the implication from the representation assuming T: Copy, not by assuming
its consequent. There is no converse: a different factory may return a Copy
callback even when T is affine.

Reject a hidden phantom index or callable domain depending on an unlisted
origin, even with no stored reference. For example, a factory over
`value: ref[a] T` returning a closure that captures value needs
`opaque[origin a, T]`; neither index can be omitted. An origin bound entirely
inside the returned callable's own invocation is not a free dependency.
An escaping factory-local borrow still rejects even with otherwise complete
indices. A Result with an opaque success type retains that same hidden identity
and its dependencies when forwarded by an ordinary generic helper.

### Named first-order family controls

Use only ordinary associated types and origin-indexed families under the
[family rules](spec/05-generics-and-traits.md#coherent-traits-and-associated-members):

```vero
trait Views {
    type Item[origin a] where Self: origin a
    fn view[origin a](self: ref[a] Self) -> Self.Item[origin a]
}
struct Window[origin data] { data: ByteView[origin data] }
impl[origin data] Views for Window[origin data] {
    type Item[origin a] = ByteView[origin a] where Self: origin a
    fn view(self) { self.data }
}
fn inspect[origin a, V: Views](source: ref[a] V) -> V.Item[origin a] {
    source.view()
}
```

A nonstatic Window accepts when it outlives the actual invocation origin.
Retain the returned view, then replace the Window before using it: reject the
receiver loan exposed by the generic signature even though the concrete body
copies a descriptor. Applying the family outside its public domain or adding
Self: origin static only in the implementation also rejects. Equality of
normalized outputs does not imply equality of origins or provider types and
does not justify covariance of an unknown family.

When type selection varies by T, put T on the trait, not a family member. This
separate module uses an ordinary associated type:

```vero
trait SelectorFor[T] {
    type Selection: fn(ref T) -> bool
    fn make(self: ref Self) -> Self.Selection
}
fn apply[T, M: SelectorFor[T]](maker: ref M, input: ref T) -> bool {
    let selection = maker.make()
    selection(input)
}
```

Accept independent admitted trait applications for scalar and affine inputs.
Holding the selection needs no `Copy` bound; acquiring it twice does. A concrete implementation or an explicit public associated equality can
supply more facts; one favorable substitution cannot. The same pattern with a
const trait parameter can name a fixed array result, without permitting invalid
lengths or adding implementation-only domain restrictions. Unapplied family heads,
type/const-indexed family declarations and invocation-result reflection are
not accepted core constructs. Projections execute no producer or cleanup and
grant no access to private representation.

### Dynamic dispatch and erased callables

Use the [chapter 6 contract](spec/06-callables-and-erasure.md#dynamic-dispatch-dyn-trait-and-erased-callables)
to distinguish reborrowing, erased representation, and destruction:

```vero
trait Tick {
    fn read(self: ref Self) -> int
    fn add(self: mut Self, step: int) -> int
}
struct Counter[origin a] { value: int, drops: mut[a] int }
impl[origin a] Tick for Counter[origin a] {
    fn read(self) { self.value }
    fn add(self, step) { self.value += step; self.value }
}
impl[origin a] Drop for Counter[origin a] {
    fn drop(self) { deref self.drops += 1 }
}
fn advance(value: mut dyn Tick, step: int) -> int { value.add(step) }
fn through_erasure(value: mut Counter) -> (int, int) {
    (advance(value, value.read()), advance(value, 1))
}
fn test_erasure() -> (int, int, int) {
    var drops = 0
    let value: Box[dyn[origin _] Tick] =
        Box.new(Counter { value: 3, drops: mut drops })
    let view = value.as_ref()
    let duplicate = view
    assert(duplicate.read() == view.read())
    let _ = (view, duplicate)
    drop(move value)
    assert(drops == 1)
    let (first, second) = {
        var next = Counter { value: 3, drops: mut drops }
        through_erasure(mut next)
    }
    (first, second, drops)
}
```

Expected: (6, 7, 2) on successful hosted allocation. The first Drop is the
erased box's vtable destructor, the second is next's ordinary hook. Copying and
disposing of shared descriptors does not destroy the target. The known mutable
erased input reborrows before erasure and permits the short shared scalar read
before activation. Erasure itself neither reallocates nor relocates the
payload. Passing `move value` in through_erasure instead transfers that
descriptor; a subsequent call rejects. Replacing the scalar argument by an
overlapping reference retained through activation also rejects.

Require separate type/dispatch controls:

- Change the boxed annotation to `Box[dyn Tick]`: reject its default static
  object origin for Counter's borrowed counter. Returning the borrowed object
  beyond that counter also rejects. Allocating with `Box.try_new` then erasing
  preserves the actual Counter on refusal; assigning Counter directly to the
  boxed type rejects rather than allocating implicitly.
- Pass `p: mut[b] dyn[origin b] Tick` to a known
  `mut[a] dyn[origin a] Tick` input with `origin b: a` fixed by a short-lived
  token argument. The same-trait reborrow accepts; p can be used after the
  child ends. An ordinary local or continuing mutable slot with the shorter
  object type cannot weaken the mutable referent this way. Do not generalize
  to implicit trait upcasts, downcasts or arbitrary mutable invariance.
- Erase to `ref dyn Iterator[Item = u8]` with a conforming implementation.
  Omitting Item rejects. For an origin-indexed member, require a public equation
  across its declared domain, not equality at one chosen origin. Adding an
  ungated type-generic method or an implementation-specific opaque return makes
  the trait ineligible; a method gated with `where Self: Sized` remains outside
  the vtable and cannot be called on the erased referent. Fresh invocation
  origins on dispatchable methods are allowed. Check for residual `Self`
  after applying the public equations. The [event refill](specimens/event-service/README.md#refuse-report-and-refill)
  must keep a raw error from one event across another invocation and host
  disposal while allowing a second buffer to be reused after scalar projection.
  The raw error still prevents overwriting its own event before last use.
- Store two different stateful closure types as
  `List[Box[dyn mut fn(int) -> bool]]` with static captures and explicit boxes.
  Traverse by borrowing each payload mutably; invoking a stored stateful
  callback twice sees its previous update. Replacing the list element type by
  one inferred opaque callable cannot unify the two concrete environments.
  For a `Box[dyn consume fn() -> int]`, invoke once, transfer its actual result
  and clean remaining captures exactly once; calling the same box again
  rejects. An uncalled consuming box still destroys its captures.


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

Compare hosted and recoverable insertion with the same prepared item and
a list that needs to grow. On success both put that one item into the list.
With injected backing allocation refusal, `push(item)` aborts without
unwinding: a following statement and prepared guards' Drop hooks do not run.
`try_push(item)` instead returns the actual uninserted owner and leaves contents
and capacity unchanged. Use an affine item with a borrowed counter incremented
by Drop: the counter is still borrowed on the refusal path, the error owns the
actual item, and disposing of it runs its hook once. Refusal reporting neither
allocates an error nor runs that hook. Check refusal at either a metadata or
payload allocation where the implementation has both.

`push(item)?` rejects because its result is void. `List[T].new()` performs no
allocation and needs neither propagation nor an allocator argument in the
caller. After successful `try_reserve`, both insertion routes up to the
promised capacity perform no further backing allocation. Count/layout
preflight has a separate deterministic oracle in the
[native count controls](#native-counts-and-refusal-boundaries).

The same comparison applies to `Box.new` / `Box.try_new`,
`Text.from_view` / `Text.try_from_view`, and standard container
`clone` / `try_clone`. A borrowed text view remains a view, not a returned
owned input. For interpolation, force OOM in the first field's formatting:
`f"{first()}{second()}"` aborts before second runs. In the recoverable
`text.try_build` counterpart, propagate refusal before evaluating the
second field; the caller may handle the typed error and observe completed
effects of first. Do not infer a fixed allocation count from either spelling.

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
owns the abandonment and retry traces. Retry uses the actual List, refused item
and advanced iterator; it does not replay the accepted prefix. End inspection
loans before growth. Numeric tags and private helper bodies do not reveal which
parent counter a returned owner still borrows.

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

The [Box and Shared constructor controls](specimens/error-composition/README.md)
exercise the same owner transfer. Shared's payload validity bound applies at
formation, not as an extra requirement for recovering the refused item. The
[text constructor control](specimens/text-records/main.vro) distinguishes return
of the actual Bytes from `Text.from_bytes` on either UTF-8 or metadata refusal,
and return of the actual builder from `try_freeze` on metadata refusal. These paths
state what must survive; they do not force a native allocation failure.

Successful reservation covers all promised insertions, including metadata and
zero-sized logical elements. Before qualifying the native OOM path, inject
an allocator refusal rather than relying on capacity overflow alone.

## Error composition and infallible extraction

The [error-composition specimen](specimens/error-composition/README.md) owns exact
read, repair, retry and cleanup outcomes. Its [combined caller](specimens/error-composition/README.md#diagnostics-recovery-and-retained-completion)
distinguishes the original load error, a partial diagnostic write and a later
completion failure. Each has its own owners and progress. A reader's error
cannot be assumed to retain input. A Body error must carry any document that
survives; Incomplete keeps the successful document and actual failed buffer.
Completion-only retry does not rerun the body.

Use constructor function values such as `map_err(LoadError.Read)` for explicit
wrapping. If success also needs an owner, leave it outside an owning callback
and transfer it only in the selected branch. The same distinction governs
`ok_or` versus the specimen's local deferred helper: deferring the callback
body does not defer acquiring its captures. Neither adapter implies
Option-to-Result propagation; `doc.find(name).ok_or(ReadError.Missing(name))?`
states the missing-field policy explicitly.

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
- Keep unused-error cleanup compatible with the protected Some payload and
  with loans already stored in survivors. Drop cannot add a new surviving loan.
  A private harmless destructor body or a standard-library identity does not
  relax acquisition.
- Return the actual owned error before cleanup. Reject an error borrowing a local
  owner destroyed on return, and keep the backing loan of a retained ticket/error
  until its actual disposal or transfer. No harmless-Drop assumption for unknown T.
- Preserve successful `?` in its surrounding expression region, including temporary
  backing owners needed by an outer call. The existing control-head witnesses still
  distinguish that behavior from a literal match expansion.

### Lexical handler boundaries

The [handler specimen](specimens/error-composition/README.md#handler-regions-and-control)
owns the success and failure traces. When a nested operand fails, its cleanup
must precede recovery without cleaning already prepared outer arguments.
A continuing handler cannot mutate an earlier reserved place; an exit abandoning
the call cancels its reservations before crossed cleanup.

The [temporary Guard](#temporary-regions-and-control-heads) supplies both positive
spellings: `deref temporary(mut count).checked()?` and
`deref (temporary(mut count).checked() catch _ => { return Err(()) })` can read in
the surrounding expression region. A successful checkpoint preserves original
temporary completion order; it cannot revive an owner from an ended nested block,
callee or control head. Loans retained by the protected error or previously
stored in survivors still count.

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
fn rejected_view(guard: ref Guard) -> Result[never, ref int] { Err(ref guard.value) }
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
- Handle a stage's Result with `input |> parse(_) catch error => { fallback }`.
  Use `(input |> parse(_) |> check(_)) catch error => { fallback }` to make
  the whole pipeline the operand. This does not recover an earlier `?` exit.
  To consume the recovered result, group it before the next pipe, operator, call or
  projection. A second catch needs a returned Result; it is not a handler for exits
  from the first body. Parentheses add no lifetime extension. Pipe markers cannot
  cross a catch boundary, even if its operand is always evaluated.

The [fold outcomes](specimens/numeric-report/README.md#expected-combined-outcomes)
distinguish returning the failed item in E from storing it in the actual
progressed state. Neither implies rollback or puts the item back in the remaining
iterator. The buffered writer uses a match to validate and apply progress on both
outcomes.

## Incremental parsing and EOF

The [incremental P5 caller](specimens/incremental-pgm/README.md) consumes chunk
contents but never keeps a descriptor to a refill buffer. The output must survive
overwrite of the input backing. Completion on the last byte does not imply EOF.
A first-image caller preserves its unused suffix; an exact-image caller rejects
a later byte. An empty open chunk must not turn an unfinished token into a
truncation error. These are scanner and caller obligations, not a new
language-wide suspension or standard reader protocol.

## Buffered completion and external state

Use the [pipeline's completion scenarios](specimens/streaming-pipeline/README.md#completion-policy)
for the exact traces. The cross-contract controls are:

- A drain's count belongs to its pending input, not the caller's new write or the
  whole callback's output. A downstream count keeps its layer. After partial
  acceptance, only the unaccepted suffix stays with the sending buffer.
- In the owned-file helper, a primary Release error cannot carry a second release
  error. Earlier Body/Drain/Flush failures can carry the observed release failure
  without allocation. Consuming the handle must disarm automatic release even on
  error; the error type alone does not prove that release occurred.
- Replacing `with_buffer`'s propagation with explicit matches must preserve E
  during buffer cleanup on body failure, and the actual buffer during U cleanup on
  completion failure. User-defined destructors still have their ordinary effects.
  Neither returning the buffer nor finding no pending bytes proves retryability.

### Standard output at hosted exit

The [ordinary report entry](specimens/numeric-report/application/main.vro)
writes to the plain standard stream. Successful return does not schedule
another output operation. Returning a reporting error does not retry the
failed write, drain a caller-owned buffer or undo an accepted prefix. A closed
stdout must report a write refusal on the real entry path. This is not an
`Output.flush` witness: completion belongs to the explicitly buffered caller
below.

### Whole-report acceptance and flush

The [exact hosted report](specimens/numeric-report/application/README.md#resume-the-same-encoded-report)
encodes once. After accepting 11 of 17 bytes with an error, progress must
refer to the whole offer, not the active formatting fragment or a prior drain.
A refusal accepting all 17 must still propagate; an explicit retry offers
nothing. A writer reporting zero success for nonempty input must stop the
loop, not spin. Flush retry uses the actual continuing writer; it neither
re-encodes nor offers report bytes again. A flush can itself drain bytes
the writer already accepted.

### Completion-only retry with a retained result

The [retained-result helper](specimens/streaming-pipeline/retained/lib.vro) keeps
the actual U and failed buffer; `with_buffer` instead destroys U on completion
failure. Only a sink that permits retry supports another completion attempt.
The [specimen guide](specimens/streaming-pipeline/README.md#completion-policy) owns
the repeated-failure and abandonment traces.

A `map_err` closure that owns U acquires it at construction, even when completion
succeeds, so subsequent use of U in Completed must reject. The lexical handler
moves U into only the selected outcome. When U's destructor borrows a counter,
the parent counter remains unavailable while Pending owns U. Keeping U and E
outside the fresh writer origin excludes that writer loan, not every dependency
on cleanup or completion.

## Thread transfer and scoped spawn

Use [chapter 8](spec/08-concurrency-and-compute.md) to separate thread
transfer from concurrent access and from storage lifetime. These generic
checks use only public bounds:

```vero
fn require_send[T: Send](value: T) {}
fn require_share[T: Share](value: ref T) {}

fn send_not_share(lock: ref Mutex[int]) {
    var cell = BorrowCell.new(7)
    require_send(mut cell)
    require_send(cell)
    require_share(lock)
}
```

- The exclusive borrow of the cell can transfer when ready, and so can the cell
  itself. In separate mutations, `require_share(cell)` and
  `require_send(ref cell)` reject. The shared descriptor is Copy, but the
  referent is not Share. With a live cell guard, moving the cell rejects on
  the existing loan even though the unborrowed cell's type is Send.
- `Arc[BorrowCell[int]]` cannot supply the Send/Share proofs for
  `Arc[Mutex[int]]`: atomic ownership alone does not make the payload
  Share. The thread-confined Mutex guard itself does not become Send.
  Neither an arbitrary Share nor an arbitrary Send bound proves the other;
  adding a safe manual impl to make either check pass rejects.
- Erase the same Send implementation twice, once as `Box[dyn Tick]` and
  once as `Box[dyn[origin static] (Tick + Send)]`. Use a static implementation
  of Tick for both. A generic Send consumer accepts only the marked erasure.
  The marker on the erased type cannot be added if the actual target lacks it.
  Likewise an opaque callback must publish Send to a generic consumer;
  private scalar captures do not suffice.

For [scope drain](spec/08-concurrency-and-compute.md#structured-concurrency-scope-and-spawn),
let the enclosing function observe mutations even when the scope exits early:

```vero
fn run(left: mut int, right: mut int, finish: Result[void, void]) -> Result[int, void] {
    let l = mut deref left
    let r = mut deref right
    scope s {
        let _ = s.spawn(consume fn[move l]() { deref l += 10 }).map_err(fn(_) { () })?
        let _ = s.spawn(consume fn[move r]() { deref r += 20 }).map_err(fn(_) { () })?
        finish?
    }
    Ok(deref left + deref right)
}

fn scoped(finish: Result[void, void]) -> (int, int, Result[int, void]) {
    var left = 1
    var right = 2
    let done = run(mut left, mut right, finish)
    (left, right, done)
}
```

With both tasks admitted, fallthrough yields (11, 22, Ok(33)); a failure at
finish yields (11, 22, Err(())). If only the second admission fails, expect
(11, 2, Err(())): refusal does not abandon the admitted first worker. The
ticket discards in run do not end the loans or defer capture acquisition.
Repeat with a return or a loop break crossing the scope; reaching caller
reuse still requires admitted work and capture cleanup to be finished.

- Read left inside the scope after discarding its live task's ticket: reject.
  Borrow a variable first declared inside that scope in an admitted task:
  reject because its storage does not outlive the scope drain. Moving an
  independent owned Send value into a task is a different acquisition and
  can accept. Moving an owner containing a stack loan to a detached task
  still fails the static requirement.
- In the [region control](#named-regions-and-partial-self-access), spawn one
  task with an inferred `p.item()` capture and another calling `p.record()`.
  They may mutate disjoint input/accounting storage, with shared policy
  access, despite the unrelated non-Share cache. Replace the latter body
  with `p.total()` while the first task is admitted: reject the whole-owner
  borrow. As a separate marker test, two tasks reading only `p.count()`
  can coexist; adding a BorrowCell field to accounting invalidates its Share
  fact even if count's body does not read that field.
- Have a Send task construct and return a single-threaded `Shared[int]`.
  If its result is unobserved, dispose of that value on the worker before
  drain. Observing that same result through the ticket requires Send and
  rejects; disposing of captures on the worker is not evidence that the
  returned value can cross threads.

## Parallel and device boundary compatibility

The accepted [compute contract](spec/08-concurrency-and-compute.md) selects
placement ceilings and memory spaces, not compiler support or qualification.
Use the [parallel compute specimen](specimens/parallel-compute/README.md) for
the combined flow and these controls to isolate distinct admission failures.

### Portable and kernel ceilings

```vero
portable fn apply[F: portable fn(u32) -> u32](value: u32, callback: ref F) -> u32 {
    callback(value)
}
fn portable_control() -> u32 {
    let factor = 3u32
    let scale = portable fn[factor](x: u32) { x.wrapping_mul(factor) }
    apply(7, ref scale)
}
```

Expected: 21 with a bounded callee set. Extraction of the multiplication
into a portable helper, including across a module boundary, preserves the
contract. Remove the portable bound on F, or extract an ordinary unmarked
helper with the same body: checking must not rescue either from the known
invocation in portable_control. An arbitrary host fnptr or dyn interface
is not a portable indirect-call proof.

- Replace wrapping multiplication by ordinary `x * factor` for unrestricted
  input: reject a potential trap even if this caller happens to use 7 and 3.
  Likewise reject unsupported host I/O, blocking, allocation, recursion, and
  unbounded loops through helpers instead of looking only at visible arithmetic.
- In the chapter's map/reduce placement, the copied factor capture can be
  staged as a scalar. Substitute `portable fn[held = ref factor](x: u32)
  { x.wrapping_mul(deref held) }` over a host-stack factor: the device
  placement rejects its address space even when the origin outlives the
  launch. A Device buffer handle is not a host-accessible slice. Staging or
  transfer must be explicit when needed; there is no silent CPU fallback.
- Replace an otherwise trivial owned capture in an empty device traversal
  with a guard whose Drop increments a counter. Invocation count is still
  zero, but cleanup is not trivial and the ceiling rejects; acquisition
  cannot be erased to avoid checking destruction. An empty List is
  allocation-free to construct but not evidence of trivial generic cleanup.
- In the chapter's `kernel[gpu.workgroup]` transpose, stage the tile, barrier
  uniformly, then read via the ready tile. Reading the pending tile before
  the barrier rejects on readiness. Place the barrier under a lane-dependent
  condition, or in the per-lane callback: reject convergence even when each
  participating lane has a pending token. A helper using workgroup-only
  operations requires the matching profile, not baseline portable alone.
  Returning Workgroup or Local storage out of its region rejects independently
  of that profile. Missing capability at placement diagnoses, not fallback.

### Workload and completion controls

The [tone specimen](specimens/parallel-compute/README.md#tone-adjustment-on-a-cpu-or-gpu)
checks the selected host-result pointwise route, including capture eligibility and
observation failure. The following scenarios test the
[ordinary-code authoring goal](constitution.md#source-and-abstraction)
without choosing additional APIs:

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
  indexes or one exclusive host borrow do not prove worker independence. The
  [resident pair](specimens/parallel-compute/README.md#two-resident-stencil-passes)
  adds a dependency and admission control: if either dispatch might already
  access storage, later refusal must not return either owner. Check both
  passes' success before publishing either result.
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
  be the storage owner; putting a suspended exclusive reference in a guard does not
  make that descriptor ready. A borrowed scope must not return normally while
  external accesses remain possible, even after completion reports an error.
  The [rectangular transpose](specimens/parallel-compute/README.md#who-owns-the-buffers)
  makes this distinction concrete: a proven admission refusal preserves actual
  device buffers, while an uncertain enqueue or failed observation does not
  authorize their immediate reuse.

Keep these further scheduling and API controls distinct from the accepted
admission rules:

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
  Implicit promotion cannot select a different call shape or recover defaults for
  an abstract callable; explicit map invokes its callback per element.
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
not only dense tensors. Vary transfers, layouts, target capabilities, and reduction/error policies
within the selected space, sharing, and ceiling rules. A device Result payload must itself have a legal representation and
cleanup; arbitrary host resources do not become portable by appearing in Err.
Define an explicit reporting/completion boundary for failures observed later by
the host. Keep submission refusal, execution failure and synchronization failure
distinct when they permit different resource recovery. The strict CPU arithmetic and ordinary ownership rules are not relaxed
by a target choice; unsupported routes diagnose rather than silently change meaning.
For f32, (16_777_216 + 1) + (-16_777_216) yields 0 while
16_777_216 + (1 + (-16_777_216)) yields 1. A target reduction policy must name its
grouping; strict source cannot inherit an arbitrary device tree. Copy and atomic
root-counting separately prove neither payload sharing nor cleanup executor legality.
These bounded scenarios do not establish race freedom, backend completion,
or performance portability.

## Owned text and byte ranges

The [text specimen](specimens/text-records/README.md) owns the reload, observer,
output reuse and delivery traces. Its [mutations](specimens/text-records/mutations.md)
give the boundary cases. Use those paths to check the interactions:

- A temporary search key may end while the result still borrows the document.
  Conversely, discarding one view cannot release the loan of a copied descendant.
  Returning actual Bytes on rejection is not the same as returning a view of them.
- UTF-8 validation precedes grammar; row allocation interleaves with the scan.
  A later syntax error need not win over earlier allocation refusal. An unknown
  Result tag does not erase a successful view's possible loan; selecting the
  nonborrowing error allows repair of the input.
- A fresh observer prefix cannot survive in fixed state or error E, including
  through delayed cleanup. A detached owned error can survive the callback and
  the destruction of its other captures. An absent field can skip invocation
  without skipping capture acquisition or cleanup. E=never excludes only Observe.
- Offset-based `append_within` / `try_append_within` preserve the effects of
  a single formatter call without borrowing the output across growth. Offsets
  are not snapshots or owner identities. An overlapping live view still
  prevents exclusive access. A recoverable refusal preserves that call's
  contents and capacity, not the effects of earlier rendering.
- Copying into a compact cache makes the selected bytes independent of the old
  backing; keeping an owning range into that backing does not. Owned Text can
  transfer to the report without a retain; a second owner requires explicit sharing.
- A preview's error counts the offered snapshot, not the whole report. Resumable
  output instead holds the actual encoded owner and a byte cursor, which may split
  a scalar. Retry the suffix on the same logical output and retry failed completion
  separately, without reformatting or replacing invalid-looking byte fragments.

The [stable metadata index](specimens/text-records/README.md#stable-metadata-index)
keeps document-backed views across iterator cleanup. Copying a selected RowView
leaves no index-slot dependency on the copy, but retains the document loan; a
retained generic `ref RowView` still borrows the index. The ordinary IntoIterator
blanket suffices; no per-cursor conversion is needed. The same specimen's
partial-order case checks that a successful sort certifies nothing about
uncompared pairs. Comparator consistency is a condition for ordering guarantees,
not for memory safety or an optimizer assumption. See the [slice controls](#slice-algorithms)
for actual permutation and owner preservation.

## Slice algorithms

The stdlib specimen owns the [algorithm contracts](specimens/stdlib/README.md#slice-algorithm-contracts),
[costs and bounds](specimens/stdlib/README.md#invariants-and-costs), and
[caller traces](specimens/stdlib/README.md#complete-callers-and-expected-outcomes).
An insertion position survives both inputs but identifies no owner. A selected
element reference can outlive the query key, not the array. Popping instead
transfers the actual element owner and its dependencies without keeping the List
alive. Neither sorting nor popping may destroy an element that remains live.

`Slice.swap` uses initialized exchange through disjoint regions. Dynamic index
inequality grants no borrowing privilege. Equal indexes are a no-op only after
validation. These controls belong in separate trap modules, not the success
driver or the source-rejection suite:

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

Choosing a plain or fallible entry point sets the callback's expected result
shape. In `try_insertion_sort`, an integer-literal error infers int; all-Ok
without another constraint cannot infer E. Do not switch entry points based on
the callback body or on the desired result at the call site.

Sort and search forward the same comparator. Failure preserves its effects, the
actual error, and the current permutation, which is the retry input. A generic
audit wrapper must record completion before returning its R, even when R is Err;
early propagation isn't an equivalent wrapper. A temporary key can drop before
the scalar search result is used without affecting any stored owner.

The [iterator caller](specimens/stdlib/README.md#iterator-caller-outcomes) covers
the distinction between Result as selected data and Result as the fallible
callback's outer protocol. Named items and generic forwarding preserve that
distinction without specializing callback bodies.

Plain fold returns its actual affine state by extracting success from the
fallible engine's Result: its residual `FoldError[I,S,never]` is publicly
uninhabited. No Copy bound or fabricated error is needed.
Keep callback-before-source cleanup in both facades. Fallible row-store folds
still return the progressed iterator, state and error; lending refusal keeps its
actual selected candidate.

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

For an interruption control, replace the scalar input and earlier outer argument
with affine guards A and B. In `make_A() |> outer(make_B(), receive(_, prepare()?))`,
let `prepare` refuse after the marker is reached. Neither call invokes; B drops
before A because the marker does not rehome A into the inner preparation. Move the
fallible operand before the marker (adjusting the receiver signature accordingly):
the same two prepared owners drop in the same order. If recovery stays within the
argument and still produces its value, neither prepared owner is abandoned.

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
`inspect_after(value: ref int, after: int) -> int { deref value + after }`, the separate
negative module `value |> inspect_after(_, { value = 2; 0 })` rejects for the
intervening write to its prepared shared input, not for a missing explicit ref.
Do not make it succeed by copying value into an artificial scalar snapshot.
For an affine Bytes owner, `owner |> inspect_owner(_)` with a known shared input
must permit subsequent owner.len(): preparation borrowed rather than consumed it.
The sequence-view controls exercise the same parity for arrays and lists.

Input-first evaluation is consequential. This direct-call control must accept:

```vero
fn inspect_owner(owner: ref Bytes) -> bool { owner.len() > 0 }
fn save(pre: bool, owner: Bytes) -> bool { pre and owner.len() > 0 }
fn direct(owner: Bytes) -> bool { save(inspect_owner(ref owner), owner) }
```

With the same declarations, this separate negative module must reject the inspection
of the already-transferred owner, not the reference input or ordinary owning call:

```vero
fn inspect_owner(owner: ref Bytes) -> bool { owner.len() > 0 }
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
delivery cannot restore the source or destroy that operand again. Loans already retained by ordinary calls still constrain recovery; cleanup
cannot publish a new surviving loan. Binding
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

Expose conditional derives and Send/Share, variance, inhabitation, opaque
bounds, region names and regional markers, and operational ceilings as public
facts even when they derive from private fields. An at-node query for
`advance(value, value.read())` in the erased-call control must show the
reborrow/reservation and erasure plan, not a second type-check or dispatch. Do not expose those fields or a
hidden opaque environment as caller-accessible representation. A local closure query
can show source captures/modes but must label them local, and neither view is a claim
that a runtime object is ready. Text and JSON project the same checked facts, not
independent inference. Check selector ambiguity, byte-span containment, no-node/error
paths, explicit/inferred/defaulted arguments and competing-fallback failures, erased alias requirements and
stable binder kinds/scopes; a successful query must not add an explicit origin slot
or print a solver/loan-ID protocol as a proposed source repair. These are design
controls for inspection, not execution evidence.

Artifact qualification additionally compares a same-module file split (identical
facts) with a canonical-directory rename behind a facade (changed identity). Add
or remove a public field, variant, member, blanket/generated implementation and
wildcard export; retain their client-relevant facts, not private field paths.
Select an exported type alias and its public method, preserving alias route and
canonical identity; reject module/wildcard selectors and dependency-private access.
Adding `@must_use` to exported `Summary` changes the interface facts even when
its type spelling and output bytes stay fixed: ignoring `report(...)?` as a
statement now rejects instead of warning. A public type alias must not hide that
change. Changing a normalized value default changes the interface facts. Rewriting its
expression without changing the value does not. API-diff exit 0 still is not
behavior equivalence. Target/semantic/schema mismatches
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
proof instead. Equivalent requests through implied bounds, guards and origin-indexed
family projections must share the effective work bound rather
than reset it at subsystem handoffs. This specifies future qualification, not a measured latency
or a requirement to reject every recursive implementation declaration.

## Shared typed packs and recoverable presentation

The following separate design-only module exercises shared packs without a print
special case or Copy bound on its affine elements:

```vero
trait Score { fn score(self: ref Self) -> int }
impl Score for int { fn score(self) { deref self } }
struct Scored[origin d] { value: int, drops: mut[d] int }
impl[origin d] Score for Scored[origin d] {
    fn score(self) { self.value }
}
impl[origin d] Scored[origin d] {
    fn drop_count(self: ref Self) -> int { deref self.drops }
}
impl[origin d] Drop for Scored[origin d] {
    fn drop(self: mut Self) { deref self.drops += 1 }
}
fn scores[...T: Score](values: ...ref T) -> int {
    var total: int = 0
    for ...value in values { total += value.score() }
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
struct Tracked[origin d] { value: int, drops: mut[d] int }
impl[origin d] Tracked[origin d] {
    fn drop_count(self: ref Self) -> int { deref self.drops }
}
impl[origin d] Drop for Tracked[origin d] {
    fn drop(self: mut Self) { deref self.drops += 1 }
}
fn interior_ownership() -> bool {
    var drops: int = 0
    let owner = BorrowCell.new(Tracked { value: 1, drops: mut drops })
    let first = match owner.try_borrow() { Ok(guard) => guard, Err(_) => { return false } }
    let second = match owner.try_borrow() { Ok(guard) => guard, Err(_) => { return false } }
    let shared = first.get().value == 1 and second.get().value == 1
    let _ = second
    let _ = first
    var writer = match owner.try_borrow_mut() { Ok(guard) => guard, Err(_) => { return false } }
    let payload = writer.get_mut()
    payload.value += 2
    let busy = match owner.try_borrow() {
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
    let root = Shared.new(BorrowCell.new(0))
    let owner = root.as_ref()
    var writer = match owner.try_borrow_mut() { Ok(guard) => guard, Err(_) => { return false } }
    let payload = writer.get_mut()
    deref payload += 1
    let other = root.share()
    let _ = other
    let refused = match owner.try_borrow() { Err(.Busy) => true, _ => false }
    deref payload += 1
    let _ = writer
    match root.try_unwrap() {
        Ok(actual) => actual.into_inner() == 2 and refused,
        Err(_) => false,
    }
}
```

Both functions must return true. Busy-through-an-active-child must run and return
Busy, not fail a static payload-readiness check or take a snapshot. Other strong
claims can be retained/released without treating the writer's suspended payload as an acquired T.
No Drop/clone of Tracked occurs until the actual extracted owner is disposed.

Rejection controls: disposing/moving a guard while a returned slot reference is
still used; moving or destroying its cell while a guard remains needed; obtaining
mut T from a read guard; moving T out of a shared payload borrow; and changing
a BorrowCell's contained reference origin through covariance. A shortened or wrapped
child retains the actual guard-storage lease. A shared guard's covariance may
shorten permitted data origins but never retag/expose its original invariant cell.
Copying an independently stored shared descriptor retains its own origin; obtaining
a child through an embedded exclusive descriptor does not shed the guard lease.

The [complete registry callers](specimens/stdlib/README.md#shared-registry-and-actual-owner-recovery)
exercise separately checked detachment and both displaced-owner destruction orders.
Reentry while its writer remains held observes Busy; release then destroy permits
reentry. Weak upgrade during final-root cleanup instead observes a closed root,
not resurrection. The guide owns exact event counts and the recovery helper's
refusal/retry outcomes; an aliased try_unwrap call is runtime refusal,
not a static rejection. No cleanup or refusal rolls back earlier effects. Reader
count exhaustion refuses without changing state or allocating. Nested cell mutation
under an outer read guard remains explicit and legal, not evidence of deep purity.
Moving a pool lease into `Shared[BorrowCell[Option[Lease]]]` with a finite origin
rejects at formation, even if the cell starts empty. The constructor refusal
specimen still admits the same borrowed ticket through Box; the restriction is
on cycle-capable shared roots, not on heap storage or generic allocation.

These traces require no concurrent claim access or atomic count guarantee. The
closed-root observation still holds on synchronous reentry, including when cleanup
releases another weak claim. Cross-executor claim use needs its own contract.
These are source obligations, not executed tests.

## Inherited implementation contracts

The [numeric operator/formatter library](specimens/numeric-report/operators/lib.vro)
inherits fixed trait contracts rather than discovering interfaces from its bodies.
Keep its borrowed sum, actual-owner overflow recovery and exact drop counts.
Drop inherits an exclusive descriptor; an owning Add can use a writable
`var self` slot. A bare AddAssign receiver inherits its exclusive reference
type. Equal's bare right inherits the shared descriptor just as a written
`right: ref u64` does; scalar comparison uses `deref right` on either route.
Preserve independently bound input origins. Borrowed-number Add likewise
receives two shared descriptors. Number.debug explicitly
names Out for a local universal-origin fnptr but inherits the method's remaining
types. One selected type instantiation must still accept distinct invocation borrows.

The [sink](specimens/numeric-report/debug/lib.vro) binds bytes locally while its named
caller still uses the public input label. Keep its exact affine error and partial
formatting behavior. The [frame/source](specimens/streaming-pipeline/stream/lib.vro)
retains the declared Record/item relationships and family domains with omitted
results/binders; same-family lending must not become static or caller-specialized.
The [factory controls](#trait-factory-boundaries) distinguish a statically
exposed Copy promise from a weaker inherited opaque contract; generic
clients use only the latter.

Repeat an override's inherited type with the same declared shape: lookup,
acquisition and public interface facts remain unchanged. Changing a public
requirement from `ref T` to owning T instead changes caller acquisition and
must show up in the API diff. Alpha-rename trait binders without changing
checked acceptance.
With an omitted binder list, an outer same-spelled binder remains outer; without
such a binder the name is unbound. An explicit list names method binders by position
and kind. Repeating annotations must preserve expected origins; written type/const
applications retain named-interface rules. Reject mismatched shapes, stronger input
bounds/domains, hidden Copy assumptions, wrong public labels and missing required
bodies for their actual reasons. A written closed opaque result is not an omitted
result permission list. These specify contextual completion, not compiler execution.

## Scalar byte authoring

The [encoded-byte examples](specimens/numeric-report/README.md#encoded-bytes-not-character-arithmetic)
and [caller outcomes](specimens/numeric-report/README.md#expected-combined-outcomes)
show where byte literals replace numeric constants in parsing and formatting.
Preserve accepted input, error encounter order and report bytes. The refactor must
not change widths, validation, allocation or ownership: byte notation supplies a
u8 input even in the presence of generic fallback, not a new character type.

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

The [numeric specimen](specimens/numeric-report/README.md#output-and-resident-sizes)
uses one `digit_count` definition for both a constant storage bound and ordinary
runtime calls through a function pointer. Preserve that reuse, not just the
resulting capacity: hardcoding the bound would not exercise const evaluation.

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

The [numeric output specimen](specimens/numeric-report/README.md#output-and-resident-sizes)
owns the storage bounds, partial-write trace and cross-target conversion outcomes.
Views of temporary digit owners last through the append that borrows them. Keep
wire values fixed-width and convert only where resident storage needs an int.
Destination types do not choose source expression widths. A checked shift/add
rewrite is not checked multiplication: a valid shift can discard high bits.
The cross-target expectations do not establish native32 execution.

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

The [compound-update specimen](specimens/numeric-report/README.md#compound-updates)
uses the in-place interfaces independently of their value-returning counterparts.
Generic `accumulate` needs only `AddAssign[R]`, not Copy or Add. The affine
receiver retains its counter loan and remains initialized while the owned RHS
is handed off and cleaned up. A separate checked method can refuse; assignment
syntax does not acquire an implicit Result or rollback contract.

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

The [named/piped report caller](specimens/numeric-report/README.md#named-arguments-and-pipes)
combines the [slot controls](#pipe-argument-slots) with buffered retry. A pipe may
choose an argument slot, not replace the written receiver or extend a temporary's
lifetime. Exclusive activation waits for callable preparation even when there
are no remaining arguments. Cancel abandoned reservations before observing
cleanup. After invocation, clean up remaining parameters in reverse position
order, then the remaining consumed environment. Written argument order does not
change that order, and the caller must not clean the transferred environment again.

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
upfront or explicitly retain a remainder handle. Use this parts interface for generic traits; named regions provide a separate
inherent-method control, not first-class stored views. Measure the actual
ordinary parts representation and checking cost. When draining iteration is available, retain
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
