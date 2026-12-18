# Three ways to say what failed

Historical comparison. Hold access rules fixed: read by default,
mark mutation and transfer, and publish borrowed result sources.
Change the same three operations in every draft. The test is whether a
caller can decide what to do next from an imported signature and the
operation's documented effects. No syntax below is implemented by this test.

| Change | What the caller needs to distinguish |
| --- | --- |
| A decoder reads stdin, then the CLI writes the winner | Invalid input, failed input transport, possibly partial output |
| A queue depth is sometimes unavailable | No winner on comparison failure, distinct from a tie or a later display failure |
| A status recorder can fail after routing | Routing failed, recording failed, or delivery failed after recording |

## The deciding edit: two operations, one error type

A handler loads a page from storage. The logging wrapper writes a status
record to storage. Both can fail with `IoError.Full`. An outer layer may
substitute a static page on route failure. It must **not** send an unrecorded
response after recording failure. In all three drafts `run` returns a
response backed by the current request or by its own storage.

### A. Explicit results

```text
enum Failure { Route(IoError), Record(IoError) }

fn logged(req: Request, run: Handler) -> Result[Response, Failure] from req {
    let reply = match run(req) {
        Ok(value) => take value
        Err(e) => return Err(.Route(take e))
    }
    match record(reply.status) {
        Ok(()) => Ok(take reply)
        Err(e) => Err(.Record(take e))
    }
}
```

No second calling convention. The result can be stored, matched or passed
to generic code. Both failure paths are unambiguous. But even forwarding
an unchanged comparator error through `better` needs a match to obtain the
boolean. Repeating the same early return invites inconsistent repairs.

### B. Declared failure

```text
fn logged(req: Request, run: Handler) -> Response from req throws Failure {
    let reply = run(req) catch e => fail .Route(take e)
    record(reply.status) catch e => fail .Record(take e)
    take reply
}
```

`throws E` plus `?` makes unchanged propagation light. Each origin still
needs a name. A caller wishing to store the outcome now needs a defined
way to turn the call into a value. If the answer is “it already is a
`Result`,” measure how much the second signature spelling buys before
adding a distinct effect system.

### C. Inferred composition

```text
fn logged(req: Request, run: Handler) -> Response from req {
    let reply = run(req)
    record(reply.status)
    take reply
}
```

An inferred union of error **types** collapses `IoError | IoError` to
`IoError`. Tagging by source location makes extracting a helper change the
public error identity. Tagging by operation name breaks when two operations
call the same helper. Explicit stage labels repair this, but then the
interesting part of B is back. Inference is still attractive for a private
closure whose complete failure set is fixed by its expected type.

**Counterexample to mandatory labels:** if the caller only needs to stop,
combining both errors is correct. A pipeline can propagate `IoError` unchanged.
Require distinctions when a caller acts on them, not at every stack frame.

## Does the answer transfer?

| Job | Explicit results | Declared failure | Inferred composition |
| --- | --- | --- | --- |
| CLI | Match each read and write. Tag the stage at the application boundary. | `?` forwards a decoder error inside the scan. Remap once at output. | A distinct `DecodeError` works until an adapter flattens it to `IoError`. A late read must not be mistaken for a partial write. |
| Selection | A returned `Err(E)` carries the comparator error without a winner. | `throws E` forwards through both functions. A plain comparator needs a rule for an empty error set. | A closure that reads another source can change a public wrapper's errors without a signature edit unless a public bound stops inference. |
| Service | Both stage labels survive storage and a later match. | Both survive explicit mapping. Storing the outcome needs a value representation. | Equal error types erase the distinction unless labels or wrappers are retained. |

None of the three designs can infer whether the operation already committed
an effect. A `Record` failure may have written a prefix. A successful record
can precede a failed socket write. The type identifies the operation; its
contract must explain progress and whether repeating it is safe.

A later [private helper experiment](propagation.md) keeps explicit
propagation but tests whether only the error type can be inferred. The
distinction between equal causes and different stages still applies.

## Remove one mechanism

The [working candidate](candidate.md#inspect-first-propagate-once)
combines A with a single early-return operator from B.
It drops `throws`, `fail`, `catch`, automatic error conversion and a special
inferred failure union for `main`. It keeps ordinary matching. Compare the
new cost on the successful path: explicit `Ok`, nested generic signatures,
error mapping and adapting infallible callbacks. This is an experiment,
not a verdict that result types are always the simpler interface.
