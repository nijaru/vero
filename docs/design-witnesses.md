# Vero design witnesses

These controls target the [current specification](spec/README.md),
not the [paper redesign](design/README.md). Each states a required
checker or runtime outcome. Snippets isolate
the decisive edit. Named test helpers have the effects described alongside
the control.

## Read, mutate, or transfer

```vero
fn resize(mut items: List[int], n: int) -> ! AllocationError {
    if n > 0 {
        items.push(n)?
    }
}

fn dispose(take items: List[int]) {
    drop(take items)
}

fn example() -> ! AllocationError {
    var items = List[int].new()
    let n = items.len()
    resize(mut items, n)?
    dispose(take items)
    dispose(List[int].new())
}
```

- **Accept** reading the length into a local and transferring a fresh list
  without `take`. A named value with a proved `Copy` type can also fill a
  consuming parameter without `take` and remains available to the caller.
- **Reject** `resize(items, n)`, `dispose(items)` for a named affine list,
  and any read after the transfer. Last use still needs `take` at the call.
- **Reject** `resize(mut items, items.len())`. The first argument already
  holds exclusive access. Accept `resize(n: items.len(), items: mut items)`,
  which reads the length first. Named arguments follow written order.
- **Accept** a later argument's `?` leaving before invocation. Release
  acquired loans and drop prepared owners in reverse acquisition order
  before crossed lexical cleanup. Earlier transfers stay completed.

