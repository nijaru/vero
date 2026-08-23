# Kero syntax reset — design draft

Status: active syntax proposal for the greenfield design reset. Semantics outrank compatibility with the current preview.

## Principle

Kero syntax should optimize for:

- one obvious spelling per semantic concept;
- locally visible ownership/mutation/failure boundaries;
- low punctuation density without becoming wordy;
- simple formatter/parser recovery;
- strong generated-edit stability for coding agents;
- no syntax whose only purpose is mimicking Rust/C++/Python/Mojo familiarity;
- no aliases that create two equally valid ways to write the same public API.

Syntax should not hide a meaningful runtime cost, ownership transfer, failure boundary, or synchronization boundary.

## Keep the overall visual language

The current high-level visual direction remains strong:

```text
fn classify(code: I32) -> Str:
    if code == 200:
        "OK"
    else:
        "Error"
```

Keep:

- indentation + colon blocks;
- braces only for data assembly;
- parentheses for calls;
- brackets for generic arguments and indexing;
- one statement per physical/logical line under explicit continuation rules;
- no semicolons;
- dot namespacing/method access;
- snake_case functions/values and PascalCase types/protocols;
- expression-oriented function bodies, `if`, and `match`;
- final expression as the normal function result;
- `return` only for early exit.

There is no evidence that replacing this visual model would improve systems capability or agent reliability.

## 1. Ownership/access syntax

Recommended baseline:

```text
fn inspect(data: Buffer):
    ...

fn clear(mut data: Buffer):
    ...

fn store(owned data: Buffer):
    ...
```

Meaning:

- unmarked parameter: shared read access;
- `mut`: exclusive mutable access;
- `owned`: ownership transfer.

This is concise, declaration-local, and maps directly to the semantic access model.

### Keep `consume(...)` for destructive call boundaries

For a named affine place passed to an `owned` parameter:

```text
store(consume(buffer))
```

Fresh temporaries can transfer directly:

```text
store(Buffer.new(...))
```

Do not require an explicit marker for assignment, return, struct/enum assembly, or other syntax where a new owner is already visually obvious.

### Why not replace `owned` with `take`/`move` yet

Alternatives such as:

```text
fn store(take data: Buffer)
store(take data)
```

or:

```text
fn store(move data: Buffer)
```

are viable, but they do not currently improve the semantic model enough to justify changing a clear existing term.

`owned` describes the callee contract, while `consume(...)` describes the caller action. That distinction is useful.

### Experimental mutable call-site marker

Prototype only:

```text
sort(mut items)
```

versus current:

```text
sort(items)
```

A marker makes mutation visible in a call expression but creates noise and awkward asymmetry with method receivers. Measure this in the acceptance corpus rather than deciding by aesthetics.

## 2. Remove `borrow T` as a public type spelling

Borrowing is an access mode, not a general type constructor.

Remove forms like:

```text
fn first(items: Span[T]) -> borrow T?
```

Use first-class dependent view values:

```text
fn first(items: Span[T]) -> Ref[T]?
fn first_mut(mut items: MutSpan[T]) -> MutRef[T]?
```

Temporary parameter access remains annotation-free/shared or `mut` exclusive.

This yields one coherent distinction:

```text
parameter access       -> temporary checker state
Ref/MutRef/Span/...    -> first-class dependent value
```

## 3. Reference formation

Recommended syntax candidate:

```text
let r = ref value
let m = ref mut value
```

Reasons:

- explicit and searchable;
- no punctuation-only sigil;
- visually parallels `mut` access;
- clearly distinct from copying/moving the target;
- works with arbitrary places (`ref x.field`, `ref mut a[i]`).

Alternative library-looking spelling:

```text
let r = Ref.of(value)
let m = MutRef.of(mut value)
```

is easier for the parser but falsely suggests an ordinary user-callable constructor can manufacture safe dependencies. Prefer dedicated syntax unless implementation/corpus evidence shows a significant downside.

Reference formation should be uncommon in simple code because ordinary parameter/member access can remain temporary and implicit.

## 4. Dependent return contracts

Concrete functions infer dependencies and normally show no syntax:

```text
fn head(items: Span[T]) -> Ref[T]?:
    ...
```

Opaque/protocol declarations may need:

