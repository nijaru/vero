# Design 5 · What survives the next read?

Paper candidate. Change the decoder behind an imported API without changing
the search. In [Design 4](design-4.md), a cursor kept a line alive until
its next advance. Now the decoder sometimes builds a temporary string and
destroys it before returning. The same `Str` can describe both lines **during**
processing. Only the first source can lend its line **after** the call.

## Start with the edit

```text
let length = first_warning_size(mut input)?
let second = first_warning_size(mut input)?
report(length, second)
```

Run this caller with `INFO`, `WARN x`, `WARN yz`, then again with the last
two lines encoded as `WARN%20x` and `WARN%20yz`. The toy decoder replaces
`%20` with a space, not general URL escapes. Both calls should report `6`
and `7`. Neither may read past its match. An empty source returns `None`,
not a zero-length match.

## One common operation, not one lifetime

```text
// input
pub trait Lines {
    fn with_next[R](mut self, visit: fn(Str) -> R) -> Result[R?, ReadError]
}

// report
import input.{Lines, ReadError}

pub fn first_warning_size[S: Lines](mut source: S) -> Result[Int?, ReadError] {
    while let Some(size) = source.with_next(|line| {
        if line.starts_with("WARN ") { Some(line.byte_len()) } else { None }
    })? {
        if let Some(n) = size { return Ok(Some(n)) }
    }
    Ok(None)
}
```

`with_next` calls the visitor exactly once on a successful record, never on
EOF or a read error. The record is consumed before the callback runs. A
callback failure is a result of the visit, not a failed read. No prefetch
of the next logical record or later fallible step may replace the outcome.
The implementation may buffer raw bytes. Handle cleanup before returning.

The outer optional means the source had a line. The inner optional means
it matched. This is real complexity. Keep it in the helper. A caller that
just wants a number sees one optional and one possible error.

```text
// Two implementations of the same method, with signatures as above.
impl Lines for Cursor {
    fn with_next[R](mut self, visit: fn(Str) -> R) -> Result[R?, ReadError] {
        let Some(line) = self.next()? else { return Ok(None) }
        Ok(Some(visit(line)))
    }
}

impl Lines for Decoded {
    fn with_next[R](mut self, visit: fn(Str) -> R) -> Result[R?, ReadError] {
        let Some(raw) = self.input.next()? else { return Ok(None) }
        let text = decode_spaces(raw)?
        Ok(Some(visit(text.view())))
    }
}
```

`Cursor.next(mut self) -> Result[Str?, ReadError] from self` is a stronger
operation. A caller using it can keep a view while the cursor is protected.
`Decoded` does not offer `next`. Its local `text` dies on return. Adding
`from self` cannot make a local an object field. To satisfy a cursor contract
it could store the decoded string in `self` instead, accepting the retained
capacity. A client requiring that contract should reject a visit-only adapter
at the substitution site, not after inspecting its body.

### What ordinary generic checking must prove

The caller chooses one `R` before the visit. `fn(Str) -> R` promises no
new borrow from its argument. The callback also cannot write that argument
into longer-lived captured storage. No special rule for the name `with_next`.

| Callback body | Decision |
| --- | --- |
| `line.byte_len()` | Accept. No backing. |
| `line.to_text()` | Accept an independent, fallible copy. Handle the inner result. |
| `line` or `Err(line)` | Reject. Either result would keep the temporary. |
| `saved = Some(line)` into an outer variable | Reject even when `R` is `Unit`. |
| Return a pre-existing view of an unrelated label | Safe if its original backing follows the result. See the limit below. |

**Unresolved:** a blanket ban on returning any view is too strong. But
letting an anonymous closure silently lend captured data contradicts the
[handler contract](design-2.md#can-we-omit-a-single-source). An existing
view whose original backing is tracked is not a new loan of a captured
owner. Until the interface can express the difference, keep the label
outside the callback and return a choice. Do not claim the last row is
already supported.

### Failure and early stop

Substitute a policy that can fail with the same code as the reader:

```text
let step = source.with_next(|line| policy.test(line)).map_error(Fault.Read)?
let Some(answer) = step else { return Ok(None) }
let matched = (take answer).map_error(Fault.Test)?
```

A failed decode consumes the raw record but never calls the policy. A
failed policy consumes the decoded record, destroys the temporary and
returns `Test`, even if the next read would fail with `Read`. A successful
match followed by return does not perform that read. A policy error cannot
borrow the discarded record. No general rewind or retry follows from these
labels. The [refillable traversal cases](../design-witnesses.md#gate-1-refillable-each-visits)
exercise this distinction for today's language; the proposed cursor return
is not a relaxation of the lifetime of a visit-only temporary.

## Do we need a trait at all?

For the [longest-warning CLI](README.md#1-cli-retain-the-longest-warning),
try the original caller-owned destination first:

```text
while input.read_line(mut line, limit: 65536)? {
    if line.starts_with("WARN ") and line.byte_len() > best.byte_len() {
        swap(mut best, mut line)
    }
}
```

If both decoders can fill the destination, this wins on simplicity. A
scratch-only producer may have to copy every line into it. With `with_next`,
keep one owned winner and copy only improvements:

```text
while let Some(step) = input.with_next(|line| {
    if line.starts_with("WARN ") and line.byte_len() > best.byte_len() {
        return best.replace(line)
    }
    Ok(())
}).map_error(Problem.Input)? {
    (take step).map_error(Problem.Storage)?
}
```

This requires a callback that can mutate its borrowed capture synchronously.
Neither design removes the decoder's own allocation when it materializes
`text`. A plain cursor loop is still clearer for sources that actually
retain scratch. Keep the visit interface as a library option for mixed
sources, not a requirement on every reader or a new loop syntax.

## Apply the same rule outside iteration

**Selection.** `better(a, b, before) -> view T from a, b` can lend an
original queue. Replace `before` with a comparator computing temporary
scores. Returning a selected score by view would be wrong; return the
original queue or an owned score. No change to the caller comparing queues.

**Service.** A route echoing `request.path` can return `.Borrowed` because
the server keeps that request through the write. A normalization wrapper
that builds a local request cannot forward the same response unchanged:

```text
let local = normalize(request)?
let reply = run(local)?
return Ok(take reply)  // reject: reply may still read local
```

A repair is `reply.into_owned()?` before returning, moving an owned page
or copying borrowed bytes with a possible failure. Another is to normalize
into request storage before dispatch. Writing inside the callback is not
equivalent: the [service](README.md#3-service-echo-one-path-per-connection)
requires the handler to return before output. A logging wrapper that only
observes status and forwards the original request needs neither repair.

## Working decision

A library can offer `with_next` over both sources. Only advertise a returned
view when the source really retains the bytes. This distinction does not
require a `Cursor` trait until an actual generic client needs that stronger
bound. The cost still open is how many kinds of callback a programmer must
understand. The next draft should give one rule for reads, mutation and
capture escape, then test it against all three programs together.
