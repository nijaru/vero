# Design 11 · What a caller needs to know

**Adopted target, not a compiler support claim.** Use the
[specification](../spec/README.md) for today's language. The
[foundations review](foundations.md) compares alternatives and the
[application experiments](correctness.md) report what was tested.

**Leave a fact implicit when the expression, the public declaration and a
uniform rule settle it.** Changing what the program promises should be
visible where the choice is made. A caller shouldn't have to mark every
consequence of that choice or read a dependency's private implementation.

## Start with a file

Print the largest signed reading. Empty input prints nothing. A malformed
reading anywhere fails the command before it prints a result.

```text
import std.io.stdin
import std.num.parse_int

fn main() {
    var peak: Int? = None
    for line? in stdin().lines() {
        let value = parse_int(line)?
        if let Some(old) = peak {
            if old >= value { continue }
        }
        peak = Some(value)
    }
    if let Some(value) = peak { print(value)? }
}
```

The declaration gives `None` a type. The loop obtains one line or
propagates a read error. Parsing and printing have their own failure sites.
`main` reports an unhandled error after ordinary cleanup. A library must
publish its result; a command needn't define an error union just to exit.
A bare result cannot silently discard failure.

`line` borrows bytes until the next refill. The integer doesn't. Keeping
the line instead would require different storage. To print the original
spelling, snapshot only a new winner with `text(line)?`. This can fail,
so evaluate it before replacing the old winner. Don't automatically copy
every line, collect the input or turn a parse error into a skipped row.

## Extract the decision, not the input loop

Now an editor has validated readings in memory and wants the position of
the winning reading. The shared decision is which candidate replaces the
current one. The command doesn't need a source abstraction or a callback.

```text
// readings
pub pure fn improves(old: Int?, next: Int) -> Bool {
    if let Some(value) = old { next > value } else { true }
}
```

```text
// main
import std.io.stdin
import std.num.parse_int
import readings.improves

fn main() {
    var peak: Int? = None
    for line? in stdin().lines() {
        let value = parse_int(line)?
        if improves(peak, value) { peak = Some(value) }
    }
    if let Some(value) = peak { print(value)? }
}
```

Strict improvement keeps the first tie. There is no sentinel minimum.
`pure` is a checked public commitment: equal logical inputs give equal
normal results, without observable external actions. Infer it for private
helpers where needed. Don't silently export it from an unrestricted public
function just because its current implementation happens to qualify.

The editor can choose how to score a reading. Here the library owns the
loop, so a callback now earns its place. These declarations extend `readings`.

```text
pub pure fn winner(values: [Int], score: pure fn(Int) -> Int) -> Int? {
    var peak: Int? = None
    var position: Int? = None
    for i in 0..values.len() {
        let value = score(values[i])
        if improves(peak, value) {
            peak = Some(value)
            position = Some(i)
        }
    }
    position
}
```

```text
// editor
import readings.winner

fn main() {
    let samples = [3, 7, 7, 2]
    let first = winner(samples, |x| x)
    assert(first == Some(1))
}
```

An index is independent, not a permanent identity. If the editor sorts
or replaces `samples`, index 1 describes the new contents. Use a loan to
prevent replacement, an owned snapshot to keep the old value, or a checked
revision for a position that crosses edits. Bounds alone don't prove that
a match belongs to this document.

A useful library guarantee would say: on normal completion, `None` exactly
for empty input; otherwise a valid position with maximum score and no
earlier equally good position. The loop argument maintains the earliest
maximum of each processed prefix. Replacing `>` with `>=` preserves the
types, purity and maximum value but breaks that guarantee on `[3, 7, 7, 2]`.
A checked claim belongs at the definition, not at each call. An example
can refute a claim; passing it is not a proof.

## Retain the scoring rule

A service installs a ceiling for a customer. It should compare using one
version of that ceiling per request. A caller that already has the data
can use a borrowed closure immediately. A stored rule has a different
lifetime. Here is the whole policy module and a client exercising replacement.

```text
// policy
pub fn capped(limit: Int) -> pure fn(Int) -> Int {
    own |x| if x > limit { limit } else { x }
}
```

```text
// main
import policy.capped
import readings.winner

fn main() {
    let samples = [3, 7, 9]
    var rule = capped(6)
    assert(winner(samples, rule) == Some(1))
    rule = capped(10)
    assert(winner(samples, rule) == Some(2))
}
```

