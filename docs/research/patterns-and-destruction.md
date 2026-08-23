# Pattern matching, destructive matching, and partial destruction

Status: **active vNext design direction**. This document refines the pattern/destruction portions of `syntax-reset.md`, `memory-model-refinement.md`, and `vnext-design-baseline.md`.

Pattern matching must compose with affine ownership, dependent views, deterministic destruction, match guards, and custom destructors without importing a hidden matrix of move/ref binding modes.

## Decision summary

1. Matching a named affine place is **non-consuming/shared by default**.
2. Destructive matching of a named affine place is explicitly written with `consume`, e.g. `match consume(value):`.
3. Matching a fresh temporary/value result owns that temporary and may destructure it without an extra `consume` marker because there is no pre-existing named owner to surprise.
4. Pattern bindings inherit the access mode of the match rather than independently choosing implicit move/ref behavior per binding.
5. Borrowed/default matching yields temporary shared accesses or dependent views as required; it never silently moves a non-`Copy` field.
6. Destructive matching can move payloads/fields into arm bindings; unmatched/unmoved owned portions are destroyed exactly once.
7. External partial moves are allowed for aggregates with purely structural field destruction; types with a custom whole-value destructor cannot be partially moved by ordinary callers.
8. A custom destructor receives a fully initialized destructing place, may consume its own fields explicitly, and any fields left initialized are automatically destroyed in language-defined order.
9. Match guards run **before destructive moves commit**. Pattern-bound values seen by a guard are temporary shared accesses; if the guard fails, the scrutinee remains unchanged.
10. A guard may not consume/mutate the would-be moved parts of the scrutinee before the arm is selected.
11. Closed enums require exhaustive matching. Explicit open/non-exhaustive foreign/evolution enums require an unknown/fallback arm.
12. Or-pattern alternatives bind the same names with the same types/access modes, and an arm guard is evaluated at most once for that arm after structural matching succeeds.
13. Pattern matching does not invoke user-defined arbitrary extractor code initially. User-defined view/extractor patterns are deferred until their cost/effect/borrowing semantics are proven.
14. Pattern tests themselves are non-allocating/non-suspending unless the syntax explicitly calls ordinary code outside the structural pattern.
15. KIR records whether a match is borrowed or destructive and tracks field initialization/drop state directly.

## Why make match access explicit at the scrutinee

Rust allows each identifier binding in a pattern to infer or specify copy/move/ref/ref-mut modes. This is expressive, but the effective ownership behavior can depend on type `Copy` status, reference nesting, edition binding-mode rules, and individual subpatterns.

Kero already has a simpler source principle:

- ordinary access is shared;
- `mut` requests exclusivity;
- `owned`/`consume` changes ownership.

Pattern matching should follow the same principle rather than introducing a second ownership language inside patterns.

## 1. Default borrowed match

For a named affine value:

```text
match message:
    Message.Text(text):
        render(text)
    Message.Quit:
        stop()
```

`message` remains owned by the surrounding scope after the match if control continues.

The pattern inspects its tag/shape through shared access. A payload binding such as `text` receives shared access semantics appropriate to the payload; it is not silently moved because the payload happens not to be `Copy`.

Conceptually, for an owned payload `String`, `text` behaves like a temporary shared access/`Str`-like projection when the pattern context can expose a natural view, or as a shared parameter-style access to `String` where the nominal type itself matters. Exact elaboration follows the projection/access system rather than inventing pattern-only reference types.

For `Copy` scalar payloads, the compiler may simply copy the value when that preserves the same semantics.

## 2. Destructive match

To take ownership from a named place:

```text
match consume(message):
    Message.Text(text):
        store(consume(text))
    Message.Quit:
        ...
```

The `consume` occurs at the **scrutinee boundary**, so a reviewer knows immediately that the original owner will not survive the match.

Inside the selected arm, owned payload bindings become ordinary owned locals.

Do not require `move`/`take` annotations on each sub-binding. The match has already declared its ownership mode.

## 3. Matching temporaries

A fresh result has no named existing owner:

