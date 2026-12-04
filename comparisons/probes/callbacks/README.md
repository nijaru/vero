# Synchronous callback composition

This [Rust reference](main.rs) compares two representations of the same bounded
event host. It is not a Vero implementation or part of the 45-case CLI runner.
The [contract comparison](../../contracts.md#synchronous-event-composition) owns the
design judgment; this guide owns the executable scope and observations.

## Task and representations

The host admits three independently constructed registrations in runtime order.
Providers have private state and affine cleanup tickets. Every dispatch borrows fresh
event bytes; a handler error owns a separate non-Copy ticket, not the event payload.
Dispatch stops at the first error without undoing earlier effects or replaying work.

One unchanged generic Host is instantiated over:

- An application enum containing nominal Alpha, Beta and Delta providers.
- An owned Box of a dynamic Handler with an explicit nonstatic environment lifetime.

Adding Delta requires application enum/adapter or construction wiring, not a host
implementation change. Both representations meet that extensibility requirement.
An unchanged generic library is not the same requirement as admitting previously
unknown types behind an unchanged concrete registration interface.

Full-capacity refusal returns the actual submitted owner. Unregister returns the
actual removed owner without destroying it; the caller chooses its cleanup point.
Shutdown explicitly destroys remaining registrations in order, with the same
fallback on normal Host destruction. No container element-drop order is assumed.
There is no reentrancy, concurrent dispatch or removal during an active invocation.
A ticket models resource cleanup, not successful socket close, flush or durability.

## Required observations

The identical trace is asserted for both representations:

1. Construct A1, B2, A3 and D4 once each. Refuse D4 without invoking or destroying it.
2. Dispatch byte 7: A1 visit 1, then B2 visit 1 returns its actual error. A3 is untouched.
3. Dispose the actual error once. Invoke recovered D4 once, then dispose D4 once.
4. Unregister B2 without destruction; dispose the returned B2 once.
5. Mutate and reuse the caller's buffer with byte 9: A1 visit 2, then A3 visit 1.
6. Shutdown disposes A1 then A3, once each.

The error and capture cleanup log uses fixed inline storage, so observation from
Drop does not allocate. Reusing the payload buffer checks that the reference program
does not retain its invocation loan. It does not qualify Vero's origin checker.

## Refill a caller's scratch buffer

[The second Rust program](refill.rs) adds an event-borrowing refusal to both a
closed enum and an owned erased provider. The counter runs before the gate,
so two refused events followed by one success leave three visits and six
bytes. A fourth dispatch hits the visit limit. The caller retains the raw
`!x` failure from independent backing, converts the scratch `!y` failure
to `(1, Some('!'), 2)`, and overwrites scratch to `ay`. Both observations
survive counter removal and host destruction. Reordering the first buffer
write before the raw read rejects with E0506.

Rust 1.100.1 accepted a lifetime-generic `handle<'input>` in `dyn Handler`
when its error was the concrete `Refusal<'input>`. A trait with the same
method returning `Self::Error<'input>` from a generic associated type was
not dyn-compatible (E0038), even with a higher-ranked equality at the use.
The [dyn-compatibility rule](https://doc.rust-lang.org/reference/items/traits.html#dyn-compatibility)
is separate from Rust's ability to lend the event through the concrete type.

[The current Vero control](current.vro) runs that input reuse with a stored,
origin-polymorphic code pointer and separate caller-owned visit state.
The narrower control ran natively; moving either overwrite before a live
view's last use rejects with B002. It does not store a closure environment,
own a provider registry, or dispatch through a vtable. At `90fc3b9`,
the previous event-service design rejected the indexed associated-type
equation in its first implementation. See the Clean-Slate
[callables and erasure chapter](../../../docs/spec/06-callables-and-erasure.md)
for the selected interface rules.

[The Go control](scanner.go) exercises the same reuse cost in the standard
[`Scanner.Bytes`](https://pkg.go.dev/bufio@go1.27.4#Scanner.Bytes) API.
With a deliberately reused three-byte backing, the old slice reads `ay`
after the next scan. The scalars still describe `!x`; a retained
[`Scanner.Text`](https://pkg.go.dev/bufio@go1.27.4#Scanner.Text) string also
keeps `!x` by copying the result. This is a documented scanner policy and a
specific execution, not a general promise that Go scanners always overwrite
in place. No Go event-host parity is claimed.

The refill controls passed on macOS arm64 (Rust 1.100.1 at `-O0` and `-O3`,
Go 1.27.4, Vero compiler source `90fc3b9` with LLVM 23.1.6). From the repo root:

```bash
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
rustc --edition=2024 -D warnings -O comparisons/probes/callbacks/refill.rs -o "$work/refill"
"$work/refill"
go run comparisons/probes/callbacks/scanner.go
cargo run --locked -- build comparisons/probes/callbacks/current.vro -o "$work/vero-refill"
"$work/vero-refill"
```

## Run and evidence

From the repository root in Bash:

```bash
build=$(mktemp -d .tmp/callback-reference.XXXXXX)
trap 'rm -rf "$build"' EXIT
rustfmt --edition 2024 --check comparisons/probes/callbacks/main.rs
rustc --edition=2024 -D warnings -C opt-level=0 -C debug-assertions=yes \
  comparisons/probes/callbacks/main.rs -o "$build/debug"
"$build/debug"
rustc --edition=2024 -D warnings -O \
  comparisons/probes/callbacks/main.rs -o "$build/release"
"$build/release"
```

Both assertion drivers and formatting passed on 2026-11-17 with Rust 1.100.0
(`0ef1bc386`, 2026-11-09), LLVM 23.1.5, rustfmt 1.11.0-stable and host
`aarch64-apple-darwin`. There are no third-party dependencies or unsafe blocks.

Capacity refusal is not allocator refusal. Box construction happens before admission,
including for D4, and uses Rust's hosted failure policy. No allocator fault was forced;
no actual-owner OOM guarantee, dispatch/heap cost, comparative performance, borrowed
registry removal protocol, Vero execution or whole-language soundness is established.
