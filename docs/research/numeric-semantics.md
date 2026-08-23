# Numeric semantics — integers, literals, conversions, floating point, and SIMD

Status: **active vNext design direction**.

Kero needs numeric rules that are predictable across targets, preserve safe semantics under optimization, work well for kernels/DSP/HPC, and do not reproduce C/C++ implicit-promotion hazards.

## Decision summary

1. Ordinary integer types are explicit fixed-width signed/unsigned two's-complement types: `I8..I128`, `U8..U128` as supported by the language profile.
2. `ISize`/`USize` are explicit target pointer/size-width integers used for object sizes, indices, address-relative arithmetic, and platform APIs where appropriate. They are **not** the default general integer type.
3. Integer literals are arbitrary-precision compile-time values until context selects a runtime type.
4. An unconstrained runtime integer literal defaults to a **fixed-width signed type**, never pointer width. Exact `I32` versus `I64` remains intentionally open pending workload evidence.
5. Floating literals default to `F64` when underconstrained.
6. Runtime values do not participate in C/C++-style implicit integer promotions or user-defined implicit numeric conversions.
7. Compile-time literals may initialize/participate in an operation of a target numeric type when the literal is exactly representable under that operation's rules.
8. Ordinary integer `+ - *` and unary negation trap on overflow in every safe build profile.
9. Division by zero, signed `MIN / -1`, and invalid shift counts trap under ordinary safe operations.
10. Wrapping, saturating, overflowing/result-returning, and checked conversion operations are explicit.
11. Safe casts that can fail do not silently truncate. Exact spelling (`cast`, `try_cast`, etc.) remains a surface decision; the semantic choices are checked/fallible versus explicitly truncating/reinterpreting operations.
12. Integer-to-float and float-to-integer conversions are explicit because exactness/range can change.
13. Default floating-point semantics are IEEE-oriented and do not silently enable reassociation, finite-only assumptions, flush-to-zero, reciprocal approximations, or contraction beyond the specified contract.
14. Relaxed/fast floating-point is an explicit local/function/kernel policy, not a release-build mode.
15. Fixed-width SIMD is a first-class zero-cost numeric abstraction whose ordinary operators preserve the corresponding scalar Kero semantics; explicit wrapping/relaxed operations expose hardware-native alternatives where needed.
16. Scalable-vector values are a separate target-restricted hardware category and do not retroactively make every generic Kero value dynamically sized.
17. Atomic integer RMW arithmetic remains wrapping as specified in `atomic-memory-model.md` and is intentionally different from ordinary scalar trapping arithmetic.

## 1. Fixed-width integer family

Core fixed-width types:

```text
I8   I16   I32   I64   I128
U8   U16   U32   U64   U128
```

Exact availability of 128-bit native operations may depend on lowering/runtime support, but their language arithmetic semantics remain defined where the profile exposes them.

All signed integers use two's-complement representation.

Fixed widths make storage/range behavior stable across 32- and 64-bit targets, which matters for serialization, arithmetic proofs, FFI, reproducible builds, and generated code.

## 2. Size and pointer-width integers

Provide:

```text
ISize
USize
```

with width sufficient for the target's ordinary addressable object/pointer offset domain as defined by the target profile.

Common uses:

- collection lengths/capacities;
- array/span indices;
- `size_of`/`align_of`;
- pointer offsets/differences where numeric offsets are appropriate;
- OS APIs whose ABI uses pointer-sized integers.

This is a **semantic role**, not an excuse to make all integer arithmetic target-width.

An API representing a protocol field, timestamp, database ID, sample count, etc. chooses the width its domain requires rather than defaulting to `USize`.

## 3. Integer literal model

A source literal such as:

```text
42
0xff
0b1010
```

is initially an arbitrary-precision compile-time integer constant.

Context may choose its type:

```text
let x: U8 = 42
let n: USize = 128
let mask: U64 = 0xff
```

The compiler checks representability at compile time.

This avoids meaningless explicit suffixes for literals whose type is already determined by the API while retaining exactness.

## 4. Underconstrained integer default remains open

For:

```text
let x = 42
```

Kero needs a deterministic runtime type.

The decision already made is:

> it must be a fixed-width signed integer, not `ISize`/pointer width.

The remaining candidates are primarily `I32` and `I64`.

### Arguments for I32

