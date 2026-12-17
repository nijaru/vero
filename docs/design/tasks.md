# Let a running job discover more work

A package checker verifies each directory's manifest. Start at the path
on the command line. Each directory can contain more packages. The input
is a finite tree: the reader doesn't follow links, and each child is
listed once. Stop on the first reported failure. The command must not say
that checking succeeded while a descendant is still running.

## First write the sequential version

```text
import package.{root, Path, verify, children, next, Problem}

fn check(dir: Path) -> Result[Unit, Problem] {
    verify(dir)?
    var dirs = children(dir)?
    while let Some(child) = next(mut dirs)? {
        check(child)?
    }
    Ok(())
}

fn main() {
    check(root()?)?
}
```

Use this when depth is modest and traversal order matters. It keeps a
stack frame and a directory cursor per ancestor. The [joined pair](compute.md#when-refusal-matters-charge-and-record-an-attempt)
isn't a good replacement: nobody knows how many children there are, and
waiting for each pair before discovering the rest serializes unrelated
subtrees.

## Allow independent checks to overlap

```text
import package.{root, Path, verify, children, next, Problem}
import std.task.{run, Pending, Refused}

pub enum Failure: Send { Check(Problem), Admission(Refused[Path]) }

fn check(take dir: Path, pending: Pending[Path]) -> Result[Unit, Failure] {
    verify(dir).map_error(.Check)?
    var dirs = children(dir).map_error(.Check)?
    while let Some(child) = next(mut dirs).map_error(.Check)? {
        pending.offer(take child).map_error(.Admission)?
    }
    Ok(())
}

fn main() {
    run(root()?, check)?
}
```

Each child is an **owned path**, not a slice of directory scratch. A
successful offer transfers it. The parent can close its cursor without
waiting for the child. Only the outer call waits for the tree. There is
no future per file, no user-selected worker count and no implicit promise
that a particular directory will finish first. Verification must tolerate
this order. A graph with aliases needs a separate deduplication policy.

The three conversions to `Check` preserve the package library's original
problem. The fourth identifies a path that never entered the queue. This
version pays that cost because it returns the refused path. An application
that already has an admission variant can use its existing error type.

## The library boundary

```text
fn run[J: Send, E: Send](take root: J, visit: shared fn(take J, Pending[J]) -> Result[Unit, E])
    -> Result[Unit, E]
```

```text
fn offer[J: Send](self: Pending[J], take child: J) -> Result[Unit, Refused[J]]
```

`run` borrows **one** callable until it returns. The environment is safe
for concurrent reads. Jobs and the selected error may cross workers, so
both must be safe to hand off. The package module has to publish that
promise for `Path` and `Problem`. `Failure` must satisfy it for both
variants. Storing a thread-affine guard in either one breaks the promise
at its definition.

`Pending` is a borrowed view of the running group's admission operation,
not ownership of a scheduler. Its synchronized implementation can admit
children during overlapping calls. It cannot escape through a saved
reference, an error or a queued job. No new lifetime syntax: `J` and `E`
are fixed before the first visit and neither result contract lends from
`pending`. An existing borrowed dependency of a job would have to stay
valid through drain. A local created by a visitor cannot back a child
that might start after that visitor returns.

The caller can run the root itself. Additional workers are optional;
lack of an extra worker isn't a failure to start the whole operation.
The root requires no queue slot. Any fallible runtime setup must finish
before consuming it or have an inline path. The signature doesn't give
the scheduler permission to invent an `E`.

### Finish without waiting on yourself

- Claim a waiting item and count it as active in **one** synchronized
  step. An empty queue isn't completion while a running visitor can add
  more work. Success requires no waiting items and no active visitors.
- `offer` never waits for a free queue slot. It admits the item or returns
  `Full(item)` or `Stopped(item)` with the original owner. Otherwise all
  workers could be waiting for each other to make room. Queue storage can
  grow; no fixed test capacity is a language limit. Admission doesn't
  promise execution after cancellation.
- Serialize admission and claims with closing the group. The first worker
  to publish a failure closes it. No further claims or offers succeed.
  A job already claimed may finish and change state. Preserve the selected
  error, dispose of later errors and unstarted jobs once, and wait for all
  active visitors and cleanup before returning. Don't run user cleanup
  while holding the queue lock.
- A returned error identifies **one** failure. It is not a list of skipped
  paths. A caller that must account for every item needs a different
  reporting policy. Don't infer permission to replay the tree.

Consider two workers and room for one waiting item. A parent starts a
child, queues a sibling and offers a third path. That offer is refused.
After the parent publishes the refusal, the active child tries to offer
another path. It gets `Stopped`, not `Full`. The queued sibling never
runs. The outer caller recovers the third path only after the child exits.
The [separate-module control](../comparisons.md#can-a-worker-add-children-without-escaping)
forces this ordering. No timing assumption chooses the winner.

## Where this stops working

Passing one shared function is enough for a tree of jobs of one type.
Different job kinds can use an enum when there is a closed set. This does
**not** implement arbitrary scoped spawning. A caller that wants to run
different closures borrowing different local buffers would have to package
those borrows into a common job type. That can obscure both disjointness
and the point where a result becomes available.

Don't loosen the lifetime of an ordinary function argument to fake that
capability. The deciding edit for a registrar is to enqueue a borrowed
child from a helper, return from the helper, then join or cancel the child
without allowing its captured storage to disappear. Compare that program
with the owned queue before deciding whether it needs a new language rule.
