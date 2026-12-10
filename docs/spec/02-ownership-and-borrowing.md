# 2. Ownership and Borrowing

Examples in this chapter illustrate the language design.

## Values, storage, and `Copy`

Mutable Value Semantics gives each ordinary value an owner. A place is a
binding or an addressable part of a value, such as a field, tuple member, or
element. Exclusive access to a place gives direct access to its value.
An assignment through that place changes the value seen by its owner.

`Copy` is a positive structural guarantee the compiler verifies. Copying
duplicates the bits of a value without taking ownership away from the
original or running user hooks, including reference-count operations.
A type with custom `Drop` cannot be `Copy`. An aggregate can be `Copy`
only if its fields or variant payloads meet the same guarantee. A copy
of a dependent view preserves its source dependencies. Copying an
existing valid aggregate preserves its field values and grants no
field access beyond the aggregate's declared visibility.

An owning position acquires a fresh value, copies a proved `Copy` value,
or moves an affine value. A generic type with no `Copy` bound is treated
as affine. A read alone never transfers an owner.

<a id="borrowing-at-call-sites-and-implicit-exclusive-reborrowing"></a>
<a id="call-preparation-and-exclusive-reservations"></a>

## Three parameter intents

| Declaration | Access in the body | Call syntax |
| --- | --- | --- |
| `x: T` | Read-only borrow for the call, extended by a dependent result if needed | `f(x)` |
| `mut x: T` | Exclusive in-place access to the caller's writable place | `f(mut x)` |
| `take x: T` | Ownership of the value | `f(take x)` for a named affine place, or `f(x)` for a fresh expression or proved `Copy` value |

A read borrows without a semantic copy, clone, retain, or transfer. The
compiler chooses whether to pass the argument in registers or through
storage. The parameter intent is part of the callable's checked interface.

```vero
fn increment(mut count: int) {
    count += 1
}

fn reset_and_count(mut count: int) {
    count = 5
    increment(mut count)
}

fn example() -> int {
    var count = 0
    reset_and_count(mut count)
    count
}
```

A subcall reborrows a borrowed place. An exclusive reborrow suspends
conflicting parent access until the child loan ends, including when the
child loan is carried by a returned view. A `mut` parameter must be fully
initialized on every ordinary exit, including failure. Replacing a value
leaves its new value in the original place.

Dot calls apply the receiver's intent automatically for `self`,
`mut self`, and `take self`. A consuming dot call such as `x.finish()`
moves an affine receiver place, which is unusable until reinitialized.
A proved `Copy` receiver is copied and remains available. A named affine
place requires explicit `take` in any written consuming argument,
including the receiver of a qualified call (`Finish.finish(take x)`),
even on its last use. Within a body, an owned affine result can leave
through a tail or `return`.

The receiver or callee is evaluated first. Each supplied argument is
evaluated and its access or ownership acquired strictly left to right in
written order. Each loan starts at that argument, with no reservation
phase. Thus `update(mut xs, xs.len())` conflicts, and evaluating the
length into a local first is valid. If a later argument exits early, the
call is abandoned. Acquired loans end and prepared owners are dropped in
reverse acquisition order before crossed lexical cleanup. Completed
effects and transfers stay completed.

Two places can be read together. Exclusive access forbids all competing
access to overlapping storage for the duration of the loan. No independently
usable stored pointer in safe value data aliases an exclusive place. A
parent loan suspended by a reborrow provides no competing access. This
gives MLIR and LLVM the access facts for `noalias` where valid, scalar
replacement, and vectorization.

### Call-site span views

At a read parameter whose type is independently known to be `Span[T]`,
an argument of type `Array[T, N]` or `List[T]` supplies the same view
as `arg.span()`. Passing a `MutSpan[T]` to a read `Span[T]` parameter
instead reborrows its elements as if the caller wrote `arg.as_span()`.
Neither operation transfers the owner or the mutable descriptor. At a
`mut` parameter independently known to have type
`MutSpan[T]`, `mut arg` borrows a writable array or list exclusively,
as if the caller formed a local descriptor with `arg.span_mut()` and
passed that descriptor with `mut`. Reassigning the descriptor changes
only that local, while element writes change the original storage.

