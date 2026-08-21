# Kero lexical grammar and concrete syntax

Status: normative for general-program-v0 tokenization, parsing, and recovery.
Static and dynamic semantics live in `docs/spec/`. This document also retains a
clearly marked **prototype-superset catalog** for syntax being removed or
deferred; those productions are migration input, not valid general-program-v0
source. Parser acceptance alone never promotes a catalog form into the language.
If prose, profile availability, and a production disagree, the mismatch is a
specification defect rather than parser license to guess.

The notation is EBNF: quoted text is literal, `A B` is sequence, `A | B` is a
choice, `[A]` is optional, `{A}` repeats zero or more times, and `(A)` groups.
UPPERCASE names are lexer tokens or virtual layout tokens. Lowercase names are
parser productions. Whitespace is omitted except where layout is explicit.

## Source and lexical model

A source file is UTF-8. A byte-order mark is rejected. Line endings are LF or
CRLF and normalize to one logical newline while retaining original byte spans.
NUL and malformed UTF-8 are lexical errors. Identifiers use Unicode XID_Start
and XID_Continue plus `_`; keywords are recognized only after a complete
identifier is scanned. Unicode normalization is not implicit: two differently
encoded identifiers are distinct and tooling warns when NFC normalization
would collide.

```ebnf
source_file   = { NEWLINE }, { item, { NEWLINE } }, EOF ;

identifier    = IDENT ;
type_name     = IDENT ;
value_name    = IDENT ;
module_name   = IDENT, { ".", IDENT } ;

line_comment  = "#", comment_text ;
doc_comment   = "##", comment_text ;
```

`##` is recognized before `#`. Comments run to the physical line ending and do
not consume `NEWLINE`. A comment-only or blank physical line never changes the
indentation stack. Nested block comments do not exist in v0.

The general-program-v0 reserved words are:

```text
as assert borrow break const consume continue debug_assert defer else enum
extend false fn for from if import in is let match mut owned protocol pub
return Self self static struct test true type unsafe var where while
```

The current prototype also recognizes the following deferred spellings in its
parser catalog. They are not general-program-v0 keywords or portable syntax;
the parser rejects every form that uses them with the stable feature-
unavailable diagnostic `P1012` before semantic analysis, and a later language
profile may reserve them or return them to identifier use:

```text
async await blocking catch comptime dyn errdefer export extern nobreak
nosuspend region try using with
```

`Ok`, `Err`, and `Some` are ordinary prelude variant names, not keywords.
`copy` is a context keyword only inside a closure capture list; elsewhere it
remains available as an identifier (for example, in a method named `copy`).

### Production availability

The EBNF below preserves the parser catalog for recovery and tooling. The
parser classifies catalog forms into tree nodes, then the general-program-v0
profile gate rejects every production in the following table with `P1012`
before name or type checking. These forms have no portable
semantics and may change or disappear without migration:

| Catalog form | Status |
|---|---|
| `async_let_stmt`, `await_expression`, async callable/test modifiers, `async_with_stmt` | later concurrency profile |
| callable/test `blocking`, `nosuspend_stmt` | later concurrency profile |
| `capability_clause`, call overrides, `with_stmt`, reserved source `alloc` provider | deferred; dependencies are ordinary parameters in v0 |
| `region_stmt` | deferred allocation domain; compiler-internal borrow scopes remain |
| `errdefer` branch of `defer_stmt` | removed from v0; use `defer`, `Drop`, or explicit control flow |
| `nobreak` loop clauses | removed from v0; use ordinary control flow |
| `comptime_stmt` | deferred; const expressions and const generics remain |
| associated `type` branches of `protocol_member` and `extension_member` | deferred static-abstraction extension; use protocol type parameters in v0 |
| `dyn_type` | later dynamic-dispatch profile |
| `foreign_decl`, `export_decl` | provider/FFI profile, not portable v0 source |
| `try_expression` | provider implementation concern; never portable Kero source |

All other reachable productions form the general-program-v0 syntax unless a
normative specification narrows them further. The conformance manifest must
record a case's language profile so prototype-superset coverage cannot be
reported as general-program-v0 coverage.

### Literals

```ebnf
literal       = integer_literal | float_literal | string_literal
              | rune_literal | byte_literal | "true" | "false" ;

integer_literal = INT_LITERAL ;
float_literal   = FLOAT_LITERAL ;
string_literal  = STRING_LITERAL | RAW_STRING_LITERAL
                | MULTILINE_STRING_LITERAL | FORMAT_STRING_LITERAL ;
rune_literal    = RUNE_LITERAL ;
byte_literal    = BYTE_LITERAL ;
```

