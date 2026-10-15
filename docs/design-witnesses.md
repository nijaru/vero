# Design witnesses

These are behavioral obligations for the [accepted core](core-design.md), not
claims that today's compiler accepts the snippets. Standalone snippets are separate
modules. Larger API relationships below are qualification scenarios, not fabricated
executed programs. The [language reference](language.md) owns implemented support
and [conformance](conformance.md) owns actual evidence.

Each witness protects a meaningful interaction. Implementations may consolidate
existing tests that cover it; this is neither a test-count target nor permission
to change expectations to whatever the compiler currently does.

## Candidate-model integrated stress test

The [borrowed-buffer pipeline](specimens/streaming-pipeline/README.md) supplies complete
library and driver source plus composition mutations. It tests uniform acquisition,
ordinary borrowing-resource RAII, and shared inferred captures as a **candidate revision**
to the current restoration/release baseline. Its expected observations are not execution
evidence or accepted-core obligations. Reconcile the core owner before adopting those
changes; do not specialize the generic lender to make the specimen pass.

## Value and reference acquisition

```vero
fn identity[T](value: T) -> T { value }
fn increment(value: &mut I64, amount: I64) -> Unit {
    *value = *value + amount
    *value = *value + amount
}
fn main() -> I64 {
    var n = 1
    increment(&mut n, n)
    identity(n)
}
```

Expected: return 3. The amount is copied before invocation; the direct exclusive
argument reserves then activates. Replacing amount with a retained overlapping
reference must reject, not produce alias-dependent 4. A function-value call with
the same signature has the same rule.

An ordinary `identity(parent)` where parent is an exclusive descriptor transfers
it. `identity(&mut *parent)` transfers a fresh child and preserves the parent slot.
A later parent use is allowed only after that child ends. Known identity does not
receive private permission to accept a suspended parent that the ordinary owning
interface cannot accept. Local descriptor relocation must not itself retarget
children or create authority.

## Generic destruction is ordinary

