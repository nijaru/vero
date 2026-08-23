# Syntax decisions R2 — current surface after semantic audit

Status: **current syntax direction**, superseding older research-note surface examples where they conflict. This is still not a normative grammar freeze.

The purpose of this file is to stop older candidate spellings from looking equally current after the semantic design changed.

## Governing rule

Freeze syntax only when the semantic distinction is strong and the spelling has a clear advantage. Otherwise preserve the semantic requirement and leave the surface open.

Kero should continue to optimize for:

- one canonical spelling;
- readable ownership/mutation/failure boundaries;
- low punctuation density;
- deterministic parsing/formatting;
- strong incomplete-code recovery;
- no hidden allocation/dynamic dispatch/synchronization behind innocent-looking syntax;
- same language for humans and coding agents.

## 1. Visual structure — decided

Keep:

- indentation + colon blocks;
- braces for aggregate/data literals, not statement blocks;
- no semicolons;
- parentheses for calls;
- dot member/module access;
- snake_case functions/values;
- PascalCase nominal types/protocols;
- expression-oriented `if`/`match`/function bodies;
- trailing expression as normal function result;
- `return` for early return.

Example:

```text
fn classify(code: I32) -> Str:
    if code == 200:
        "OK"
    else:
        "Error"
```

No evidence from the semantic audit justifies replacing this overall syntax style.

## 2. Integer type spellings — changed

Canonical core integer names should be fixed-width plus explicit size-width:

```text
I8 I16 I32 I64 I128
U8 U16 U32 U64 U128
ISize USize
```

Do **not** keep `Int`/`UInt` as pointer-width aliases in canonical Kero.

Avoid adding `Int` as an alias for whichever fixed-width literal default is eventually selected; that would create two canonical names for the same type and revive ambiguity about whether `Int` is machine width.

The remaining open decision is only the underconstrained integer literal default: `I32` versus `I64`.

## 3. Parameter ownership/access — decided

Keep:

```text
fn inspect(data: Buffer):
    ...

fn clear(mut data: Buffer):
    ...

fn store(owned data: Buffer):
    ...
```

Meaning:

- unmarked parameter: shared temporary access;
- `mut`: exclusive temporary access to the parameter/place according to the type's mutation/access semantics;
- `owned`: ownership transfer.

The underlying place/access checker, not lexical lifetime syntax, determines the access duration.

## 4. `consume(...)` — decided

Keep explicit destructive use of a named affine place:

```text
store(consume(buffer))
match consume(message):
    ...
```

Fresh temporaries transfer without redundant markers:

```text
store(Buffer.new())
match parse(input):
    ...
```

Do not require `consume` on return, aggregate construction, or other positions where ownership destination is already structurally clear.

## 5. Mutable call-site marker — intentionally open

Still prototype:

```text
sort(items)
```

versus:

```text
sort(mut items)
```

The semantic declaration-side `mut` is decided. Whether every free-function exclusive argument should repeat `mut` at the callsite is not.

Do not choose by aesthetic preference. Test realistic code and method-receiver consistency.

## 6. `let` versus `var` — clarified

`let` means the binding itself cannot be replaced/reinitialized through ordinary mutable access.

`var` means the binding's stored value can be mutated/replaced where type/access rules permit.

This is **not** the same as target authority carried by the value.

Example:

```text
let r: MutRef[Counter] = ...
r.target.value += 1
```

is valid because `r` is not replaced; the `MutRef` carries an exclusive capability to another place.

Ordinary `let point = Point(...)` does not thereby permit mutation of `point.x`; a mutable owning binding/value still needs the appropriate mutable access.

## 7. Public lifetime/borrow syntax — decided removal

Do not use:

```text
borrow T
'a
'b
origin[a]
```

as ordinary Kero API vocabulary.

First-class dependent values plus compiler-inferred dependency sets are the model.

Opaque genuinely ambiguous dependency contracts may use a source-naming clause; current candidate remains:

```text
fn choose(a: Str, b: Str, left: Bool) -> Str from a, b
```

`from` spelling remains provisional, semantic finite source dependency does not.

## 8. Reference/view vocabulary — semantics decided, names partly open