A function parameter lends behavior for the call. A function returned
**by value** supplies one independent concrete environment, hidden from
the caller. The same factory always returns the same type, so the second
assignment works. That's the read-parameter / owned-result rule applied
to functions. The body must actually supply an independent value. `pure`
restricts invocation, not construction. No box is implied.

For an ordinary local closure write `|x| ...`; use `own` where the environment
acquires its captures. It copies copyable values and transfers other owned
captures at formation. A captured view remains dependent; `own` cannot
extend its backing. A named policy passed for storage moves with `take`.

If the ceiling becomes a table, parse an independent table first, then
capture it. A live mutable feed is not an equivalent replacement: two
lookups can disagree on the same input. The table may be expensive to
construct and release even when calling it is pure. A failed construction
must not destroy the old policy. The checker must also account for any
observable release when the old policy is replaced.

For a worker, require transfer of an owned job or a scoped loan that lasts
through drain. For concurrent use of the same policy, require safe sharing
and shared invocation. Neither follows from purity. Publish the requirements
on an opaque result if clients may rely on them. A heterogeneous queue
requires an explicit common storage representation that preserves these
guarantees and states how allocation can fail. Don't require every function
to have that representation. Prefer a queue of requests when the important
operation is replaying, inspecting or persisting data.

### A second provider

Another module offers a scoring table instead of a ceiling. A worker
needs transfer, not concurrent access to the environment. Assume a
transferable table with a total pure lookup. Compare two interfaces:

```text
// Concrete policy
pub struct Scale(take data: Table): Send { table: Table = take data }
pub pure fn score(self: Scale, x: Int) -> Int { self.table.lookup(x) }

// Client
let rule = Scale(take table)
let selected = winner(samples, |x| rule.score(x))
```

```text
// Callable policy
pub fn scale(take table: Table) -> (pure fn(Int) -> Int) + Send {
    own |x| table.lookup(x)
}

// Client
let rule = scale(take table)
let selected = winner(samples, rule)
```

A table borrowing a refillable configuration buffer cannot supply either
independent result. A worker-local cache breaks `Send`; a log in lookup
breaks purity. Diagnose the broken promise at the provider even if no
worker happens to be built today. Releasing the old policy is separate:
purity of lookup alone cannot justify effect-free destruction.

Use a concrete type when users also inspect, update or serialize it.
Use a function when invocation is the abstraction. A named contract such
as `Scorer` can group requirements for many providers as a generic bound,
but needn't exist just to shorten one factory declaration.

**Different factories need not return the same type.** Replacing
`capped(6)` with `scale(take table)` in the initial binding works for
a caller that only invokes the rule. Assigning it to an existing variable
of the other type doesn't. A closed runtime choice can store an enum and
dispatch in one closure. An open choice needs explicit erasure and a
storage policy. Don't silently allocate to make that assignment work.

An earlier spelling, `opaque own pure fn`, repeated independence and
hidden representation on each factory. Prefer inferring both for direct
function results. Keep a named type for a policy with borrowed state.
A parameter that retains rather than borrows a function still declares
a transfer. A type alias cannot change the underlying passing convention.

## Let the same traversal count or print

A serial traversal over a stable slice can lend each item. Its caller can
supply a stateful visitor without changing the traversal or its type arguments.

```text
// visits
pub fn visit[T](items: [T], action: fn(T) -> Unit) via action {
    for item in items { action(item) }
}
```

```text
// main
import visits.visit

fn main() {
    let samples = [3, 7, 9]
    var count = 0
    visit(samples, |x| { if x > 5 { count += 1 } })
    print(count)?
}
```

`fn(T) -> Unit` here means a scoped, repeatable, serial callback. It can
update its environment. It can't consume a capture on each invocation,
run concurrently, escape through `visit` or keep a borrowed item beyond
its valid backing. The parameter `T` is read, not transferred. A fresh
literal supplies access directly. Lending a named stateful callback uses
`mut` because it grants exclusive invocation. A `once` callable may be
consumed at most once, not necessarily invoked. It cannot stand in for
this visitor. `shared fn` permits overlapping calls with suitable captures.