```vero
struct Guard['a] { counter: &'a mut I64 }
impl['a] Drop for Guard['a] {
    fn drop(self: &mut Guard['a]) -> Unit {
        *self.counter = *self.counter + 1
    }
}
fn discard[T](value: T) -> Unit {}
fn main() -> I64 {
    var count = 0
    discard(Guard { counter: &mut count })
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
struct Permit { id: I64 }
#[copy]
struct Point { x: I64, y: I64 }
fn take(value: Permit) -> I64 { value.id }
fn main() -> I64 {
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
nominal declaration rejects. Unknown or misspelled bracket attributes diagnose.

## Disposal and retained guards

```vero
struct Guard['a] { counter: &'a mut I64 }
impl['a] Drop for Guard['a] {
    fn drop(self: &mut Guard['a]) -> Unit {
        *self.counter = *self.counter + 1
    }
}
fn main() -> I64 {
    var count = 0
    let _ = Guard { counter: &mut count }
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

## Partial ownership and repair

```vero
struct Token { value: I64 }
struct Pair { left: Token, right: Token }
fn take(value: Token) -> I64 { value.value }
fn main() -> I64 {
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

A custom Drop ancestor prevents field extraction; a leaf's own Drop does not.
Fields reached through references, Box, indexes, or unknown representation are not
owned-record paths. Returning an extracted child must remain compatible with a
remaining guard's external accesses and destruction.

## Call interruption and prepared storage

```vero
fn set(value: &mut I64, amount: I64) -> Unit { *value = amount }
fn interrupted(value: &mut I64) -> I64 {
    set(&mut *value, { return 7 })
    0
}
fn main() -> I64 {
    var n = 1
    let result = interrupted(&mut n)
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

## Assignment observes the complete old RHS

```vero
#[copy]
struct Pair { left: I64, right: I64 }
fn main() -> I64 {
    var pair = Pair { left: 1, right: 2 }
    pair = Pair { left: pair.right, right: pair.left }
    pair.left * 10 + pair.right
}
```

Expected: return 21, not 22. Result-location optimization must not turn RHS reads
into reads of partially overwritten destination storage. If RHS exits early, the
target is not evaluated; completed RHS effects still occur. Replacement of an affine
old value runs its destruction only after RHS preparation, before installation.

## Reference matching and stored descriptors

```vero
enum Reading { Count(I64), Empty }
fn lend(value: &Reading) -> Option[&I64] {
    match value {
        Reading.Count(n) => { Some(n) },
        Reading.Empty => { None }
    }
}
```

Expected: accept and lend the original scalar payload, not an arm-local snapshot.
`match &value` always binds shared payload references, including Copy leaves;
`match value` acquires. A reference to a stored ByteView slot retains its container;
copying the stored descriptor retains its external data instead. Copy does not
manufacture mutable access or prolong a temporary owner.

## Continuing slots and origin adaptation

An inspector taking &T accepts an existing shared descriptor directly; asking the
caller to borrow that descriptor instead yields &&T and is a different contract.
Contrast inspecting T with inspecting its descriptor slot, and redirecting a
caller-owned reference through &mut &T. Copy view inputs need no enclosing borrow
merely to avoid duplicating their referents. A generic nonconsuming predicate taking
&Item must still work for both owned non-Copy Item and Item = &T; test explicit
referent adapters without silently flattening the generic contract or adding Copy.
These are authoring obligations, not evidence of implemented iterator/callback APIs.

An exclusive child derived from `&'slot mut &'data mut T` must not outlive the
outer slot loan. A shared descriptor copied from a slot may retain its own data
origin. Replacing the stored exclusive descriptor with an initialized replacement
can return the displaced whole descriptor; old children still refer to the old
referent, never the replacement.

Transferring an entire List[ByteView['long]] to a shorter valid origin accepts;
reinterpreting a continuing `&mut List[ByteView['long]]` as a short-element slot
rejects. Unknown mutable calls invalidate refinements without erasing actual loans.
Origin equality is neither actual presence nor peer disjointness.

A higher-ranked source callback relying on `'short: 'call` implied by its input
must not adapt to a destination that admits calls with only `'long: 'call`.
Endpoint well-formedness and ordinary variance polarity alone are insufficient.

## Restoration and complete destruction

```vero
struct Pair['a] { left: &'a mut I64, right: &'a mut I64 }
fn update['a](pair: &mut Pair['a]) -> Unit {
    *pair.left = *pair.left + 1
    *pair.right = *pair.right + 1
}
```

Repeated calls with independently borrowed fields accept. A swap-only implementation
also accepts. Same-typed supplier alternatives are correlated affine permutations,
not independent choices that duplicate one exclusive source. Current checker
imprecision must not become a language prohibition. Genuine displacement, optional
extraction, and fresh replacement lenders retain their distinct suspension risks.

A restoring method must account for its entry referent even if its parameter or a
contained descriptor is replaced. Check a next implementation that stores an unrelated
child in its receiver and returns None: it rejects under `restores(self)`, while an
ordinary unmarked suspending helper remains legal. Returned references do not grant
inverse access to their underlying caller slots while their loans remain live.

The following hook must reject for complete-destruction restoration, not because an
empty final Item is uninitialized:

```vero
struct Node { value: I64 }
struct State['a] {
    parent: &'a mut Node,
    child: Option[&'a mut I64],
    replacement: Option[&'a mut Node],
}
fn suspend['a](state: &mut State['a], replacement: &'a mut Node) -> Unit {
    let parent = replace(&mut state.parent, replacement)
    let child = &mut parent.value
    state.parent = parent
    state.child = Some(child)
}
struct Item['call, 'data] where 'data: 'call {
    source: Option[&'call mut State['data]],
}
impl['call, 'data] Drop for Item['call, 'data] where 'data: 'call {
    fn drop(self: &mut Self) -> Unit {
        match replace(&mut self.source, None) {
            Some(source) => {
                match replace(&mut source.replacement, None) {
                    Some(replacement) => { suspend(&mut *source, replacement) },
                    Option.None => {}
                }
            },
            Option.None => {}
        }
    }
}
```

The source reference has been detached and its local descriptor ends, but the old
State still contains a suspended parent and child. A hook-exit check of only Item's
current fields would miss this. Obligations follow the entry loan through replace,
helper calls, and total field cleanup. A hook that temporarily suspends and then
releases the child accepts. Leaving a child field for automatic cleanup accepts
when that actual order discharges the obligation without conflicting cleanup uses.
Publishing that loan into new surviving storage during destruction rejects; an
explicit ordinary publish/finish operation may perform the intentionally different
transfer. Plain parent-descriptor destruction with an independently retained child
remains legal and does not prematurely resume that parent.

## Ordinary iteration versus lending

An ordinary mutable iterator must support retaining two successive disjoint items.
Use owned remainder state plus checked splitting; different runtime indexes alone
do not prove disjointness. Its Item is independent of this invocation's self loan.

A buffer-reusing lender must instead keep each result tied to that invocation.
The following generic filter is an accepted relationship, including cleanup of
non-Copy rejected items:

```vero
trait Piece {
    fn is_empty(self: &Self) -> Bool
}
trait PieceSource {
    type Item['a]: Piece where Self: 'a
    fn next['a](self: &'a mut Self) -> Option[Self.Item['a]] restores(self)
}
fn nonempty['s, S: PieceSource](source: &'s mut S)
    -> Option[S.Item['s]] restores(source) {
    loop {
        match source.next() {
            Some(item) => {
                if !item.is_empty() { return Some(item) }
            },
            Option.None => { return None }
        }
    }
}
```

A concrete implementation borrowing nonstatic external storage must satisfy this
interface without being forced to static. Rejected item destruction ends before
the next source borrow under the complete-destruction release contract; the returned
item preserves its source loan. Neither loan liveness alone nor final hook-field
readiness substitutes for that contract. Mutably operating on a returned Item may
invalidate restoration; this filter only uses shared inspection. Calling next
while a retained result still borrows the reusable buffer rejects. Family checking
must preserve the Self:'a domain and avoid treating projections as covariant by
examining one favored implementation.

## Closures and opaque adapters

```vero
fn above(limit: I64) -> impl fn(value: I64) -> Bool {
    fn(value) { value > limit }
}
fn once[T](value: T) -> impl[T] move fn() -> T {
    move fn [move value]() -> T { value }
}
fn viewer(data: Bytes) -> impl fn(self: &Env) -> ByteView {
    fn [move data](self: &Env) -> ByteView { data.view() }
}
```

Expected: Copy scalar capture, explicit owned unknown-T capture, and actual-environment
lending all work without heap promotion. Dropping an uncalled once environment runs
T's real cleanup. A consuming environment cannot lend its destroyed owned buffer.
An inferred shared capture cannot become a move because a factory needs to escape.

A scalar predicate captures a snapshot by default: changing the source threshold
from 10 to 20 after closure construction does not change its captured 10. With
`fn [&threshold](value: I64) { value > threshold }`, conflicting source mutation
while the callback remains needed rejects instead. Forced shared capture must not
silently copy a large Copy record or extend a dead local slot. `[move var x]` permits
writable environment storage even when the acquired source binding was immutable.
An explicit empty list rejects any free runtime capture.

A Copy environment that lends `&n` through an explicit shared self receiver must
lend its actual capture slot, never a temporary copy. Consuming adaptation cannot
return a borrow into the destroyed environment. A named origin-generic borrowing
function can supply a compatible `for[...] fn` pointer/callback; a function instance
whose origin was fixed by explicit arguments cannot become universal afterward.

General opaque return tests must also cover a noncallable iterator/adapter and an
opaque leaf nested in Result. Each position keeps one concrete hidden type; two
closure literals do not unify by signature. Public capture permission, actual
validity, Copy exposure, and variance are distinct. Fixed captured origins cannot
turn into fresh universal invocation binders.

## Fallible collection ownership

Try-push success puts the one prepared item into the list; refusal puts that same
item into the error. Recover a non-Copy item with Drop and borrowed dependencies
without requiring Copy/static, allocating an error message, or running the item's
destructor inside refusal reporting. Existing owner/content/capacity remain unchanged.
Metadata allocation failure must have the same publication discipline as payload
failure. Later ordinary error disposal runs the item's actual destructor.

Reserve must cover all promised insertions, including metadata and zero-sized
logical elements. A native injected allocator refusal, not only capacity overflow,
is necessary before declaring the native OOM path qualified.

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

Later external-memory APIs must prevent storage reuse until actual completion even
when the user-visible operation handle is dropped or forgotten. A cancellation
request is not a quiescence proof; pinning is not completion either.

## Numeric, layout, and authoring checks

Resident lengths/indexes use Usize; wire/file quantities retain explicit fixed widths.
Cross-target conversion and capacity failure must not silently truncate. Keep checked
integer overflow in optimized builds, MIN%-1 zero, negative shifts invalid, exact
versus truncating float conversion order, direct F32 literal rounding, gradual
underflow, and explicit fused multiply-add. Strict text validation/slicing must not
copy, normalize, repair, or erase the input loan.

Named arguments evaluate in written order even when mapped to different parameter
positions. Pipes evaluate the input once before their callable and other arguments;
they do not create hidden scope/lifetime extension. Formatter changes preserve tails,
explicit disposal, parentheses, and ownership. Unknown attributes fail closed.

For representative helper extraction, generic wrapping, and callback substitution,
compare acceptance from the same public contract. Diagnostics must explain real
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
    fn len(self: &Self) -> Usize
}
trait PendingSource {
    type Item['a]: Message where Self: 'a
    fn next['a](self: &'a mut Self) -> Option[Self.Item['a]] restores(self)
}
trait AccountingAccess {
    fn record(self: &mut Self, amount: Usize) -> Unit restores(self)
}
trait ConfigurationAccess {
    fn enabled(self: &Self) -> Bool
}
struct Parts[P, A, C] {
    pub pending: P,
    pub accounting: A,
    pub config: C,
}
trait Processor {
    type Pending['a]: PendingSource where Self: 'a
    type Accounting['a]: AccountingAccess where Self: 'a
    type Config['a]: ConfigurationAccess where Self: 'a
    fn parts['a](self: &'a mut Self)
        -> Parts[Self.Pending['a], Self.Accounting['a], Self.Config['a]] restores(self)
}
fn process_one['s, P: Processor, F](owner: &'s mut P, var account: F)
    -> Unit restores(owner)
where F: for['call] mut fn(
    target: &'call mut P.Accounting['s],
    config: &'call P.Config['s],
    amount: Usize,
) -> Unit restores(self, target) {
    var work = owner.parts()
    match work.pending.next() {
        Some(item) => {
            let amount = item.len()
            account(&mut work.accounting, &work.config, amount)
            account(&mut work.accounting, &work.config, amount)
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
callback is incompatible. After item, parts, and callback cleanup end, the owner's
restoration promise permits its next operation. A callback that mutates accounting
or its environment without the required restoration guarantee cannot substitute.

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
