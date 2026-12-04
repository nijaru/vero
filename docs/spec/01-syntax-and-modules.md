# 1. Syntax and Modules

## Lexical structure and layout

Source is UTF-8. Identifiers are case-sensitive ASCII letters, digits, and underscores, not starting with a digit. Capitalization has no lookup meaning; keywords and primitive spellings are reserved.

- **Comments:** `#` line comments only; there are no block comments.
- **Blocks and statements:** Braces delimit blocks; indentation is purely formatting. Newlines or semicolons separate statements. A newline ends a completed expression except when continued by an incomplete trailing binary operator or a leading `|>` pipe stage on the next line.
- **Tail values:** A final expression before `}` without a trailing semicolon yields the block's value; a trailing semicolon discards it subject to `@must_use` and unused-value diagnostics.
- **Formatting invariance:** Whitespace and line-wrapping edits that preserve statement boundaries never change evaluation order, ownership, or destruction timing.
- **Attributes:** Closed `@name` / `@name(...)` attributes precede `pub` when present. Unknown, malformed, duplicate, or misplaced attributes diagnose (including retired `#[...]` syntax). Supported baseline attributes are `@derive(...)` and `@must_use`.

## Operator precedence

From highest to lowest:

1. Postfix calls `f(...)`, field/tuple selection `.name` / `.0`, indexing `a[i]`, propagation `?`
2. Tight prefix `-`, `~`, `deref`, `ref`, `mut`, `move`
3. Multiplicative `*`, `/`, `%`
4. Additive `+`, `-`
5. Shifts `<<`, `>>`
6. Bitwise `&`, `^`, `|`
7. Comparisons `==`, `!=`, `<`, `<=`, `>`, `>=` (non-chaining)
8. Logical `not`
9. Short-circuit `and`
10. Short-circuit `or`
11. Ranges `..`, `..=`
12. Lexical recovery `catch`
13. Explicit-slot pipe `|>`

An ungrouped `catch` after a pipe stage handles that stage's result. To handle
the result of the whole pipeline, group the pipeline before `catch`.

`not a < b and ready` parses as `(not (a < b)) and ready`. Parenthesize `not` inside tighter operators (`a == (not b)`). Record literals in control-flow conditions/scrutinees must be parenthesized when `{` would open the control body.

## Bindings and declarations

- `let name = expr` introduces an immutable binding; `var name = expr` introduces a writable binding.
- Bindings are always initialized; there are no uninitialized locals or mutable module globals.
- Sequential shadowing creates a new binding identity after evaluating the initializer in the previous scope; it does not destroy the shadowed owner early.
- Named functions declare parameter types and any non-`void` result type. An omitted result annotation on a free function, inherent method, or trait requirement declares `void` before body checking (never body-inferred). Trait implementation methods instead inherit omitted signature parts from their trait requirement.
- `void` and `()` denote the same zero-sized `Copy` one-value type (`()` is its value; `return` without an operand returns `()`). `fnptr(void) -> void` takes one argument; `fnptr() -> void` takes none. `never` is the uninhabited type.

```vero
pub struct Packet[T, const N: int] where T: Piece {
    pub data: Array[T, N],
}
pub enum Event[T] { Empty, One(T), Pair(T, T), Named { item: T } }
pub type Ref[origin a, T] = ref[a] T where T: origin a
pub trait Source: Parent where Self: Requirement { ... }
impl[origin d, T] Source for Cursor[origin d, T] where T: Piece { ... }
impl[origin d, T] Cursor[origin d, T] where T: Piece { ... }
pub fn apply[T: Piece](value: T) where T: Other { ... }
pub const CAPACITY: int = 32
```

- `pub` is optional. Struct fields have individual visibility; enum variants and their payloads inherit enum visibility; trait members inherit trait visibility.
- `Self` names the lexical implementing type; `Env` names a closure's concrete environment type.
- Bounds combine with `+`; independent `where` predicates are comma-separated.
- Record construction supplies every field once; `Record { field }` abbreviates `Record { field: field }`. There is no record-update spread in the baseline.
- Tuple/unit structs, associated constants, function overloads, nested named items, and user-defined unsized nominal structs are outside the baseline.