The selected signature must independently fix the parameter's outer
constructor as `Span[U]` or `MutSpan[U]`. The argument's element type
must match `U` and can infer it when generic. For example, calling
`size[T](xs: Span[T])` as `size(xs)` with a `List[Elem]` infers
`T = Elem`. This conversion acquires the view in written argument order and
has no cost beyond forming the explicit span. It allocates and copies no
elements. The view carries the exact backing dependency of the explicit
view, including through a dependent return. The ordinary lifetime rules
still apply to temporary sources.

For a mutable-to-shared reborrow it is the **parameter**, not a later use
of the result, that requests the shared span. A signature can fix the target
through the receiver's interface or explicit type arguments. An unconstrained
`T` does not request a shared view of a `MutSpan`; inferring `Span` from
an expected result is not enough either. Assignment, `take` and return do
not apply this conversion. There is no reverse conversion. A result declared
`Span[T] from (a, b)` protects both possible backings but grants no write
access, even if both arguments are writable. `from` describes backing,
not permission.

### Read text views

Where a read context expects `Str`, `Text` and `TextBuilder` can supply
it without an explicit `.str()`. This borrows the same bytes as `.str()`,
with the same backing dependency, and does not allocate, copy bytes, or
retain the owner. It does not infer `Str` for an unconstrained type parameter
or satisfy a `mut` or `take` argument. A view of a locally owned value
cannot escape that owner, even through a dependent return.

<a id="origins-elision-and-variance"></a>
<a id="unified-first-class-references"></a>

## Dependent views

`view struct Name { ... }` declares a nominal aggregate that can contain
views. `Str`, `Span[T]`, `MutSpan[T]`, `TableSpan[T]`, and
`MutTableSpan[T]` are built-in dependent views. They give direct access
through ordinary field and index syntax. The checker tracks which storage
backs each view and whether access is read-only or exclusive.

A dependency travels with a view through assignments, copies, calls, and
returns. It also travels through `Option`, `Result` (including `T ! E`),
tuples, and other view structs. A generic instantiation inherits the
restrictions of any view it carries. A wrapper provides no way to hide
a dependency from the checker.

A value with a scoped dependency can live in a local scope or in a
view struct within that scope. It cannot be stored in an ordinary
struct or other user-defined owning aggregate, a heap owner such as
`List`, `Map`, or `Box`, a detached task, or an escaping closure. The
restriction applies transitively. A borrow-backed result can return
to the caller when its source remains
valid there. While a view is live, the checker rejects any mutation,
replacement, clear, move, or destruction that would invalidate it or
conflict with its access. Disjoint mutation remains legal. A loan can end
at its last use, independently of the source owner's lexical cleanup.

