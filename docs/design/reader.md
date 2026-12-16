# Can a reader predict a callback edit?

Use the [working candidate](candidate.md) and the signatures below. These
are paper programs. Record a prediction before checking any implementation.

## Reader sheet

```text
fn inspect(step: fn(Str) -> Unit) -> Unit
fn twice(mut step: fn(Str) -> Unit) -> Unit
fn relay[R](line: Str, step: fn(Str) -> R) -> R
fn forward(req: Request, run: Handler) -> Response from(req)
type Handler = fn(req: Request) -> Response from(req)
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

## Change the program

1. In the CLI replace the destination buffer with a decoder that lends a
   line only inside a callback. Keep the winning line without retaining the
   whole input. Show what must happen if growing its storage fails.
2. In the selector replace the left queue after selection but before output.
   Print the original winner's name. What can you change at the call site
   without modifying either imported function?
3. In the service normalize the request into a local value before forwarding
   it. The response still has to be written after the handler returns.
   Which implementation should be rejected? Give a repair and name its cost.

For each edit, give the expected result or the location and reason for
rejection. Name the declaration you relied on. Mark anything the candidate
does not tell you rather than filling it in from another language.