Numeric suffixes are part of the literal token. Radix prefixes and separators
follow `docs/spec/syntax.md`; separators must occur between digits and cannot be
repeated. `r"…"`, `'…'`, `b'…'`, ordinary strings, triple strings, and `f"…"`
are recognized before identifier tokenization. Interpolation contents are
lexed as nested expression token streams with balanced delimiters; format
specifiers remain literal-token payload for the formatter and later checker.

## Layout and logical lines

The lexer maintains a delimiter-depth counter and a stack of indentation
columns beginning with zero. Tabs advance to the next multiple of eight only
for diagnosing input; canonical output uses four spaces. Mixing tabs and spaces
in one indentation prefix is an error. Two prefixes that reach the same column
with different bytes are an ambiguity error until formatted.

At delimiter depth zero, a physical newline normally emits `NEWLINE`. Inside a
delimiter it is normally suppressed for expression continuation, except when
the preceding colon introduces a suite. Before the first significant token of
the next logical line, increased indentation emits `INDENT`; decreased
indentation emits one or more `DEDENT` tokens and must land exactly on a prior
stack entry.

A physical newline is suppressed when:

1. `(`, `[`, or `{` is open, except when the preceding `:` is the suite
   introducer for the current construct; suite-introducing colons always emit
   `NEWLINE`/`INDENT`, even inside delimiters;
2. the previous significant token requires a following operand or item
   (`OPERATOR`, `,`, `=`, `=>`, `->`, or a keyword whose production is
   incomplete). A non-suite colon is included only when its enclosing
   production explicitly requires continuation; a suite-introducing colon
   always ends the header. A comma at delimiter depth zero continues only onto
   a more indented line; this keeps a trailing import comma from swallowing
   the next
   top-level declaration; or
3. the next nonblank line is more indented and begins with `.` or `?.`.

Rule 3 forms one postfix chain. Every continuation line uses the same
indentation column, and no blank or comment-only line may separate the base
from its first continuation. Mere indentation never suppresses a newline.
There is no backslash continuation and no semicolon token.

```ebnf
suite         = NEWLINE, INDENT, block_item, { NEWLINE, block_item },
                [ NEWLINE ], DEDENT ;
block_item    = statement | expression ;
```

An empty source-level suite is invalid. A semantic empty block, when required
by generated code, is represented explicitly by `()`.

## Names, paths, and attributes

```ebnf
path          = identifier, { ".", identifier } ;
attribute     = "@", identifier,
                [ "[", generic_argument,
                  { ",", generic_argument }, [ "," ], "]" ], NEWLINE ;
attributes    = { attribute } ;
visibility    = [ "pub" ] ;

loop_label    = "@", identifier ;
```

An `@name` immediately followed on the same logical line by `for` or `while` is
a loop label. Other `@name` forms must occur on their own logical line directly
before a declaration and are attributes. Attributes cannot attach to arbitrary
expressions or statements.

## Top-level items

```ebnf
item          = import_item | from_import_item | declaration ;

import_item   = "import", module_name ;
from_import_item
              = "from", module_name, "import", import_name,
                { ",", import_name }, [ "," ] ;
import_name   = identifier, [ "as", identifier ] ;

declaration   = attributes, visibility,
                ( function_decl | struct_decl | enum_decl | protocol_decl
                | extension_decl | type_alias | const_decl | static_decl
                | foreign_decl | export_decl | test_decl ) ;
```

Imports precede non-import items in canonical source. Wildcard and relative
imports are not grammar forms. Top-level executable statements are invalid.

## Bindings and stored declarations

```ebnf
let_stmt      = "let", irrefutable_pattern, [ ":", type ], "=", expression ;
let_else_stmt  = "let", pattern, [ ":", type ], "=", expression,
                 "else", ":", suite ;
var_stmt      = "var", irrefutable_pattern, [ ":", type ], "=", expression ;
async_let_stmt = "async", "let", irrefutable_pattern, [ ":", type ],
                 "=", expression ;
const_decl    = "const", identifier, ":", type, "=", expression ;
static_decl   = "static", identifier, ":", type, "=", expression ;
type_alias    = "type", type_name, [ generic_params ], "=", type ;
```