```text
fn head(items: Span[T]) -> Ref[T]? from items

fn choose(a: Str, b: Str, left: Bool) -> Str from a, b
```

Keep `from` as the leading candidate because it names actual source values rather than introducing symbolic lifetime variables.

Do not expose `'a`, `'b` lifetime syntax unless real safe abstractions prove source-set dependencies insufficient.

## 5. Canonical failure/type syntax

### Result

Use only:

```text
Result[T, E]
```

Remove:

```text
T!E
```

Keep postfix `?` for propagation:

```text
let value = parse(text)?
```

Rationale:

- `Result[T, E]` is explicit and recognizable;
- `T!E` saves little space at public boundaries;
- removing it eliminates a major overloaded role for `!`;
- generated code has one canonical signature form.

### Optional

Keep:

```text
T?
```

as the preferred Optional type spelling for now.

It is frequent, compact, and widely understood. The expanded semantic type can still be `Optional[T]` internally/tooling-side.

Do not make both forms equally canonical in source.

### Unit

Use only:

```text
()
```

Remove `Void` as an alias.

Functions returning unit normally omit the return annotation:

```text
fn log(msg: Str):
    ...
```

### Never

Use only:

```text
Never
```

Remove `!` as the type alias.

`Never` appears rarely enough that the named form is preferable to punctuation reuse.

## 6. Logical negation

Once `!` is no longer Result/Never syntax, two coherent choices remain:

```text
!ready
```

or:

```text
not ready
```

Recommendation: keep `!` unless a broader operator review chooses keyword boolean operators (`not`/`and`/`or`) consistently.

Changing only negation to a keyword while retaining symbolic binary logical operators would be less coherent. This is low priority compared with ownership/reference syntax.

## 7. Generic brackets versus indexing

Keep:

```text
List[T]
f[T](x)
items[i]
```

The parser may initially represent postfix brackets as a neutral node and let resolution classify generic application versus indexing.

This is an implementation complexity, not necessarily a user ambiguity. Replacing it with angle brackets creates different parser/recovery issues and substantially more C++/Rust visual noise.

Revisit only if formatter/LSP/partial-program measurements show a real problem.

## 8. Strings and views

Under the dependent-value model:

```text
String      # owning UTF-8 string
Str         # dependent validated UTF-8 view
Span[Byte]  # dependent byte view
```

`Str` should become an ordinary standard-library dependent value built from the same compiler dependency machinery as user-defined views, not a compiler-only stored-view exception.

String literals may continue to produce static `Str` values whose dependency is static/immortal.

Avoid implicit heap allocation from a literal solely due to expected type.

## 9. Mutable and shared spans

Prefer a visibly distinct exclusive type:

```text
Span[T]
MutSpan[T]
```

rather than trying to encode stored exclusivity through:

```text
mut Span[T]
```

Reason: `mut` on a parameter is an access convention, while a `MutSpan[T]` is itself a first-class affine value carrying exclusive access. Reusing the same syntax for both would blur the access/value distinction.

The exact name (`MutSpan` versus `MutableSpan`) is a style choice; `MutSpan` matches the existing `mut` vocabulary and keeps fundamental types short.

## 10. Closures

Current capture lists remain broadly sound:

```text
fn[copy x]
fn[borrow x]
fn[mut x]
fn[owned x]
```

But if `borrow T` disappears from type syntax, consider renaming capture-mode `borrow` to `ref` for vocabulary consistency:

```text
fn[ref x]
fn[mut x]
fn[owned x]
fn[copy x]
```

This is not required semantically. `borrow` is arguably clearer English for a capture mode and avoids conflating a temporary shared capture with the first-class `Ref[T]` value.

Recommendation: keep `borrow` in capture lists unless user testing shows vocabulary confusion.

## 11. Patterns and destructive matching

Current:

```text
match consume(value):
    ...
```

is explicit and remains good.

Do not add a second `move match`/`take match` syntax merely because other ownership syntax evolves.

Normal matching should borrow a named affine scrutinee; destructive matching should be visibly consuming.

## 12. Operators and explicit cost

Keep conventional built-in operators but do not allow arbitrary user-defined operator symbols.

Protocol-backed overloading is acceptable when:

- the operator's semantic family remains conventional;
- hidden allocation is still caught by effect contracts such as `@no_alloc`;
- mutation/consumption is not silently introduced by an operator expected to be value-producing;
- a large affine type can expose explicit consuming/in-place methods for cost-sensitive use.