- common machine/ABI integer width;
- Rust uses `i32` as the underconstrained literal default;
- compact arrays/cache footprint when inference fixes stored types from literals;
- efficient on 32-bit/embedded targets;
- SIMD lane density.

### Arguments for I64

- much larger practical overflow headroom for general application counters/arithmetic;
- modern general-purpose machines are predominantly 64-bit;
- fewer accidental range failures when a casually inferred local later grows;
- common dynamic/application-language integer expectations are closer to 64-bit ranges.

Neither argument is strong enough to freeze the choice without workload data because Kero's explicit `USize`, contextual literal typing, and checked arithmetic reduce the impact relative to languages that use one universal `int`.

Measure:

- application/compiler/database code;
- embedded/kernel targets;
- generated structure size/cache behavior;
- arithmetic conversion noise;
- SIMD/numeric kernels;
- agent inference mistakes.

Do not decide by familiarity alone.

## 5. Floating literal default

An underconstrained floating literal defaults to:

```text
F64
```

This matches the dominant precision expected in general numerical/application code and the defaults used by Rust (`f64`), Swift (`Double`), C-family `double`, Python, JavaScript, etc.

Contexts can infer `F32` naturally:

```text
let gain: F32 = 0.5
```

No implicit runtime `F64 -> F32` narrowing occurs later.

## 6. No implicit runtime numeric promotion lattice

Reject C/C++-style rules where mixing widths/signedness silently changes operands to a third type.

For runtime values:

```text
let a: I32 = ...
let b: I64 = ...
a + b               # type error without explicit conversion
```

Reasons:

- C's integer promotions/usual arithmetic conversions are difficult to review;
- signed/unsigned comparison surprises cause real security bugs;
- overload/generic resolution becomes more complex if conversions compete;
- silent widening can alter SIMD/storage/performance behavior;
- silent narrowing is plainly unsafe.

The compiler should produce a structured diagnostic identifying possible explicit conversions and whether each is lossless/checked.

## 7. Literal coercion is not general implicit conversion

This remains ergonomic:

```text
let n: U64 = 1
n + 5
```

because `5` is still a compile-time value and can be proven exactly representable as `U64`.

This does **not** imply that an `I32` runtime variable automatically becomes `U64`.

Generic literal protocols should not become a user-defined implicit-conversion system. Literal construction can be protocolized only if definition-checked and unambiguous, with built-in numeric literal semantics retaining compiler-known exactness rules.

## 8. Ordinary overflow

For fixed-width integers, safe ordinary operations:

```text
+
-
*
unary -
```

trap if the mathematical result is not representable in the result type.

This rule is invariant across debug/release/optimization profiles.

The optimizer can remove overflow checks when proven impossible.

Kero does not adopt C/C++ signed-overflow UB or build modes that silently turn checked arithmetic into wrapping/unchecked behavior.

## 9. Explicit alternative arithmetic

Provide named/namespace methods conceptually:

```text
x.wrapping_add(y)
x.saturating_add(y)
x.checked_add(y)       # returns Optional/Result-like value
x.overflowing_add(y)   # result + overflow flag
```

Exact names/return shapes follow standard-library design.

Corresponding subtract/multiply/negate/shift operations exist where meaningful.

Do not create punctuation variants such as `+%` unless real corpus evidence shows named operations are materially worse; one conventional operator should have one safe default meaning.

## 10. Division and remainder

Ordinary integer division/remainder:

- trap on divisor zero;
- signed `MIN / -1` traps because the mathematical quotient is out of range;
- define quotient rounding/truncation direction explicitly (leading candidate: truncation toward zero for parity with common hardware/C/Rust);
- define remainder sign from that quotient rule.

Euclidean division/remainder are useful explicit named operations where algorithms require nonnegative remainder semantics.

## 11. Shifts and rotates

Ordinary shifts require a shift count in `[0, bit_width)` and trap otherwise.

Do not inherit target instruction masking behavior implicitly.

Explicit operations can provide masked/wrapping shift-count semantics where desired.

Right shift of signed values should be defined as arithmetic sign-extending shift rather than implementation-defined behavior.

Rotates are explicit named operations and naturally mask modulo width according to their specified contract.

## 12. Numeric conversions

Separate semantic categories.

### Exact/lossless conversion