There is no declaration without an initializer and no comma-separated binding
statement. Whether a pattern is irrefutable is checked after name resolution.

## Functions, methods, closures, and tests

```ebnf
function_decl = "fn", function_name, [ generic_params ], parameter_clause,
                [ "async" ], [ "blocking" ], [ "->", type ], [ capability_clause ],
                [ where_clause ], ":", suite ;

function_name = identifier | type_path, ".", identifier ;
type_path     = identifier, [ generic_args ], { ".", identifier, [ generic_args ] } ;

parameter_clause
              = "(", [ parameter, { ",", parameter }, [ "," ] ], ")" ;
parameter     = parameter_pattern, ":", type,
                [ "=", expression ]
              | "self", [ ":", ( "mut" | "owned" ) ] ;
parameter_pattern = identifier | tuple_pattern | struct_pattern | "_" ;

capability_clause
              = "using", capability, { ",", capability } ;
capability    = identifier, ":", type ;

where_clause  = "where", constraint, { ",", constraint }, [ "," ] ;
constraint    = type, ":", type_path, { "+", type_path } ;

closure       = "fn", [ capture_list ], [ generic_params ],
                closure_parameter_clause, [ "async" ], [ "blocking" ],
                [ "->", type ], [ capability_clause ],
                ( "=>", expression | ":", suite ) ;
closure_parameter_clause
              = "(", [ closure_parameter,
                        { ",", closure_parameter }, [ "," ] ], ")" ;
closure_parameter
              = [ prefix_ownership ], identifier, [ ":", type ] ;
prefix_ownership = "borrow" | "mut" | "owned" ;
capture_list  = "[", [ capture, { ",", capture }, [ "," ] ], "]" ;
capture       = ( "copy" | "borrow" | "owned" | "mut" ), identifier ;

test_decl     = "test", STRING_LITERAL, [ "async" ], [ "blocking" ],
                [ "->", type ],
                [ capability_clause ], ":", suite ;
```

Header elements have exactly the order shown in the prototype catalog. A
multiline header continues only under the logical-line rules. General-program
v0 permits the parameter/result/constraint parts but rejects the catalog's
`async`, `blocking`, and capability suffixes. Parameter ownership is written
once inside the type after `:` (`value: owned T`); the type production already
owns that marker. Closure parameters have a separate grammar because their
types may be omitted when contextual typing can supply them.
An ownership marker may appear before an inferred parameter (`mut item`) or
inside a typed parameter (`item: owned T`), but not both; an unmarked
parameter is borrowed by default. `copy` is a capture mode, not a parameter
ownership marker.

A completed call followed immediately by `fn` parses as a trailing-closure
candidate:

```ebnf
trailing_closure = closure ;
```

Type checking confirms that the selected callable has a final callable
parameter. The parser does not perform signature lookup.

## Aggregate and protocol declarations

```ebnf
struct_decl   = "struct", type_name, [ generic_params ], ":", struct_suite ;
struct_suite  = NEWLINE, INDENT, struct_member,
                { NEWLINE, struct_member }, [ NEWLINE ], DEDENT ;
struct_member = attributes, visibility, identifier, ":", type,
                [ "=", expression ] ;

enum_decl     = "enum", type_name, [ generic_params ], ":", enum_suite ;
enum_suite    = NEWLINE, INDENT, enum_variant,
                { NEWLINE, enum_variant }, [ NEWLINE ], DEDENT ;
enum_variant  = identifier,
                [ "(", [ variant_field, { ",", variant_field }, [ "," ] ], ")" ] ;
variant_field = [ identifier, ":" ], type ;

protocol_decl = [ "unsafe" ], "protocol", type_name, [ generic_params ],
                [ ":", type_path, { ",", type_path } ],
                [ ":", protocol_suite ] ;
protocol_suite
              = NEWLINE, INDENT, protocol_member,
                { NEWLINE, protocol_member }, [ NEWLINE ], DEDENT ;
protocol_member
              = attributes, "fn", identifier, [ generic_params ],
                parameter_clause, [ "async" ], [ "blocking" ], [ "->", type ],
                [ capability_clause ], [ where_clause ], [ ":", suite ]
              | "type", identifier, [ ":", type_path, { "+", type_path } ] ;

extension_decl
              = [ "unsafe" ], "extend", type, [ ":", type_path ], [ where_clause ],
                [ ":", extension_suite ] ;
extension_suite
              = NEWLINE, INDENT, extension_member,
                { NEWLINE, extension_member }, [ NEWLINE ], DEDENT ;
extension_member
              = attributes, visibility, function_decl
              | "type", identifier, "=", type ;

generic_params = "[", generic_param, { ",", generic_param }, [ "," ], "]" ;
generic_param = identifier, [ ":", type_path, { "+", type_path } ]
              | "const", identifier, ":", type ;
generic_args  = "[", generic_argument,
                { ",", generic_argument }, [ "," ], "]" ;
generic_argument = type | expression ;
```

