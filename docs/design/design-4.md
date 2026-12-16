# Design 4 · One search loop, two honest signatures

Paper candidate. Keep [Design 3's result values](design-3.md#what-a-call-means)
and [borrowed parameters](design-2.md#rules-to-read-the-programs). Test a
smaller goal than one universal `find`: one implementation of traversal,
with no invented predicate error in the ordinary caller's signature.

## Start at the call site

A decoder lends a UTF-8 line until the next read. Find a warning, inspect
it, then resume after it. A second search consults a policy that can fail.
Both input and policy can report the **same** `IoError`.

```text
fn warning(line: Str) -> Bool { line.starts_with("WARN ") }

fn check(mut lines: Lines, policy: Policy) -> Result[Unit, SearchError[IoError]] {
    let first = lines.find(warning).map_error(SearchError.Read)?
    if let Some(line) = first { display(line) }
    let allowed = lines.try_find(|line| policy.allows(line))?
    if let Some(line) = allowed { display(line) }
    Ok(())
}
```

`display` here is an infallible observer, not the CLI's checked output.
A caller that only needs `find` can use `lines.find(warning)?` with
`IoError`. Combining the searches requires labeling that first error.
`warning` is a function. The closure borrows the local policy; the search
cannot keep it. Neither a matching line nor an error borrows that closure.

## The library, including the adapter

```text
pub enum SearchError[E] { Read(IoError), Test(E) }

impl Lines {
    pub fn try_find[E](mut self, test: fn(Str) -> Result[Bool, E])
        -> Result[Str?, SearchError[E]] from self {
        while let Some(line) = self.next().map_error(SearchError.Read)? {
            if test(line).map_error(SearchError.Test)? {
                return Ok(Some(line))
            }
        }
        Ok(None)
    }

    pub fn find(mut self, test: fn(Str) -> Bool) -> Result[Str?, IoError] from self {
        let outcome = self.try_find[Never](|line| Ok(test(line)))
        (take outcome).map_error(|take e| match take e {
            .Read(cause) => take cause
            .Test(impossible) => match impossible {}
        })
    }
}
```

`Lines.next` advances a scratch-backed cursor. Its success is a line or
EOF. Here the decoder has already mapped input faults into `IoError`.
`Str` reads the current line, not an owned string. `E` must be independent
of the visit. A predicate that returns the current line inside its error
is rejected. `Never` is an ordinary enum with no variants. The empty match
has no possible input. No implicit conversion from `Result[T, Never]` to
`T` and no implicit error widening are needed.

The adapter removes an impossible error once in the library. It does not
run the predicate twice, catch input errors as EOF, or allocate a result
collection. Count the adapter as public API and maintenance cost even if a
compiler can inline it. Its callback must remain usable without a heap box.

## Three competing ways to collapse the pair

| Approach | Plain call | What the reader or library must handle |
| --- | --- | --- |
| Only the fallible operation | `lines.find[Never](\|s\| Ok(warning(s)))` | Every plain caller gets `SearchError[Never]`. Exact propagation to `IoError` still needs a match. |
| Library protocol for predicate answers | `lines.find(warning)` | `Bool` chooses `IoError`; `Result[Bool, E]` chooses `SearchError[E]`. Generic wrappers must express the dependent error type and construct both kinds of failure. |
| Compiler lifts a plain predicate | `lines.find(warning)` | Producing `Ok` is not enough. The rule must also simplify the nested error wrapper or the caller still pays for `Never`. |

For the protocol alternative, the minimum contract is more than a conversion
to boolean. It must describe what happens **before the predicate runs**:

```text
trait Answer {
    type Failure
    fn read_failed(take error: IoError) -> Self.Failure
    fn decide(take self) -> Result[Bool, Self.Failure]
}
```

That gives a predicate's return type authority over the representation of
an unrelated reader error. Changing `IoError` to the decoder's own failure
requires another parameter or an associated type family. Restricting the
protocol to two compiler-known types buys shorter library code but makes
custom `Result` wrappers second-class. Prefer the small explicit adapter
until a second family of operations demonstrates that the protocol pays.

## The hard part is the returned line

The search result crosses a module that knows nothing about the cursor:

```text
// relay
pub fn label[T, E, F](take result: Result[T, E], tag: fn(take E) -> F)
    -> Result[T, F] {
    (take result).map_error(tag)
}
```

```text
// caller, inside a function returning Result[Unit, Problem]
let hit = relay.label(lines.find(warning), Problem.Input)?
if let Some(line) = hit {
    display(line)
}
let next = lines.next().map_error(Problem.Input)?
inspect(next)
```

Move `lines.next()` above `display(line)` inside the successful branch.
Reject the refill, pointing back through `label` to `find` and forward to
`display`. `T = Str?` carries an existing dependency. The mapper introduces
no *new* borrow of the consumed result. Replacing `label` with the identity
function must not change either outcome.

Inside `try_find`, require the complementary **acceptance**: a miss ends
the visit before the loop repeats. A hit returns from the function and has
no edge back to `next`. A predicate error carries no line and ends the
visit. A checker that protects every iteration until function exit rejects
the library itself. A checker that ends every visit at the closing brace
can incorrectly permit the caller's stale read. Test both sides.

**Alternative contract:** a cursor can expose `advance` and `current`
separately. Search tests the current line, ends that borrow and reborrows
`current` only when returning. This requires stable rereading until advance.
It cannot be assumed for a producer that destroys a temporary as soon as
a visitor returns. For that producer a search must run a consumer during
the visit or return independent data. A `from self` annotation does not
extend a temporary's life.

## Stop and resume controls

Use one overwriteable slot. The source offers `INFO`, `WARN x`, `bad`,
`WARN y`, then fails with code 7. The policy also fails with 7 on `bad`.

| Call in order | Outcome | Cursor and effects |
| --- | --- | --- |
| `find(warning)` | `Some("WARN x")` | Two visits. No lookahead past the match. |
| `try_find(policy)` | `Test(7)` | `bad` was delivered. One policy call. Do not retry it implicitly. |
| `find(warning)` | `Some("WARN y")` | Resumes after `bad`, not at `bad`. |
| `try_find(policy)` | `Read(7)` | No policy call for the failed read. No general promise about the raw source offset or retry. |

Run EOF separately on an empty input: `Ok(None)`, zero predicate calls.
If a caller needs to reconsider `bad`, it must retain the record before
advancing or use a different commit protocol. A stage tag alone cannot
recover it.

## Carry the decision back to the three programs

**CLI.** Longest warning still needs a full scan. Do not replace it with
first-match search. With a scratch-only decoder, search repeatedly and
copy a new winner before the next search. The caller-owned swap loop from
[Design 3](design-3.md#cli-the-error-boundary-is-outside-the-loop) remains
better when the source fills caller storage directly.

```text
fn longest(mut lines: Lines) -> Result[Text, IoError] {
    var best = Text.empty()
    while let Some(line) = lines.find(warning)? {
        if line.byte_len() > best.byte_len() {
            best.replace(line).map_error(IoError.Storage)?
        }
    }
    Ok(take best)
}
```

`Storage` wraps a growth refusal. If callers must distinguish retention
from input, use separate error labels instead of folding both into `IoError`.
A late failure still skips output.

**Selection.** Keep `better` and `try_better`, but do not force the plain
implementation through `Never`. Share the part after the comparison:

```text
fn choose[T](a: T, b: T, right: Bool) -> view T from a, b {
    if right { return view b }
    view a
}

pub fn better[T](a: T, b: T, before: fn(T, T) -> Bool) -> view T from a, b {
    choose(a, b, before(b, a))
}

pub fn try_better[T, E](a: T, b: T, before: fn(T, T) -> Result[Bool, E])
    -> Result[view T, E] from a, b {
    Ok(choose(a, b, before(b, a)?))
}
```

`shorter` with uncertain depth calls `try_better`. A plain caller sees no
error type. Both wrappers compare once, keep the left on ties, and lend
only from the queues. The selector does not need a universal `Answer`.

**Service.** Do not automatically create a plain twin for every wrapper.
Routing and recording already have independent failure modes. Keep
[the one `logged` operation](design-3.md#service-fail-between-choosing-and-sending).
A plain route can adapt where a concrete application error is known:

```text
fn handle(req: Request) -> Result[Response, Failure[IoError]] from req {
    logged[IoError](req, |r| Ok(echo(r)))
}
```

The expected handler type permits a result backed by `r`, not by the
closure's captures. The signature admits a route failure even when `echo`
cannot fail. That is a deliberate upper bound, not an exact description.
If exactness matters, `logged[Never]` leaves only recording failure possible.
Dispatch and output stay outside these two stages.

## Can we avoid four variants?

Add a fallible projection after the predicate. The tempting API takes two
callbacks, each plain or fallible. Instead keep one decision per visit:
return `None` to skip or `Some(value)` to stop with an independent result.
Use `try_find_map` only when the callback can fail.

```text
enum Step { Policy(IoError), Parse(ParseError) }

let number = lines.try_find_map(|line| {
    if not policy.allows(line).map_error(Step.Policy)? { return Ok(None) }
    let n = parse_number(line).map_error(Step.Parse)?
    Ok(Some(n))
})?
```

A plain predicate replaces the condition with `not warning(line)`. A plain
projection replaces the last two lines with `Ok(Some(line.byte_len()))`.
No mixed overloads. The outer result is
`Result[Int?, SearchError[Step]]`. A reader failure never invokes this
closure; rejection skips parsing; a parse failure consumes the matched line.
Unlike `find`, this operation may not return a view of a callback argument.

Compare the direct version before admitting another library operation:

```text
while let Some(line) = lines.next().map_error(Problem.Read)? {
    if not policy.allows(line).map_error(Problem.Policy)? { continue }
    return Ok(Some(parse_number(line).map_error(Problem.Parse)?))
}
Ok(None)
```

For this caller the loop has one error enum, no nested stage mapping and no
new library operation. Prefer it. A repeated combination across unrelated
sources would be a reason to test the adapter again.

## Decision to revisit

Use two names when both plain and fallible callbacks are common and their
callers need different results. One library algorithm is more important
than one public name. The harder question is whether the result-source rule can distinguish a
cursor-backed view from a visit-only temporary through the same generic
interface. Try forwarding both through an imported adapter. Do not let the
more capable source's signature promise a lifetime the other cannot supply.