When every source value is representable in the target, an explicit conversion is guaranteed to succeed.

Example `U32 -> U64`.

Kero may eventually allow a concise `.to[T]()`/constructor spelling, but it remains source-visible.

### Checked potentially failing conversion

Example `I64 -> I32`, `I32 -> U32`.

The operation returns a checked result/optional or traps only when the caller explicitly chooses a trapping cast form.

### Truncating/wrapping conversion

Explicitly discards high bits or maps modulo width. This is never the meaning of the ordinary checked cast.

### Bit reinterpretation

A representation operation distinct from numeric conversion and subject to size/validity/provenance requirements.

Do not overload one `cast` word with all four semantics without a clear operation/policy parameter.

## 13. Integer and floating conversion

Integer -> floating conversion can lose precision even when range fits.

Floating -> integer has questions of:

- NaN;
- infinity;
- out-of-range finite values;
- fractional rounding.

Therefore these are explicit.

Provide checked conversions with stated rounding policy and named unchecked/saturating/truncating alternatives only where useful.

A bare general-purpose cast must never silently map NaN/out-of-range values according to backend-specific instruction quirks.

## 14. Floating-point baseline

`F32` and `F64` use IEEE 754 binary32/binary64 semantics as the language baseline, with target/profile documentation for supported operations and exceptional flags where relevant.

Default arithmetic does not assume:

- NaNs never occur;
- infinities never occur;
- signed zero is irrelevant;
- reassociation is legal;
- multiplication/addition may always contract to FMA;
- denormals may be flushed;
- reciprocals/rsqrt approximations may replace correctly specified division/sqrt.

Compiler optimizations preserve the declared floating semantics.

## 15. FMA and contraction

Fused multiply-add can produce a different result from separately rounded multiply then add.

Therefore either:

- explicit `fma(a, b, c)` requests fused semantics; or
- a declared relaxed FP policy permits contraction.

Do not silently change contraction based only on optimization level.

The standard math library should specify accuracy/error requirements for transcendental functions independently of backend defaults.

## 16. Relaxed floating point

DSP/HPC/ML workloads often legitimately want aggressive arithmetic transformations.

Support an explicit lexical/function/kernel policy conceptually:

```text
@fp(relaxed)
fn kernel(...):
    ...
```

Exact syntax and policy granularity remain open.

Potential independent flags include:

- reassociation;
- contraction/FMA;
- no-NaN/no-Inf assumptions;
- signed-zero disregard;
- reciprocal approximation;
- flush-to-zero/denormal handling.

Prefer named presets plus inspectable expanded compiler metadata over one opaque “fast math” bit.

A relaxed policy is part of the API/semantic contract for code whose callers depend on exact reproducibility.

## 17. Floating equality and ordering

Ordinary `==` follows IEEE numeric equality:

- NaN compares unequal, including to itself;
- `+0.0 == -0.0` is true.

Ordinary `< <= > >=` follow IEEE partial-order behavior around NaN.

Algorithms requiring a total order use an explicit total-order operation/wrapper based on IEEE totalOrder-like semantics.

Hash containers must ensure their equality/hash contract. A direct floating key policy may canonicalize signed zero in hashing and must explicitly decide NaN key behavior; a `TotalF64`-like wrapper can provide simpler total identity semantics.

Exact library APIs remain open.

## 18. Decimal and arbitrary precision

Do not make decimal floating point, bigint, rationals, or arbitrary precision runtime numbers implicit core numeric semantics initially.

They are library types with explicit allocation/performance contracts.

Compile-time integer literals may still be arbitrary precision because they are compiler values used to check representability, not heap-allocated runtime big integers.

## 19. Indexing and lengths

Contiguous collection lengths/indices use `USize` in the baseline model.

This makes addressable object limits explicit and matches pointer offset capabilities.

Literal loops infer naturally:

```text
for i in 0..items.len:
    items[i]
```

Here `items.len` constrains the literal/range index type to `USize` without requiring suffixes.

Do not implicitly convert arbitrary signed runtime integers to `USize` for indexing. A possibly negative value requires an explicit checked conversion.

## 20. Fixed-width SIMD

Conceptual type:

```text
Simd[T, N]
```

where `N` is a compile-time positive lane count and `T` is a supported lane type.

A fixed vector is an ordinary statically materializable Kero value unless a target/profile restricts specific widths.