Protocol members without a suite are requirements. A protocol may omit its
suite when it is a marker or inherits all of its requirements. An extension
may likewise omit its suite for a conformance with no new members; semantic
checking still requires either a protocol list or a method suite, and rejects
a bare `extend Type`. The prototype catalog accepts associated type
requirements/bindings, but general-program v0 rejects those branches and uses
ordinary protocol type parameters instead. Extension suites otherwise accept
functions and compiler-recognized attributes. An `unsafe extend` declaration
marks an explicit unsafe protocol-conformance promise when structural
derivation is unavailable; a compiler-derived conformance does not need the
modifier when the protocol defines such a derivation rule. `Send`/`Sync`
derivation belongs to the later concurrency profile. Other
declaration shapes receive a local syntax diagnostic.

The adjacent optional colon clauses in `protocol_decl` and `extension_decl`
use deterministic one-token lookahead: after `protocol`/`extend` headers, a
colon followed by `NEWLINE` begins the declaration suite; a colon followed by
an identifier begins an inheritance or conformance list, which may then be
followed by a second colon and suite. The parser must not choose by
backtracking or name lookup. Stored struct fields and enum payloads are owning
by default; semantic checking rejects `borrow`, `mut`, and redundant `owned`
qualifiers at those positions.

## Deferred foreign declarations and exports

```ebnf
foreign_decl  = "extern", STRING_LITERAL, "fn", identifier,
                [ generic_params ], parameter_clause, [ "async" ], [ "blocking" ],
                [ "->", type ], [ capability_clause ] ;

export_decl   = "export", STRING_LITERAL, "fn", identifier,
                parameter_clause, [ "->", type ], ":", suite ;
```

These are prototype-superset productions for a later provider/FFI profile.
General-program-v0 source rejects both declarations. Provider shims may use
Mojo, C, or generated adapter input, but their syntax is not portable Kero.

## Types

```ebnf
type          = result_type ;
result_type   = optional_type, [ "!", result_type ] ;
optional_type = owned_type, { "?" } ;
owned_type    = [ ownership ], atomic_type ;
ownership     = "borrow" | "mut" | "owned" ;

atomic_type   = "!" | "()" | "Self"
              | type_path
              | tuple_type
              | array_type
              | function_type
              | dyn_type
              | "(", type, ")" ;

tuple_type    = "(", type, ",", [ type, { ",", type }, [ "," ] ], ")" ;
array_type    = "[", type, ";", expression, "]" ;
function_type = [ "extern", STRING_LITERAL ], "fn", [ generic_params ],
                parameter_type_clause,
                [ "async" ], [ "blocking" ], [ "->", type ],
                [ capability_clause ] ;
parameter_type_clause
              = "(", [ type, { ",", type }, [ "," ] ], ")" ;
dyn_type      = "dyn", type_path ;
```

`T!E` is right-associative in the grammar but nested error results should be
parenthesized for readability. Postfix `?` applies to the complete ownership-
modified type to its left. Fixed arrays always use `[T; N]`; borrowed views and
owned dynamic buffers use the named `Span[T]` and `List[T]` types instead of a
bare bracket type. `dyn_type`, async/blocking function effects, capability
clauses, and foreign function types are prototype-superset forms unavailable in
general-program v0.

## Statements and control flow

