# Paused V1 tutorial

> **Paused V1 prototype documentation — superseded by [Clean-Slate Vero](spec/README.md).**
> V1 sources are preserved in Git history at `3eebd3b`.

This walkthrough uses the V1 prototype compiler. The
[V1 language reference](language.md) gives its exact rules and limits.
Start with [install and run](../README.md#install-and-run). Source checking
alone does not require the native toolchain.

## Own a value or borrow access

A parameter `data: Bytes` owns a value. Passing an existing Bytes transfers it;
the caller cannot keep using that owner. A parameter `data: ref Bytes` receives a
shared reference: the caller lends access and retains ownership. When the
signature already calls for a shared reference, `measure(data)` can borrow
`data` without transferring it.

Save this as `ownership.vro`:

```vero
import std.alloc.AllocationError

fn measure(data: ref Bytes) -> int {
    data.len()
}

fn finish(var data: Bytes) -> Result[Bytes, AllocationError] {
    data.push(66) catch refusal => {
        return Err(refusal.error)
    }
    Ok(data)
}

fn main() -> Result[i64, IoError] {
    var data = Bytes.new()
    data.push(65) catch _ => {
        return Ok(1)
    }
    let length = measure(data)
    let result = finish(data) catch _ => {
        return Ok(1)
    }
    print_int(length)?
    print_int(result.len())?
    Ok(0)
}
```

```sh
cargo run --locked -- check ownership.vro
cargo run --locked -- run ownership.vro
```

The program prints `1` and `2`, each followed by LF. `measure` borrows without
copying the bytes. `finish` takes their owner, appends one byte, and returns that
owner or an `AllocationError` if growing the buffer is refused. Its `var` permits
modification of its own parameter storage; it does not turn the input into a
borrowed argument. The returned value becomes `result`.
Trying to use `data` after its transfer rejects.

`catch` handles allocation refusal locally, while `?` propagates a printing
failure rather than ignoring it. `Ok(0)` means
successful process completion. See [errors and control flow](language.md#expressions-control-flow-and-errors).

## Read bracketed parameters

`Result[i64, IoError]` supplies two compile-time type arguments: a success value
and an error value. `List[u8]` similarly chooses a list's element type. A generic
function declares a parameter with `fn id[T](value: T) -> T`; a call can supply it
as `id[i64](7)`, though routine arguments usually infer.

V1 uses `origin name` in binders and type arguments to describe reference
validity. Routine V1 helpers often infer origins. Clean-Slate uses
[dependent views without named lifetimes](spec/02-ownership-and-borrowing.md).

```vero
fn view(input: ref Bytes) -> ByteView { input.view() }
```

The result depends on the input borrow. Function inputs/results can also omit
origin arguments on an ordinary record or alias while supplying required types:
`Borrowed[T]` can replace `Borrowed[origin _, T]`. Calls such as `as_ref[i64]` likewise
select a type without repeating inferred origins. The runnable
[generic borrowed-record example](https://github.com/nijaru/vero/blob/3eebd3b8af0e51ed67483e5eba33901d0d7efd73/examples/basics/generics.vro) shows both.
If you write any origin argument, use the full declaration-ordered vector. Use named
origins when multiple input relationships are possible; inference does not inspect
the body to guess which one you intended. See [references and origins](language.md#references-and-function-origins)
for those interfaces and the difference between storage and data dependencies.

## Copying is a type promise

A value position copies when the type is Copy and otherwise transfers. Integers
are Copy; Bytes is not. A shared descriptor copies the descriptor, not the object
it refers to. Nominal records/enums are affine unless marked with the checked
`@derive(Copy)` promise; custom Drop prevents that promise. Copy does not run a user-defined
cloning hook. See [values and acquisition](language.md#types-and-access).

## Binding writability and reference access are different

`let` prevents replacing its binding; `var` permits it. `ref T` grants shared access;
`mut T` grants exclusive access to a referent. An immutable binding can hold an
exclusive descriptor and use its referent without rebinding the descriptor.

A dot call such as `data.len()` can borrow its receiver. A free or qualified call
can also borrow at a known shared input, as in `measure(data)`. To lend owned
storage exclusively to a free function, write `edit(mut data)`.
See [values and access](language.md#types-and-access) and [methods](language.md#inherent-methods).

Pass an existing shared reference directly when that is what the function needs:

```vero
let borrowed = ref data
let length = measure(borrowed)
```

The expression `ref borrowed` borrows the reference's binding, producing a
`ref ref Bytes`. There is no need to form that extra reference to call
`measure`. Nested references are useful when an API needs descriptor storage:
`mut ref T` can replace which T a caller's reference identifies; it does not permit
modifying T. A Copy view such as ByteView can also travel by value without copying
its bytes.

## A retained view keeps its storage protected

If a view is used after an attempted mutation or move of its owner, that later use
keeps the loan relevant. Moving the owner, growing its buffer, or dropping it cannot
invalidate a view that remains usable. A copied view retains that dependency.

For example, inserting `let view = data.view()` before `finish(data)` and using
`view` afterward makes the earlier transfer invalid. Ending the view's use before
the transfer is different from deleting the requested later use. Borrowing errors
should be understood from the original loan and the use that keeps it alive, not
repaired reflexively with cloning or a static bound.

See [references and origins](language.md#references-and-function-origins). Most local
origins infer; explicit origins describe validity relationships, not addresses or
proof that referents are disjoint.

## Know when ownership ends

Owned locals and parameters have deterministic cleanup on normal exits. Returning
or transferring an owner moves that responsibility. Last-use loan termination does
not itself destroy a named owner or guard. `let _ = value` explicitly disposes of its
acquired value immediately; a named `_guard` stays lexical. Traps have a separate
no-unwind policy. Dropping a reference never destroys its referent.

See [cleanup](language.md#cleanup-and-execution-limits). Whole-value unknown
non-Copy T can be discarded, chosen, and replaced; finite variant publication and
bounded collection transport work within the [current borrowing limits](language.md#references-and-function-origins).
The [historical V1 backlog](language.md#historical-v1-backlog) records earlier proposals and prototype gaps.

## Continue with a real program

The [records walkthrough](https://github.com/nijaru/vero/blob/3eebd3b8af0e51ed67483e5eba33901d0d7efd73/examples/README.md#index-access-and-ownership) retains
owned file input, lends key/value views, queries without retaining the search key,
and recovers the input after views end. It extends these same rules rather than
introducing a separate ownership convention.

Use the [documentation index](README.md) to find the Clean-Slate contracts
and the V1 prototype's historical qualification evidence.