Working types:

```text
Ref[T]
MutRef[T]
Span[T]
MutSpan[T]
```

These names remain good candidates but are not yet frozen because the projection prototype may show that a smaller family suffices.

Do not proliferate additional reference qualifiers until the prototype requires them.

## 9. Reference formation — still provisional

Leading candidate:

```text
let r = ref value.field
let m = ref mut value.field
```

Reasons remain strong: explicit, searchable, and clearly semantic rather than an ordinary constructor call.

But final spelling waits for the projection/reborrowing prototype.

Do not introduce `&`/`&mut` merely to look like Rust/C++/Hylo unless corpus evidence clearly favors it.

## 10. Direct user projections — semantic commitment, syntax open

Conceptual candidate:

```text
project fn item(self, index: USize) -> Element:
    self.storage[index]
```

`project fn` is **not frozen syntax**.

What is frozen semantically:

- it returns a place/projection, not an owned value;
- ordinary direct projection cannot hide allocation/blocking/suspension/setup-teardown cleanup;
- access mode follows the use when valid;
- first-class access can be materialized with reference formation.

Do not add Swift's accessor vocabulary (`get`, `set`, `borrow`, `mutate`, `yielding ...`) wholesale.

## 11. Failure types — decided canonical spelling

Use:

```text
Result[T, E]
T?
```

where `T?` is canonical source spelling for optional/absence and `Result[T,E]` is the explicit recoverable-error type.

Remove canonical/public:

```text
T!E
Optional[T]   # may remain semantic/compiler name, not equally canonical source spelling
```

Keep postfix propagation:

```text
let value = parse(text)?
```

`?` is not initially user-programmable control-flow dispatch.

## 12. Unit and never — decided

Use only:

```text
()
Never
```

Do not retain `Void` or `!` as aliases.

## 13. Logical operators — open/low priority

Current symbolic forms may remain:

```text
!x
x && y
x || y
```

A coherent switch to keyword `not/and/or` can be evaluated in the final syntax corpus.

Do not change only one operator in isolation.

## 14. Closures — changed

Ordinary shared captures are inferred.

```text
let summarize = fn():
    buffer.len
```

Ownership-changing captures are explicit:

```text
let edit = fn[mut buffer]():
    buffer.clear()

let worker = fn[owned job]():
    run(job)
```

A separate `[borrow x]` annotation is no longer the normal default.

`Copy` values can be copied into a closure when the closure's required lifetime/escape behavior makes that the ordinary safe interpretation; do not require `[copy x]` everywhere.

When an escaping closure cannot safely borrow a non-`Copy` value, the compiler requires explicit ownership transfer rather than guessing.

Exact capture-list punctuation can still be corpus-tested, but this ownership rule is current.

## 15. Text syntax/iteration — changed

`String`/`Str` are validated UTF-8 text.

Ordinary iteration:

```text
for rune in text:
    ...
```

yields Unicode scalar `Rune` values.

Explicit representation/presentation views:

```text
for byte in text.bytes():
    ...

for cluster in text.graphemes():
    ...
```

Reject numeric:

```text
text[i]
```

Use explicit byte/rune/grapheme view operations.

Prefer:

```text
text.byte_len
text.rune_count()
text.grapheme_count()
```

over an ambiguous text `.len` unit.

## 16. `Rune` — semantic name currently preferred

`Rune` means one Unicode scalar value and is a nominal semantic scalar, not an alias for `I32`.

`Rune` is currently preferred over `Char` because “character” often means grapheme cluster to users and over `UnicodeScalar` because the fundamental type appears frequently in parsing/text code.

This name can still change before normative freeze if ecosystem testing strongly favors another term.

## 17. Paths are not strings — decided semantic distinction

Filesystem/native paths use a separate `Path`/`OsStr`-like API rather than `Str`.

Exact type names remain stdlib design.

Do not add implicit path-to-UTF8-string conversions.

## 18. Pattern matching — updated

Default named affine match is borrowed/non-consuming:

```text
match value:
    Some(payload):
        inspect(payload)
```

Destructive:

```text
match consume(value):
    Some(payload):
        store(consume(payload))
```