```ebnf
statement     = let_stmt | let_else_stmt | var_stmt | async_let_stmt
              | assignment | defer_stmt | return_stmt
              | break_stmt | continue_stmt | for_stmt | while_stmt
              | region_stmt | unsafe_stmt | with_stmt | async_with_stmt
              | nosuspend_stmt
              | assert_stmt | comptime_stmt ;

assignment    = place, assignment_op, expression ;
assignment_op = "=" | "+=" | "-=" | "*=" | "/=" | "%=" ;
place         = postfix_expression ;

defer_stmt    = ( "defer" | "errdefer" ), expression ;
return_stmt   = "return", [ expression ] ;
break_stmt    = "break", [ loop_label ] ;
continue_stmt = "continue", [ loop_label ] ;

for_stmt      = [ loop_label ], "for", pattern, "in", expression,
                ":", suite, [ NEWLINE, "nobreak", ":", suite ] ;
while_stmt    = [ loop_label ], "while", expression,
                ":", suite, [ NEWLINE, "nobreak", ":", suite ] ;

region_stmt   = "region", identifier, ":", suite ;
unsafe_stmt   = "unsafe", ":", suite ;
with_stmt     = "with", provider_binding, { ",", provider_binding },
                ":", suite ;
provider_binding = identifier, "=", expression ;
async_with_stmt = "async", "with", async_with_operand, "as", identifier,
                  ":", suite ;
async_with_operand = postfix_expression ;
nosuspend_stmt = "nosuspend", ":", suite ;

assert_stmt   = ( "assert" | "debug_assert" ), expression,
                [ ",", expression ] ;
comptime_stmt = "comptime", ( if_expression | for_stmt | assert_stmt ) ;
```

The parser accepts a general postfix expression as an assignment place; the
place checker rejects calls, optionals, temporaries, and other non-places.
General-program v0 also rejects the catalog-only `async_let`, `errdefer`,
`region`, `with`, `async with`, `nosuspend`, `nobreak`, and `comptime` forms.
`nobreak` aligns with its loop and is consumed by the loop production rather
than parsed as an independent statement. `let_else_stmt` is a refutable
binding form; semantic checking requires its `else` suite to diverge and
places successful bindings in the enclosing scope. `async_let_stmt` requires
an async task expression and starts a structured child. `async_with_stmt` is
reserved for `TaskGroup` scopes; its `as` binding and async epilogue are not a
general context-manager protocol. Its operand is a postfix construction so the
`as` binder cannot be confused with the `as` cast operator. `nosuspend_stmt`
rejects suspension in its suite, including calls whose declared effect may
suspend.

Capability overrides are value bindings and therefore use `=`. They must be
the final argument group in a call; ordinary positional and named arguments
come first. A call may use either ordinary arguments or an override group, and
the formatter keeps the override group visually separate. `async with ... as`
uses a distinct context-enter binding for a structured nursery; it is not a
capability provider and is not generalized to arbitrary context managers.

## Expressions

```ebnf
expression    = coalesce_expression ;
coalesce_expression
              = or_expression, [ "??", coalesce_expression ] ;
or_expression = and_expression, { "||", and_expression } ;
and_expression = comparison_expression, { "&&", comparison_expression } ;
comparison_expression
              = range_expression,
                [ comparison_op, range_expression ] ;
comparison_op = "==" | "!=" | "<" | ">" | "<=" | ">=" | "is" ;
range_expression
              = additive_expression,
                [ ( ".." | "..=" ), additive_expression ] ;
additive_expression
              = multiplicative_expression,
                { ( "+" | "-" ), multiplicative_expression } ;
multiplicative_expression
              = cast_expression,
                { ( "*" | "/" | "%" ), cast_expression } ;
unary_expression
              = ( "-" | "!" ), unary_expression
              | await_expression
              | postfix_expression ;
cast_expression = unary_expression, { "as", type } ;
await_expression
              = "await", await_operand, { "?" } ;
await_operand = primary_expression,
                { call_suffix | bracket_suffix | deref_suffix | member_suffix
                | optional_member_suffix }, [ trailing_closure ] ;

postfix_expression
              = primary_expression, { postfix_part }, [ trailing_closure ] ;
postfix_part  = call_suffix | bracket_suffix | member_suffix
              | deref_suffix | optional_member_suffix | "?" ;
call_suffix   = "(", [ call_arguments ], ")" ;
call_arguments = call_override_clause
               | call_argument, { ",", call_argument }, [ "," ]
               | call_argument, { ",", call_argument }, ",",
                 call_override_clause ;
call_argument = [ identifier, ":" ], expression ;
call_override_clause
              = "using", capability_override,
                { ",", capability_override }, [ "," ] ;
capability_override = identifier, "=", expression ;
bracket_suffix = "[", generic_argument,
                 { ",", generic_argument }, [ "," ], "]" ;
deref_suffix   = "[", "]" ;
member_suffix = ".", identifier ;
optional_member_suffix = "?.", identifier ;

primary_expression
              = literal | path | tuple_expression | list_expression
              | struct_expression | if_expression | if_let_expression
              | match_expression | closure | try_expression
              | consume_expression
              | "(", expression, ")" ;
consume_expression
              = "consume", "(", place, ")" ;
```

