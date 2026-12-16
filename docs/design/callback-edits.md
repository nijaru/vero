# Can a reader predict a callback edit?

Use [Design 6](design-6.md) and only the declarations below. These are
predictions for review, not compiler results. Make a call on each edit
before reading the proposed answers.

## Reader sheet

```text
fn inspect(step: fn(Str) -> Unit)
fn twice(mut step: fn(Str) -> Unit)
fn relay[R](line: Str, step: fn(Str) -> R) -> R
fn forward(req: Request, run: Handler) -> Response from req
type Handler = fn(req: Request) -> Response from req
```

`inspect` and `twice` each call their argument on `short` and then `longer`.
`relay` and `forward` each invoke once and return the result unchanged.
Assume a `var count = 0`, an owned local `label: Text`, a pre-existing
`let prior = label.view()` and an ordinary request `req`.

| Edit | Predict acceptance, final value and any storage held live |
| --- | --- |
| A | `twice(mut \|s\| { count += 1 })` |
| B | `inspect(\|s\| { count += 1 })` |
| C | `twice(mut \|s\| { drop(take label) })` |
| D | Change the body of `twice` to save `step` in a global queue. |
| E | `relay("input", \|s\| s)` |
| F | `relay("input", \|s\| prior)` |
| G | `relay("input", \|s\| label.view())` |
| H | `forward(req, \|r\| Response(200, .Borrowed(r.path)))` |
| I | As H, but lend bytes from a captured local fallback instead of `r.path`. |

## Proposed answers

- **A: yes, 2. B: no.** `mut` at the call lends exclusive access to the
  callback's environment. The body tells the caller which local it changes.
  The callee has to forward `mut` through any helper that needs that access.
  Neither declaration guarantees two calls by type. That is a library
  promise. Calling an otherwise legal comparison twice violates `better`'s
  contract even if no type error occurs.
- **C and D: no.** The first invocation cannot leave a capture missing on
  the second. A borrowed callable cannot be stored past return even if its
  current implementation happens not to capture anything. An API that
  retains work needs a distinct ownership contract. `mut` is not that
  contract.
- **E: no.** The callback promises no loan of `s`. It must work even if an
  implementation supplies temporary storage. The literal at this call site
  does not strengthen the imported contract.
- **F and G: reject under this draft.** F copies an existing view; G creates
  a new loan of a captured owner. Neither result has a published route back
  to the capture. This deliberately rejects a safe F. Accepting F by silently
  attaching every capture to every result would also keep unrelated data
  live and frustrate mutation. A generic identity taking a view by
  value is different: it has an explicit, tracked input to forward.
- **H: yes. I: no.** `Handler` promises the result can be kept by preserving
  this invocation's request alone. A saved fallback is not part of it.
  A response owning its fallback bytes is valid. `from req` is an upper
  bound, not a demand that every response must borrow.

For F, make the source explicit without introducing capture lifetimes:

```text
fn fallback(line: Str, prior: Str) -> Str from prior {
    prior
}
```

This changes the interface. The cheaper local repair is often to return a
boolean and choose `prior` in the caller. If real libraries routinely need
to return unrelated captured views, try an explicit context parameter before
relaxing `Handler`. A language that tracks existing captured dependencies
through generic substitution could accept F without accepting I. That is
the strongest argument against this conservative rule.

## Does mutation need new syntax?

Replace the CLI's caller-owned read with a decoder that destroys its
scratch after a visit. `with_next` reports input errors and calls an
exclusive visitor once per delivered line. The visit's outcome is separate
from the read. `best.replace` can fail without destroying the old winner.

```text
while let Some(step) = input.with_next(mut |line| {
    if line.starts_with("WARN ") and line.byte_len() > best.byte_len() {
        return best.replace(line)
    }
    Ok(())
}).map_error(Problem.Input)? {
    (take step).map_error(Problem.Storage)?
}
```

This edit adds a `Storage` case to the CLI's error enum. Compare it with
returning an independent replacement from a read-only callback:

```text
while let Some(step) = input.with_next(|line| {
    if line.starts_with("WARN ") and line.byte_len() > best.byte_len() {
        return line.to_text().map(Some)
    }
    Ok(None)
}).map_error(Problem.Input)? {
    if let Some(next) = (take step).map_error(Problem.Storage)? {
        best = take next
    }
}
```

The second spelling assumes the alternative read-only visitor signature,
not an overload chosen by inspecting the body. It can need a fresh allocation
while the old winner still owns adequate capacity. Returning just a decision
is too late for a visit-only line. A third option needs no mutation of captured state:

```text
fn keep(mut best: Text, line: Str) -> Result[Unit, StorageError] {
    if line.starts_with("WARN ") and line.byte_len() > best.byte_len() {
        return best.replace(line)
    }
    Ok(())
}

while let Some(step) = input.with_next(mut best, keep).map_error(Problem.Input)? {
    (take step).map_error(Problem.Storage)?
}
```

Here the alternative method takes `mut state: S` and `visit: fn(mut S, Str) -> R`.
The caller sees exactly which storage changes and the helper can reuse its
capacity. Every adapter now forwards state, even for a function that needs
none. Two unrelated mutable captures require grouping their access or a
second parameter. This version is compelling for a reusable accumulator,
less so as the only way to express a local update.

**Working choice:** reuse `mut` for callback access, not invocation count.
Prefer direct loops when possible. Keep the no-escape default. Reconsider
the conservative answer to F only with a concrete caller and a signature
that an independent reader can interpret.