Literal-backed views such as `"hello"` of type `Str` and `b"..."` of type
`Span[u8]` have program-long validity. Copies and subviews of that
storage retain this validity. A view proved to have program-long validity
can be captured by an [`own` closure](06-callables-and-erasure.md#closures-and-captures)
or stored in a long-lived owner.

<a id="output-origin-elision"></a>
<a id="loan-retention-across-interfaces"></a>

### Return dependencies

A result that can carry a scoped view dependency names its source on
the return type if there are competing inputs. The checker supplies
the source for a single eligible input or for unambiguous `self`.

```vero
fn find(index: Index, key: Str) -> Option[Str] from index {
    index.lookup(key)
}

fn suffix(s: Str) -> Str {
    s.slice(1..)
}
```

`from (a, b)` and `from a, b` both declare a conservative dependency on both inputs. An
eligible input supplies borrowed storage or an existing view dependency
that can survive the call. A function may select a narrower declared
source only if every returning path satisfies it. At the call site a
possible dependency remains protected until the value carrying it is
used for the last time or is proved absent, for example in a `None` arm.

Borrowing storage and forwarding a dependency have different effects.
`bytes(owner)` borrows the storage of `owner`. Returning a slice of
`s: Str` forwards the loan of the bytes backing `s`, so the view can
survive the local parameter binding. Borrowing a callee-owned local or
temporary cannot yield a view that survives its cleanup. The return
contract never extends the backing storage.

An input that lends storage containing views can also supply the
dependencies of values read from that storage. A return dependency on
such an input accounts for the possible stored view dependencies during
the call, not just those known when the input descriptor was formed.
The caller uses the published contract conservatively, including possible
changes through declared writebacks. A result that copies an element
retains its backing dependency; a local copy need not keep the containing
storage alive merely because that was where the element was read.
The dependency declaration grants no additional access permission.

`-> ViewType from src` returns a view such as `Str`, `Span[T]`, or a
`view struct`, possibly carried in a result or aggregate. It borrows
storage or forwards a view dependency. Acquiring an owned non-view
payload follows the ordinary ownership rules. For example,
`-> Option[Box[int]] from self` cannot lend a borrowed box as an owned
payload. Use a [yielding accessor](#yielding-accessors) to project an
arbitrary element of a stable collection. A built-in dependent owner
such as [`ArenaVal[T]`](03-data-and-containers.md#scoped-arena) uses
`from` to name its backing storage and transfers ownership of a value
it already owns.

### Writable view dependencies

A `mut` view parameter lets the callee replace the view stored in the
caller's place. To assign a view parameter into that place, the
signature must declare the possible dependency on the source.

```vero
fn save(mut dst: Str <= src, src: Str) {
    dst = src
}
```

`mut dst: Str <= src` allows the value written back to `dst` to carry
the backing dependency of `src`. Use `mut dst: Str <= (a, b)` to allow
multiple sources. At the call site the checker accounts for
that possible dependency as well as any incoming dependency that can
remain. In `fn save(mut dst: Str, src: Str)`, assigning `src` into
`dst` is rejected. The same requirement applies when the dependency
travels through a wrapper or a generic type. The checker maps the
callee's writeback dependencies to the caller's places, including both
directions of a `swap`. If a writeback into an outer `mut` parameter
cannot be represented by that parameter's signature, the call is
rejected. These checks apply on every ordinary exit, including failure
after assignment, because completed writes remain in effect. A possible writeback
is not a promise of replacement: existing dependencies that can survive
the call must remain accounted for.

Storing a view through a mutable descriptor, or through writeback into an
element place, updates the backing element's stored dependency. A later
read through any descriptor or alias of that backing observes the stored
dependency, including a descriptor formed before the store, so a stored
view cannot outlive its backing through a pre-formed descriptor or a copy
of one of its elements. A copied view retains the dependencies of the value
read, independently of subsequent writes to the slot that contained it.
Replacing a slot neither changes the backing of an earlier copy nor extends
its validity. The checker may conservatively merge possible stored
dependencies when a destination is ambiguous. It may discard an old stored
dependency only to the extent that the write definitely replaces the
corresponding value on every relevant path; uniqueness of an enclosing
aggregate alone does not establish uniqueness of a projected element.

<a id="public-disjoint-splits"></a>

### Disjoint views

Read-only views such as `Str` and `Span[T]` are `Copy`. Mutable views
such as `MutSpan[T]` and `MutTableSpan[T]` are affine. Reborrow a mutable
view to narrow access. A checked `split_at` on a list or mutable span yields two
disjoint child views on success. The checker preserves their established
disjointness while restricting the parent. A failed split yields no
child loans. Two arbitrary runtime indices give no disjointness proof.

## Yielding accessors

An accessor is a method that lends a receiver place to a caller body.
Its parameters use ordinary call acquisition, and its receiver declares
the whole-receiver or [named-region footprint](#named-disjoint-regions-partial-self-borrowing)
required by the accessor. The checker verifies all receiver access,
including the yielded place and cleanup, against that footprint.

```vero
struct Counter {
    count: int,
}

impl Counter {
    accessor value(mut self) -> mut int {
        yield mut self.count
    }

    accessor inspect(self) -> read int {
        yield self.count
    }
}
```

Additional parameters follow the receiver as in a method declared
with `fn`. `-> mut V` requires `yield mut place` for a writable place
of type `V` in the exclusive receiver footprint. `-> read V` uses `yield place`
for a readable place of type `V` in the receiver footprint. Each
dynamic execution may yield at most once. A bare `return` or
fallthrough before any yield finishes without lending a place.

Use `if let mut v = receiver.name(args) { ... }` for a mutable
projection or `if let v = receiver.name(args) { ... }` for a read
projection. In an indexed mutable argument, the receiving call
supplies the body.

```vero
if let mut value = counts.entry(key) {
    value += 1
}

increment(mut xs[i])
```

When an accessor finishes without yielding, the body is skipped and
any `else` runs. A map miss takes this path. Ordinary checked indexing
traps on an invalid index. On yield, the accessor suspends and the
caller gets direct access to the place under a read or exclusive loan.
Conflicting parent access is frozen while the child loan is live.
Overlapping nested projections conflict whenever either requires
exclusive access. Arbitrary keys confer no disjointness proof.

On every ordinary exit from the caller body, including fallthrough,
`?`, `return`, `fail`, `break`, and `continue`, the caller first
runs the body's cleanup and ends its child loans. A projection cannot
escape in an outgoing payload. The accessor then resumes its
cleanup-only post-yield path exactly once, before the pending exit
continues. That path cannot yield again, fail, or replace the pending
exit. An early exit during acquisition runs the cleanup for the state
actually acquired. Traps abort without unwinding, including during
cleanup.

## Named disjoint `region`s (partial-self borrowing)

```vero
struct Ledger {
    balance: int,
    limit: int,

    region accounting { balance }
    region policy { limit }
}

impl Ledger {
    fn add(mut(accounting) read(policy) self, amount: int) {
        self.balance = min(self.balance + amount, self.limit)
    }
}
```

### Region rules

The struct declaration verifies that every named region contains only its
own fields, with each field in at most one region. Fields outside named
regions remain available to whole-receiver access. The checker grants a
regional method the declared portions of the receiver and checks every
direct and transitive access against that grant.

`mut(accounting) self` can read and write the accounting region. Reading
another region requires a corresponding `read(region)` declaration.
Actual disjoint regional accesses can coexist. A shared regional read
conflicts with mutation of that region. Whole-receiver access requires
all regions to be available for the requested intent. Whole-value
mutation, transfer, and destruction require them all to be free of loans.

## Partial field moves and readiness

A partial move out of an owned aggregate makes the selected place
uninitialized. It remains possible to use initialized, disjoint places.
Using the whole value requires restoring full initialization. Partial
moves out of a value with custom `Drop` are forbidden because its cleanup
needs the whole value. The same boundary applies to restoration: after
moving a value with custom `Drop`, assign the **whole** receiver before
writing its fields. A field assignment on an already live receiver is
unchanged. For example, after `drop(take packet.handle)`, assigning a new
`packet.handle` is valid; assigning only `packet.handle.fd` cannot create a
new owner. A plain record or tuple can still be restored field by field.
On an early exit cleanup visits only the fields that are initialized;
no custom hook ever receives a partly initialized `self`.

Assigning through a box requires a live box; it cannot recreate a moved
box by writing into its former payload. When a place has already borrowed
storage to reach an indexed field (for example, `owner.rows[i]` through a
box), that storage stays borrowed while evaluating `i`. If computing the
index needs exclusive access to the owner, compute it first, then index.

Moving out of a borrowed place requires a checked
replacement or a proved restoration before access returns. `replace`
and `swap` keep their places initialized on ordinary exit.

At a control-flow join, a place is definitely initialized only if it
is initialized on every reachable incoming edge. A move on any arm
that reaches the join leaves the place unavailable after the join
unless it was reinitialized on that arm. Initialization checking
does not correlate separate conditionals, even when they test the
same unchanged discriminator. Cleanup still follows the actual
path and destroys only the initialized parts.

<a id="bounded-loan-analysis"></a>
<a id="outcome-conditioned-transfer-summaries"></a>

## Modular place and dependency checking

One polynomial checker tracks places, initialization, access rights,
view dependencies, closure captures, named regions, and outstanding
task and device loans. It uses exported module summaries for intent,
return and writeback dependency sources, and checked access guarantees.
Callers need no private-body inspection or separate proof language.

A scoped closure may read or mutate captured places within its checked
access and dependencies. It cannot escape those places. An owned closure
holds acquired values, using ownership transfer for affine captures and
structural copying where allowed. It carries no non-escaping capture.
A scoped task or device operation may hold a loan until proven
completion. An escaping environment must own its storage and meet the
execution boundary's thread and memory-space requirements.