Comparison and range productions deliberately allow at most one operator.
Chained comparisons and chained ranges are syntax errors with a fix suggesting
`&&` or parentheses. Assignment is statement-only in v0 and is not an
expression operand. Chained forms such as `a = b = c` are rejected; use two
statements when sequencing updates is intended. Every left side must be a
valid mutable place, and an assignment statement has type `()`. Compound
assignment evaluates the destination place once, evaluates the right side
once, applies the matching arithmetic protocol, and writes the result once.

`cast_expression` gives the safe `as` cast a fixed position between unary
operators and multiplication. Cast targets are complete types (including
`?`/`!` suffixes), so `value as T?` has an optional target while
`(value as T)?` propagates the cast result. Static semantics applies the
closed safe-cast relation in `docs/spec/syntax.md`; potentially lossy
conversions use `.cast()` or `.try_cast()`.

`consume` is a consuming expression with an explicit place operand:
`consume(value)`. Because it is a primary expression, a consuming transfer may
be followed by ordinary member/call suffixes, as in
`consume(node).into_inner()`. The place checker still rejects temporaries,
calls, and other non-places inside the parentheses.

`await` has its own catalog production so a later concurrency profile can
preserve propagation order: `await task?` would mean `(await task)?`. It is not
a general-program-v0 expression.

### Bracket application

Non-empty postfix `[...]` always parses as one neutral bracket-application
syntax node. Name and type resolution classify it as compile-time arguments on
a generic declaration or runtime indexing on a value. This is necessary because
`f[T]()` and `items[i]` have the same token shape once const generic arguments
are allowed. Empty postfix `[]` is a dereference of `Box[T]` only in v0; it is
not indexing and cannot be overloaded. `Shared`, `Weak`, `RawPtr`, and `dyn`
values must use their explicit access operations.
Zero valid classifications is an invalid-application error; multiple valid
classifications is an ambiguity error requiring qualification or an
intermediate typed binding. The lossless tree, recovery, and formatter preserve
the neutral node and therefore never consult a symbol table.

## Primary expression forms

```ebnf
tuple_expression
              = "()" | "(", expression, ",",
                [ expression, { ",", expression }, [ "," ] ], ")" ;
list_expression
              = "[", [ expression, { ",", expression }, [ "," ] ], "]"
              | "[", expression, ";", expression, "]" ;

struct_expression
              = type_path, "{", [ struct_entry, { ",", struct_entry }, [ "," ] ], "}" ;
struct_entry  = identifier, ":", expression | "..", expression ;

if_expression = "if", expression, ":", suite,
                { NEWLINE, "else", "if", expression, ":", suite },
                [ NEWLINE, "else", ":", suite ] ;
if_let_expression
              = "if", "let", pattern, "=", expression, ":", suite,
                [ NEWLINE, "else", ":", suite ] ;

match_expression
              = "match", expression, ":", NEWLINE, INDENT,
                match_arm, { NEWLINE, match_arm }, [ NEWLINE ], DEDENT ;
match_arm     = pattern, [ "if", expression ], "=>",
                ( expression | suite ) ;

try_expression
              = "try", ":", suite, NEWLINE, "catch", identifier,
                ":", suite ;
```

`try_expression` is retained only as a prototype migration production. It is
not portable Kero syntax, including at foreign boundaries; a provider shim must
translate host exceptions before entering Kero. A struct update `..base` must
be the first entry and may occur once. Every array literal has a fixed inline
array type `[T; N]`; contextual typing never changes it into `List[T]`.
Growable construction uses `List.from(array)`, while an empty list uses
`List[T].new()`. Array literals at primary-expression position cannot be
confused with postfix indexing. The legacy production name `list_expression`
will be renamed when grammar fixture IDs migrate.

## Patterns