```text
match parse_packet(bytes):
    Ok(packet):
        process(consume(packet))
    Err(error):
        report(error)
```

The temporary result is owned by the match operation. Destructuring it may move its payloads into the selected arm without `match consume(parse_packet(...))` punctuation.

This follows Kero's ordinary ownership rule that fresh temporaries can transfer directly to an `owned` destination.

If a temporary is only inspected and not destructively bound, the compiler is free to keep it in place and destroy it at the normal temporary lifetime end.

## 4. Exclusive borrowed matching

Some algorithms need to mutate a payload without taking ownership.

The semantic model needs an exclusive match mode, but exact syntax should remain provisional until the general mutable callsite/projection syntax is resolved.

Candidate:

```text
match mut state:
    State.Ready(value):
        value.reset()
```

Alternative APIs can often use a normal `mut` method/projection before matching.

Decision now: **exclusive matching is a real access mode; exact surface spelling remains open.**

It must never be inferred merely because the source binding was declared `var`: binding reassignment capability and exclusive access remain different concepts.

## 5. Structural field moves

For a struct/enum without custom whole-value destruction, destructive patterns may move selected owned fields and leave others initialized.

Example:

```text
struct Pair:
    left: String
    right: String

let pair = Pair { left: ..., right: ... }
let left = consume(pair.left)
use(pair.right)
```

The abstract machine tracks initialization per place:

```text
pair.left   = moved/uninitialized
pair.right  = initialized/owned
```

At scope exit only the still-initialized field is destroyed.

The parent aggregate cannot be used as a whole after a partial move until it is fully reinitialized, but unaffected fields remain usable subject to ordinary access rules.

This extends naturally to destructive pattern matching.

## 6. Custom destructor boundary

A type with a custom whole-value destructor may rely on relationships among multiple fields.

Allowing arbitrary callers to move one field out and then invoking the same destructor on a partially initialized object would require the destructor body to be valid for an arbitrary dynamic field mask. That is not a good default abstraction.

Therefore:

- ordinary callers may not partially move fields out of a value whose type has a custom whole-value destructor;
- they may consume the whole object;
- the type can expose explicit `into_parts`, `take_*`, or other owning APIs if decomposition is meaningful;
- compiler-generated purely structural destruction does allow partial moves.

This keeps a simple, statically checkable boundary and avoids Rust's broader `ManuallyDrop`-style escape-hatch burden for ordinary users.

## 7. Destructor internals may consume fields

Inside the custom destructor itself, Kero can do better than a `drop(&mut self)` model that cannot move fields.

Conceptually:

```text
drop fn FileBundle(destroying self):
    if self.temp.is_open:
        self.temp.close()
    consume(self.buffer)
    # remaining initialized fields auto-destroy afterwards
```

Exact syntax for `destroying self` remains open.

Semantic rules:

- destructor entry receives a fully initialized object;
- it cannot transfer/resurrect `self` as a whole;
- it may mutate fields;
- it may consume individual fields;
- the compiler tracks which fields remain initialized;
- after user destructor code returns, still-initialized fields are destroyed automatically in the language-defined field destruction order;
- consuming a field twice or reading a consumed field is a compile error;
- destructor cannot suspend or return an error.

This gives type authors precise cleanup sequencing without exposing partially initialized destructor states to every caller.

## 8. Destruction order

Keep the vNext rule:

- locals destroy in reverse initialization order;
- aggregate fields destroy in reverse initialization/declaration order unless a future explicit layout/destruction policy states otherwise;
- a user destructor body runs before automatic destruction of fields it leaves initialized.

Field destruction order is semantic even when physical field layout differs.

FFI types whose foreign destructor owns recursive destruction use the explicit unsafe foreign-drop contract described in `ffi-abi-semantics.md` rather than normal field destruction.

## 9. Match guards do not commit moves early

Consider:

```text
match consume(item):
    Item.Record(record) if record.is_valid():
        use(consume(record))
    _:
        fallback()
```

The guard may fail. Kero must not move `record` out and then need to reconstruct `item` to try the next arm.

Therefore matching has two phases:

