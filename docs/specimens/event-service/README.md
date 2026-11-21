# Synchronous event service

**Design-only source, not compiler-qualified.** [The application](main.vro)
assembles private-state [counter](providers/counter/lib.vro) and
[gate](providers/gate/lib.vro) providers in a named enum.
[The generic host](host/lib.vro) owns a fixed pair of registration slots. It
dispatches synchronously in slot order (not registration-time order); it does
not allocate, support reentrant removal, or promise independent runtime plugins.

Start with the counter alone; introducing the gate changes application assembly
and supplies a new dispatch arm, not a new bound or operation in the host. A
full host returns the actual disabled gate on admission refusal. The enabled
gate rejects an empty event before the counter runs; dispatching two bytes
then advances the counter. Removal returns the actual counter with one visit
and two bytes counted; it does not destroy it. Explicit disposal increments the drop count once.
Removing the enabled gate and registering the returned disabled gate allows an
empty event. The design driver returns zero.

The host checks against its public handler contract, not against either
provider. Each call gets a fresh event origin; no provider can save that view
in fixed state or return it in its fixed error type. A retained event would
need a separately owned snapshot or a different interface. At lowering, the
prepared exclusive place is the occupied slot's payload, not a moved-out
handler. A failed dispatch ends that borrow before returning; it neither
removes the provider nor invokes later slots.

`dispatch` attaches the failing slot to the actual provider error, rather than
replacing it or requiring a common diagnostic representation. The host uses
`map_err` and `?`; the provider and the application enum need no new method or
bound. The error mapper borrows the iteration index only for the immediate call.
In `failure_after_progress`, the counter runs before the gate fails at slot 1;
removing the counter exposes the recorded visit, and disposing of it releases
its loan. The slot is diagnostic context, not a retry token. Earlier handlers
have already run, and the failing handler's contract does not promise rollback,
so dispatching the entire event again may repeat work.

The enum allocates no separate handler environments and uses inline storage
large enough for its largest variant. This is a fit for a bounded set assembled
by the application, not proof that erasure is unnecessary. Adding a provider
without changing the assembly vocabulary still calls for a different model.
The [countermodel](../../../comparisons/contracts.md#synchronous-event-composition)
compares owned erasure and names which storage, refusal and cleanup contracts
it would need. There are no Vero runtime or performance results here.
