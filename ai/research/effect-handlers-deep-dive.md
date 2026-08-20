# Effect Handlers Deep Dive

Status: research complete

## Is the Learning Curve That Bad?

**No.** The evidence says effect handlers are accessible to mainstream programmers, but the surrounding ecosystem (docs, tooling, stdlib) is what creates friction.

### Evidence from Koka

A self-described "primarily Go programmer" with no Haskell-in-production experience found Koka "surprisingly accessible." Key quote: *"Programming with effects feels like a very natural way to view the programming concepts I'm familiar with."*

The actual difficulties were:
- **Documentation gaps** — many Koka book sections are "todo" or empty
- **Tooling issues** — language server silently fails on certain syntax, no partial type checking
- **Type inference edge cases** — `list` vs `sslice` disambiguation
- **Undocumented keywords** — `inline`, `fip`, `fbip`, `^` prefix

The effect handler concept itself was NOT the barrier. The ecosystem was.

### Evidence from TypeScript (Effect-TS)

Effect-TS (algebraic effects in TypeScript) has a steeper curve:
- 2-4 weeks for basic productivity
- 3-6 months for full mastery
- But this includes the entire Effect ecosystem (DI, streams, resource management), not just effects

The `Effect.gen` generator syntax makes it feel like async/await:
```typescript
// Effect.gen looks like async/await
const program = Effect.gen(function* () {
  const response = yield* http.get(url)
  const body = yield* response.body()
  return body
})
```

### Key Insight

The learning curve for effect handlers is comparable to learning async/await for the first time. The concept is not harder — it's just different. The real barrier is ecosystem maturity (docs, tooling, examples).

## Advantages of Effect Handlers

### 1. No Function Coloring

With async/await, you have two categories of functions:
- Sync functions can call sync functions
- Async functions can call both, but sync can't call async

This is the "function coloring" problem. Effect handlers eliminate it:

```kero
# With async/await — coloring problem
fn process(data: Data) -> Result[Value, Error]:  # can't await
    let result = fetch(data)  # ERROR: can't call async from sync

# With effect handlers — no coloring
fn process(data: Data) -> Value:  # no async annotation needed
    let result = fetch(data)  # works fine — effect is tracked, not the function
```

### 2. Effects Are Composable

Multiple effects compose naturally. With async/await, you have one mechanism for async. With effects, you can define custom control flow:

```kero
# Custom effects (not just async)
effect retry:
    fn retry[T](times: Int, f: fn() -> T) -> T

effect timeout:
    fn with_timeout[T](ms: Int, f: fn() -> T) -> T

effect log:
    fn log(message: String) -> Void

# All compose naturally
fn process(data: Data) -> Value with retry, timeout, log:
    log("starting")
    let result = retry(3):
        with_timeout(1000):
            fetch(data)
    return result
```

### 3. Structured Concurrency Built In

Effect handlers provide structured concurrency by design. When a handler is exited, all effects within it are cleaned up:

```kero
async with TaskGroup() as group:  # this IS an effect handler
    group.spawn(fn() -> compute(a))
    group.spawn(fn() -> compute(b))
# all tasks joined here — no leak possible
```

### 4. Testing and Mocking

Effects can be replaced with test implementations without changing the code:

```kero
# Production handler
fn http_get(url: String) -> Response with http:
    http.get(url)

# Test handler — replaces http effect entirely
fn test_handler():
    run http_get("example.com") with http = MockHttp({ "example.com": "test data" })
```

### 5. Typed Effect Signatures

Function signatures declare what effects they use. This is more expressive than async/await:

```kero
# Async/await: only tells you "this function is async"
fn fetch(url: Str) async -> Response

# Effect handlers: tells you exactly what the function does
fn fetch(url: Str) -> Response with http, log, retry
```

## Tradeoffs for Kero

### For Effect Handlers

| Factor | Assessment |
|--------|-----------|
| Learning curve | Moderate — comparable to learning async/await from scratch |
| Ecosystem maturity | Koka is research-grade; OCaml 5 is production-grade |
| Mojo backend mapping | Requires runtime support — Mojo has Task, not generic effects |
| Expressiveness | Strictly more powerful than async/await |
| Composability | Effects compose; async/await doesn't |
| Industry adoption | Growing (OCaml 5, Unison, Eff, Koka) but not mainstream |

### For Explicit `await`

| Factor | Assessment |
|--------|-----------|
| Learning curve | Minimal — everyone knows await |
| Ecosystem maturity | Battle-tested across 10+ languages |
| Mojo backend mapping | Direct — `await task` maps 1:1 |
| Expressiveness | Limited to async only |
| Composability | No — async is a special case |
| Industry adoption | Universal |

## Recommendation Revision

**Explicit `await` for v0. Effect handlers as a v1+ feature.**

Rationale:
1. **Kero already has capability-passing** — effects like IO and allocation are parameters, not annotations. This is half of what effect handlers provide.
2. **Mojo has `await` on Task** — direct backend mapping, no runtime complexity.
3. **Effect handlers require a runtime** — continuations, fiber management, handler lookup. This is significant implementation work.
4. **The learning curve is real but manageable** — the Koka experience shows it's the ecosystem, not the concept. Kero can design a better ecosystem from the start.
5. **Effect handlers can be added later** — they're backward-compatible with explicit `await`. You can have both.

### v0 Path
```kero
fn fetch(url: Str) async -> Response:
    let response = await http.get(url)
    response
```

### v1+ Path (if needed)
```kero
# Effect handlers as library feature
effect async:
    fn await[T](future: Future[T]) -> T

# Same code, different mechanism
fn fetch(url: String) -> Response with async:
    let response = await http.get(url)
    return response
```

## Sources

- Koka experience report: https://zephyrtronium.github.io/articles/koka-experience.html
- Effect-TS learning curve: https://howlongfor.com/technology/learn-effect-ts
- Effect-TS adoption guide: https://sph.sh/en/posts/learning-effect-adoption-guide/
- Koka LibUV async: https://github.com/koka-lang/koka/pull/852
- OCaml 5 effect syntax: https://github.com/ocaml/ocaml/pull/12309
- Effect vs Promise: https://effect.website/docs/additional-resources/effect-vs-promise/