Fresh temporary matches own/destructure the temporary naturally.

Exclusive borrowed match is semantically required but syntax remains open; `match mut value` is only a candidate.

Do not add per-binding Rust-style `ref`/`ref mut` move-mode inference language.

## 19. Match guards — semantic rule decided

A destructive arm's guard observes provisional shared bindings; destructive moves commit only after guard success.

A guard cannot consume/mutate the would-be moved scrutinee portions or suspend.

For or-patterns, the arm guard executes at most once after one alternative structurally matches; guard failure advances to the next arm, not another same-arm alternative.

No special syntax beyond ordinary `if` guard is currently needed.

## 20. Async calls — changed

Use direct-style async:

```text
async fn fetch(...):
    ...

let response = await fetch(...)?
```

`await` does not create a child task/future value; the call executes within the current task and may suspend it.

This replaces older cold-`Task` semantics.

## 21. Explicit concurrency — current candidate

Prefer a spelling containing `spawn` because it names actual concurrent child creation:

```text
spawn let users = fetch_users()
spawn let orders = fetch_orders()
```

`spawn let` is still a syntax candidate rather than frozen grammar.

Do not use `async let` in current design examples because it obscures the suspension-versus-concurrency distinction.

Dynamic fan-out uses a task-group API/scope whose exact spelling remains open.

## 22. Cancellation — no ordinary parameter syntax

Do not require:

```text
async fn work(cancel: Cancellation, ...)
```

through every async call chain.

Cancellation is inherited task execution state, observed by explicit cancellation-aware operations/checks.

First-class cancellation handles appear only where code manages/bridges cancellation scope.

## 23. Async cleanup — semantic commitment, syntax provisional

Async lexical cleanup is required without async `Drop`.

Working candidate:

```text
defer:
    await connection.close()
```

with an explicit cancellation-shield scope where required.

The syntax can be refined alongside task-group grammar; the semantic rule that asynchronous cleanup belongs to lexical structured control flow is decided.

## 24. Operational guarantees — partly frozen

Keep:

```text
@no_alloc
```

as strongly justified.

Working:

```text
@no_trap
@no_block
```

The compiler facts are required; whether both annotations remain public source contracts is still workload-gated.

Do not add a general `effects[...]` surface or algebraic-effect-handler grammar now.

## 25. Unsafe — decided shape

Keep a visible local unsafe boundary:

```text
unsafe:
    ...
```

Unsafe declarations/protocol conformances/foreign contracts may also require `unsafe` at the declaration point.

Do not scatter “unchecked” punctuation variants throughout ordinary expressions.

## 26. FFI — updated

Foreign ABI is explicit and declaring it is unsafe.

Current conceptual shape:

```text
unsafe extern "C":
    fn strlen(ptr: RawPtr[Byte]) -> USize
```

Exact block/item grammar remains open, but do not use old examples where foreign declarations look safe by default.

C layout working spelling:

```text
@c_layout
struct Header:
    ...
```

`@c_layout` remains a candidate name; semantics are settled separately in `ffi-abi-semantics.md`.

## 27. Imports — changed rooting

Standard library is explicitly rooted:

```text
import std.fs
from std.net.http import Server
```

Do not use bare `import fs` as magical stdlib fallback.

Dependency roots are manifest aliases.

Current-package root is explicit but spelling remains open (`package.*`/`root.*` etc.).

Keep explicit symbol imports; reject wildcard imports.

## 28. Visibility — expanded semantics, spelling partly open

Keep:

```text
pub fn api(...)
```

Default is module-private.

Add package-private semantic visibility; syntax candidates:

```text
package fn helper(...)
pub(package) fn helper(...)
```

Do not freeze the spelling yet.

Do not add friend/path-expression visibility initially.

## 29. Re-export — semantic commitment, syntax open

Public re-export is explicit and affects public dependency/API identity.

Working shape:

```text
pub from dependency.types import Id
```

Final grammar can choose another concise explicit form.

Wildcard re-export is not planned initially.

## 30. Generic application versus indexing — still open to measurement

Current candidate remains:

```text
List[T]
parse[T](x)
items[i]
```

