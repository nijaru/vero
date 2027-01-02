# 1. Syntax and Modules

## Lexical structure and layout

Source is UTF-8. Identifiers are case-sensitive ASCII letters, digits, and
underscores. The first character must be a letter or underscore. Reserved
keywords and primitive type spellings cannot name ordinary identifiers.
A lone `_` is a discard, not an identifier. It can repeat in patterns and
in parameter lists of functions, closures and callable types. It introduces
no name for the body, argument labels or dependency clauses. Discarding
a parameter name does not change argument evaluation, passing intent,
borrowing or cleanup. Names such as `_count` are ordinary identifiers.

Contextual keywords (`where`, `from`, `lends`, `value`, `shape`, `read`, `test`, `accessor`, `always`,
`with`, `yield`, `pure`, `via` and `requires`) have special meaning only in their
grammatical positions. For example, `from` introduces a dependency clause
after a return type. In a `from` or `<=` clause, `value` followed by a
parameter name restricts the source to incoming dependencies. In a result
`from` clause, `shape` followed by a parameter name also preserves
[component correspondence](02-ownership-and-borrowing.md#structural-forwarding). Elsewhere
these words can name parameters, fields, bindings and methods.

`#` starts a comment through the end of the line. Braces delimit blocks.
Indentation is formatting.

Integer literals use decimal digits or a `0x`, `0b`, or `0o` prefix
followed by hexadecimal, binary, or octal digits, respectively.
Hexadecimal digits accept either case. Decimal float literals have
digits on both sides of a decimal point, a decimal exponent, or both.
An exponent starts with `e` or `E`, with an optional sign before its
digits, as in `1e-5`. A single `_` may separate adjacent digits within
a digit sequence. An optional suffix names an integer or float scalar
type of the corresponding kind, as in `0u32` or `1.0f32`.

`"..."` is a UTF-8 `Str` literal. `b"..."` is a `view [u8]` literal and
`b'P'` is a `u8` literal whose contents must decode to exactly one byte.
The two view literals use program-long storage. Byte literals allow
unescaped ASCII characters. Escape the closing quote and backslash in
each form.

All three forms accept `\n`, `\r`, `\t`, `\\`, `\"`, `\'`, `\0`, and
`\xHH` (one byte, exactly two hex digits). Text also accepts `\u{...}`
(one to six hex digits for a Unicode scalar, encoded as UTF-8).
Unknown or malformed escapes, unescaped line breaks, and text that
decodes to invalid UTF-8 are source errors.

`f"..."` follows the text literal rules for its literal fragments. `{expr}`
interpolates a Vero expression and `{{` and `}}` insert literal braces.
The scanner consumes each escape before recognizing interpolation
delimiters, so `f"\u{7B}"` produces a literal `{`. Within an interpolation,
the scanner tracks nested braces and consumes string, byte, and character
literals as units. For example, `f"{Record { x: 1 }}"` contains one
expression, and a quoted `}` inside an expression leaves it open.
A lone closing brace or a missing closing delimiter is a source error.
See [text interpolation](07-numerics-and-text.md#bytes-and-validated-utf-8-text)
for evaluation and allocation.

A newline or semicolon separates statements. A newline continues a statement
when the parser still needs part of it, such as an operand after a trailing
operator or a closing delimiter in a parenthesized expression. A newline
before `and` or `or` continues an `if`, `for`, or `requires` head, or
an expression in parentheses. Outside such a context it does not join
statements in a block. A newline before `else` continues a `let ... else`
declaration. Apostrophe-prefixed
identifiers name `for` labels in declarations and labeled transfers.

A function or block-bodied closure must explicitly `return` a non-unit
result on every successful path. A single-expression closure returns its
expression directly. In a block used as an expression, a final expression without a terminating semicolon gives its block that
value, even when `}` is on the next line. A semicolon discards the expression
value subject to unused-value checks. A block without a tail expression has
value `()` on fallthrough. Formatting that preserves tokens and statement
boundaries preserves evaluation order, ownership, and cleanup.

Attributes precede the declaration's visibility modifier if present. The
attribute set is closed. `@derive(...)` requests [structural implementations](05-generics-and-traits.md#closed-structural-derives).
[`@must_use`](04-control-and-errors.md#discarding-values) marks a struct,
enum, function or method, including a trait requirement. [`@repr(C)`](09-representation-and-tooling.md#foreign-interfaces)
selects C layout for an ordinary struct. Unknown, duplicate, malformed and
misplaced attributes are errors.

## Operator precedence

The highest precedence is first.

| Level | Operators and forms |
| --- | --- |
| Postfix | Call `f(...)`, field `.name`, tuple element `.0`, index `[i]`, specialization `f.[T]`, [range projection](07-numerics-and-text.md#slicing) `[a..b]`, propagation `?` |
| Prefix | `-`, `~`, `mut`, `take` |
| Multiplicative | `*`, `/`, `%` |
| Additive | `+`, `-` |
| Shift | `<<`, `>>` |
| Bitwise AND | `&` |
| Bitwise XOR | `^` |
| Bitwise OR | `\|` |
| Range | `..`, `..=` |
| Comparison | `==`, `!=`, `<`, `<=`, `>`, `>=` |
| Logical negation | `not` |
| Short-circuit conjunction | `and` |
| Short-circuit disjunction | `or` |
| Option coalescing | `??` |
| Recovery | `expr catch pat => handler` |

Postfix forms and repeated binary operators at the same level associate
left to right. Prefix operators nest from the right. Comparisons and range
operators require parentheses to combine at their own level.
`not a < b and ready` means `(not (a < b)) and ready`.
Parenthesize a record literal in a control head if its opening brace would
otherwise start the body. Assignment and compound assignment are statements.

The right operand of `??` can be any expression, including an exit such as
`fail .MissingNode`, `return`, `break`, or `continue`. When `return`,
`fail`, or `break` has a payload, it consumes a full expression up to the
enclosing delimiter, control-head boundary, or statement boundary. It runs
only on `None`, under the [equivalent match rules](04-control-and-errors.md#option-coalescing).
A `catch` handler takes a full expression or block after `=>`, like a
match arm. For example, `inspect(bytes) catch _ => 0` supplies a fallback.
Parenthesize the whole recovery expression to apply a following operator
to its result. A nested `catch` needs parentheses or a block boundary.

## Bindings and declarations

`let x = expr` creates an immutable binding. `var x = expr` creates a
mutable binding. Both require an initializer. A local declaration or pattern
cannot reuse a binding visible in the same or an enclosing lexical scope,
including a parameter. A closure starts a fresh callable scope; it may
name its own parameters independently, but cannot redeclare one in its
body. Use assignment or a distinct name for updates. Sibling scopes
can use the same name independently. The module has
no mutable globals or executable top-level initializers.

Both forms accept irrefutable tuple and struct patterns. `var (a, b) = expr`
and `var Point { x, y } = expr` introduce separately mutable bindings.
The initializer is evaluated once. Destructuring uses the
[pattern acquisition rules](04-control-and-errors.md#matching-patterns-and-early-exits).
Copying a `Copy` component needs no `take`. Moving affine components out of
a named place requires `take`, as in `var (a, b) = take halves`. A fresh
initializer such as `var (a, b) = xs.split_at(1)` supplies its parts directly.
Owned bindings register cleanup in pattern order.

| Declaration | Purpose |
| --- | --- |
| `struct`, `view struct`, `enum`, `view enum` | Nominal values and dependent aggregates |
| `type` | Type alias |
| `trait`, `impl` | Interface and implementation |
| `fn`, `const fn` | Function and function eligible for constant evaluation |
| `test "name" { ... }`, `test "name" -> void ! E { ... }` | Private test case in a test build |
| `accessor` | User-defined yielding projection |
| `pure fn`, `pure (T) -> R`, `fn … via action` | [Restrict observable actions](06-callables-and-erasure.md#action-restrictions) |
| `portable fn`, `portable[f64] fn`, `pure portable fn`, `pure portable[f64] fn`, `kernel[gpu] fn`, `kernel[gpu, f64] fn` | [Portable functions and target-profile entry points](08-concurrency-and-compute.md#operational-ceilings) |
| `const` | Constant value |
| `extern "C" fn` | C ABI function declaration |

A named function declares its parameter types. An omitted result type
declares `void` unless inherited from a trait requirement. `void` and
`()` name the same one-value type, whose value is `()`. `never` is
uninhabited. `Self` names the implementing type in a trait or impl.
Independent bounds use `+` within a bound and commas between `where`
predicates.

In a type, postfix `T?` is shorthand for `Option[T]`. Write
`Result[T, E]` for a result value and `Result[T, E]?` for an optional one.
The `!` in a [fallible header](04-control-and-errors.md#result-first-error-handling)
belongs to the declaration, not the type. A function declared
`-> T? ! E` returns `Result[Option[T], E]`.
Adjacent `??` is always one token and is invalid in a type; write
`Option[T?]` for a nested option.
In an expression, postfix `?` is [propagation](04-control-and-errors.md#result-first-error-handling).

`read` marks access intent and `test` introduces a quoted test declaration.
Both are ordinary names elsewhere, including in imports. A
[yielding accessor](02-ownership-and-borrowing.md#yielding-accessors) uses
`accessor` or `accessor always` in its declaration and `yield` in its body.
`with` binds a guaranteed projection. Use `requires` in
[kernel headers](08-concurrency-and-compute.md#direct-gpu-kernels).

A method's first parameter is its receiver. Use `self` to read, `mut self`
to change in place, and `take self` to consume. A receiver confined to
named regions uses `read(r) self` or `mut(r) self`. It can declare both
kinds of access, as in `mut(accounting) read(policy) self`.
A [regional writeback bound](02-ownership-and-borrowing.md#regional-writeback-sources)
follows one region name inside `mut`, as in `mut(content <= value line) self`.

A module function can declare a typed first parameter named `self`.
It must be in the module that declares the receiver's struct or enum.
This is one function with two call forms, not an extension discovered by
searching imports. A plain first parameter, even of the same type, does
not make a function a method.

```vero
struct Counter { n: int }

fn add(mut self: Counter, amount: int) {
    self.n += amount
}

fn main() {
    var counter = Counter { n: 0 }
    counter.add(2)
    add(mut counter, 3)
    assert(counter.n == 5)
}
```

In another module, a public receiver function is available through the
value without importing the function. An ordinary call still needs its
name in scope. The receiver participates in the same visibility,
overlap and ambiguity checks as an inherent method declared in an
`impl`. The latter takes its receiver type from the block and does not
introduce a module function.

Declarations are private to their module by default. `pub` exposes a
declaration through the module's accessible import paths. Fields have
individual visibility. Enum cases and trait members inherit the visibility
of their declaration.

A record literal names every field once; `Record { field }` is short for
`Record { field: field }`. There is no `..base` or `..take base` spread.
A field assignment changes an existing record without requiring its
other fields to be visible. To construct a new record using parts of
another, supply the fields individually under the ordinary
[ownership rules](02-ownership-and-borrowing.md#partial-field-moves-and-readiness),
respecting field visibility, or call a constructor that does so.

A module-level test has a zero-argument body. `test "name" { ... }`
returns `void`. `test "name" -> void ! E { ... }` requires `E: Debug`
and uses the ordinary fallible body rules, including `?` and `fail`.
The frontend checks test bodies with their declaring module's privacy
rules only when testing their package. A test name is a string literal.
Its stable ID is the canonical module identity
paired with the decoded name, so moving it within the module leaves
the ID unchanged. Duplicate names within a module are errors. See
[`vero test`](09-representation-and-tooling.md#test-runner-vero-test).

## Packages and source files

A package is declared by `vero.toml`. Only `package.name` is required.
The name matches `[a-z][a-z0-9_-]*`, starting with an ASCII lowercase
letter and continuing with ASCII lowercase letters, digits, hyphens,
or underscores, with at most 200 bytes so default artifact names fit
within common filesystem component limits.

```toml
[package]
name = "server"
root = "src"          # optional, defaults to "src"; root module is the library facade
entry = "src/main"    # optional executable entry module (omitted for library-only)

[dependencies]
storage = { path = "../storage" }
checksum = { path = "../checksum" }

[ffi]
links = ["z"]         # optional native link libraries
```

Paths in the manifest are relative to its directory. After canonicalization,
`root` must be the manifest's directory or a descendant. `entry` names
`root` itself or a descendant module directory, such as `src` or
`src/main` when the root is `src`. Each dependency key is an import alias
for the package at the given directory. The canonical real path of
`vero.toml` identifies the package. Paths and aliases resolving to the
same manifest share nominal type identities and coherence checks.
Distinct manifests in one build graph may not claim identical or
overlapping canonical source roots. See
[manifest discovery](09-representation-and-tooling.md#project-and-target-selection).

A canonical directory within the source root is one module. Its immediate
ordinary `.vro` files participate automatically and share declarations
and privacy. A stem ending in `_test` participates only when its package
is being tested, including modules imported from within that package.
A package compiled as another package's dependency excludes its test
files and test declarations.
Target-qualified and pre-generated files use `stem.qualifier.vro`
(for example, `io.linux.vro` or `codec.generated.vro`). Dotted stems
participate only when listed in a `files` array in `[build]` (all
targets), `[build.os.<os>]` for the selected OS, `[build.arch.<arch>]`
for the selected architecture, or `[build.target.<os>.<arch>]` for the
selected OS and architecture pair. OS keys are `linux`, `macos`, `windows`,
`freebsd`, `wasi`, and `none` (freestanding). Architecture keys are
`x86_64`, `aarch64`, `wasm32`, and `riscv64`. Unknown keys in
`[build]` or its subtables are manifest errors. The selected lists
are combined and duplicate canonical paths participate once. Every
listed path must resolve within the canonical source root, including
after resolving `..` and symlinks, or the manifest is invalid.
The `_test` rule applies before the qualifier.
A subtree with its own `vero.toml` belongs to a separate package and
is excluded from the parent scan and build list. File order has no
semantic effect.

## Modules, imports, and visibility

```vero
import std.io
import std.collections.{Map, Set}
import .records.Document as RecordDocument
pub import .records.{Document, Rejected}
import "../codec" as codec
```

An unprefixed import starts at a dependency alias, a standard library root,
or an imported module alias. Dependency aliases must be valid identifiers
distinct from built-in roots such as `std`. One leading dot starts at
the current module and each extra dot moves up one directory. A quoted
relative import selects a directory relative to the importing module.
Its default alias is the directory name.

An ordinary top-level import is visible throughout its file, regardless
of declaration order. Inside a block, an import takes effect at its
statement and ends at the close of the block. It can bring a trait’s
methods into scope for just one branch. Both forms add dependencies to
the selected module’s import graph.

Only a module-level import can be `pub`. It makes the exported alias
available to all files in the module and to importers with an accessible
route to it. Moving a declaration to another file in the same module
preserves its identity when its imports follow it.

The build assigns each canonical directory to one source root. Within
that root, code can import participating directories and their public
items. Across roots, imports must enter through the dependency root's
public declarations and re-exports. Relative imports obey the same
boundary. Modules may import each other. Alias cycles without a
canonical declaration are errors.

## Lookup, method resolution, and prelude

Lexical lookup commits to the nearest binding before checking its kind
and accessibility. Explicit bindings beat wildcard imports, which beat
the prelude. Conflicting wildcard candidates are errors at use.

For `value.name(args)`, collect these candidates on the known receiver type:

1. An inherent method on the receiver type.
2. A callable field. `(value.name)(args)` explicitly calls the field.
3. A method of an in-scope trait, including declared bounds and their
   supertraits. A module alias alone brings none of its traits into scope.

Count a declaration reached by multiple paths once. Distinct candidates
are ambiguous, even if their parameter types or access intents differ.
Use `Type.name(value, ...)`, `Trait.name(value, ...)` or
`(value.name)(...)` to select the intended operation. A private inherent
member cannot cause lookup to fall back to another candidate. Generic
calls use only the declared bounds, never methods discovered at
specialization. A dot call infers read or exclusive access, never
a move of a named owner. A qualified call treats the receiver as a written
argument, as in `Finish.finish(take x)` for a consuming method and a
named affine place. Callers may carry
inferred values of private nominal types and use their public interfaces.
Naming and construction still require the relevant visibility.

At a borrowed range parameter, `f(array)` and `f(list)` can supply `[T]`;
`f(mut array)` and `f(mut list)` can supply `mut xs: [T]`. See
[range parameters](02-ownership-and-borrowing.md#range-parameters-and-views).

### Shadowable prelude

- Traits and ordering: `Real`, `Copy`, `Storable`, `Clone`, `TryClone`, `Drop`,
  `Send`, `Share`, `Transfer`, `Zeroable`, `Equal`, `PartialOrder`, `Order`,
  `Ordering`, `Hash`, `Debug`, `Display`, `Diagnostic`, `TextSink`.
- Traversal: `Cursor`, `Control`.
- Values and containers: `Option` (`Some`, `None`), `Result` (`Ok`, `Err`),
  `Array`, `Box`, `List`, `Range`, `Index`, `Mut`, `Map`, `Set`,
  `Arena`, `ArenaVal`, `Pool`, `PoolView`, `Id`, `Table`, `TableSpan`,
  `MutTableSpan`.
- Sharing and tasks: `Shared`, `Weak`, `Arc`, `Mutex`, `Atomic`, `Scope`,
  `TaskHandle`.
- Text and errors: `Bytes`, `Text`, `Str`, `TextBuilder`, `Utf8Error`,
  `SliceError`, `NumericError`, `ParseIntError`, `ParseFloatError`,
  `AllocationError`, `PoolError`, `SpawnError`.
- Functions: `drop`, `replace`, `swap`, `assert`, `trap`, `print`, `text`,
  and the scalar helpers `min` and `max`.

Use the prelude constructors `Some(x)`, `None`, `Ok(x)`, and `Err(e)`
directly in expressions and patterns. Dotted forms such as `.Ok(x)`
require a known contextual type.

See [standard library APIs and conventions](../stdlib/README.md).
