# When a scheduling helper returns first

A label printer receives a batch of ASCII labels and a monochrome strip
stored right to left. Uppercase the labels, reverse the strip and print
the normalized byte count with the batch. A separate module knows how
to prepare the layout. The buffers belong to the caller.

## Keep the short call

```text
import printer.{read_batch, layout, print_batch}
import format.{normalize, reverse}
import std.task.pair

fn main() {
    var batch = read_batch()?
    let count = pair(mut batch.labels, mut batch.strip, normalize, reverse).first
    let page = layout(batch.paper)?
    print_batch(batch, page, count)?
}
```

Here `pair` runs two infallible operations and returns their two results
after joining. It can run inline. Extracting this expression into a
helper needs only ordinary `mut` parameters. Use it if layout can wait.
If the goal is just three independent calculations, a joined operation
over three inputs would also do. No registration annotation belongs on
these calls.

## Let the printer decide what happens between start and wait

Now the format module chooses which work to start, but a printer driver
must prepare the page on the calling thread while those operations can
run. It may fail before it asks for the count. It must never send a
partially prepared batch. A helper returning a plan would let the caller
schedule it later, but wouldn't start work before returning. Passing a
continuation to the helper works if the driver can put **all** intervening
work there. It gives the helper control over when that continuation runs.

Try this [experimental declaration](registration.lark) instead:

```text
import std.task.{Group, Task, Refusal, start, discard}
import format.{normalize, reverse}

pub fn prepare(group: Group, mut labels: Bytes until(group),
    mut strip: Bytes until(group)) -> Result[Task[Int], Refusal] from(group) {
    let count = start(group, mut labels, normalize)?
    discard(start(group, mut strip, reverse)?)
    Ok(take count)
}
```

```text
import printer.{Batch, Ready, Failure, read_batch, layout, print_batch}
import preparation.prepare
import std.task.{scope, wait}

fn stage(mut batch: Batch) -> Result[Ready, Failure] {
    scope(|group| {
        let count = prepare(group, mut batch.labels, mut batch.strip).map_error(.Busy)?
        let page = layout(batch.paper).map_error(.Layout)?
        Ok(Ready(take page, wait(take count)))
    })
}

fn main() {
    var batch = read_batch()?
    let ready = stage(mut batch)?
    print_batch(batch, ready.page, ready.count)?
}
```

The stage's declared result supplies the destination for both error
constructors through the result of `scope`. The format operations have
types `fn(mut Bytes) -> Int` and `fn(mut Bytes) -> Unit`.

## Two independent promises

**Recommend a loan to a group, not a loan to a handle.** Read
`mut labels: Bytes until(group)` as “give this group exclusive access to
labels through its drain.” The caller still writes `mut batch.labels`.
Only a helper that leaves work behind has to name the longer duration.
The [ordered archive search](ordered-report.md) can borrow a caller's
filter without registration because the helper itself joins the work.
`from(group)` separately prevents a returned task from escaping the group.
Deleting the returned handle, or returning only an error, cannot shorten
either buffer loan.

- Each `scope` invocation creates a fresh group identity. Its callback
  cannot return the group or a dependent task. The group outlives calls
  made inside that callback, **not** the surrounding function. A local
  declared inside the callback generally dies too early. Move the owner
  outside or open a smaller scope around it.
- Check the helper once. Reject forwarding an ordinary `mut` to `start`:
  “`labels` is lent for this call; the task can still use it after return.
  Join here or declare `until(group)`.” The loan must reach the named
  group, not just any live group. A wrapper must publish the same duration.
  A read loan requires sharing safety; exclusive worker access requires
  transfer safety. Neither proves duration.
- Here `start` retains a checked operation on an explicit operand. The
  examples use function items, not escaping anonymous captures. A captured
  environment must itself be valid and safe to transfer through drain;
  an ordinary scoped callback is insufficient. Don't infer extra operands
  from a helper body. Keep general capturing task syntax separate.
- `wait` consumes a task and delivers its result. `discard` abandons
  observation, not execution. Neither releases the group's loans. A worker
  may finish before `prepare` returns, or after the driver finishes layout.
  Tasks have no dependency on the driver making progress; a waiting
  single-worker runtime must be able to run queued work itself.

| Exit | What the driver can assume |
| --- | --- |
| Both admitted | The count can be read inside the scope. The strip may still be changing. Print only after drain. |
| Second refused | The first task remains registered even as `?` drops its handle. Labels may have changed. Don't print or assume rollback. |
| Layout failed | Both tasks may finish. Preserve the layout error and drain before reporting it outside. |
| First refused | Neither operation ran. The signature still reserves both fields through drain; it doesn't promise a shorter loan on this variant. |

These infallible workers run to completion even on an early exit. Refusal
is an admission error, not a worker error. A fallible worker would need an
explicit policy for an unobserved failure; discarding a unit result here
doesn't settle that policy. A task returning a view of an external name
would need a separate dependency on that name. Draining removes worker
access, not the dependency of a view the driver kept.

The [separate-module test](../comparisons.md#does-waiting-return-the-buffer)
shows the price of this rule: even a successful wait doesn't release the
first field. For early reuse, shorten the scope or transfer an owned
buffer and get it back as the result. Don't add per-handle lifetime
tracking to the common call. The annotation is a paper experiment, not
part of the working grammar.