[Three parameter intents](spec/02-ownership-and-borrowing.md#three-parameter-intents)

## Returned views keep their backing dependency

```vero
fn decode(bytes: Span[u8]) -> Str ! Utf8Error from bytes {
    Str.try_from_bytes(bytes)?
}

fn suffix(text: Str) -> Str from text {
    text.slice(1..)
}
```

- **Accept** calling `decode(bytes)?` directly with a byte list or array,
  passing the result through `suffix`, and using the suffix after the
  intermediate bindings end. The coerced span borrows the original
  storage. The wrapper forwards that dependency through the view parameter.
- **Reject** changing the viewed bytes or clearing, replacing, moving, or
  destroying the list before the last suffix use. Accept those operations
  after that use if no other loan survives. A disjoint field can still change.
- **Reject** returning a view of storage owned by a callee-local binding.
  A `from` clause cannot extend its storage. With competing eligible inputs,
  declare the source and verify every returning path against it.
- **Accept** passing an imported `label(s: Str) -> Str from ()` that returns
  literals to a callback of type `(x: Str) -> Str from ()`. Use its result
  after the local text owner dies. **Reject** returning `s` from that
  implementation, or dropping the bound on `label` while keeping the
  callback type. Adding a defaulted read `int` must not change either outcome.
- **Reject** storing `Some((view, 1))` in a list, a detached task, or an
  escaping closure. A local `view struct` can carry the dependency. Copying
  the descriptor or forwarding it through a generic helper keeps it.
- **Accept** using the backing owner in a `None` arm once the only possible
  dependent result is proved absent.

[Dependent views](spec/02-ownership-and-borrowing.md#dependent-views) ·
[Fixed-page parser](specimens/fixed-page/README.md)

## Modular dependent-value publication

These design outcomes are implemented and regression-covered across
real module boundaries (`sound_targets_and_modular_dependency_effects`
in `tests/checker.rs`). The dependency sources in the imported helper's
signature alone decide the caller-visible guarantees.

```vero
pub fn first(xs: Span[Span[u8]]) -> Span[u8] from value xs[*] {
    xs[0]
}

pub fn save(mut dst: MutSpan[Span[u8]] <= value src, src: Span[u8]) {
    dst[0] = src
}

pub fn remember(mut dst: MutSpan[Span[u8]] <= value src, src: Span[u8]) -> ! int {
    save(mut dst, src)
    fail 7
}
```

- **Accept** a caller copying a view of a longer-lived owner through
  `first`, destroying the containing array and descriptor, then using the
  copied view. **Reject** using the copy after its actual backing ends.
  A broad `from xs` may retain the container. The precise clause cannot
  authorize returning a loan of the storage of a selected element.
- **Accept** storing a longer-lived view through `save` and observing it
  through the original array after the descriptor ends. **Reject**
  publishing a local view that dies in the helper, omitting the necessary
  `<=` source, or using the stored view after its backing ends. The same
  holds for `remember` after catching the error: the write completed.
- **Accept** a consuming descriptor with an explicit `take dst: MutSpan[Span[u8]] <= value src`
  contract writing through its external referent; the caller's descriptor
  is moved, not its owner. **Reject** dropping the contract or treating
  descriptor destruction as disposal of the referenced storage.
- **Reject** a helper that overwrites a parameter with a view from another
  input and returns or publishes it under the old parameter's incoming
  source alone. Include the original source in the contract. Check
  independent cases for direct/indirect writes, wrapping in `Option`
  or `Result`, retargeting, and forwarding through a generic or trait.
- **Reject** an offset slice that stores a local view at its relative
  element zero, writes a different owner element, then uses the
  original stored view beyond its backing. **Accept** an exact overwrite
  of that same physical cell before the backing ends, if no live copy
  preserves the old dependency. A may-writeback helper is not proof of
  such an overwrite.

[Return dependencies](spec/02-ownership-and-borrowing.md#return-dependencies) ·
[Writable view dependencies](spec/02-ownership-and-borrowing.md#writable-view-dependencies)

## Paired regional updates

Export the [entry](spec/02-ownership-and-borrowing.md#regional-writeback-sources)
with private fields, an empty constructor and two public getters:
`text(read(content) self) -> Str from value self` and
`file(read(origin) self) -> Str from value self`. Only `set` can change
which file goes with a line. Separate public setters would let a caller
change the file without changing the line.

- **Accept** a caller passing views of two independent `Text` owners,
  saving `entry.text()`, replacing the entry, reusing the file owner and
  then reading the saved text. **Reject** reusing the line owner instead.
  Reverse the checks for `entry.file()`.
- Make `set` fallible. Reject an empty line before either write; fail a
  notification after both writes. **Observe** the old pair on the first
  failure and the new pair on the second. After catching either error,
  retain both possible line owners for the text getter, not the file owners.
- **Reject** swapping the inputs or copying the old file into the new
  text, even through a helper. Repeat with a descriptor in `content` and
  a write to one of its cells. Replacing the cell must not release a view
  already copied out of it.
- Change only the receiver contract to
  `mut(content, origin) self <= (value line, value path)`. **Reject** the
  original early reuse of the file owner. The common bound now permits
  either input to back the text.

## Cross-module composition

These are required outcomes, not claims of compiler support.

- A helper returns `xs.slice(1..)` under `from xs`. Save its first
  element from a two-slot span of views, then overwrite the second slot.
  **Reject** use of the copy after its original backing dies. **Accept**
  the same edit with independently surviving backing. Split the returned
  descriptor: the children remain disjoint despite the unknown offset.
- Put a borrowed span into a nominal view through a constructor. Return
  it through a separate `from value p.bytes` getter. **Accept** destruction
  of the packet, **reject** destruction of the bytes before last use. When
  two view fields have independent owners, declare their field sources and
  **accept** releasing the unselected owner after projecting one field;
  **reject** swapping the implementations under the unchanged contract.
- With [component sources](spec/02-ownership-and-borrowing.md#component-result-sources),
  keep only `pair(long, short).0` beyond the shorter backing. **Reject**
  swapping the implementation's outputs under the unchanged contract.
  A wrapper declaring the union must lose that precision. Forward a
  projection through `apply`; reject returning invocation-local storage.
- Append `Text` through an imported `List[T]` helper without a device
  bound. Reject `List[Str]` and retention of a borrowed `Token.Word`.
  Keep two JSON pull results live, but reject invalidating their document.
- Return an enclosing affine owner from a terminating visit, not a yielded
  loan. Fail the second visit inside a task scope, both directly and via
  `?`. The first iteration's defer sees no cancellation; the second and
  the scope-local defer see cancellation. Require the same order for
  ranges and imported streams, with producer cleanup exactly once.
- Add an inherent method competing with an imported trait method. The dot
  call must become ambiguous, not silently change results. Qualified
  calls and a generic call through the original bound keep their meanings.

## Mutable span calls and list splits

```vero
fn bump_first(mut xs: MutSpan[int]) {
    xs[0] += 1
}

fn bump_two() -> ! AllocationError {
    var items = List.of(10, 20)?
    var (left, right) = items.split_at(1)
    bump_first(mut left)
    bump_first(mut right)
    bump_first(mut items)
}
```

- **Accept** both halves as separately writable bindings. After their
  last uses, the final call borrows the list as a whole. Its elements
  are then `12` and `21`.
- **Reject** moving the final call before the last use of either split
  view. Reject `bump_first(items)` without explicit `mut`.
- **Reject** `var (left, right) = halves` after binding
  `let halves = items.split_at(1)`. The named tuple contains affine
  views. **Accept** `var (left, right) = take halves`, which transfers
  both views and preserves the disjoint split.

[Call-site span views](spec/02-ownership-and-borrowing.md#call-site-span-views) ·
[Collection APIs](stdlib/collections.md#stdcollections)

## Gate 1: Refillable Each visits

Apply all four forms to sources implementing the trait selected by the loop head.

| Loop head | Accept | Reject |
|---|---|---|
| `for x in xs` | Read each stable item through `Each`. | Move an affine element out of the borrowed source. |
| `for mut x in xs` | Update the yielded place through `EachMut`. | Access an overlapping place through the source during the visit. |
| `for x in take xs` | Use `EachTake` to keep an owned item and break. Drop each item in the unvisited suffix once. | Read the transferred source after the loop. |
| `for x in mut reader` | Use an `EachStream` view before advancing the reader and handle a fallible traversal's result. | Save the view for an outer use across visits. |

Compare searches over the same refillable line producer.

- **Accept** `find(is_match, |line| { report_line(line) })` when
  `report_line` uses the line within the visit. Accept `find_map` returning
  `Some(text(line))` on a match. Searching again starts immediately
  after the previous match, with unread buffered lines intact. Producer
  errors remain visible.
- **Reject** `find_map` returning `Some(line)` or saving that view through a
  captured outer place. Reject a returning `find(pred)` on the refillable
  producer. A stable collection may lend the matched place from an
  accessor or return an actual dependent view as `Option[View] from self`.
- **Accept** a failing `?` in a loop body when its error is independent of
  the visit. Protect the error, run visit cleanup, stop further visits, and
  finish producer cleanup before resuming the exit. A pending stop cannot
  be replaced by a new traversal error.
- **Reject** continuing to `visit` or failing after a callback returns
  `.Stop`, including by calling a helper that does either.
- **Accept** `for line in mut file.lines() { report_line(line) }?` under
  an `IoError` result signature, or the same loop followed by
  `catch e => fail .File(e)` under a domain error signature. In both
  cases the cursor finishes cleanup before the error handler runs or
  propagation exits. A local `break` yields `Ok(())`.
- **Reject** discarding the result of the fallible loop, including under
  a signature with the same error type. An infallible loop yields `()`.

[Scoped iteration](spec/05-generics-and-traits.md#scoped-iteration) ·
[Streaming processor](specimens/streaming-processor/README.md)

## Gate 2: Early exit through a yielded map entry

Here `check_total(int) -> void ! CountError` can fail after a write.
`Key` is a storage-eligible type implementing `Equal` and `Hash`.
The recording helpers return `void`.

```vero
fn update(mut map: Map[Key, int], k: Key) -> void ! CountError {
    defer record_attempt()
    if let mut v = map.entry(k) {
        defer record_total(v)
        v += 1
        check_total(v)?
    }
}
```

- **Accept** a hit followed by failure. Preserve the increment, protect
  the error, run the body defer with the updated value, end child loans,
  resume accessor cleanup exactly once, and run the outer defer.
- **Accept** a miss skipping body effects, including defer registration.
  A successful hit also ends the projection before outer reuse.
- **Reject** growing the map during the body or returning a view of the
  yielded value in an outgoing payload. Repeat the control with a yielding
  accessor and its caller in different modules.

Repeat the test with the accessor defined in an imported module. Here
`record_release` returns `void` and records one release.

```vero
pub struct Slot {
    enabled: bool,
    value: int,
}

impl Slot {
    pub accessor entry(mut self) -> mut int {
        if self.enabled {
            defer record_release()
            yield mut self.value
        }
    }
}
```

```vero
fn update_slot(mut slot: Slot) -> void ! CountError {
    defer record_attempt()
    if let mut v = slot.entry() {
        defer record_total(v)
        v += 1
        check_total(v)?
    }
}
```

- **Accept** an enabled slot whose check fails after the increment.
  The trace records the updated total, one release, then the attempt.
  The caller can borrow the slot again and observe the increment.
- **Accept** a disabled slot recording only the outer attempt.
- **Reject** passing the entire slot to a mutating helper while `v`
  is still needed or propagating a payload that borrows `v`.

Now make the slot unconditional: remove the `enabled` check, declare
`pub accessor always entry(mut self) -> mut int`, and use
`with mut v = slot.entry()`. The same cleanup trace must hold. Reject
a path that returns before yielding, or a caller that still uses `with`
after the module drops the guarantee.

[Yielding accessors](spec/02-ownership-and-borrowing.md#yielding-accessors) ·
[Map entries](stdlib/collections.md#map-entries) ·
[Log aggregator](specimens/log-aggregator/README.md)

## Gate 3: Regional access through task drain

```vero
struct Ledger {
    balance: int,
    limit: int,
    events: int,

    region accounting { balance }
    region policy { limit }
    region audit { events }
}

impl Ledger {
    fn charge(mut(accounting) read(policy) self) {
        if self.balance < self.limit {
            self.balance += 1
        }
    }

    fn record(mut(audit) self) {
        self.events += 1
    }
}

fn process(mut ledger: Ledger) -> void ! SpawnError {
    scope s {
        s.spawn(|| { ledger.charge() })?;
        s.spawn(|| { ledger.record() })?;
    }
}
```

- **Accept** concurrent tasks over these disjoint footprints. Force the
  second spawn to refuse. Propagation requests cancellation before
  crossed scope-local cleanup, then drains the first task with its loans
  protected. Outer cleanup and caller reuse follow the drain.
- **Accept** discarding either successful `TaskHandle[void]` after
  propagation or recovery, including `s.spawn(|| { ledger.charge() })
  catch _ => fail .Spawn` with a domain error signature. **Reject**
  discarding the unhandled spawn result or an extracted non-`void` handle.
- **Reject** omitting `read(policy)` even when a helper reads the limit on
  `charge`'s behalf. Reject replacing `record` with a policy writer while
  the task's policy read stays protected.
- **Accept** another shared read of policy while the task holds a policy
  read. Reject parent access overlapping a task write, whole-receiver
  transfer, or conflicting scope-local cleanup. Accept reuse after drain,
  including from an outer defer. Dropping the handle keeps the protection.

- **Reject** this forwarding helper, including when it and its caller
  are in separate modules. The supplied callable's environment is scoped
  to the call to `enqueue`, while the task can run through `s`'s drain.

```vero
fn enqueue(s: Scope, callback: () -> void) -> void ! SpawnError {
    s.spawn(|| { callback() })?;
}
```

- **Accept** calling `s.spawn` at the source of the captures when they
  survive that registrar's drain. Force admission refusal and verify
  that the task never invokes its body, prepared owners are destroyed
  once, and the denied capture loans introduce no conflict after the call.
- **Accept** `s.spawn_with(take request, |r| handle(take r))` for an
  independent, sendable request. Force refusal. The caller can retry
  with the returned request, but other moved captures are already
  destroyed. **Reject** reusing the original binding or writing a region
  still borrowed by an earlier task in the refusal handler.
- **Accept** a child borrowing its hosted `Scope: Share` registrar to
  query or request cancellation and admit a descendant.

```vero
fn descendants() -> void ! SpawnError {
    scope s {
        s.spawn(|| {
            if s.is_cancelled() { return }
            s.spawn(|| { assert(true) }) catch _ => { return };
            s.cancel()
        })?;
    }
}
```

On successful descendant admission, cancellation leaves the descendant
in the same drain. The scope waits for both tasks on exit.

- **Accept** `(take handle).join()` within its registrar's scope. A view
  in the delivered result keeps its backing dependency through last use.
  **Reject** joining the same handle again, letting the handle escape
  the registrar, or invalidating storage while the returned view is live.
  If the caller drops the handle instead, drain destroys the unobserved
  result while its dependencies are still protected.

[Named regions](spec/02-ownership-and-borrowing.md#named-disjoint-regions-partial-self-borrowing) ·
[Structured concurrency](spec/08-concurrency-and-compute.md#structured-concurrency) ·
[Streaming processor](specimens/streaming-processor/README.md)

## Closure escape and invocation

- **Accept** a scoped `(int) -> void` callback that updates an outer
  accumulator across repeated serial calls. Accept forwarding to another
  scoped parameter. Reject storing it for use after the accepting call.
- **Accept** naming a scoped closure that borrows a search key and updates
  a counter, passing it to two searches, then reading the counter. **Reject**
  replacing the key or reading the counter between calls. A deferred call
  keeps both captures live through that call.
- **Accept** returning `(int) -> int` with a closure that
  captures a scalar offset by structural copy at formation. Reject an
  escaping closure carrying a non-escaping view, even inside a capture.
- **Accept** moving an affine owner into an owning capture at formation
  and moving it back out during one `once` invocation. Reject a second
  invocation or selection of repeated-call `own (T) -> R` for that body.
- **Accept** dropping the uncalled single-use closure with cleanup of its
  initialized captures. Reject moving a borrowed input into an owning capture.

[Callables and captures](spec/06-callables-and-erasure.md)

## Success wrapping follows the written signature

```vero
enum ReadError { Empty }

fn count(n: int) -> int ! ReadError {
    if n == 0 {
        fail .Empty
    }
    n
}

fn explicit(n: int) -> Result[int, ReadError] {
    Ok(count(n)?)
}

fn id[T](take x: T) -> T {
    x
}
```

- **Accept** `count(4)` as `Ok(4)` and `count(0)` as `Err(.Empty)`.
  Accept both `count(n)?` inside `Ok` and an early `fail .Empty` in
  `explicit`.
- **Reject** substituting a plain `n` in `explicit` or using `fail` in
  `id`, whose return type is abstract.
- **Accept** `id(count(0))` preserving the whole result. Under a written
  `-> Result[int, ReadError] ! OuterError`, a normal tail `Err(.Empty)`
  becomes `Ok(Err(.Empty))`. A failing `?` returns its matching outer
  error directly rather than applying success wrapping.

[Result-first errors](spec/04-control-and-errors.md#result-first-error-handling)

## Propagation and lazy fallback preserve the outer wrapper

```vero
fn payload(packet: Span[u8]) -> Span[u8]? from packet {
    let size = packet.try_read_u16_be(0) catch _ => return None
    let count = int.try_from(size) catch _ => return None
    if count > packet.len() - 2 {
        return None
    }
    Some(packet.slice(2..2 + count))
}

fn payload_size(packet: Span[u8]) -> int? {
    let bytes = payload(packet)?
    Some(bytes.len())
}

fn require_payload(packet: Span[u8]) -> Span[u8] ! PacketError from packet {
    payload(packet) ?? fail .MissingPayload
}
```

- **Accept** returning `None` for a truncated packet in both `payload`
  and `payload_size`. With a one-byte packet the reader returns
  `SliceError` before accessing any bytes. The plain `read_u16_be`
  would trap at that same offset.
- **Accept** `require_payload` returning the packet-backed view on
  `Some` and running the diverging fallback only on `None`. An enclosing
  loop may use `?? break` or `?? continue` with the same cleanup as
  the corresponding match.
- **Reject** replacing the coalescing expression in `require_payload`
  with `payload(packet)?`. Its outer return wrapper is `Result` and
  cannot propagate `None`.

[Option coalescing](spec/04-control-and-errors.md#option-coalescing) ·
[Endian byte reads](stdlib/text.md#endian-byte-reads)

## Late-use defer and non-publishing drop

```vero
fn work() -> void ! WorkError {
    var count = 0
    let a = tracked(1)
    defer log_count(count)
    let b = tracked(2)
    count = 7
    finish()?
}
```

- **Accept** the same cleanup trace on success and failure: drop `b`,
  log `7`, drop `a`. Here `tracked` produces an owner with a logging
  destructor. Registration borrows nothing and saves no snapshot of `count`.
- **Reject** a move leaving a deferred binding uninitialized at a reachable
  exit. Reject returning a view across a defer that clears its backing list.
- **Reject** a destructor publishing a loan of the dying owner, including
  through a helper or closure. A destructor cannot fail or suspend. A trap
  aborts without unwinding.
- **Reject** a direct call such as `x.drop()` or a qualified call to the
  `Drop.drop` hook. **Accept** `drop(take x)` to run cleanup early.
  Reject `dyn Drop` and `dyn Send` as erased trait heads.
- **Reject** a destructor calling an imported helper that reaches
  `Mutex.lock`. The helper transitively carries `may_suspend`, even
  when the test mutex is uncontended.
- **Accept** letting an open `File` reach lexical cleanup for silent
  best-effort close. If the caller needs the close outcome, call
  `file.close()?` after the last cursor use. An injected close error
  propagates and the file stays closed.

[Lexical cleanup](spec/04-control-and-errors.md#deterministic-lexical-cleanup) ·
[Files](stdlib/files.md#stdfs)

## Arena reclamation and pool identity

```vero
fn use_then_reset(mut arena: Arena) -> int ! AllocationError {
    let point = arena.alloc(Point { x: 7 })?
    let x = point.x
    arena.reset()
    x
}
```

`Point` here has one `int` field and trivial destruction.

- **Accept** resetting in the same scope after the last use of
  `ArenaVal[Point]`. Reject moving reset before reading `point.x` or
  before the last use of any view into `point`.
- **Accept** lexical destruction of payloads that need cleanup before
  bulk reclamation. Reclamation takes O(1) for the backing region
  regardless of how many values were allocated. Refused `alloc_recover`
  returns the actual unaccepted owner.
- **Reject** reset with a live dependent owner or an admitted task still
  using the arena. Reject returning an arena-backed owner from that scope
  even when its contents are plain scalars.
- **Accept** storing a copied `Id[T]` after removing the entry or destroying
  the pool. Lookup using a stale or wrong-pool token fails. A successful view
  still depends on the live pool.
- **Reject** reviving a stale token on generation wrap or pool identity
  reuse. Retire slots before generations repeat, and refuse capacity when
  safe tokens are exhausted.

Use `ArenaVal[Tracked]` with affine payloads whose destructors record IDs.
Allocate A, move its `ArenaVal` to a new binding, allocate B, then attempt
C with insufficient capacity.

- **Accept** refusal returning the original C for immediate destruction.
  Ordinary exit then destroys B before the moved A because A's final
  binding was registered before B's. Reclamation follows the last live
  owner. Assert the ledger is exactly C, B, A. With ordinary `alloc`,
  C must already be destroyed when the caller handles refusal.
- **Reject** copying an `ArenaVal` or resetting before B or the new
  binding for A ends. The moved-from binding registers no second drop.
- **Accept** explicitly dropping B and the moved A in that order before
  reset, with the same ledger and no repeat at lexical exit.

[Container contracts](spec/03-data-and-containers.md) ·
[Request arena](specimens/request-arena/README.md)

## Nested allocation refusal

- **Accept** passing a populated list to `Map.insert_recover`. Force map
  growth to fail, then retry with the returned key and list. Through
  `entry`, pass the resident list to a helper that calls `push_recover`.
  Refuse list growth. The resident list keeps its contents and the
  helper returns the actual pending owner. Retry with that owner and
  verify [each allocation is released once](../src/backend/map_tests.rs).
- **Reject** clearing the map while the helper still needs the projected
  list, or reusing the original moved argument instead of the returned
  owner.

A separate design question is whether two workers can grow independent
maps against one caller-supplied byte budget. The budget must cover the
map, lists and text buffers that opt into it, including owners returned
on refusal and results retained after join. A per-map entry limit cannot
enforce that bound. Hosted collections do not provide this facility.

## Column layout and check-once specialization

- **Accept** `rows.x[i] += rows.vx[i] * dt` through a
  `MutTableSpan[Particle]` with a valid index. The named columns are
  contiguous and disjoint. Reject a table shape change while a column
  loan is live.
- **Accept** `comptime if` arms using their respective declared facts.
  Reject undeclared member lookup even if every instantiation tried so
  far selects the other arm.
- **Accept** `comptime for i in 0..N` with array bounds proved from the
  induction range and initialized carried places on every back edge.
  Reject carrying a moved-out place through `continue` or relying on a
  loop to initialize a value when `N` may be zero.

- **Accept** a two-column table of affine fields with one live row.
  Force the second column's growth allocation to refuse. The first
  staged allocation is released, the live row and its capacity remain
  unchanged, and the returned row still owns both original fields.
  Retry successfully with that row and destroy the table. The drop
  ledger records the second row before the first and each row's
  fields in reverse declaration order, exactly once per field.
- **Reject** a staged growth path that publishes one column early,
  destroys a moved field twice, or leaves the columns with different
  logical row counts.

[Table layout](spec/03-data-and-containers.md#struct-of-arrays-tablet) ·
[Compile-time evaluation](spec/05-generics-and-traits.md#bounded-compile-time-evaluation) ·
[Physics table](specimens/physics-table/README.md)

## Gate 4: GPU access through quiescence

- **Accept** `grid.partition(mut xs)` for a 15-element span. Include
  groups with empty lane slices and assert that the lane slices cover
  every element exactly once. **Reject** a claimed partition that
  floors the per-lane length and omits the final partial slice.
- **Accept** the three-by-two grid of two-by-two workgroups for the
  3-by-5 transpose. The output guard excludes padding, and each valid
  destination determines its group and lane uniquely. **Reject** a
  three-by-three workgroup shape for the imported `Grid[2, 2]`
  kernel. Treating it as compatible would break the two-cell stride:
  an extra lane in one group can collide with the first lane of the
  adjacent group. Also reject widening a kernel to `Grid[3, 3]`
  while retaining that stride and emitting stores from all active lanes.
- **Refuse** a `(2, 2)` grid for the 15-element transpose before
  enqueueing. The imported kernel publishes
  `groups.x * 2 >= width and groups.y * 2 >= height` as an admission
  requirement. Two workgroups in the width direction miss the fifth
  input column. **Accept** the sparse variant with the original grid
  and `and index != 0` added to the destination guard. The skipped cell
  retains its initialized zero, and the host assertion expecting `1.0` fails.
- **Reject** `device.allocate_zeroed[Cell](1)` for an imported `pub`
  struct `Cell` with a private `u32` field and a defined, padding-free
  representation. **Accept** after its defining module adds
  `@derive(Zeroable)` and the representation satisfies `Transfer`.
- **Reject** two lanes executing `xs[i] = xs[1 - i]` for indices zero
  and one. Each store overlaps the other lane's unordered read, even
  if the load is factored into an imported helper.
- **Accept** `block.tabulate(|r, c| ...)` supplying initialized
  padding without an out-of-bounds load, and `block.sync()` after
  lane-varying control reconverges. **Reject** a lane-dependent return
  or possible individual-lane trap that bypasses either collective.
  Repeat with the collective in an imported helper.
- **Accept** `by * side + r` with `r: Index[R]` in a tabulation
  callback. Reject replacing a tile's typed row coordinate with that
  widened `int` expression without establishing an `Index[R]`.
- **Accept** pre-admission refusal returning actual owners unchanged.
  After admission, release storage only at completion or proven
  quiescence. Release exposes the actual state after completed effects.
- **Reject** host mutation, recycle, or destruction of protected storage
  after cancel or ticket discard. A dependent pass extends protection
  through the last hardware access. A scope or retirement operation
  still owes completion after observation ends.

[GPU kernels and completion](spec/08-concurrency-and-compute.md#direct-gpu-kernels) ·
[GPU transpose](specimens/gpu-transpose/README.md) ·
[WGSL uniformity analysis](https://www.w3.org/TR/2026/CRD-WGSL-20260703/#uniformity)

## Fallible tests and JSONL results

- **Reject** `test "refusal" -> void ! Refusal { fail .Denied }` when the
  error enum `Refusal` lacks `Debug`. With `@derive(Debug)` on the enum,
  the declaration checks and its failure reports the formatted error.
- **Check** `vero test --message-format json` on tests that return normally,
  fail with a typed error, and trap. Parse stdout as JSONL. Expect one
  `test_result` per test with statuses `"pass"`, `"fail"`, and `"trap"`
  respectively, then a `summary` counting one of each. The typed failure
  includes the formatted error. A build rejected for the missing `Debug`
  instead emits a compiler diagnostic on stderr and produces no test events.

[Test runner contract](spec/09-representation-and-tooling.md#test-runner-vero-test)

## Raw pointers and C ABI

- **Accept** a safe wrapper invoking an imported `extern "C"` function
  in `unsafe { ... }` when the wrapper establishes its ownership, range,
  alignment, aliasing, and completion obligations.
- **Reject** a raw load through `Ptr[T]` or store through `MutPtr[T]`
  outside `unsafe`. A raw address conveys no access proof.
- **Reject** using `unsafe` to return a safe view of a dead local.
  Ordinary dependency and cleanup checking still applies. Foreign work
  retaining an address needs valid storage until explicit release or
  proven quiescence.

[Unsafe operations and foreign interfaces](spec/09-representation-and-tooling.md#unsafe-operations)
