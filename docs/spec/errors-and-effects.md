# Errors, cleanup, and dependencies

This document is normative for the single-threaded **general-program-v0**
source profile. Portable Kero uses typed returns for recoverable failure,
ordinary parameters for dependencies, and one synchronous cleanup model.
Exceptions, source capability injection, blocking/suspension effects, and public
foreign declarations belong to later profiles or provider implementation code.

## Recoverable failure

Kero uses typed values for recoverable failure.

```text
enum Result[T, E] {
    Ok(value: T)
    Err(error: E)
}

enum Optional[T] {
    Some(value: T)
    None
}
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

`?.` maps exactly one optional layer and never flattens nested optionals. `??`
is right-associative and evaluates one short-circuiting match: its right side is
evaluated only for `None`, and a named affine optional must be consumed
(`consume(maybe) ?? fallback`) before its payload can move.

```text
protocol From[T] {
    fn from(owned value: T) -> Self
}

enum ConfigError {
    Io(IoError)
    Json(JsonError)
}

implement From[IoError] for ConfigError {
    fn from(owned error: IoError) -> ConfigError {
        ConfigError.Io(error)
    }
}

fn process(fs: FileSystem, path: Str) -> Config!ConfigError {
    let data = fs.read(path)?
    Ok(json.parse(data)?)
}
```

`From` replaces an unconstrained, target-ambiguous error conversion protocol.
`?` consumes the source error when invoking `From`; conversion never stores a
borrow of a temporary error. Library APIs should keep error enums small and
domain-specific. Applications may define their own owning presentation type at
an explicit boundary; dynamic protocol erasure is not part of general-program
v0.

## Traps and cleanup

Traps signal bugs: failed `assert`, checked bounds failure, integer overflow,
and failed `.cast()`. They abort and make no cleanup guarantee.

Errors and `None` propagation are normal returns. They run the same lexical
cleanup as successful normal returns:

1. actions registered by `defer` run in last-in, first-out order;
2. live owned values run `Drop` in reverse initialization order.

Kero v0 has no error-only cleanup construct. A resource acquired before a
fallible operation should be represented by an owning guard whose `Drop`
restores the invariant, or handled by an explicit `match` when success and
failure require different actions. This gives every normal exit one cleanup
schedule instead of separate `defer` and error-only stacks.

`Drop.drop` and actions registered by `defer` are synchronous and non-fallible:
they return `()` and may not use `?`. `Drop.drop` is also no-allocation;
cleanup discharges existing obligations but does not acquire new resources.
Cleanup that can fail, meaningfully allocate, or wait on an external operation
must be explicit ordinary control flow before scope exit. A cleanup action that
traps still aborts.

```text
fn replace_file(fs: FileSystem, path: Str, data: Span[Byte]) -> ()!IoError {
    let temporary = fs.create_temporary(path)?
    var rollback = TemporaryFileGuard.new(temporary)
    defer rollback.remove_if_present()

    rollback.file.write_all(data)?
    rollback.commit(path)?
    Ok(())
}
```

## Dependencies and authority

Filesystems, clocks, loggers, randomness sources, test doubles, and similar
dependencies are ordinary typed values. A function receives them as explicit
parameters, stores them in an owning value when needed, or calls a standard-
library handle whose implementation is selected by the toolchain. There is no
implicit `using`/`with` lookup and no type-directed search for a provider in
general-program v0.

```text
fn write(fs: FileSystem, path: Str, data: Span[Byte]) -> ()!IoError {
    fs.write(path, data)
}

fn sync(fs: FileSystem, log: Logger, data: Span[Byte]) -> ()!IoError {
    write(fs, "/tmp/a", data)?
    log.write("done")
    Ok(())
}

