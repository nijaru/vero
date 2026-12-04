# 1. Syntax and Modules

## Lexical structure and layout

Source is UTF-8. Identifiers are case-sensitive ASCII letters, digits, and
underscores. The first character must be a letter or underscore. Keywords and
primitive type spellings are reserved. `#` starts a comment through the end of
the line. Braces delimit blocks. Indentation is formatting.

A newline or semicolon separates statements. A newline continues a statement
when the parser still needs part of it, such as an operand after a trailing
operator or a closing delimiter in a parenthesized expression. A newline
before `else` continues a `let ... else` declaration. Apostrophe-prefixed
identifiers name loop labels in declarations and labeled transfers.

A final expression without a terminating semicolon gives its block that
value, even when `}` is on the next line. A semicolon discards the expression
value subject to unused-value checks. A block without a tail expression has
value `()` on fallthrough. Formatting that preserves tokens and statement
boundaries preserves evaluation order, ownership, and cleanup.

Attributes precede the declaration's visibility modifier if present. The
attribute set is closed. `@derive(...)` requests supported structural
implementations and `@must_use` requires acknowledgment of a value
when it would otherwise be discarded. Unknown, duplicate, malformed, and
misplaced attributes are errors.

## Operator precedence

The highest precedence is first.

| Level | Operators and forms |
| --- | --- |
| Postfix | Call `f(...)`, field `.name`, tuple element `.0`, index `[i]`, propagation `?` |
| Prefix | `-`, `~`, `mut`, `take` |
| Multiplicative | `*`, `/`, `%` |
| Additive | `+`, `-` |
| Shift | `<<`, `>>` |
| Bitwise AND | `&` |
| Bitwise XOR | `^` |
| Bitwise OR | `\|` |
| Comparison | `==`, `!=`, `<`, `<=`, `>`, `>=` |
| Logical negation | `not` |
| Short-circuit conjunction | `and` |
| Short-circuit disjunction | `or` |
| Range | `..`, `..=` |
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
to its result.

## Bindings and declarations

`let x = expr` creates an immutable binding. `var x = expr` creates a
mutable binding. Both require an initializer. A shadowing declaration
evaluates its initializer in the previous scope and creates a new binding.
The shadowed binding keeps its original cleanup position. The module has
no mutable globals or executable top-level initializers.

Both forms accept irrefutable tuple and struct patterns. `var (a, b) = expr`
and `var Point { x, y } = expr` introduce separately mutable bindings.
The initializer is evaluated once. Each binding acquires its part under the
ordinary copy and move rules. The bindings register cleanup in pattern order.

| Declaration | Purpose |
| --- | --- |
| `struct`, `view struct`, `enum` | Nominal values and dependent aggregates |
| `type` | Type alias |
| `trait`, `impl` | Interface and implementation |
| `fn`, `const fn` | Function and function eligible for constant evaluation |
| `test "name" { ... }` | Private test case in a test build |
| `accessor` | User-defined yielding projection |
| `portable fn`, `kernel[profile] fn` | Portable function and target-profile entry point |
| `const` | Constant value |
| `extern "C"` | C ABI declaration |

A named function declares its parameter types. An omitted result type
declares `void` unless inherited from a trait requirement. `void` and
`()` name the same one-value type, whose value is `()`. `never` is
uninhabited. `Self` names the implementing type in a trait or impl.
Independent bounds use `+` within a bound and commas between `where`
predicates.

