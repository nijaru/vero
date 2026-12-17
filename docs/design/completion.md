# Keep the receipt when close fails

Change one contract in the [direct-call experiment](direct.md#now-consume-a-job).
The print client gets an acknowledgement from the queue. It must also
finish its input channel, which now has a checked close. The two operations
can fail independently with the **same** `IoError`. The operator needs the
receipt number even if closing fails.

This compares calls that attempt handoff. Unlike [refusal](spool.md), no
outcome here returns a usable job. Do not retry automatically.

## What the application should know

```text
import input.{Job, Channel}
import jobs.complete
import display.{show_receipt, show_uncertain, show_close_error}

fn run(take job: Job, take channel: Channel) {
    let done = complete(take job, take channel)
    match done.submission {
        Ok(receipt) => show_receipt(receipt)
        Err(error) => show_uncertain(error)
    }
    if let Err(error) = done.close {
        show_close_error(error)
    }
}
```

This is the explicit-result client. The display operations update local
state and cannot fail. Both matches just read their payloads. The client
can keep `done` for later inspection. It shows a close problem **in addition
to** the delivery status, never instead of it. Acquisition is outside this comparison. The client receives an
independent job and the open channel that supplied it. The same client
works unchanged in the direct-call version. The jobs module publishes
the same record in both models:

```text
pub struct Completion { submission: Result[Receipt, IoError], close: Result[Unit, IoError] }
```

The fields are separate because checking the second does not require
reinterpreting the first. A four-variant enum would make a client repeat
its receipt handling in both close branches. Conversely, this record
doesn't force a caller to inspect both fields. If the product requires a
particular reaction to every combination, enforce it in the operation
that owns that policy, not in every display.

## Two implementations of the same boundary

With ordinary result values:

```text
pub fn complete(take job: Job, take channel: Channel) -> Completion {
    let submission = submit(take job)
    let closed = close(take channel)
    Completion(take submission, take closed)
}
```

With direct calls and lexical capture:

```text
pub fn complete(take job: Job, take channel: Channel) -> Completion {
    let submission = attempt { submit(take job) }
    let closed = attempt { close(take channel) }
    Completion(take submission, take closed)
}
```

`complete` itself cannot propagate a failure in either version. It returns
two values. Both versions sequence submission before close. Each owner
is consumed once. Even an error from `submit` must reach the binding,
not leave the function. There is no callback, additional queue operation
or need to copy a job. The two `attempt` blocks deliberately catch only
their own operation.

## The attractive wrong implementation

```text
fn complete(take job: Job, take channel: Channel) -> Receipt throws IoError {
    let receipt = submit(take job)
    close(take channel)
    receipt
}
```

Wrapping this **whole** function in `attempt` is too late. Writing `?`
after both calls in an explicit-result helper has the same defect.

| Submission | Checked close | What two outcomes preserve | What one early-exit chain loses |
| --- | --- | --- | --- |
| Acknowledged | Succeeds | Receipt | Nothing |
| Acknowledged | Fails | Receipt and close error | Receipt |
| Unconfirmed | Would succeed | Submission error and successful close | Checked close never ran |
| Unconfirmed | Would fail | Both errors | Checked close never ran, so its error is unknown |

Unconfirmed includes both a prefix and a complete send with a lost
acknowledgement. Neither the number of bytes sent nor the fact that a
destructor ran can replace the receipt. A [Swift control](../comparisons.md#can-a-close-error-erase-a-receipt)
distinguished checked close from release even when both owners were
destroyed exactly once in every history.

Now [add refusal and an offline queue](dispatch.md). The caller must
recover an owner as well as display the status. This changes the public
submission type, not the obligation to check close.

## Design consequence

**Choose the public result by what the caller must know, not by how many
operations can fail.** A command that only needs to stop benefits from
[direct propagation](direct.md#the-whole-command). A submission that has
already changed the world should expose a value describing what happened.
Don't turn an acknowledged job into an exception because unrelated cleanup
failed. Neither shorthand for propagation repairs a wrong result type.

For the working candidate, keep ordinary results and `?` as the baseline.
The direct alternative can serve this client without another callable type,
but only with lexical capture or explicit handlers. This exercise gives no
reason to add both failure conventions to every library. The remaining
question is which default makes the **whole application** easier to evolve,
including callers that don't need recovery.
