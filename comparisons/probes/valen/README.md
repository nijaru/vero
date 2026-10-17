# Valen native pipeline kernel

This first-party, multi-file program executes a **fixed-input kernel**, not the
[45-case comparison CLI](../../README.md). Ordinary owned-array construction and
borrowed-string printing hit reproducible compiler assertions on the supplied
standalone compiler, so the full records/I/O route is not qualified.

```sh
export VALEN=/absolute/path/to/valec
comparisons/probes/valen/build.sh /tmp/vero-valen-kernel
/tmp/vero-valen-kernel                 # status 0, no stdout/stderr
python3 comparisons/probes/valen/test.py
```

The executable checks observations computed from executed state. Status 0 means
its source assertions passed; statuses 1–11 identify selection/resource assertions,
and 20–32 identify writer assertions. Do **not** pass it to `comparisons/run.py`:
it accepts no records, query, recovery or pipeline commands.

## Executed scope

`model.vale` processes `(kind,value)` messages **(0,3), (1,10), (1,20)** through a
named selector and accounting helper. Threshold 10 yields accepted **2**, sum **30**,
checksum **32**, audit **4**; threshold 20 yields **1**, **20**, **21**, **2**.
`Row` explicitly copies the two scalar payload fields for checksum processing and is
left at scope exit (Valen has no destructor); there is no retained row collection or
byte parser.

An owned `Frame` contains its owned `Pool` state and `Message`. `release` consumes
the frame and returns the pool owner. The generic zero-capacity `refuse<T>` returns
the actual unknown owned `T` inside `Refused<T>`; its frame instantiation is unpacked
and returned through `release`, without reconstructing the frame. The threshold-10
run checks four checkouts/returns (the three messages plus this refusal control) and
the refused message's observed value 7; the threshold-20 run checks its stats. These
counters measure explicit protocol calls, not allocation counts or implicit
destructor calls.

`writer.vale` implements two pending scalar slots and a two-slot memory sink. Its
source assertions exercise:

- short success followed by error, and same-call prefix acceptance plus error;
- cumulative progress, exact retained suffix and retry;
- an empty pending buffer retrying downstream flush;
- a failed old-pending drain accepting **zero new input**;
- full-sink refusal preserving both pending values;
- body-error abandonment returning the sink without flushing pending bytes.

`finish` leaves the writer live on failure. No C application code or interpreter is
involved. This kernel does **not** implement reusable borrowed scratch storage,
retained rows, selected borrowed-item return, general storage APIs, input recovery,
closed-stdout normalization, or held-success destruction on finish failure.
The fixed integer fields are not a substitute for those omitted contracts.

## Exact foreign-compiler route

Verified on macOS arm64 with [Valen](https://github.com/valen-lang/valen)
`valec version` **0.1.0**, source revision
**7cf925b1cc715e2a60c71e635412c17ef11a15ad**, LLVM **23.1.3**, standalone
`--no-std --borrow-check` and default **O0** native lowering. The supplied compiler
was built with Rust **1.99.1** and command-local `RUSTC_BOOTSTRAP=1` for
`box_patterns`. That is an experimental foreign-compiler build, not Vero's Rust
policy or a changed global toolchain. Rust interop requires Valen's custom Rust
compiler and is outside this comparison.

The build stages the compiler's `.vale` builtin resources **and its own C runtime
sources** together in a temporary directory for `--builtins-dir-override`. Passing
the source-tree resources directory alone reaches a linker failure for
`__vale_TruncateI64ToI32`, numeric casts and `__vale_numMainArgs`: the standalone
linker expects runtime C files beside the resources. The staged C is an external
compiler dependency, not vendored solution logic or a fallback implementation.
All build artifacts remain outside the source tree. Missing tools fail.

`VALEN` overrides the compiler. `VALEN_SOURCE` overrides its source checkout
(default: two directories above the compiler's containing directory), and
`VALEN_BUILTINS` optionally overrides `src/builtins/resources`. The source files
here use `.vale`: this revision did not discover `.valen` files despite that
extension appearing in its README's standalone example.

`test.py` executes the native kernel and checks narrow reproducers against exact
revision-specific failure markers. These failures are not claimed as permanent
language restrictions:

| Source under `failures/` | Observed boundary |
|---|---|
| `owned_array` | `Array<int>(3)` plus ordinary destruction: backend assertion in `peel_all_references`, `types.cpp:20` |
| `print_string` | `print(&"x")`: backend `ShareRef` assertion in `translateType`, `rcimm.cpp:857` |
| `restackify` | move an owner into a returning helper, then reinitialize the same local: `groupify_function.rs:522`, unimplemented `Restackify` |
| `borrowed_guard` | group-parameterized guard retaining a counter borrow with a custom destructor: `groupify_function.rs:1604`, unimplemented placeholder handling |
| `use_after_move` | consuming an owned record twice: compiler assertion in `function_environment_t.rs:645`, already-unstackified local |

The last case is invalid ownership use; it rejects, but currently by compiler
assertion rather than a user-facing diagnostic. No invalid program is executed.
If any failure changes, reassess its scope instead of accepting an arbitrary
nonzero status. Uncompiled reproducers are not supported kernel features.

## Concrete Vero questions

The compiling `Refused<T>` and returning `release` helper are useful owned-value
composition controls even without a mature standard library. Explicit primitive
binding types keep scalar snapshots owned rather than leaving reference inference
implicit. Conversely, a routine move/reinitialize loop hits a current compiler
hole; this kernel uses distinct pool locals rather than presenting an uncompiled
loop as working code. Vero should qualify ordinary owner return/reinitialization,
unknown-owned refusal and cleanup together, not infer support from a generic type
that parses. The borrowed-guard failure leaves completion/resource composition
unqualified here; it does not establish a flaw in Valen's language model or support
for Vero's design-only pipeline. No performance, OOM or general soundness claim
follows from these runs.