In a type, postfix `T?` is shorthand for `Option[T]` and `T ! E` denotes
`Result[T, E]`. Postfix `?` binds more tightly than `!`, so `T? ! E` means
`Result[Option[T], E]` and `(T ! E)?` means `Option[Result[T, E]]`.
Adjacent `??` is always one token and is invalid in a type; write
`Option[T?]` for a nested option.
In an expression, postfix `?` is [propagation](04-control-and-errors.md#result-first-error-handling).

The contextual keywords are `accessor` in
[yielding projection declarations](02-ownership-and-borrowing.md#yielding-accessors),
`yield` in accessor bodies, and `requires` in
[kernel headers](08-concurrency-and-compute.md#direct-gpu-kernels).

A method's first parameter is its receiver. Use `self` to read, `mut self`
to change in place, and `take self` to consume. A receiver confined to
named regions uses `read(r) self` or `mut(r) self`. It can declare both
kinds of access, as in `mut(accounting) read(policy) self`.
See [parameter intents and regions](02-ownership-and-borrowing.md).

Declarations are private to their module by default. `pub` exposes a
declaration through the module's accessible import paths. Fields have
individual visibility. Enum cases and trait members inherit the visibility
of their declaration. Record construction supplies each field once,
with `Record { field }` short for `Record { field: field }`.

A module-level `test "name" { ... }` declares a private test case with a
zero-argument `void` body. The ordinary frontend checks the body under
the declaring module's privacy rules in test builds only. A test name
is a string literal. Its stable ID is the canonical module identity
paired with the decoded name, so moving it within the module leaves
the ID unchanged. Duplicate names within a module are errors. See
[`vero test`](09-representation-and-tooling.md#test-runner-vero-test).

## Modules, imports, and visibility

A canonical directory is one module. Participating immediate `.vro` files
share module declarations and privacy. Subdirectories form separate
modules. Ordinary source files participate automatically. Test,
target-specific, and generated inputs follow explicit build selection.
File order has no semantic effect.

```vero
import std.io
import std.collections.{Map, Set}
import .records.Document as RecordDocument
pub import .records.{Document, Rejected}
import "../codec" as codec
```

An unprefixed import starts at a build-declared logical root or an imported
module alias. One leading dot starts at the current module and each extra
dot moves up one directory. A quoted relative import selects a directory
relative to the importing module. Its default alias is the directory name.

An ordinary import is file-local, or block-local inside a block. A
module-level `pub import` makes the exported alias available to all files
in the module and to importers with an accessible route to it. Moving
a declaration to another file in the same module preserves its identity
when its imports follow it.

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

For `value.name(args)`, lookup considers the following in order.

1. An inherent method on the receiver type.
2. A callable field. `(value.name)(args)` explicitly calls the field.
3. A method of an in-scope trait, including declared bounds and their
   supertraits. A module alias alone brings none of its traits into scope.

Resolution commits before visibility, access intent, and argument checks.
An error after selection cannot trigger fallback. Qualification such as
`Trait.name(value, ...)` resolves trait ambiguity. Callers may carry
inferred values of private nominal types and use their public interfaces.
Naming and construction still require the relevant visibility.

At an independently known span parameter, `f(array)` and `f(list)` can
pass a `Span[T]`, and `f(mut array)` and `f(mut list)` can pass a
`MutSpan[T]`. See [call-site span views](02-ownership-and-borrowing.md#call-site-span-views)
for access and dependency rules.

### Shadowable prelude

- Traits and control: `Copy`, `Clone`, `TryClone`, `Drop`, `Each`,
  `Control`, `Send`, `Share`, `Transfer`, `Zeroable`, `Equal`, `Order`, `Hash`,
  `Debug`, `Display`.
- Values and containers: `Option` (`Some`, `None`), `Result` (`Ok`, `Err`),
  `Array`, `Box`, `List`, `Span`, `MutSpan`, `Map`, `Set`, `Arena`,
  `Pool`, `Id`, `Table`, `TableSpan`, `MutTableSpan`.
- Sharing and synchronization: `Shared`, `Weak`, `Arc`, `Mutex`, `Atomic`.
- Text and errors: `Bytes`, `Text`, `Str`, `TextBuilder`, `Utf8Error`,
  `SliceError`, `NumericError`, `AllocationError`.
- Functions: `drop`, `replace`, `swap`, `assert`, `print`, `print_to`,
  `print_or_exit`, and the scalar helpers `min` and `max`.

Use the prelude constructors `Some(x)`, `None`, `Ok(x)`, and `Err(e)`
directly in expressions and patterns. Contextual `.Case` spelling is for
domain enum cases.

See [standard library APIs and conventions](../stdlib.md).
