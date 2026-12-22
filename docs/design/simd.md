# Redesigning SIMD and data-parallel execution

This study records the original alternatives and the remaining proposals.
[Portable SIMD](../spec/07-numerics-and-text.md#portable-simd) and
[`std.simd`](../stdlib/compute.md#stdsimd) own the adopted contract, including
scalar identity, operators, broadcasting and checked partial loads. See the
[controls](#tail-and-iteration-controls) for the follow-up experiments.
The original sketches below do not imply implementation support.

## Why redesign `std.simd` before `v0.0.1`

The pre-redesign SIMD contract already had strong foundations: safe inline
values `Simd[T, N]` (`1 <= N <= 64`) and `Mask[N]`, checked arithmetic by
default, strict IEEE 754 floating-point rules, checked `Index[N]` lane access,
and masked loads/stores where inactive lanes never compute addresses.

When used in a real byte scanner or numerical kernel, however, the current
surface imposes heavy ceremony and leaves key gaps:

- **No direct construction or contiguous memory ops.** `Simd` has `splat`,
  `select`, `masked_load`, and `masked_store`, but no `Simd.from([...])`,
  `to_array()`, `load(src, base)`, `store(mut dst, base)`, or `load_or`. A
  full-width load must fabricate `Mask.from([true; 32])` and pass an unused
  fallback vector.
- **Method-only lane comparisons even though `==` is unused.** `Simd` and
  `Mask` do not implement `Equal` or `Order`, and `==`/`<` on `Simd` are
  currently rejected, yet callers still have to write `a.eq(first)` and
  `Simd.select(a.lt(lo), lo, a)`.
- **Pervasive `Simd.splat` noise.** Same-lane scalar operations such as
  `x * 2.0`, `a == b'\n'`, or `v >> 4` require explicit `Simd.splat(...)`
  wrappers.
- **Duplicated scalar tails.** A width-generic `Simd[f32, N]` function cannot
  be called on a plain `f32` or passed to `Span.map`. Earlier work in
  [compute.md](compute.md#change-the-calculation-once) already showed how
  duplicating a formula between a vectorized loop and a scalar tail causes
  silent divergence after an ordinary edit.
- **Missing structural vocabulary.** There is no target-width query or
  multi-target dispatch story, no compile-time `shuffle` or dynamic byte-table
  `swizzle`, no `slice`/`join`/`interleave`/`deinterleave`, no lane `cast` or
  `min`/`max`/`mul_add`/`saturating_*`, and no wrapping horizontal sum
  (`reduce_sum` lowers to sequential checked scalar additions).
- **ABI cliff on non-inlined helpers.** Lowering `Simd[T, N]` and `Mask[N]` as
  `[N x T]` arrays across internal calls works only when every helper inlines;
  any non-inlined boundary marshals lanes one by one.

Because Vero plans to implement its own standard library (including text search,
UTF-8 validation, and JSON scanning) in Vero, `std.simd` needs to be pleasant
and reliable enough for systems library code without adding cognitive burden
to programmers who never import it.

## Comprehensive survey: seven paradigms across languages

Rather than copying one reference language, it helps to separate the seven
distinct ways modern languages attack data-parallelism and SIMD—what each
guarantees, what it trades away, and what Vero can synthesize.

| Paradigm & languages | How they handle SIMD / parallelism | What Vero should adopt | Trade-off Vero should avoid |
| --- | --- | --- | --- |
| **1. Implicit graph-reduction parallelism** — Bend (HVM) | Pure, affine functions compile to interaction nets; CPU multi-core and GPU parallelism happen automatically with zero manual threads or SIMD and guaranteed data-race freedom. | Use **purity (`pure`/`portable`) + exclusive ownership (`MutSpan`)** as the compiler’s proof of iteration independence. | Abandoning flat contiguous buffers for heap-allocated graph nodes, which hurts cache bandwidth, dense byte scans, and predictable layout/cost. |
| **2. Contract-verified low-level SIMD** — Rattle (AnTT), Blood | Rattle still writes explicit SIMD (even inline AVX-512) for peak speed, but `requires`/`ensures` proofs guarantee in-bounds memory access and equivalence to a scalar spec. Blood keeps `std.simd` inside zero-`unsafe` safe bounds. | **Prove-once bounds via types and preconditions** (`Index[N]`, proven-length `Span.chunks[N]()`, kernel `requires`) so inner SIMD loops need neither `unsafe` nor per-load checks. | Requiring a heavyweight formal theorem prover for ordinary application code. |
| **3. Schedule separation** — Halide, Exo | Separate *what* is computed (the pure algorithm) from *how* it runs (vectorization, tiling, unrolling, parallelization), preserving mathematical equivalence. | Keep **one formula** (`portable fn` or pure loop) and separate execution placement/chunking so an edit never desynchronizes scalar, SIMD, and GPU paths. | Splitting every program into a separate scheduling DSL detached from normal control flow and error handling. |
| **4. Typed index spaces** — Dex | Arrays are functions over typed bounded index sets (`Fin n`), statically ruling out out-of-bounds indexing and giving the backend exact stride/independence facts. | Extend Vero’s existing **`Index[N]`** across `Simd`, `Mask.indices()`, fixed-width chunks, and `Tile[T, R, C]`. | Requiring full dependent-index machinery for dynamic slices and everyday I/O. |
| **5. Fusion & SPMD** — Julia, Futhark, ISPC, Triton | Julia fuses dotted broadcasts (`out .= a .* b .+ c`); Futhark fuses functional `map`/`reduce`/`scan`; ISPC runs scalar-looking `foreach` bodies across masked SIMD lanes; Triton operates on GPU blocks/tiles instead of threads. | Fuse **lazy `Span` adapters** (`map`/`filter`/`fold`/`zip`) without temporary allocations, and keep GPU programming block/tile-friendly where appropriate. | Introducing a parallel dotted-operator syntax (`.*`, `.+`) or restricting the language to a pure/DSL subset. |
| **6. Scalar-unified & ergonomic fixed SIMD** — Mojo, Zig, Odin, C3, Swift, Rust `std::simd`, WGSL/HLSL/Slang | Mojo unifies `Scalar[T] == SIMD[T, 1]` and `vectorize`; Zig/Odin/C3/WGSL give natural `==`/`<` and scalar broadcast (`v * 2.0`); Rust `std::simd` gives safe slice `load_or_default`. | Natural operators (`==`/`<` returning `Mask[N]`), same-lane scalar broadcast, safe `load`/`store`/`load_or`, and evaluating `Simd[T, 1] == T` unification. | Mojo’s unchecked `UnsafePointer` loads and `SIMD[DType.float64, 1]` diagnostic leaks; Zig/C3’s unchecked release loads; Rust’s `.simd_eq()` ceremony. |
| **7. Scalable vectors & dynamic ISA dispatch** — Google Highway, C# `.NET` (`Vector<T>`), C++26 `std::simd`, Rust `pulp`/`multiversion` | Handle hardware whose vector width is unknown at compile time (ARM SVE/SVE2, RISC-V RVV) and compile one portable binary with multiple ISA targets (SSE4/AVX2/AVX-512), dispatching once outside the hot loop. | Keep Tier 1–2 APIs **width-agnostic** so portable native binaries can use runtime CPU multi-versioning and future scalable SVE/RVV lowering without rewriting user code. | Baking compile-time `const W` assumptions into every high-level API (which breaks portable x86-64 binaries and scalable SVE/RVV registers). |

### How Vero can improve on all of them

No single language above combines **flat contiguous memory**, **100% safe
ownership-backed spans**, **checked arithmetic**, **unified scalar/SIMD/GPU
formulas**, and **zero-ceremony everyday code**. Vero’s existing guarantees
(exclusive `MutSpan`, `pure`/`portable` effects, checked `Span` bounds, and
`Index[N]`) let us organize data-parallelism into **three smooth tiers** inside
one language:

1. **Tier 1 — Everyday Vero (no SIMD imports, width-agnostic).**
   Ordinary loops (`for mut x in xs`), lazy `map`/`filter`/`fold`, and stdlib
   search (`Str.find`, byte counts) run on flat contiguous memory. Exclusive
   borrows and `pure`/`portable` effects give the compiler Bend/Futhark-style
   independence facts on flat buffers, and leave the compiler free to choose
   fixed-width SIMD, runtime multi-target dispatch, or scalable SVE/RVV
   lowering.
2. **Tier 2 — Width-generic portable kernels (single formula, safe spans).**
   One `portable fn` runs at scalar width (`N = 1`, including `map` and tail
   elements), target SIMD width, and GPU without duplicating the formula or
   dropping to `UnsafePointer`. This brings Mojo’s single-formula ergonomics
   and Halide’s non-drifting semantics into Vero’s safe span model.
3. **Tier 3 — Explicit horizontal and structural SIMD (full control, still safe).**
   For algorithms that are inherently multi-lane—packed-pair byte filtering,
   JSON structural bitmasking, UTF-8 validation, codecs, hashes—where no
   auto-vectorizer can invent the algorithm, Vero provides concise, 100% safe
   contiguous loads, proven-length chunks (Rattle/Dex’s prove-once spirit via
   types), bitmask queries, and lane permutations.

## Four design axes

Separating the redesign into four axes keeps uncontroversial improvements
distinct from the one deep type-system decision.

### Axis 1: Operators, same-lane broadcasting, and mask queries (proposed baseline)

- **Comparison operators return `Mask[N]`.** On `Simd[T, N]`, `==`, `!=`, `<`,
  `<=`, `>`, and `>=` apply lane-wise and return `Mask[N]`. Because `Simd` does
  not implement `Equal` or `Order`, this breaks no existing operator meaning.
  Writing `if a == b` on a multi-lane vector is a compile-time type error with
  a direct hint (*expected `bool`, found `Mask[32]`; use `.any()` or `.all()`*).
- **Same-lane-type scalar broadcasting.** Binary arithmetic, bitwise, shift,
  and comparison operators accept `(Simd[T, N], T)` and `(T, Simd[T, N])` by
  broadcasting the scalar of the **exact same lane type `T`** (including
  unconstrained numeric literals inferred to `T`, such as `x * 2.0`, `v >> 4`,
  or `a == b'\n'`). Cross-width or mixed-type operations (`Simd[u8, 32] + u32`,
  `Simd[f32, 8] + f64`) remain rejected.
- **Mask-first selection and lane queries.** Move selection onto `Mask[N]` as
  `mask.select(if_true, if_false)`. Add `mask.count() -> int`,
  `mask.first() -> Index[N]?`, `mask.prefix(count: int) -> Mask[N]`, and a
  set-lane iterator `mask.indices()` yielding `Index[N]` in ascending lane
  order without requiring manual bit-twiddling loops (`bits & (bits - 1)`).
  Keep `mask.to_bits() -> u64` for algorithms that manipulate bitmasks across
  blocks (such as carry-less prefix XOR in JSON string scanning).

### Axis 2: Scalar unification — settling on Candidate A

Comparing the two candidates against Vero’s actual type system ([check-once generics](../spec/05-generics-and-traits.md#check-once-generics-inference-and-defaults)
and scalar representation) settles cleanly in favor of **Candidate A**:

- **Candidate A (Recommended — Unified scalar/vector):** For every
  `T: SimdLane`, `Simd[T, 1]` normalizes canonically to `T`, and `Mask[1]`
  normalizes canonically to `bool`.
- **Candidate B (Rejected):** Keeping `Simd[T, 1]` distinct from `T` forces
  either formula duplication between SIMD loops and scalar tails (reintroducing
  the drift bug from [compute.md](compute.md#change-the-calculation-once)) or
  `Simd[T, 1].splat(x)` / `.extract(Index.from(0))` noise at every scalar call.

Checking all four edge cases against Vero’s rules confirms Candidate A is
sound without weakening check-once generics or leaking complexity to non-SIMD
users:

1. **`int` and `uint` belong in `SimdLane` (eliminates the asymmetry).**
   Vero’s `representation::scalar` already gives `int` and `uint` fixed target
   width (just as `Index[N]` is already `Transfer` and `Zeroable`). Including
   `int` and `uint` in `SimdLane` means **every** numeric scalar in Vero
   satisfies `T == Simd[T, 1]` with no `int` vs. `i64` split.
2. **Diagnostic hygiene is guaranteed by canonical normalization.**
   Normalizing `Simd[T, 1]` directly to `T` and `Mask[1]` directly to `bool`
   whenever `N` is concretely `1` ensures non-SIMD code never sees
   `Simd[f64, 1]` or `Mask[1]` in types, errors, or IR. Specialization of a
   generic `f[1]` lowers straight to scalar operations with zero vector
   pack/unpack overhead.
3. **Check-once generics and inference stay clean.**
   Inside `fn f[const N: int](x: Simd[f32, N])`, `N` is generic so `Simd[f32, N]`
   does not normalize to `f32`; only operations valid for all `N in 1..=64`
   are accepted (`+`, `*`, `<`, `mask.select`, `reduce_sum`), and `if x < 0.0`
   is rejected once at check time. At call sites, matching a scalar `f32` (or
   calling `f` inside `Span[f32].map(|x| f(x))`) against `Simd[f32, N]` uniquely unifies
   `N = 1`. Because function arguments do not implicitly broadcast scalars to
   multi-lane vectors, passing an unsuffixed literal like `damp_gain(-4.0, 1.5)`
   also uniquely solves `N = 1`.
4. **`bool` operators and `N = 1`-only traits.**
   Under `Mask[1] == bool`, `bool` gains eager `&`, `|`, `^`, `~`, and
   `cond.select(yes, no)`, while `and`/`or` remain short-circuiting
   `bool`-only control flow (and stay rejected on `Mask[N]` for `N > 1`).
   Scalar-only traits (`Equal`, `Order`, `Hash`) and methods (`parse`) live on
   the concrete scalar types (`N = 1`); multi-lane `Simd[T, N]` does not
   implement `Equal` or `Order`. The one real trade-off is trait coherence:
   a user cannot write both `impl MyTrait for f32` and a blanket
   `impl[const N: int] MyTrait for Simd[f32, N]` (they overlap at `N = 1`).
   For math/compute traits a single generic impl covering `N >= 1` is strictly
   better; for wire formats that distinguish scalars from fixed arrays, encode
   `Array[T, N]` explicitly.

### Axis 3: Construction, safe memory, target width, and permutations

- **Construction and conversion:**
  ```text
  Simd.from(lanes: Array[T, N]) -> Simd[T, N]
  Simd.to_array(self) -> Array[T, N]
  Simd.splat(value: T) -> Simd[T, N]
  ```
- **Safe contiguous and partial loads/stores** (uniform across `Span`/`MutSpan`
  and `DeviceSpan`/`DeviceMutSpan`):
  ```text
  Simd[T, N].load(src: Span[T], base: int) -> Simd[T, N]
  Simd[T, N].store(self, mut dst: MutSpan[T], base: int) -> void
  Simd[T, N].load_or(src: Span[T], base: int, fill: T) -> Simd[T, N]
  Simd[T, N].masked_load(src: Span[T], base: int, mask: Mask[N], fallback: Simd[T, N]) -> Simd[T, N]
  Simd[T, N].masked_store(self, mut dst: MutSpan[T], base: int, mask: Mask[N]) -> void
  ```
  `load` and `store` check the contiguous range `base..base + N` once and trap
  on out-of-bounds access. `load_or` checks `0 <= base <= src.len()`, loads up
  to `min(N, src.len() - base)` lanes, and fills trailing lanes with `fill`
  without reading past `src.len()`.
- **Proven-length chunk iteration (check-once safety):**
  Returning a pair `(chunks, tail)` from `Span.chunks[N]()` and
  `MutSpan.chunks_mut[N]()`—rather than a callback-based `vectorize`
  combinator—lets ordinary `for` loops keep `return`, `break`, and `?` while
  proving chunk length `N` once per iteration (zero per-load bounds checks,
  zero `unsafe`, exclusive borrows preserved on `MutSpan`). Paired with
  Candidate A, both loops call the exact same width-generic function:
  ```text
  const W = simd.preferred_width[f32]()
  let (chunks, tail) = speeds.chunks_mut[W]()
  for mut chunk in chunks {
      chunk.store(damp_gain(chunk.load(), factor))
  }
  for mut x in tail {
      x = damp_gain(x, factor)
  }
  ```
- **Width cap `1..=64`:** Keep `1 <= N <= 64` for explicit `Simd[T, N]` so
  `Mask[N].to_bits() -> u64` is always total, exact, and fits in one register
  (covering NEON 16 B, AVX2 32 B, and AVX-512 / JSON 64 B blocks).
- **Target width vs. runtime dispatch vs. scalable targets:**
  Separate three distinct mechanisms rather than conflating them:
  - *Algorithmic fixed width* (`Simd[u8, 16]`, `Simd[u8, 64]`): chosen by the
    algorithm’s data layout (e.g. 16-byte lookup tables or 64-byte bitmasks).
  - *Compile-time target hint* (`const W = simd.preferred_width[T]()`): matches
    the compilation target (useful for native/specialized builds and GPU).
  - *Runtime multi-target dispatch & scalable lowering* (Highway / `.NET`
    lesson): for portable binaries distributed across SSE4/AVX2/AVX-512 or
    future ARM SVE / RISC-V RVV targets, Tier 1 loops and Tier 2 width-generic
    dispatch should not hardcode a single compile-time width into the caller.
- **Data movement and numeric completeness:**
  - Lane permutation: compile-time `shuffle` (one-vector and two-vector) plus
    evaluating dynamic 16-byte table lookup (`swizzle`) for parsers/codecs.
  - Shape changes: `slice`, `join`, `interleave`, `deinterleave`.
  - Lane math: `min`, `max`, `clamp`, `abs`, `mul_add`, `saturating_add` /
    `saturating_sub`, lane `cast` / widening / narrowing conversions.
  - Reductions: `reduce_wrapping_sum` (explicitly associative modulo `2^W`,
    allowing vector tree reduction without weakening checked `reduce_sum`),
    plus `reduce_and`, `reduce_or`, `reduce_xor`.

### Axis 4: Internal vector ABI and lowering (compiler-only)

Keep `Simd[T, N]` represented as a tightly packed `[N x T]` array (alignment
`W`, no padding) in memory, structs, and `Transfer` buffers so layout and
device-transfer guarantees remain unchanged. Inside native codegen:

- Pass and return `Simd[T, N]` and `Mask[N]` as native LLVM vector SSA values
  across internal Vero function calls rather than unpacking to scalar arrays at
  call boundaries.
- Give `MaskedStore` the same full-mask contiguous fast path that `MaskedLoad`
  already uses.
- Audit `mask_bits`, `first()`, `count()`, and `reduce_wrapping_sum` lowering
  on both arm64 NEON and x86-64 AVX2/SSE2 with IR/codegen regression tests.

## Three discriminating workloads

Each sketch below compares what a programmer writes and where Candidate A and
Candidate B diverge.

### 1. Packed-pair literal byte scanner

Today, scanning 32 candidate positions at once requires `Mask.from([true; 32])`,
dummy fallback vectors, `.eq()`, and manual bit-clearing. With Axes 1 and 3:

```text
fn locate_short(s: Str, pattern: Str) -> int? {
    let src = s.bytes()
    let needle = pattern.bytes()
    let n = needle.len()
    if n < 2 or n > 32 or src.len() - n < 31 {
        return s.find(pattern)
    }
    var offset = n - 1
    while offset > 1 and needle[offset] == needle[0] {
        offset -= 1
    }
    var i = 0
    while src.len() - n - i >= 31 {
        let a = Simd[u8, 32].load(src, i)
        let b = Simd[u8, 32].load(src, i + offset)
        let hits = (a == needle[0]) & (b == needle[offset])
        for lane in hits.indices() {
            let at = i + lane
            if n == 2 or s.slice(at..).starts_with(pattern) {
                return Some(at)
            }
        }
        i += 32
    }
    # Scalar tail respects UTF-8 boundaries before delegating to Str.find.
    ...
}
```

- **Predicted behavior:** Identical bounds safety and UTF-8 boundary handling
  as the current masked-load scanner, with zero dummy masks or fallbacks.
  `lane` has type `Index[32]` and widens losslessly to `int` in `i + lane`.
- **Candidate A vs. B:** Both produce the exact same code here. This workload
  validates Axes 1, 3, and 4, not scalar unification.
- **Note on Tier 1:** Ideally, `Str.find` itself adopts this strategy in the
  standard library so application callers simply write `s.find(pattern)` and
  never import `std.simd`.

### 2. JSON structural scanner (byte classification and block carry)

A fast JSON scanner classifies 64-byte blocks into quotes, backslashes,
structural punctuation (`{`, `}`, `[`, `]`, `:`, `,`), and ASCII whitespace,
carrying quote/escape state across block boundaries. Scalar auto-vectorization
cannot invent this algorithm; it is a genuine Tier 3 workload:

```text
fn scan_block(block: Simd[u8, 64], in_string: bool, prev_escape: bool) -> (u64, bool, bool) {
    let quotes = (block == b'"').to_bits()
    let escapes = (block == b'\\').to_bits()
    let structural = (
        (block == b'{') | (block == b'}') |
        (block == b'[') | (block == b']') |
        (block == b':') | (block == b',')
    ).to_bits()
    let whitespace = (
        (block == b' ') | (block == b'\t') |
        (block == b'\n') | (block == b'\r')
    ).to_bits()
    # Combine escape runs and prefix-XOR string state using u64 bitmasks;
    # return structural mask outside strings plus next carry bits.
    ...
}
```

A nibble-lookup variant (simdjson-style) additionally needs a 16-byte table
lookup (`swizzle` on `Simd[u8, 16]` with dynamic lane indices, plus
`(block >> 4) & 0x0F`).

- **What this exposes:** Operator comparisons (`block == b'{'`), mask `|`,
  same-lane broadcast (`block >> 4`), `to_bits()`, and byte-table `swizzle`
  turn a noisy wall of `Simd.splat` / `.eq` calls into readable code.
- **Tail handling:** The final partial block uses
  `Simd[u8, 64].load_or(bytes, pos, b' ')` so trailing bytes are harmless
  whitespace without reading past `bytes.len()`.
- **Candidate A vs. B:** Again identical; validates Axes 1 and 3 and highlights
  that dynamic 16-byte table lookup (`swizzle`) is worth evaluating alongside
  compile-time `shuffle`.

### 3. Portable damped gain across scalar `map`, CPU SIMD, and GPU

This revisits the exact edit from [compute.md](compute.md#change-the-calculation-once)
where damping negative velocities caused a duplicated SIMD loop and scalar tail
to produce different results on the same input.

**Under Candidate A (`Simd[T, 1] == T`, `Mask[1] == bool`):**

```text
portable fn damp_gain[const N: int](v: Simd[f32, N], factor: f32) -> Simd[f32, N] {
    let scaled = v * factor
    (v < 0.0).select(scaled * 0.5, scaled)
}

# 1. Ordinary scalar use (N infers to 1; returns f32)
let one = damp_gain(-4.0, 1.5)

# 2. Everyday lazy map over borrowed values (N = 1, auto-vectorizable)
let total = speeds.map(|v| damp_gain(v, 1.5)).fold(0.0, |a, b| a + b)

# 3. Width-generic in-place CPU SIMD with single-source tail (N = W, tail N = 1)
fn scale_fast(mut speeds: MutSpan[f32], factor: f32) {
    const W = simd.preferred_width[f32]()
    var i = 0
    while i + W <= speeds.len() {
        let v = Simd[f32, W].load(speeds.as_span(), i)
        damp_gain(v, factor).store(mut speeds, i)
        i += W
    }
    while i < speeds.len() {
        speeds[i] = damp_gain(speeds[i], factor)
        i += 1
    }
}

# 4. GPU kernel calls the exact same portable fn
```

Edit `damp_gain` once and all four paths stay in lockstep. Notice the tail loop
calls `damp_gain(speeds[i], factor)` directly on `f32`—zero wrapper, zero
formula duplication.

**Under Candidate B (distinct `Simd[T, 1]`):**

`damp_gain` cannot be called directly on `f32`. The caller must either
duplicate the formula for scalars (reintroducing the drift bug from
[compute.md](compute.md#change-the-calculation-once)) or wrap every scalar
call:

```text
speeds[i] = damp_gain(Simd[f32, 1].splat(speeds[i]), factor).extract(Index.from(0))
```

This is the clearest single edit separating Candidate A from Candidate B.

## What must still fail and safety invariants

Any adopted redesign must preserve these rejections and runtime guarantees:

- **No implicit width mixing:** `Simd[u8, 32] + u32` and `Simd[f32, 8] + f64`
  must fail typechecking.
- **No implicit mask-to-bool coercion:** `if a == b { ... }` where `a, b: Simd[u8, 32]`
  must fail with a diagnostic pointing to `.any()` or `.all()`.
- **No short-circuit operators on multi-lane masks:** `m1 and m2` on `Mask[32]`
  must be rejected; use `&` and `|`.
- **Checked arithmetic preserved identically across widths:**
  `Simd[i32, 8] + 1` traps if any lane overflows, matching scalar `i32 + 1`.
  Auto-vectorizing a checked scalar loop must preserve trap behavior—including
  when an overflow occurs at index `W` (the first element after a full vector).
  Use `wrapping_*` or `saturating_*` when wrapping or clamping is intended.
- **Inactive masked lanes stay inert:** `masked_load` and `masked_store` never
  compute addresses or touch memory for false lanes. `load_or` never reads past
  `src.len()`.
- **Exclusive borrow discipline:** Mutable chunk iteration must reject any
  overlapping read or write to the backing `MutSpan` while a chunk borrow is
  live.

## Tail and iteration controls

Search for a byte using the needle itself as the fill. A missing mask then
produces a false match on every short, otherwise unsuccessful final block.
An indexed loop with `load_partial` needs no separate tail scan:

```text
var base = 0
while base < src.len() {
    let (v, live) = Simd[u8, 16].load_partial(src, base, needle)
    if let Some(i) = ((v == needle) & live).first() { return base + i }
    base += live.count()
}
```

A borrowed `Blocks` view implementing `Each[(int, Simd[u8, N], Mask[N])]`
can own this stepping rule. It visits only nonempty blocks, stopping on
`.Stop`. The caller can still return directly from the loop:

```text
for (base, v, live) in blocks {
    if let Some(i) = ((v == needle) & live).first() { return base + i }
}
```

Manual stepping, `Each`, `Pull` and a callback all handled byte search and
JSON punctuation scanning in user code with `load_or` plus `Mask.prefix`.
The JSON control carried string and escape state across blocks, including
backslash runs split at the boundary. It is not a JSON validator. Use `Pull`
when the caller must resume. Keep explicit offsets for overlapping windows.

With `load_partial`, both the manual loop and `Each` compiled to a 16-byte
comparison without a callback call in the optimized search loop on macOS
arm64 (LLVM 23, opt 2). Searching 4,000,003 ASCII bytes for an absent byte
showed no consistent winner across two sets of 12 alternating warm runs
including file read and process startup. This does not establish parity at
other widths or across non-inlined module boundaries. Before standardizing
an adapter, check those boundaries and how a generic caller proves `N` is a
valid width when its signature doesn't otherwise mention `Simd` or `Mask`.

## Arithmetic controls

Keep checked arithmetic and ordered `reduce_sum` as defaults. Selection is
an eager value operation, not a guard for a division. A separate predicated
operation would need to specify exactly which lane preconditions it suppresses.

On an M3 Max, opt 2, checked `i32` addition took 1.5–3.5 times as long as
wrapping addition for widths 3, 4, 7 and 8. Checked code used scalar overflow
branches; wrapping code used NEON additions. Investigate vector overflow
detection before attributing that gap to the language rule. Ordered and
explicitly pairwise `f32` sums were nearly tied at widths 4 and 7; pairwise
was about 5% faster at width 8. Their results differed bitwise in 29–54%
of the sampled groups. Neither order always minimizes rounding error.

These were hot-buffer controls at `b70db8a`, not application benchmarks:
13,440 elements, 30,000 calls per sample, 21 interleaved rounds, comparing
medians. Integer inputs stayed within ±1,000,000. Each operation was checked
against a C reference with the same arithmetic order.

### Checked addition follow-up

Native lowering combines per-lane overflow flags into one trap decision for
128- and 256-bit integer vectors with lanes up to 32 bits. This changes
neither the trap site nor the order of a horizontal sum. On macOS arm64
(M3 Max, LLVM 23, opt 2), an in-place loop over 1,680 `i32` elements took
21.46 → 13.29 ms at width 4 and 22.67 → 11.38 ms at width 8. At width 4
the loop used NEON `add` and `sqadd` rather than per-lane `adds` and overflow
branches. Forcing the vector path at width 7 instead increased the median
from 22.77 to 42.15 ms. Widths 3 and 7 retain the scalar path; both stayed
within 1% of baseline in the final comparison.

These are medians of 11 interleaved process runs per build against
`3122331`, after warmup. Each run added `b[i] = i - 840` into an initially
zero array 60,000 times and checked every result. This measures hot arrays,
not streaming throughput. The shape cutoff is a lowering heuristic, not a
recommended logical width or a timing claim for other targets.

## Remaining proposals

1. **Verify `Span.chunks[N]()` / `MutSpan.chunks_mut[N]()` codegen** under
   LLVM 23 on both arm64 and x86-64: confirm inner-loop bounds checks disappear
   and mutable borrows reject overlapping access to the parent span.
2. **Check `swizzle` (dynamic 16-byte lookup) vs. compile-time `shuffle`**
   against the JSON-query application, so we add the permutation
   primitives real callers actually need rather than a speculative catalog.
3. **Measure internal vector ABI + `MaskedStore` fast path** on both macOS
   arm64 and Linux x86-64, checking compile time and CGU cache reuse alongside
   runtime throughput.
4. **Design runtime multi-target dispatch separately from fixed-width `Simd`**,
   so portable x86-64 binaries (SSE4/AVX2/AVX-512) and future scalable targets
   (ARM SVE/RVV) fit Tier 1–2 cleanly without forcing fixed widths onto callers.