1. **probe** structural pattern and bind temporary shared views/copies needed by the guard;
2. if the guard succeeds, **commit** destructive bindings for the selected arm.

If the guard fails, no ownership transfer from the scrutinee has occurred.

Rust uses a similar useful rule: would-be moved bindings are observed through shared references during guards and only moved after the guard succeeds. Kero should make this part of the explicit match semantics from the beginning.

## 10. Guard restrictions

A guard may:

- read pattern-bound values;
- copy `Copy` values;
- call non-mutating operations whose effects are otherwise permitted;
- inspect unrelated program state according to ordinary rules.

A guard may not:

- consume a would-be destructive pattern binding;
- take exclusive access to the would-be moved portion of the scrutinee;
- mutate the discriminant/shape being matched;
- suspend.

The last rule keeps the probed match state stable and avoids keeping speculative destructive-match borrows across suspension.

Whether blocking/allocation is permitted in guards is governed by the enclosing operational effect contracts, though style/tooling may discourage expensive guards.

## 11. Guard side effects and or-patterns

Kero should avoid a subtle behavior where one textual guard can execute multiple times because multiple alternatives in one or-pattern structurally match.

Define:

```text
PatternA | PatternB if condition:
    body
```

as:

1. test alternatives left to right until one structurally matches;
2. establish the arm's common bindings;
3. evaluate `condition` **once**;
4. if false, reject the entire arm and proceed to the next arm.

Do not retry later alternatives in the same arm after the guard fails.

Because every alternative must bind the same names/types/access modes, retrying the same guard would not provide useful expressive power but could duplicate side effects.

## 12. Or-pattern binding consistency

All alternatives joined by `|` must bind:

- the same binding names;
- the same nominal/value types;
- the same access/ownership modes;
- compatible dependency sources.

This permits one arm body to have one statically known environment.

The compiler can provide diagnostics showing which alternative introduced a mismatch.

## 13. Exhaustiveness

Closed Kero enums are exhaustively matched.

```text
enum State:
    Idle
    Running(Job)
    Done(Result)
```

A `match State` must cover every case unless a wildcard/otherwise pattern intentionally handles remaining known cases.

The exhaustiveness checker should understand:

- enum variants;
- booleans;
- finite integer/rune ranges where practical;
- nested tuple/struct/enum patterns;
- or-patterns.

Avoid making guards contribute to exhaustiveness proof: a guarded arm is not guaranteed to match.

## 14. Open/non-exhaustive enums

An enum/API that must admit future or foreign unknown tags uses an explicit open/non-exhaustive contract.

Consumers outside the defining evolution boundary must include an unknown/fallback arm.

Do not silently make every public enum non-exhaustive “for resilience”; exhaustive closed enums are valuable for refactoring, diagnostics, and generated code.

For stable foreign ABI enums, unknown numeric values must be representable without creating an invalid closed Kero enum value. Use an explicit open enum representation or wrapper that preserves unknown tags.

## 15. Refutable `let` patterns

Simple irrefutable destructuring remains useful:

```text
let Point { x, y } = point
```

Its ownership behavior follows the expression/source context:

- destructuring a named affine place without `consume` is borrowed/non-consuming;
- destructive extraction from a named place requires an explicit consuming form;
- fresh temporary results can transfer into bindings.

For refutable patterns, prefer `match`/conditional pattern syntax rather than allowing a failed `let` to trap implicitly.

Exact `if let`/`let ... else` surface should be reviewed in the final syntax pass; the semantic rule is that failure is visible control flow.

## 16. Patterns do not run arbitrary extractor code initially

Do not initially add Scala/Kotlin-style arbitrary user extractor patterns or C++-style overloaded decomposition that can hide:

- allocation;
- failure;
- mutation;
- dynamic dispatch;
- borrowing lifetime changes;
- expensive computation.

Initial patterns are structural over language-known/explicit pattern protocols whose cost is statically transparent.

User-defined **projections** are still required for ordinary zero-copy APIs, but invoking arbitrary methods to decide whether a pattern matches is a separate feature.

