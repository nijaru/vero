# Errors and capabilities

## Recoverable failure

Kero uses typed values for recoverable failure.

```text
enum Result[T, E]:
    Ok(value: T)
    Err(error: E)

enum Optional[T]:
    Some(value: T)
    None
```

`T!E` is `Result[T, E]` sugar and `T?` is `Optional[T]` sugar. `?` unwraps
one layer and performs an early normal return on `Err` or `None`. It consumes
its operand under the ordinary ownership rule: a named affine result must be
written `consume(result)?`, while a `Copy` result is copied and remains usable.
A fresh call result can be propagated directly. The success payload is moved
into the surrounding expression when affine and copied when `Copy`; no hidden
clone, allocation, or borrow is introduced.

Success is never inserted implicitly. A function returning `T!E` must produce
`Ok(value)` on a successful path, just as an optional-returning function must
produce `Some(value)` or `None`. This keeps the function body's type equal to
its declared return type and prevents refactors from silently adding a failure
context.

`Result[T, E]` and `Optional[T]` are must-use values. A bare expression
statement that produces either type is a compile error; intentional discard is
written as `let _ = expression`. The rule applies even when the payloads are
`Copy`: absence and failure are control information, not ordinary scalar
results. Generic result/optional values are conditionally `Copy` when every
payload and error component is `Copy` and `TrivialDrop`; otherwise they remain
affine. Must-use and copyability are independent.

`?` is deliberately type-directed but not magical:

- `Result[T, E]?` may appear in a function returning `U!E`;
- it may also appear if the enclosing error type implements `From[E]`;
- `Optional[T]?` may appear only in a function returning an `Optional`;
- Kero never implicitly converts between `Optional` and `Result`.

`?.` maps exactly one optional layer and never flattens nested optionals.
`??` is right-associative and evaluates one short-circuiting match: its right
side is evaluated only for `None`, and a named affine optional must be
consumed (`consume(maybe) ?? fallback`) before its payload can move. `await`
also consumes the task operand; `await task?` means `(await task)?`, while
parentheses are required to propagate before awaiting.

```text
protocol From[T]:
    fn from(value: owned T) -> Self

enum ConfigError:
    Io(IoError)
    Json(JsonError)

extend ConfigError: From[IoError]:
    fn from(error: owned IoError) -> ConfigError:
        ConfigError.Io(error)

fn process(path: Str) blocking -> Config!ConfigError using fs: FileSystem:
    let data = fs.read(path)?
    Ok(json.parse(data)?)
```

`From` replaces an unconstrained, target-ambiguous error conversion protocol.
`?` consumes the source error when invoking `From`; conversion never stores a
borrow of a temporary error.
Library APIs should keep error enums small and domain-specific; applications
may use `Box[dyn Error]` at an explicit boundary when that tradeoff is
worthwhile.

`Error` is a small dyn-compatible standard protocol for presentation at that
boundary. It does not replace typed error enums in library APIs:

```text
protocol Error:
    fn message(self) -> Str
```

## Traps and cleanup

Traps signal bugs: failed `assert`, checked bounds failure, integer overflow, and
failed `.cast()`. They abort and make no cleanup guarantee.

Errors, `None` propagation, and cooperative cancellation are normal returns.
They run `defer`, `errdefer`, and `Drop`. `errdefer` runs only for this normal
non-success return path—including `Err`, `None` propagated by `?`, and an
explicit `return None`—and it does not run on a trap.

`Drop.drop` and the actions registered by `defer`/`errdefer` are synchronous,
nonblocking, and non-fallible: they return `()`, may not use `await`, `?`, or a
`blocking` call, and may not start a task. A cleanup action that traps still
aborts, but cleanup cannot silently suspend, host-block, or replace the
in-flight error with another recoverable error. Code that needs a potentially
blocking close must call it explicitly before scope exit and declare
`blocking`; implicit destruction never adds a hidden caller effect.
Allocation, unsafe operations, and named capability requirements in cleanup
are still ordinary effects: they are included in the enclosing summary and
are checked by `@no_alloc`, `unsafe`, and capability resolution. Scope exit
cannot bypass those contracts merely because the call is implicit.
This makes region teardown, cancellation, and error unwinding locally
reasoned about.

Structured async scopes have a distinct compiler-generated epilogue that may
suspend while cancelling and joining children. That epilogue completes before
the synchronous `defer`/`errdefer`/`Drop` phase begins; user cleanup actions do
not gain suspension merely because the surrounding function is async.

## Capabilities

Kero uses named lexical capabilities instead of a generalized effect runtime.
A function lists required capabilities in a trailing `using` clause. A caller
installs providers with `with`; an individual call may override named
capabilities. Resolution is by the nearest lexical binding with the requested
name. The compiler never searches for an arbitrary value of matching type.

```text
fn write(path: Str, data: Span[Byte]) blocking -> ()!IoError using fs: FileSystem:
    fs.write(path, data)?
    Ok(())

fn sync(data: Span[Byte]) blocking -> ()!IoError using fs: FileSystem, log: Logger:
    write("/tmp/a", data)?
    log.write("done")
    Ok(())

with fs = FileSystem.system(), log = Logger.stdout():
    sync(data)?

sync(data, using fs = test_fs, log = test_log)?
```