Do not create separate punctuation for “fast” or “unchecked” arithmetic. Use named operations/policies.

## 13. Attributes/effect contracts

Keep attribute-style verified contracts:

```text
@no_alloc
@no_trap
fn process(...):
    ...
```

This scales better than adding function-header keywords for every effect promise.

The compiler may infer richer effect summaries, but source should expose only contracts that users need to promise or audit.

Avoid generic `effects[...]` syntax until concrete APIs need effect polymorphism.

## 14. Unsafe

Keep block-local:

```text
unsafe:
    ...
```

Do not add unchecked variants of ordinary syntax throughout the language.

Unsafe operations themselves should be explicit named primitives/methods where possible so diagnostics can attach structured proof obligations.

## 15. FFI/ABI syntax

FFI should prioritize explicitness over extreme terseness.

Candidate shape:

```text
extern "C" fn memcpy(dst: RawPtr[Byte], src: RawPtr[Byte], len: Int) -> RawPtr[Byte]
```

Exports/layout/alignment can use attributes:

```text
@c_layout
struct Header:
    ...

@export("kero_entry")
extern "C" fn entry(...):
    ...
```

Do not invent a separate FFI type syntax if ordinary fixed-width types, pointers, function pointers, and attributes can express the contract.

## 16. Build/target syntax stays out of source where possible

Freestanding/hosted, linker scripts, target triples, CPU features, output kind, and allocator/platform selection belong primarily in the build/manifest contract.

Source attributes are appropriate only when a declaration itself requires a semantic ABI/layout/section property.

Avoid large target-conditional source grammars.

## 17. Async/concurrency syntax

The existing direction remains plausible:

```text
async fn fetch(...):
    ...

let x = await fetch(...)
async let a = work_a()
async let b = work_b()
```

Do not redesign this until the new dependency/access model is tested across suspension. The key requirement is semantic: dependent views may not silently cross suspension/task boundaries unless their ownership/Send/Sync contracts permit it.

## 18. Syntax to actively remove from the current preview

Recommended removals before stabilization:

```text
Void                 # use ()
! as Never           # use Never
T!E                   # use Result[T, E]
borrow T return/type  # use Ref[T]/MutRef[T] dependent values
```

Also remove documentation/examples that imply only compiler-known `Str`/`Span` values may be stored as views once generalized dependent values land.

## 19. Syntax experiments to measure rather than decide immediately

Build small corpus variants for:

1. `ref x` / `ref mut x` versus `Ref.of(...)` / `MutRef.of(...)`;
2. mutable call-site marker (`f(mut x)`) versus declaration-only `mut`;
3. `MutRef`/`MutSpan` versus `MutableRef`/`MutableSpan` naming;
4. `from a, b` versus a bracketed dependency syntax for opaque signatures;
5. capture `[borrow x]` versus `[ref x]`;
6. symbolic versus keyword boolean operators if broader syntax readability is reconsidered.

Evaluate:

- human scan/review errors;
- agent generation compile rate;
- agent repair success after diagnostics;
- formatter stability;
- parser recovery on incomplete edits;
- visual density in realistic systems/application code.

## Recommended candidate style

A representative future Kero program should look roughly like:

```text
@no_alloc
@no_trap
fn normalize(mut samples: MutSpan[F32]) -> Result[Stats, NormalizeError]:
    if samples.len == 0:
        return Err(NormalizeError.Empty)

    let peak = find_peak(samples.span())
    if peak == 0.0:
        return Ok(Stats { peak: 0.0 })

    for i in 0..samples.len:
        samples[i] /= peak

    Ok(Stats { peak })

fn choose_label(a: Str, b: Str, use_a: Bool) -> Str:
    if use_a:
        a
    else:
        b

fn first[T](items: Span[T]) -> Ref[T]?:
    if items.len == 0:
        None
    else:
        Some(ref items[0])
```

The exact reference-formation spelling is provisional, but the important properties are visible:

- ordinary reads are quiet;
- mutation is explicit at declaration boundaries;
- ownership transfer is explicit when ambiguous;
- failure is a named type, not punctuation soup;
- borrowed results are composable ordinary types;
- allocation/trap guarantees are machine-checkable;
- no lifetime variables appear in routine code.
