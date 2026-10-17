# Hylo scoped pipeline kernel

This is an executable **subset**, not an implementation of the 45-case comparison
CLI. It shares the pipeline's three input messages `(0,3)`, `(1,10)`, `(1,20)` and
its selection/accounting outcomes. No records parser, host I/O, byte-buffer
allocation bound, or returned opaque lending item is qualified here.

```sh
export HC=/absolute/path/to/hylo-new/.build/release/hc
comparisons/probes/hylo/test.sh /tmp/vero-hylo-kernel
```

Use the [new Hylo compiler](https://github.com/hylo-lang/hylo-new), not the former
implementation. The [upstream build instructions](https://hylo-lang.org/docs/contributing/building-the-compiler/)
own compiler installation. The script defaults to `hc` on PATH; absence fails.
Use `export HC=hc` for that setup when also running the manual controls below.
The test script requires an absolute output directory outside the sources. It
disables compiler caching and builds both unoptimized and `-O` native programs.

Verified 2026-10-16 UTC on macOS arm64 with `hylo-new` revision `272c242`, its
Swifty-LLVM submodule `8a122041`, Swift 6.4 and Homebrew LLVM 23.1.3. The compiler
was built in release mode with Swift Package Manager against a local `llvm.pc`;
that is separate from the two generated-program optimization modes. Other
compiler revisions/platforms are unqualified.

## Libraries and observations

- `model.hylo` defines the message, summary, nominal threshold predicate, generic
  selector interface and reusable source. A subscript projects the same two-Int
  message storage. Opening the projection increments checkouts; code **after**
  `yield` increments returns when the projection ends. These are executed scope
  transitions, not driver-invented lease counts. This is not four-byte storage.
- `pipeline.hylo` extracts inspection and processing through generic `Selector`
  bounds. It borrows each projected message during accounting and checksum work.
- `main.hylo` asserts threshold 10 gives two accepted messages, sum 30, checksum
  32 and four accounting calls; threshold 20 gives one, 20, 21 and two calls.
  Both paths check three returns; the first also checks three checkouts. Its nonzero
  statuses identify failed
  observations; no JSON serializer or external application implements the kernel.

The native programs pass in both modes. `controls/overlap.hylo` keeps the projection
live after attempting conflicting parent mutation. It rejects for illegal access;
the script checks that reason and never executes the negative program.

Hylo's scoped projection is a different interface from returning a resource-bearing
frame whose dependent view can escape the call. These outcomes do not qualify that
returning interface, general generic resource recovery, Vero execution, a soundness
proof, native OOM, performance or authoring superiority.

## Preserved implementation gaps

The additional controls are not counted as native successes:

1. `controls/refusal.hylo` and `refusal-main.hylo` return an actual unknown owned
   `T` in a generic carrier. The frontend accepts the program, which the test
   script verifies with `--emit typed-ast`. Native compilation at the revision
   above traps with `BackEnd/Program+LLVM.swift:1837: unexpected dynamic size`.
   This is a native-lowering gap, not proof that Hylo's language forbids refusal.
2. `controls/scalar-return.hylo` extracts a helper returning an explicitly copied
   Int from the projection. Typed-AST emission succeeds; native compilation
   rejects `item.value.copy()` with `illegal 'let' access`. That helper/recovery
   route is unqualified; the working inline consumer is not its substitute.

Reproduce these routes separately from the passing kernel, using an output folder
outside the sources:

```sh
"$HC" --no-caching --module-name Refusal --emit typed-ast \
    comparisons/probes/hylo/model.hylo \
    comparisons/probes/hylo/controls/refusal.hylo \
    comparisons/probes/hylo/controls/refusal-main.hylo -o /tmp/refusal.ast
# Removing --emit typed-ast attempts the currently failing native route.
"$HC" --no-caching --module-name ScalarReturn --emit typed-ast \
    comparisons/probes/hylo/model.hylo \
    comparisons/probes/hylo/controls/scalar-return.hylo -o /tmp/scalar-return.ast
```

The useful comparison is scoped projection and generic inspection versus a
returning loan-bearing abstraction. It reinforces the need to qualify Vero's
helper extraction, held-result cleanup and generic carrier lowering independently;
passing an inline loop cannot establish those contracts.