Capabilities are ordinary, statically passed values after lowering. They are
visible in API signatures, have no dynamic lookup, and can be supplied by
tests. They are appropriate for filesystems, clocks, randomness, logging,
cancellation, and device contexts. The reserved active `alloc` provider is the
one signature-level exception: allocation appears in the effect summary rather
than as repeated parameter text, and lexical `with alloc` or `region` selects
its provider. Capabilities are not a substitute for
ownership or for the `Send`/`Sync` rules.

### Dependency versus authority

Named `using` values are dependencies, not unforgeable security authority. A
filesystem used for testing may be replaced lexically; the active allocator may
serve many calls. Do not infer that a function has exclusive permission
merely because it receives a capability.

An exclusive or revocable right—such as a transaction, a device command queue,
or a privileged permit—is an affine value passed as `owned`. It is returned,
consumed, or dropped explicitly and is never supplied by implicit capability
resolution. This keeps dependency injection convenient without weakening the
meaning of authority.

`region scratch:` creates a lexical region and installs its allocator in
the reserved active `alloc` slot for the block; it does not participate in
type-directed capability search.

## Effect summary

`blocking` appears in the callable header when an operation may block the host
thread. It is independent of `async` and propagates through function and
closure types:

```text
fn read_blocking(path: Str) blocking -> Bytes!IoError using fs: FileSystem:
    fs.read(path)?

fn fetch(path: Str) async -> Bytes!IoError using fs: FileSystem:
    # `await` may suspend, but this wrapper must not call read_blocking unless
    # it also declares `blocking`.
    await fs.read_async(path)?
```

The compiler computes a closed summary for checked Kero functions:

- may allocate / verified `@no_alloc`;
- result components that may carry active-allocator provenance;
- may suspend (`async`);
- declared `blocking` effect (may block a host thread);
- contains audited unsafe/foreign operations;
- requires the caller to enter `unsafe` (raw foreign imports and any future
  explicitly unsafe callable declarations only);
- named capabilities;
- `Send` and `Sync` requirements for callable values.

The two unsafe facts are distinct: a safe wrapper may contain a locally audited
unsafe operation without imposing `unsafe` on its callers. Only a callable
whose public contract leaves an obligation to the caller has the second fact.
`blocking` is a public compatibility fact, separate from `async`: a checked Kero
declaration without `blocking` promises that its checked calls do not
host-thread-block. A body that reaches a blocking operation must declare the
effect, and callers inherit it in their public summaries. The summary powers
diagnostics, API documentation, optimization, and versioned compiler interface
metadata. A separate public API-inspection command is not required for v0.
Inferred facts such as allocation remain inspectable implementation metadata.
Unknown foreign calls are conservatively blocking unless an audited foreign
contract restores a stronger guarantee; an `@assume_no_block` declaration is an
explicit unsafe promise. `nosuspend:` checks suspension locally but does not
imply nonblocking.

There is intentionally no separate `noblocking:` lexical assertion in v0.
Checked Kero callables are nonblocking unless they declare `blocking`, and the
ordinary `CallableOnce`/`CallableMut`/`Callable` families enforce that default
at callback boundaries. This is sufficient for the v0 lock and cleanup APIs;
future APIs that accept arbitrary suites or provide blocking offload must
revisit whether a local assertion is worth adding.

This conservative rule applies to a direct foreign declaration, not to an
already-typed function pointer. An unannotated `extern` declaration cannot be
coerced to an unmarked `extern "C" fn` pointer; the declaration must carry
`@assume_no_block` (or the pointer must retain `blocking`). Pointer calls remain
`unsafe:` operations, and coercion never erases a declared blocking effect.

## Foreign boundaries

Kero code uses `Result` and `?`. `try/catch` exists only inside an explicit
Mojo boundary wrapper because Mojo exceptions are foreign behavior.

```text
extern "mojo" fn parse_raw(data: Span[Byte]) -> RawTree

fn parse(data: Span[Byte]) blocking -> Tree!MojoError:
    try:
        unsafe:
            Ok(lower(parse_raw(data)))
    catch err:
        return Err(MojoError.from_exception(err))
```

Foreign imports may not satisfy Kero's allocation, cancellation, ownership, or
thread-safety contracts. Safe wrappers restore those guarantees at the boundary.
An import used from `@no_alloc`, a task transfer, or an unsafe-sensitive API
must state a verified compiler-known contract or be rejected.

No foreign exception, panic, `longjmp`, or backend unwind may cross a Kero
frame unless the specific foreign boundary has an explicit catch-and-translate
construct such as the Mojo wrapper above. Plain `extern "C"` declarations are
an unsafe no-unwind promise. A violation aborts; it is never converted into a
Kero `Result` implicitly. Likewise, a Kero trap reached through a foreign
callback aborts before unwinding into foreign frames.

## Deferred effects

Algebraic effect handlers remain deferred. Capability passing covers resource
provision without continuations or hidden control flow; `async`, `unsafe`, and
foreign calls remain explicit language markers. Kero also has no `pure` or
`total` source annotation in v0: `@no_alloc`, nonblocking execution, absence of
capabilities, mutation, foreign behavior, and termination are independent
properties. A future purity/totality contract must define each property and its
optimizer and diagnostic obligations instead of treating one effect bit as a
functional proof.