Default operators preserve scalar semantics lane-wise.

For integer vectors this means ordinary `+` traps if any lane overflows unless the operation is explicitly wrapping/saturating/etc.

This can require overflow-mask generation, but safe semantics should not silently change merely because values are vectorized. Performance-sensitive DSP/crypto code commonly wants wrapping semantics and can state them explicitly.

The optimizer may vectorize scalar trapping loops when it preserves the same first-observable trap/result semantics required by Kero.

## 21. SIMD masks

Comparisons return an explicit mask type associated with lane count rather than pretending a vector of booleans necessarily has a portable byte layout.

Mask operations include logical combination, any/all, select/blend, and target lowering.

Conversions between masks and integer bitmasks are explicit because lane ordering/width matters.

## 22. Horizontal reductions

Reduction order affects integer overflow and floating rounding.

Therefore a generic `sum` must state semantics.

Options include:

- deterministic left/fixed-tree reduction;
- widened accumulator where protocol specifies it;
- relaxed/parallel reduction under an explicit policy.

Do not silently reassociate floating reductions just because SIMD/parallel execution is enabled.

This is especially important for reproducible scientific/audio results.

## 23. Scalable vectors

Architectures such as SVE/RVV expose vector lengths determined by hardware/runtime rather than a source compile-time constant.

Do not model these as ordinary `Simd[T, N]` with a fake dynamic `N`, and do not weaken every Kero generic to support runtime-sized values.

Instead use a target-restricted scalable-vector category/handle with rules such as:

- only live in compatible functions/frames/register-oriented contexts unless explicitly materialized;
- restricted aggregate/storage/ABI use;
- explicit predication/mask semantics;
- compiler-known hardware placement;
- no `size_of` as an ordinary compile-time constant.

Exact source surface belongs to the accelerator/SIMD design pass.

## 24. Address arithmetic remains separate

Pointer/address arithmetic should not become ordinary integer arithmetic accidentally.

`Addr` is a numeric address representation distinct from raw-pointer provenance. `USize` is a size/offset integer, not dereference authority.

Pointer offset APIs state element/byte units and unsafe bounds/provenance obligations.

This integrates with `memory-model-refinement.md` rather than using integer casts as the primary pointer API.

## 25. KIR numeric semantics

KIR distinguishes operations rather than attaching ambiguous backend flags later:

- trapping add/sub/mul;
- wrapping add/sub/mul;
- saturating operations;
- checked operations;
- signed/unsigned division rules;
- checked/truncating numeric conversion;
- FP strict operations;
- relaxed FP policy flags;
- fixed SIMD operations/masks;
- atomic wrapping RMW separately.

Backends lower these semantics explicitly. LLVM `nsw`/`nuw`/fast-math flags are consequences of proven Kero facts, never source semantics inferred from optimization mode.

## Open items

Intentionally unresolved:

1. unconstrained integer default `I32` versus `I64`;
2. exact conversion API spelling;
3. whether literal suffix spelling exists in addition to contextual types;
4. exact strict-FP contraction/default math-library accuracy contracts;
5. relaxed-FP policy spelling/granularity;
6. standard SIMD API names and supported lane counts;
7. scalable-vector source model;
8. float hashing/total-wrapper standard API.

These can be decided from workload/prototype evidence without changing the core numeric safety model.

## Acceptance tests

Require:

1. same integer overflow behavior in debug/release/LLVM/alternate backend;
2. 32-bit and 64-bit target build where ordinary fixed-width inferred APIs remain semantically identical;
3. pointer/index APIs using `USize` without conversion noise in normal loops;
4. signed/unsigned mixed-runtime arithmetic diagnostic with precise fix-its;
5. compile-time literal fit/error diagnostics;
6. checked/truncating conversion tests at boundaries;
7. `MIN / -1`, zero division, and invalid shifts;
8. strict floating tests for NaN, signed zero, infinities, FMA-sensitive expressions;
9. explicit relaxed FP kernel showing intended optimized lowering;
10. scalar versus SIMD trapping/wrapping differential tests;
11. deterministic versus relaxed reduction tests;
12. DSP/HPC benchmark against Rust/C++/Swift/Zig equivalents;
13. embedded 32-bit footprint benchmark informing `I32` versus `I64` default choice.