`via action` says that apart from the access in the signature, the wrapper
can produce observable effects only through the supplied operation. Check
it with an abstract callback. A visitor can log; **the wrapper can't add its
own log even when every current visitor logs**. Changing the slice to an
arbitrary reader adds the reader's effects. Dropping a resource returned by
a callback is also work by the wrapper. Account for it or reject the claim.
For fallible output use a fallible traversal or an ordinary loop with `?`;
this `Unit` callback doesn't propagate an error across a function boundary.

Local scratch updates can be unobservable outside a computation even
when its callback is stateful. Conversely, calling a read-only function
can read a clock. Infer from operations and affected storage, not the
presence or absence of `mut`. A `via` clause doesn't say how often a
callback runs. A search operation needs a separate promise that it visits
in order and stops after a match or error. Repeating a stateful predicate
on one item can invent a streak without violating any effect bound.

## Language boundary

- **Programs.** A file can run alone. Files in a module share declarations,
  not imports. Public names keep their identity across re-exports. Module
  dependencies are acyclic; imports run no initialization. Resolve names
  before checking arguments, without overload search or conversion chains.
  Calls and record construction use the same labels and evaluation order.
  A checked factory returns a result, never a partly initialized object.
- **Control flow.** A block's final expression supplies its value. Branches
  agree on a type; an exit needs no dummy value. Match exhaustively.
  Loop exits are lexical; a callback starts a new function boundary.
  `T?` means absence. A known argument slot can supply one `Some`, not
  nested tags. Propagate a `Result` with `?`; handle absence separately.
  The destination enum may [declare one wrapper](../spec/04-control-and-errors.md#result-first-error-handling)
  per exact error type with `@from`. Only `?` inserts that tag. No user
  code, conversion chains or silent discard. [Map explicitly](../comparisons.md#when-should-propagation-add-a-tag)
  when the caller knows the stage or needs to add context.
- **Values.** `let` prevents replacement, not transfer. `var` permits
  replacement, not overlapping loans. Evaluate a replacement before
  destroying the old value. Don't split an owner with custom destruction.
  A temporary can supply exclusive access but cannot back a surviving loan.
  Arrays own fixed inline storage; sequences can lend bounded views without
  copying. Check bounds and disjointness. Lists own growable slots; an
  element may still borrow its data. Borrowed map lookup never inserts.
  Empty containers need no backing allocation. Growth, snapshots and
  explicit dynamic allocation report failure.
- **Numbers.** Default literals to native-width `Int` and `F64`. Convert
  explicitly. Ordinary integer overflow traps in every build; request a
  checked result, wrapping or saturation explicitly. A trap promises no
  cleanup. Ordinary loops grant no permission to reassociate arithmetic.
- **Execution.** Transfer between workers requires `Send`, concurrent reads
  require `Share`, and exclusive accesses must be disjoint. Admission
  publishes inputs and completion publishes writes. Drain joined work
  before reuse. Device placement is explicit, with no silent CPU fallback.
- **Foreign code.** A C calling convention and record layout do not prove
  ownership or lifetime. Keep unsafe operations in lexical unsafe blocks.
  Validate representations before constructing safe values. A wrapper
  that lends a pointer synchronously must change if the foreign operation
  starts queuing work. Keep storage until confirmed quiescence. No unwinding
  across the boundary.

## Rules at module boundaries

| If the author writes… | The reader can assume… |
| --- | --- |
| `f(x)` | A read or a permitted inline copy. No unmarked move of a named owner, even at last use. Copy never runs user code, allocates or increments a reference count. |
| `f(mut x)` or `x.update()` | Exclusive access as declared. A dot supplies the receiver's grant; a named receiver still needs `(take x).finish()` to transfer. |
| `f(take x)` | The caller gives up `x`. Returning it on refusal requires an actual result payload. Fresh values need no repeated transfer marker. |
| `first[T](xs: [T]) -> (view T)?` | A direct returned loan has the only borrowed data input as its source. No new source can appear through a private edit. |
| `by_name(xs: [Event], key: Str) -> (view Event)? from(xs)` | The key can be reused immediately. With several possible data inputs name the sources; don't favor the receiver or inspect field layouts to guess. |
| `mut rows: List[T] from(item)` | The destination can retain dependencies carried by the item, even on failure. The clause doesn't say a row was appended. |
| `pub view struct Reply` | A hidden representation can carry external backing of its own. Without this permission it can still carry dependencies through type arguments. A visible record or enum exposes them structurally. |
| `Result[T, E]` | A success or a typed failure. Preserve possible loans until the variant is known. Neither typed failure nor cancellation implies rollback. |

Elide a source only for a direct loan, including one inside an explicit
variant, with exactly one eligible borrowed data input. Adding a second
candidate forces a declaration, not silent widening. A transferred value
may pass along dependencies it already carries, but cannot lend its own
destroyed storage. A returned callback loan names invocation inputs, never
an implicit capture. An owned diagnostic changed privately to a borrowed
one must fail at its provider unless the public type and operation permit it.

Resolve names before considering effects. Check a generic body once against
its bounds. The signature limits what an implementation may do, not what
today's clients happen to do. A newly required allocation, lost guarantee
or additional retained input should be visible as an interface change.
Diagnostics for people and tools should identify the same public promise,
operation and affected caller. A missing guarantee is not evidence that a
callee actually performs the forbidden action.

## Call semantics

These are the target rules. The [current return dependencies](../spec/02-ownership-and-borrowing.md#return-dependencies)
already give receivers no priority, but still allow broader elision for
dependent results and consuming inputs. The compiler checks a
[subset of action restrictions](../spec/06-callables-and-erasure.md#action-restrictions)
on declarations, not yet on returned function types.

### Form the call

Resolve the declaration and substitute its public contract. For a generic
body, work with abstract parameters and their declared bounds, not the
set of instantiations seen in this build. A private helper's inferred
requirements must fit every public promise that uses it. Recursive helpers
must satisfy their restrictions together; an unresolved operation is not
evidence of purity.

Evaluate the callee or receiver first, then supplied arguments in written
order, acquiring each before the next. A label selects a parameter, not
an evaluation position. Forming a closure acquires the captures, not the
result of executing its body. A read capture borrows its required places;
an exclusive capture excludes competing access for the loan. An owned
capture acquires its value once, even if the body mentions it twice.
A later argument failure skips entry. End acquired loans and destroy
owned temporaries on that path; never restore a transferred argument to
the caller merely because the callee didn't run.

For a direct loan, count eligible borrowed data parameters before looking
at any call site. Include the receiver on the same terms, not a scoped
callback's environment, a transferred owner or a read scalar such as an
index. A generic read input counts even if some substitutions are scalars.
An explicit optional loan uses the same test for its payload. An abstract
error or hidden field is not an optional loan. Check hidden fields against
the type's declared ceiling, then check each escaping component against
its operation's sources. A type's permission to carry a loan never grants
a function a new source.

### Invoke the operation

Serial access ends before another invocation through the same exclusive
grant. A named stateful visitor is lent, not copied; a second visit sees
its updated state. A single-use invocation consumes the callable, including
the obligation to release captures it doesn't move out. Discarding it
uncalled also releases the environment. A direct returned function has
one hidden type per defining factory and type substitution, not per call
or return branch. Each normal return must supply that type. A published
transfer guarantee must hold for the entire environment.

Check observable actions at their point of origin, including implicit
operations. For example, in `visit(xs, make_action())`:

| Event | Who must account for it? |
| --- | --- |
| Read configuration to construct the visitor | The caller evaluating `make_action()`, even on empty input. |
| Update a captured counter during a visit | The invocation of `action`. A wrapper may forward this via its parameter. |
| Print before invoking the visitor | The wrapper. The visitor's permission cannot cover it. |
| Destroy a temporary the wrapper created | The wrapper, including on early exit. |
| Release the caller's visitor after the call | The caller, not the traversal borrowing it. |

A forwarding adapter may pass its parameter to another forwarding
operation. Substitute the actual operation for the formal origin at
each call. If the adapter wraps the parameter in a closure, check the
closure's own extra actions too. Do not turn a permission to invoke one
operation into permission to invoke any operation of the same type.

A pure caller can use a forwarding traversal to update private scratch
if these writes cannot be observed except through the computed result.
It cannot expose writes to caller-owned state, observe a mutable shared
source, or let ambient resource availability choose between two normal
results. A recoverable allocation failure is a normal result. Check
implicit comparisons, conversions, dispatch, cleanup and generic release
under the same rules as explicit calls. Unrestricted imports cannot
discharge a restriction. A primitive needs a trusted contract covering
its result, actions, backing and release; a native signature alone is
insufficient. Traps and divergence are not successful results and purity
doesn't authorize removing or duplicating a possibly trapping call.

### Leave the call

Protect the selected success or error payload before cleanup. Transfer
its remaining dependencies with it. On propagation, perform the selected
error conversion at its source-defined point; include that operation's
actions and backing. A nonlocal exit requests cancellation of all crossed
task scopes before abandoning temporaries and running lexical cleanup.
Normal fallthrough drains without that request. In both cases resume
each active accessor once and drain each scope at its cleanup position.
Preserve completed writes, including writes before failure. A borrowed
argument's storage cannot be reused until the last dependent result,
writeback or admitted operation permits it.

For example, if the first job was admitted and the next submission
fails, protect the failure, request cancellation, run intervening defers,
drain the first job and its descendants, then release the outer storage.
The refused job never runs. Its inputs follow the refusal payload and
cleanup contract, not an assumed rollback.

### Evidence in the checked program

Use the [single checked program](../spec/09-representation-and-tooling.md#one-authoritative-checked-program)
for both execution and explanation:

- Resolve component sources in the header. Preserve the written argument
  sequence with each `CheckedArgument.parameter` and `acquisition`.
  `Capture.formation` and projected accesses describe creation, not effects
  of invoking the resolved `CallTarget`.
- Retain the declared action restriction and the permitted origin of
  forwarded work alongside the resolved interface. Validate implicit work
  on the actual exit paths. Specialization substitutes these checked facts;
  it cannot strengthen a generic promise by examining a concrete body.
- `CleanupStep` records protection, release, defers, accessor resumption
  and drains. The native transfer path in `backend/mlir/flow.rs` derives
  the cancellation prelude from crossed drains, not a second exit list.
  A defer entry alone says nothing about which conditional writes it makes.

## What the candidate must preserve

These are paper predictions against the [cross-module checks](../roadmap.md#language-design-review),
not results from a new compiler.

| Change to an imported operation | Accept | Reject |
| --- | --- | --- |
| Save a diagnostic and refill | An owned error or offset leaves the line free. | Adding a borrowed line to a hidden independent error breaks its declaration. |
| Validate after updating a yielded entry | The completed write stands even if validation fails. | Use the containing map before the accessor releases it. |
| Queue a policy, then refuse the next job | Other disjoint work can complete. | Reuse a loan of the admitted job before drain, even if nobody wants its reply. |
| Replace synchronous processing with device submission | Keep independent owners until confirmed completion. | Recycle storage when only the observer's timeout expired. |

- **Failure and cleanup.** Evaluate arguments and acquire them in order. A
  later failure can prevent entry without undoing an earlier transfer.
  Protect the outgoing value, run ordinary cleanup in order and preserve
  completed writes. An accessor must resume exactly once. A final write
  that can fail belongs in an explicit operation, not a destructor.
- **Concurrency and foreign work.** On a transfer out of a scope, request
  cancellation of all crossed scopes before local cleanup. Drain admitted
  work, including descendants, before releasing its loans. A timeout or
  abandoned handle doesn't release device or foreign access. A safe wrapper
  must establish actual quiescence or retain the owner independently.
- **Native costs.** Distinguish an eager allocating `map`, an operation
  writing into supplied storage, and in-place mutation. Keep those choices
  visible without spelling the loop strategy. A proof about one live extent
  doesn't apply after invalidation. Widening equivalent operations is fine;
  changing checked overflow, evaluation order, floating-point grouping or
  device placement requires permission. Purity alone supplies none of it.
- **Assurance.** Give ordinary programs defined behavior without proof
  search. Prove a bound or retain its runtime check. A stronger required
  property must not pass on a timeout. Relate source decisions to one typed
  core, and check evidence independently of inference where possible. State
  exactly which translations, runtimes and targets preserve the claim.
  Neither a source proof nor a self-hosted build certifies a native binary.

## Changes from Design 10

Relative to Design 10, admit stored functions, make serial callbacks usable
with local state, elide a sole direct loan source, bound hidden dependencies
at the declaration, and support checked purity and forwarding. Keep one
result convention, visible named transfers and explicit control of storage
and execution. No general handler syntax, automatic deep snapshots, public
inference from private bodies or proof-directed overloads.

The principal trade-off is that equal call signatures don't imply equal
storage types. Hiding all functions behind one managed representation
would simplify replacement at the expense of predictable allocation and
release. Prefer an explicit choice at heterogeneous storage, not at every
call. This is a design judgment, not a measured usability result.