sync(test_fs, test_log, data)?
```

A dependency parameter is not an unforgeable security authority. An exclusive
or revocable right—such as a transaction, device queue, or privileged permit—is
an affine value passed as `owned`. It is returned, consumed, or dropped
explicitly. This keeps dependency injection and authority in the ordinary type
and ownership system.

Runtime-backed allocation is the one built-in service that source does not
thread through every allocating signature. Its use appears in the compiler's
allocation summary, owning constructors make the allocation boundary visible,
and `@no_alloc` forbids it. General-program v0 has no source allocator
replacement or lexical allocation region.

## Effect summary

The compiler computes a closed summary for every checked function. The
portable v0 summary records:

- may allocate or verified `@no_alloc`;
- contains an audited `unsafe` operation;
- calls a provider boundary with a compiler-known contract; and
- must-use, ownership, and cleanup obligations needed by callers or lowering.

The first two facts are distinct. A safe wrapper may contain a locally audited
unsafe operation without making every caller unsafe. A public operation that
leaves a proof obligation to the caller must expose that obligation in its API
rather than hide it in inferred metadata.

Synchronous Kero calls may wait on the operating system. In the single-threaded
profile there is no scheduler whose progress a `blocking` type effect could
protect, so `blocking`, `nosuspend`, and suspension summaries are not portable
v0 source concepts. APIs should still document latency and cancellation
behavior. Those properties become checked callable effects only when a later
concurrency profile specifies their composition.

That later profile keeps **blocking** and **suspension** separate. `blocking`
means direct execution may synchronously occupy the current execution thread in
a way that can impede executor progress. Suspension means the current task can
yield while another operation makes progress. A checked provider/runtime
boundary may move a blocking synchronous callable to a blocking-capable
execution domain; waiting for that correctly offloaded work is suspending for
the caller and does not by itself make the caller `blocking`. The boundary must
carry its own checked admission, ownership, cancellation, and execution-domain
contract rather than erase an unknown blocking effect.

The same policy applies to future negative guarantees: allocation, trap,
blocking, and suspension are independent callable properties. The compiler may
infer each property internally; a source-level promise is justified only when a
caller needs a stable transitive guarantee. One property must not be used as a
proxy for another.

The summary powers diagnostics, API metadata, `@no_alloc` checking, and KIR
validation. It never authorizes a backend to infer behavior by scanning source
or to weaken an unknown provider contract.

## Provider boundaries

Portable Kero source has no `try`/`catch`, foreign declaration, or provider
annotation. Mojo/C/platform shims live below the source-language boundary. A
shim catches or contains host exceptions and panics, validates ABI and ownership
contracts, and returns an explicit status plus initialized output or opaque
handle. The Kero-facing adapter translates that result into a typed `Result`
before portable code observes it.

```text
# Portable Kero declaration supplied by the standard library.
fn parse_document(data: Span[Byte]) -> Document!ParseError
```

The provider implementation of `parse_document` may use Mojo exceptions or C
status codes, but neither becomes Kero control flow. No foreign exception,
panic, `longjmp`, or backend unwind may cross a Kero frame. A provider that
cannot contain such behavior does not satisfy the adapter contract.

Provider imports may not silently satisfy Kero's allocation, ownership,
thread-safety, or `@no_alloc` guarantees. The adapter either supplies a checked
contract preserved in KIR or the frontend rejects use under that guarantee.
The same rule applies to later concurrency facts: an unknown foreign call
cannot be treated as non-blocking or non-suspending merely because one backend
happens to dispatch it away from the caller thread.

## Deferred effects

Concurrency may later add `async`, `await`, structured tasks, cancellation,
`blocking`, explicit blocking offload, and local no-suspension checks. A
provider/FFI profile may add audited foreign declarations. Neither domain
changes v0's `Result` semantics, ordinary dependency parameters, or normal-exit
cleanup order.

Algebraic effect handlers, effect rows, `pure`, and `total` annotations remain
deferred. Allocation, mutation, trapping, blocking, suspension, unsafe behavior,
foreign behavior, and termination are independent properties; a future contract
must define and justify each one rather than treating one effect bit as a
functional proof.
