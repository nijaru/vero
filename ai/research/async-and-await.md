# Async/Await and Effect Handlers

Status: research complete → adopted with a narrow v0 stored-callable boundary
(see [spec/concurrency.md](../../docs/spec/concurrency.md) and
[stdlib scope](../../docs/ecosystem/stdlib.md))

The v0 runtime supports direct async functions, non-escaping structured task
handlers, and explicit state-machine/enum dispatch. Heterogeneous stored async
callbacks and router registries remain evidence-gated until task storage,
cancellation, provider capture, `Send`, and teardown are specified together.

> **Note:** The settled design uses explicit `await` with the `async` marker **after** the parameter list (Swift-style): `fn fetch(url: Str) async -> T`. The code examples below are updated to this position.

## Three Models

### Model 1: Explicit `await` (Rust, Python, JavaScript, Mojo)

```kero
fn fetch(url: Str) async -> Result[Response, NetError]:
    let response = await http.get(url)?
    let body = await response.body()?
    Ok(body)
```

Pros:
- Clear control flow — you see exactly where the function yields
- Familiar to most developers
- Easy to reason about ordering
- Works well with `?` error propagation

Cons:
- Verbose — `await` on every async call
- "Function coloring" — async functions can only call async functions
- Requires runtime support (futures, executor, task scheduler)

### Model 2: No `await` keyword (MoonBit, Kotlin coroutines)

The compiler infers suspension points. The IDE renders `await` as virtual text, not actual source code.

```kero
# Written as:
fn fetch(url: String) -> Result[Response, NetError]:
    let response = http.get(url)?
    let body = response.body()?
    return Ok(body)

# IDE renders as:
fn fetch(url: String) -> Result[Response, NetError]:
    let response = await http.get(url)?
    let body = await response.body()?
    return Ok(body)
```

Pros:
- Less visual noise
- IDE can show/hide `await` based on preference
- Still explicit in the type system (async functions are marked)

Cons:
- Requires IDE support to see suspension points
- Source code doesn't show full picture — confusing for beginners
- Harder to reason about ordering in code review
- Compiler magic — less transparent

### Model 3: Effect Handlers (Koka, OCaml 5)

No `async`/`await` keywords at all. Async is a library-defined effect.

```koka
// Koka
effect async
  ctl await(fut : future<a>) : a

fun fetch(url : string) : async response
  val response = http.get(url)  // await is implicit from effect
  response
```

```ocaml
(* OCaml 5 *)
match perform (Fetch url) with
| effect (Fetch url) k ->
    continue k (do_http_get url)
| result -> result
```

Pros:
- Most general — any effect can be defined, not just async
- No function coloring — effects compose naturally
- Powerful abstractions (algebraic effects)

Cons:
- Steep learning curve
- Performance overhead (continuations)
- Not mainstream — harder to hire/teach
- Requires significant runtime support

## Kero's Constraints

- Must compile to Mojo (which has `await` on Task objects)
- Capability-passing model already chosen (no effect system in v0)
- Target audience: systems programmers, researchers
- Must feel intuitive, not academic

## Recommendation

**Adopted: explicit `await` with `async` after the parameter list (`fn foo() async -> T`).**

Rationale:
1. Most intuitive — everyone knows `await`
2. Maps directly to Mojo's `await task` — clean backend lowering
3. Works naturally with `?` for error propagation
4. No runtime complexity for v0
5. Effect handlers can be added later as a library feature
6. Post-params position treats async as a property of the call type (Swift), scaling with other markers

The function coloring problem is real but solvable: Kero's structured concurrency (TaskGroups) already provides the boundary. Async code lives inside `async with TaskGroup():` blocks, which is the natural place to `await`.

```kero
fn serve(listener: Listener) async -> Result[(), NetError]:
    async with TaskGroup() as group:
        while true:
            let conn = await listener.accept()?
            group.spawn(fn():
                handle_connection(conn)?
            )
```

## Sources

- Koka: https://koka-lang.github.io/koka/doc/index.html
- Koka LibUV async: https://github.com/koka-lang/koka/pull/852
- Mojo Task: https://mojolang.org/docs/std/runtime/asyncrt/Task/
- OCaml 5 effect syntax: https://github.com/ocaml/ocaml/pull/12309
- Rust async: https://blog.rust-lang.org/2024/10/17 edition-2024.html