## Modules, imports, and visibility

A canonical directory is **one module**. All participating immediate `.vro` files in that directory share declarations, nominal ownership, and privacy. Subdirectories are separate modules.

- **Build membership:** Ordinary `.vro` files in a module directory participate without a per-file manifest entry. Tests, target-specific sources, and generated files participate only under explicit build selection rules, never merely by appearing in the directory.
- **File splitting:** Moving declarations between `.vro` files in the same directory preserves identity and visibility provided each file keeps its file-local imports. There are no executable top-level initializers or file-order dependencies.

```vero
import std.io
import std.collections.{Map, Set}
import .records.Document as RecordDocument
pub import .records.{Document, Rejected}
import std.{io, io.Output}
import "../text-records/document" as records
```

- Unprefixed paths start at a declared logical root (`std`, a dependency root) or a bound module alias. One leading `.` selects the current module; each extra `.` selects its parent.
- Quoted relative paths select source **directories** relative to the importing module directory (not the working directory and not individual `.vro` files). Their default alias is the final directory name unless `as` supplies one.
- Ordinary `import` is file-local (or block-local inside a block). Module-level `pub import` exports an alias visible throughout the module and to external importers.
- **Root export boundaries:** Within one build-declared source root, cooperating modules may import any directory in that root and its `pub` declarations. Across roots (e.g., external dependencies), access begins strictly at the dependency root's exported declarations and `pub import` routes; unexported internal directories cannot be imported by path.
- Every canonical directory belongs to exactly one build root (after symlink canonicalization). Tools take root mappings from project/build configuration rather than guessing a Git root.
- Module dependency cycles are allowed; pure alias cycles without a canonical declaration diagnose.

## Lookup, method resolution, and prelude

- Lexical lookup selects the nearest binding, then checks its kind; wrong-kind lookup never falls back.
- Origins live in their own namespace (`origin a` in binders/applications, `a` in `ref[a] T`/`mut[a] T`). Runtime names never shadow origins.
- Wildcard imports (`import mod.*`) are permitted but discouraged; explicit bindings beat wildcards and the prelude, and conflicting wildcard candidates diagnose on use.
- **Method call `value.name(args)`:**
  1. Inherent method on the receiver type wins.
  2. Callable field on the receiver (`(value.name)(args)` forces field call).
  3. In-scope trait method (prelude, current module, explicitly/wildcard-imported traits, declared bounds/supertraits). A module alias alone does not activate its traits.
  - Lookup resolves before access/argument checking and never retries after a borrow or type error. Ambiguity requires qualification (`Trait.method(value, ...)`).
- **Public reachability of private types:** Public signatures may expose values of a private nominal type. Callers may infer, carry, and use its public trait/inherent surface without gaining access to its private name, fields, or constructors. Construction checks both canonical constructor visibility and field visibility.

### Shadowable prelude

The fixed prelude exports standard resolved identities:
- **Traits & markers:** `Copy`, `Clone`, `TryClone`, `Drop`, `Sized`, `Uninhabited`, `Send`, `Share`, `Equal`, `Order`, `Hash`, `Debug`, `Display`, `Iterator`, `IntoIterator`, `Lender`
- **Data & containers:** `Option` (`Some`, `None`), `Result` (`Ok`, `Err`), `Array`, `Box`, `List`, `Slice`, `Shared`, `Weak`, `Arc`, `BorrowCell`, `Mutex`, `Atomic`, `Bytes`, `ByteView`, `ByteViewMut`, `Text`, `TextBuilder`, `TextView`, `Utf8Error`, `SliceError`, `NumericError`, `AllocationError`
- **Functions:** `drop`, `replace`, `swap`, `assert`, `print`, `print_to`, `print_or_exit`

Operator traits (`Add`, `Try`, `FromResidual`, `ControlFlow`, `CheckedAdd`, etc.) live in `std.ops`.