If workloads later need view patterns, design them with explicit effects/dependencies rather than making every function eligible for pattern syntax.

## 17. Range/literal patterns

Literal and range patterns are useful for integers, `Rune`, enums, and similar statically comparable scalar domains.

They do not invoke user-defined general comparison operators during pattern probing.

A range pattern's endpoints are compile-time constants representable in the matched scalar type.

This keeps exhaustiveness analysis and match lowering deterministic.

## 18. String patterns

Exact string-literal equality patterns may be supported as a compiler/library-known operation, but they should not imply grapheme/canonical-equivalence matching.

If admitted:

```text
match token:
    "while": ...
```

means exact `Str` scalar/UTF-8 sequence equality under `text-unicode-semantics.md`.

Pattern matching does not normalize or case-fold strings implicitly.

Whether string patterns are worth core syntax versus ordinary equality guards can be decided from parser workload ergonomics.

## 19. Match lowering and performance

The compiler may lower matches to:

- jump tables;
- binary decision trees;
- tag tests;
- range checks;
- optimized string hash/compare dispatch when semantics permit;

without changing source evaluation/guard semantics.

Structural probing itself does not allocate or dynamically dispatch.

The compiler/KIR exposes which checks and moves occur so generated-code inspection remains possible for kernels/parsers/hot loops.

## 20. KIR state model

KIR match representation must preserve:

- borrowed/shared versus exclusive versus destructive scrutinee access;
- place projections tested by each pattern;
- discriminant/tag reads;
- provisional guard bindings;
- commit point for ownership moves;
- per-field initialization state after destructive binding;
- cleanup required on each arm/exit;
- exhaustiveness/default behavior;
- source mapping for diagnostics.

Do not lower destructive matching into opaque loads/stores before ownership/drop analysis has consumed these facts.

## 21. Interaction with dependent views

A borrowed pattern binding may itself become a first-class dependent view if it escapes the immediate arm expression in a way allowed by the enclosing function's dependency contract.

The dependency source is the matched scrutinee/place.

A destructive match cannot simultaneously move ownership of storage and return a view dependent on the storage that was destroyed, unless the moved owner itself becomes the returned dependency anchor.

The normal structural dependency checker handles this; patterns do not receive a lifetime exception.

## 22. Diagnostics

Ownership diagnostics should describe the match boundary rather than expose internal borrow-checker vocabulary.

Examples:

- “`message` is matched by shared access; use `match consume(message)` to take ownership of variant payloads.”
- “cannot partially move `handle.fd`: `Handle` has a custom destructor; consume the whole value or use an owning decomposition method.”
- “guard cannot consume `record` before the destructive match arm is selected.”
- “or-pattern alternative does not bind `value` with the same access mode.”

Structured fix-its can add `consume(...)` or suggest the type's owning decomposition API where unambiguous.

## Open syntax questions

Leave these open:

1. spelling for exclusive borrowed match (`match mut x` or another form);
2. final conditional-pattern syntax (`if let`, `match?`, etc.);
3. whether pattern field shorthand exactly mirrors struct construction syntax;
4. whether exact string-literal patterns earn core syntax;
5. future user-defined view/extractor patterns.

The main ownership/destruction semantics do not depend on those choices.

## Acceptance tests

Before normative freeze, require:

1. borrow-match a non-`Copy` enum and use the original afterwards;
2. `match consume(x)` moving an owned payload;
3. match a fresh temporary without redundant consume syntax;
4. partial move from a plain structural struct and correct drop of remaining fields;
5. compile-time rejection of partial move from a custom-destructor type;
6. destructor consuming one field and automatic destruction of remaining fields;
7. destructive guarded pattern whose guard fails without changing the scrutinee;
8. guard rejected when attempting to consume/mutate a provisional binding;
9. or-pattern guard executes once;
10. exhaustive nested ADT diagnostics;
11. open foreign enum preserving unknown numeric tag;
12. dependent view returned from a borrowed pattern with correct source dependency;
13. parser/tokenizer match lowering benchmark versus Rust/Swift/Go equivalents;
14. KIR initialization/drop-state differential tests for every destructive path.