The overlap is parser/resolution complexity, not necessarily human ambiguity.

Do not switch to `<T>` solely from familiarity; test incremental parser/error-recovery/LSP/agent results.

This remains one of the final grammar decisions after semantic prototypes.

## 31. Operators — current constraints

Keep conventional built-in arithmetic/comparison/index operators.

No arbitrary user-defined operator symbols initially.

Protocol-backed conventional operators are allowed only when their semantic family/cost contract is fixed and ownership-changing behavior is not hidden.

Wrapping/saturating/unchecked numeric behavior uses named operations/policies, not parallel punctuation families initially.

## 32. Numeric conversions — syntax not yet frozen

Semantic categories are now defined:

- exact/lossless conversion;
- checked potentially failing conversion;
- truncating/wrapping conversion;
- bit reinterpretation.

Do not freeze one overloaded `.cast()` API until these operations have clear distinct spellings.

Current preview examples using `.cast()` as a universal trapping conversion should not be treated as final.

## 33. SIMD/relaxed FP syntax — deferred

Fixed SIMD semantic direction is decided, but type/API naming is not fully frozen beyond a strong `Simd[T, N]` candidate.

Relaxed floating point requires explicit source policy but exact syntax such as:

```text
@fp(relaxed)
```

is provisional.

Do not introduce build-profile-dependent fast-math semantics.

## 34. Conditional compilation — surface open

Kero needs declaration/module-level target/profile conditions, but exact `@cfg(...)`, `when`, or manifest file-selection syntax remains open.

No textual preprocessor.

Conditions use declared hermetic build facts only.

## 35. Compile-time programming/reflection — no syntax freeze

The capability layering is decided:

1. const expressions;
2. deterministic typed compile-time functions;
3. semantic reflection descriptors;
4. compiler-verified derive;
5. only later sandboxed syntax-generation macros if evidence requires them.

Do not freeze macro sigils/quote syntax before layers 1–4 prove insufficient.

## 36. Things explicitly removed from canonical target syntax

Do not carry forward:

```text
Void
! as Never
T!E
borrow T
pointer-width Int/UInt aliases
bare magical stdlib imports
explicit [borrow x] on every ordinary closure capture
async let as current concurrency spelling
numeric text[i] indexing
```

Some may remain temporarily implemented while the compiler migrates; they are not target design commitments.

## 37. Syntax decisions deliberately deferred

These require corpus/prototype evidence:

1. `I32` vs `I64` integer literal default;
2. mutable callsite marker;
3. `ref`/`ref mut` formation final spelling;
4. `Ref`/`MutRef`/`Span`/`MutSpan` final vocabulary;
5. `project fn` declaration grammar;
6. transparent user projection/deref, if any;
7. exclusive match spelling;
8. generic `[]` grammar versus alternatives;
9. boolean operator keyword/symbol choice;
10. package-private and current-package-root spelling;
11. public re-export syntax;
12. async defer/task-group/shield grammar;
13. conversion API spelling;
14. conditional compilation syntax;
15. relaxed-FP syntax;
16. macro/syntax-generation language, if ultimately necessary.

Deferral is intentional: each can be changed without reopening the underlying semantic model.

## Representative current style

```text
from std.io import Writer

@no_alloc
fn normalize(mut samples: MutSpan[F32]) -> Result[Stats, NormalizeError]:
    if samples.len == 0:
        return Err(NormalizeError.Empty)

    let peak = find_peak(samples.span())
    if peak == 0.0:
        return Ok(Stats { peak: 0.0 })

    for i in 0..samples.len:
        samples[i] /= peak

    Ok(Stats { peak })

fn count_letters(text: Str) -> USize:
    var count: USize = 0
    for rune in text:
        if rune.is_letter():
            count += 1
    count

fn first[T](items: Span[T]) -> Ref[T]?:
    if items.len == 0:
        None
    else:
        Some(ref items[0])

async fn load(url: Str) -> Result[Document, LoadError]:
    let response = await fetch(url)?
    parse(response)
```

This example still contains provisional reference-formation spelling, but no longer uses superseded async, integer, closure, or import conventions.
