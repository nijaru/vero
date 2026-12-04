# Synchronous event service

**Design-only source, not compiler-qualified.** [The application](main.vro)
assembles private-state [counter](providers/counter/lib.vro) and
[gate](providers/gate/lib.vro) providers in a named enum.
[The generic host](host/lib.vro) owns an inline array whose capacity is chosen
by the application as a constant. It
dispatches synchronously in slot order (not registration-time order). The closed
assembly does not allocate. The host does not support reentrant removal or define
a runtime plugin loader.

`Host[Route, 2]` and `Host[Route, 0]` use the same implementation. Initialization
constructs each vacant `Option[H]` independently with `from_fn`. Repeating `None`
with `[None; N]` would require `Option[H]: Copy` even though this particular value
has no payload. The factory is the existing way to initialize storage without
that constraint; the host need not duplicate or default-construct a handler.
Zero capacity accepts no registrations and dispatches to nobody. The driver
checks that admission returns the actual counter and that disposing of it records
one drop. A runtime-chosen capacity would call for a different storage policy,
not a change to the handler contract.

Start with the counter alone; introducing the gate changes application assembly
and supplies a new dispatch arm, not a new bound or operation in the host. A
full host returns the actual disabled gate on admission refusal. The enabled
gate rejects an empty event before the counter runs; dispatching two bytes
then advances the counter. The next nonempty event reaches the counter but
exceeds its configured visit limit. Removal returns the actual counter with
one visit and two bytes counted; refusal changed neither total. `remove(slot)`
returns `None` for both an invalid index and a vacant slot, without touching
other registrations. The caller can use the slot from a dispatch failure without
first checking bounds. A slot is a position, not a persistent handler identity:
a later registration can reuse it. Explicit disposal increments the drop count
once.
Removing the enabled gate and registering the returned disabled gate allows an
empty event. The design driver returns zero.

The host checks against its public handler contract, not against either
provider. Each call gets a fresh event origin. `Error['input]` permits a
refusal to borrow the event, not the handler slot; the counter's error still
owns all its data. In `inspect_after_shutdown`, the gate returns rejected bytes
without copying them, and the caller reads them after the host is destroyed.
Writing to the backing after that read is valid; moving the write before it
must reject. A provider still cannot save the event view in its fixed state.

A fixed associated `Error` is simpler when every refusal owns its data or has
an independent origin. Use the family here because this interface deliberately
allows errors tied to individual inputs. The family cannot borrow the temporary
handler receiver, though a different family could carry independently valid
loans. The host's exclusive borrow of the occupied slot ends on failure; it
neither removes the provider nor invokes later slots.

The providers own distinct refusal types. Application assembly names the two
alternatives in `RouteError` and maps them with `map_err(.Count)` and
`map_err(.Gate)`. These are ordinary constructor values, not implicit conversions.
The match supplies the output type; each provider call supplies the constructor's
input type. The common host needs neither provider knowledge nor an error bound.
This keeps closed assembly explicit without requiring a closure or a conversion
implementation for each arm. Matching the exclusive route descriptor gives each
plain binding an exclusive payload reference; the match does not move a handler.

`dispatch` attaches the failing slot to the mapped error without losing the
provider's typed cause. The host uses `map_err` and `?`. The error mapper borrows the iteration index only for the immediate call.
In `failure_after_progress`, the counter runs before the gate fails at slot 1;
removing the counter exposes the recorded visit, and disposing of it releases
its loan. The slot is diagnostic context, not a retry token. Earlier handlers
have already run, and the failing handler's contract does not promise rollback,
so dispatching the entire event again may repeat work.

## Open providers through `dyn Handler`

[open.vro](open.vro) uses the same Host with `dyn['env]` behind `Box`.
`Handler[Error['a] = OpenRefusal['a]]` binds `'a` for each event independently
of the erased provider's `'env`. Providers implement that interface in their own modules; adding
one requires no new host arm or provider discriminant. The shared refusal
vocabulary is part of the interface. A provider with different errors must map
them explicitly, not hide them behind a downcast. The Box implementation
forwards to a borrowed erased receiver; no handler ownership crosses dispatch.

The fixture uses hosted `Box.new`, then coerces at the known erased destination.
The explicit object lifetime preserves the counter's actual audit loan. Erasure
adds no allocation, but unlike the inline enum this assembly boxes provider
state and dispatches through a vtable. An application that must recover from
boxing refusal uses `Box.try_new` before erasure, which returns the actual
concrete owner and the allocation error. This is separate from a full host:
`register` returns the actual erased box without invoking or destroying it.

The open driver exercises both refused dispatch and refused admission. After
removing and disposing of the counter through the vtable, it registers the
returned disabled gate and dispatches an empty event. It reads the earlier
rejection bytes after host shutdown, then edits their backing; the counter
drops once. A borrowed event error is independent of the host in either assembly.

## Refuse, report, and refill

[The shared driver](refill.vro) takes a borrowed callable. Its signature says
the error may retain a view of this invocation's event. The caller can extract
closed or open dispatch as a closure without changing that input/result
relationship. Each closure captures the host, but the retained refusal does
not borrow that capture or the slot used to dispatch it.

| Action | Required outcome |
|---|---|
| Dispatch `!x` in a separate buffer and retain its raw refusal | Gate at slot 1 refuses; the raw view keeps those bytes live. Counter at slot 0 has already advanced. |
| Dispatch `!y` in scratch and retain only slot, first byte and length | Receipt is `(1, Some('!'), 2)`. It cannot inspect the second byte after refill. No loan of scratch survives. |
| Overwrite scratch to `ay` and dispatch again | Success. The subsequent attempt hits the counter's limit at slot 0, so the gate is not called. |
| End the dispatch closure, remove and dispose of the counter, then destroy the host | The closed caller reads actual totals `(3, 6)` from the removed counter; the open caller observes the same visit-limit edge without downcasting. Both observe one drop. The raw first refusal still reads `x`; the scratch receipt still reports `!`. |

Keep the borrowed error when you still need the bytes. Take a scalar receipt at
the refill boundary when you do not. Automatically owning the whole error
would either copy bytes that some callers already hold or discard information
before those callers can inspect it. Copying this receipt does not allocate or
roll back earlier provider effects.

Negative controls: overwrite `first[1]` before reading the retained refusal;
keep the scratch refusal and use it after the scratch write; or give a provider
a field with a fixed lifetime and try to save the incoming event there. Each must
reject. Removing the host while the raw refusal is live must *not* reject.
None of these checks can be justified from the provider's private body at the
call site.

Neither assembly is runnable qualification. The
[comparison](../../../comparisons/contracts.md#synchronous-event-composition)
provides independent context, not Vero runtime or performance evidence.