```ebnf
pattern       = or_pattern ;
or_pattern    = as_pattern, { "|", as_pattern } ;
as_pattern    = atomic_pattern, [ "as", identifier ] ;
atomic_pattern
              = "_" | literal | identifier | variant_pattern
              | tuple_pattern | struct_pattern | range_pattern
              | "(", pattern, ")" ;

variant_pattern
              = path, [ "(", [ pattern_field, { ",", pattern_field }, [ "," ] ], ")" ] ;
pattern_field = [ identifier, ":" ], pattern ;
tuple_pattern = "(", pattern, ",",
                [ pattern, { ",", pattern }, [ "," ] ], ")" ;
struct_pattern
              = type_path, "{", [ struct_pattern_entry,
                { ",", struct_pattern_entry }, [ "," ] ], "}" ;
struct_pattern_entry
              = identifier, [ ":", pattern ] | ".." ;
range_pattern = literal, ( ".." | "..=" ), literal ;

irrefutable_pattern = pattern ;
```

Name resolution distinguishes a binding identifier from a unit enum variant.
Or-pattern binding agreement, guard ownership, exhaustiveness, refutability,
and destructive matching are semantic checks. List/slice rest patterns are not
grammar forms in v0.

## Parser recovery and diagnostics

Recovery is deterministic and never changes accepted syntax:

1. At top level, synchronize at `NEWLINE` followed by a declaration/import
   starter at indentation zero.
2. In a suite, synchronize at `NEWLINE` at the current indentation or `DEDENT`.
3. In delimited lists, synchronize at `,` or the matching closing delimiter;
   a mismatched closer reports both opener and closer spans.
4. In a match suite, synchronize at `NEWLINE` followed by a token that can
   begin a pattern at the arm indentation.
5. A missing `:` before a suite and missing comma between same-line list items
   receive targeted insertions. The parser does not broadly invent identifiers,
   expressions, delimiters, or indentation.

Every lexical or parse diagnostic has a stable category code, primary byte
span, optional related spans, and at least one recovery action. The first
prototype fixture IDs use `Lxxxx` for lexical/layout errors and `Pxxxx` for
parser errors; exact numbers are assigned with the fixture corpus and then
remain stable. `P1012` denotes a form that is unavailable in the active
source profile (general-program v0); its primary span covers the rejected
form and its recovery names the form to remove.

## Canonical syntax-fixture map

The initial corpus must provide at least one accepted and one rejected case for
each suite below. The listed productions are parser-catalog rule IDs; each
manifest case must additionally declare `general-v0` or
`prototype-superset`. A deferred production counts only toward prototype
parser coverage. During a staged surface migration,
`tests/conformance/manifest.toml` records an explicit `pending_rules` allowlist;
no production may be silently absent.

| Suite | Productions | Required boundaries |
| :-- | :-- | :-- |
| `G-SOURCE-001` | `source_file`, `identifier`, `type_name`, `value_name`, `module_name`, `path` | invalid UTF-8, keyword prefix, normalization collision, empty/blank files |
| `G-COMMENT-001` | `line_comment`, `doc_comment` | `##` priority, comment-only layout lines, EOF comment |
| `G-LITERAL-001` | `literal`, `integer_literal`, `float_literal`, `string_literal`, `rune_literal`, `byte_literal` | radix/separators/suffixes, escapes, multiline indentation, interpolation nesting |
| `G-LAYOUT-001` | `suite`, `block_item` | indent/dedent, blank comments, mixed prefixes, bad dedent, continuation chain, no empty suite |
| `G-ATTR-001` | `attribute`, `attributes`, `visibility`, `loop_label` | attributes versus labels, attachment newline, invalid expression attribute |
| `G-IMPORT-001` | `item`, `import_item`, `from_import_item`, `import_name`, `declaration` | import ordering, aliases, no wildcard/relative import, no top-level execution |
| `G-BIND-001` | `let_stmt`, `let_else_stmt`, `async_let_stmt`, `var_stmt`, `const_decl`, `static_decl`, `type_alias` | required initialization/types, destructuring, refutable outer bindings, one binding per statement |
| `G-FN-001` | `function_decl`, `function_name`, `parameter_clause`, `parameter`, `parameter_pattern`, `capability_clause`, `capability`, `where_clause`, `constraint` | exact header order, receiver forms, defaults, blocking effect, multiline header |
| `G-CLOSURE-001` | `closure`, `closure_parameter_clause`, `closure_parameter`, `capture_list`, `capture`, `trailing_closure` | inferred parameters, ownership markers, capture modes, expression/suite body, candidate recovery |
| `G-TEST-001` | `test_decl` | bare, fallible, async, blocking, capability, header-order errors |
| `G-STRUCT-001` | `struct_decl`, `struct_suite`, `struct_member`, `struct_expression`, `struct_entry` | defaults, visibility, update-first rule, trailing commas, missing fields syntactically accepted |
| `G-ENUM-001` | `enum_decl`, `enum_suite`, `enum_variant`, `variant_field` | unit/tuple/named fields and malformed mixed fields |
| `G-PROTOCOL-001` | `protocol_decl`, `protocol_suite`, `protocol_member`, `extension_decl`, `extension_suite`, `extension_member` | requirements/defaults, unsafe conformance promises, associated type, inheritance, conformance and inherent extension |
| `G-GENERIC-001` | `generic_params`, `generic_param`, `generic_args`, `generic_argument` | type/const parameters, bounds, trailing comma, nested type/expression ambiguity |
| `G-FOREIGN-001` | `foreign_decl`, `export_decl` | ABI literal, body/no-body boundary, syntactically accepted semantic restrictions |
| `G-TYPE-001` | `type`, `result_type`, `optional_type`, `owned_type`, `ownership`, `atomic_type`, `type_path` | `!` positions, optional/result precedence, ownership binding, grouping |
| `G-TYPE-002` | `tuple_type`, `array_type`, `function_type`, `parameter_type_clause`, `dyn_type` | unit/one tuple, view/fixed array, async/capability function, `dyn` |
| `G-STMT-001` | `statement`, `assignment`, `assignment_op`, `place`, `defer_stmt`, `return_stmt`, `break_stmt`, `continue_stmt`, `let_else_stmt`, `async_let_stmt`, `nosuspend_stmt` | statement-only assignment, invalid place deferred to semantics, divergence, task start, and optional values/labels |
| `G-LOOP-001` | `for_stmt`, `while_stmt`, `region_stmt`, `unsafe_stmt`, `with_stmt`, `async_with_stmt`, `async_with_operand`, `nosuspend_stmt`, `provider_binding`, `comptime_stmt`, `assert_stmt` | `nobreak` alignment, region/nursery `as` binding, label placement, provider list, suite recovery, comptime forms |
| `G-EXPR-001` | `expression`, `coalesce_expression`, `or_expression`, `and_expression`, `comparison_expression`, `comparison_op` | assignment excluded from expressions, coalesce/boolean precedence, short circuit, no comparison chains |
| `G-EXPR-002` | `range_expression`, `additive_expression`, `multiplicative_expression`, `cast_expression`, `unary_expression`, `await_expression`, `await_operand`, `consume_expression` | every precedence boundary, safe casts, await/propagation order, consuming postfixes, no range chains |
| `G-POSTFIX-001` | `postfix_expression`, `postfix_part`, `call_suffix`, `call_arguments`, `call_argument`, `call_override_clause`, `capability_override`, `bracket_suffix`, `deref_suffix`, `member_suffix`, `optional_member_suffix` | receiver-first chain, final capability overrides, neutral brackets, dereference, postfix `?` |
| `G-PRIMARY-001` | `primary_expression`, `tuple_expression`, `list_expression` | grouping versus tuple, unit, repeated list, delimiter recovery |
| `G-BRANCH-001` | `if_expression`, `if_let_expression`, `match_expression`, `match_arm`, `try_expression` | else alignment, guard, expression/suite arms, catch alignment, missing colon |
| `G-PATTERN-001` | `pattern`, `or_pattern`, `as_pattern`, `atomic_pattern`, `variant_pattern`, `pattern_field` | binding/variant ambiguity retained, or/as precedence, nested variants |
| `G-PATTERN-002` | `tuple_pattern`, `struct_pattern`, `struct_pattern_entry`, `range_pattern`, `irrefutable_pattern` | one tuple, rest marker, range bounds, refutability deferred to semantics |
| `G-RECOVERY-001` | all declaration and statement starters | top-level, suite, delimiter, match-arm, missing-colon synchronization |
| `G-WHOLE-001` | `source_file` and all profile-reachable productions | general-v0 examples, shuffled declarations, formatter round trips; deferred examples are separate catalog cases |

The corpus structure and manifest are specified in `docs/conformance.md`.
Diagnostic numbers become normative when their first failing fixtures are
reviewed. The manifest validator publishes separate reachable-production
totals per profile: general-program-v0 coverage counts only `general-v0`
cases, and catalog productions count only toward `prototype-superset`
coverage, with any unmigrated production listed explicitly in
`pending_rules`.
