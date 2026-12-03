# Implemented language subset

**The compiler is partway through the value/reference migration.** The accepted
[value/reference design](core-design.md) includes contracts not yet implemented.
This reference describes current compiler behavior; design acceptance alone does
not establish compiler support.
[Roadmap](roadmap.md) owns replacement order; [conformance](conformance.md) owns exact
qualified source/platform checkpoints. Both the language and its APIs are unstable.

## Topics

- [Source and declarations](#source-and-declarations)
- [Generic declarations and applications](#generic-declarations-and-applications)
- [Types, acquisition, and calls](#types-and-access)
- [Patterns and partial ownership](#patterns-and-partial-ownership)
- [Methods and traits](#trait-methods-and-associated-types)
- [Function values and closures](#function-values)
- [References and function origins](#references-and-function-origins)
- [Expressions, control flow, and errors](#expressions-control-flow-and-errors)
- [Numbers and conversions](#numbers-and-conversions)
- [Standard input and output](#standard-input-and-output)
- [Bytes and builtins](#bytes-and-builtins)
- [Cleanup and execution limits](#cleanup-and-execution-limits)
- [Accepted core work not yet implemented](#accepted-core-work-not-yet-implemented)

For a first program, use the [ownership walkthrough](learn.md). This reference
specifies current behavior; it is not the future design or a compiler-internals guide.

## Source and declarations

Parsing and formatting enforce a source-nesting implementation budget: at most 32
active recursive grammar entries and 32 nodes along a constructed syntax-tree
branch. The two counts differ from delimiter depth. This also bounds flat operator,
suffix and catch chains before recursive checking or tree destruction. Excess reports
T010 rather than changing language meaning; shallow wide programs do not spend
depth per sibling. These guards do not establish arbitrary-stack safety for every
compiler phase.

Source is UTF-8; identifiers use ASCII letters/digits/underscores with no leading
digit. Braces delimit blocks; indentation is formatting. Newlines or semicolons
separate statements. A final expression remains the block result with a trailing
newline; a semicolon discards it subject to must-use checking. A newline after a
binary operator continues its right-hand operand; a new line beginning with an
operator does not continue a completed expression outside a multiline context
such as parentheses or call arguments. Headers permit newlines through types/bounds
to the body. Alias targets
may start on the next line and terminate after their complete target and bounds.
A required block or immediately associated else may start on the next line.

`@derive` and `@must_use` go before a struct or enum declaration, before `pub`
when present. They may appear in either order. `@derive` takes a nonempty
comma-separated list of distinct entries. `Copy` works on structs and enums;
`Debug` works on records and enums whose stored fields already implement it.
`Equal` is recognized but not yet supported. `@must_use` takes no arguments. An
unused expression statement of
a marked nominal type (or an alias of one) is an error; the marker does not propagate
through fields or generic substitution. Other unused inhabited non-void,
non-`never` expression statements report W001. Use `let _ =` to explicitly discard
the result, or bind it for later use.

Unknown, malformed, duplicate, and misplaced attributes diagnose in checking and
formatting. The retired `#[...]` syntax is an error, not a comment. Other `#` forms
still start line comments, so `# #[other]` is a comment.

W002 warns when a let/var declaration with else has an irrefutable pattern under
the definition's public type facts. Known initializer values and later generic
instantiations do not establish irrefutability; uninhabited heads do not warn.
The warning preserves acceptance and checking of the unreachable else, and appears
once per written pattern through loop replay or alternative continuations.
Constant-shadowing diagnostics remain unimplemented with named constants and const
parameters. `if let` and `while let` also report W002 for a proved
irrefutable pattern.

Diagnostics include bounded source excerpts and causal move/loan notes. When a
conflicting loan is directly retained by a local's live value, the checker can
also point to a use that keeps it live, including across a loop backedge. Loops report
an unused source expression once, not once per checker replay. Location labels retain
byte columns; caret padding expands tabs at four-column stops and uses Unicode scalar
cell widths. This display policy does not change byte-based source spans.

`vero inspect SOURCE` uses the same target and project routing as `vero check`.
It checks the full source graph before printing the target module's public
interface, including re-exports. It needs neither `main` nor native tools.
`--decl NAME` selects one declaration or a `Type.method` inherent member;
`Trait.method` selects a trait requirement, not an override. An explicit query
can show private declarations and members in the target module, but following a
re-export does not reveal private dependency declarations, fields, or methods.
File-local import names are not declaration selectors.

The view shows resolved types, checked bounds, and explicit, inherited, and
implicit binders separately. The nominal properties shown are Copy status
(guaranteed, conditional, or not Copy), proven uninhabitation, custom Drop, and
`@must_use`. `--json` exposes the same facts for tools; its shape is not a stable
API artifact. Check errors and selector failures print no interface.

Use `vero inspect FILE --at LINE:COLUMN` to inspect a checked expression rather
than a declaration. The coordinates are one-based; columns count UTF-8 bytes,
as in diagnostic locations. The result gives a half-open source range, the
checked type, and how the expression is acquired. At a call, it shows the
selected target and operand preparation in evaluation order, with parameter
numbers when delivery can occur. A call cancelled by an exiting operand shows
its checked prefix but no delivered call. `--json` gives the same facts without
native tools. This query needs a source file, cannot be combined with `--decl`,
and does not inspect declarations, patterns, or closure capture lists.

`vero fmt SOURCE` formats one parsed file with the ordinary lexer/parser. `--check`
exits 1 on layout changes; `--write` stages and replaces only after successful parsing.
The flags conflict. Formatting does not load imports, check types, or invoke native
tools. It retains comments, literal spelling, explicit semicolons, and expression
newline boundaries; uses four-space indentation/LF; and preserves up to one blank
line at each internal source gap, trimming leading/trailing blank lines. It groups
bitwise/comparison mixtures without reordering expressions. Replacement follows
symlinks to a regular file, preserves permissions, and detects changed contents before
installation, but is not a concurrent-editor lock. No line-width wrapping is promised.

`vero fmt DIRECTORY --check` and `vero fmt DIRECTORY --write` recursively process
regular `.vro` files, including `.test.vro`, in path order. They do not consult
manifests or follow symlinks found in the tree. `--check` lists files that need
formatting; `--write` replaces each valid changed file independently, even if
another file fails to format. A directory requires one of these two flags.

```vero
fn write(input: ByteView) -> Result[void, IoError] { print_view(input) }
fn main() -> Result[i64, IoError] {
    var data = Bytes.new()
    data.push(75) catch _ => {
        return Ok(1)
    }
    write(data.view())?
    Ok(0)
}
```

Free functions and inherent methods require parameter types and default an
omitted result to `void`. Trait implementations can omit parameter types, a
result type, or the method's origin binders. The checked requirement supplies
the omitted parts, with `Self`, associated types, and origins substituted for
the implementation. A bare `self` in a Drop hook inherits `mut Self` and its
usual fresh origin; the result is still `void`. None of these rules infer the
interface from the body or its callers. Written `-> void` and `-> ()` always
declare a void result; function-pointer types require a result annotation.

`let` defaults named bindings to immutable storage; `var` defaults them to writable storage. A `var name` pattern
leaf makes that local writable even in a `let` or match arm. Local type/component/
origin/numeric inference uses initializers, later uses, and declared call contracts
within one body.
A binding keeps one type; conflicting, infinitely recursive, or unresolved component
constraints diagnose. Only numeric literals default. `return` without a value returns
void; `()` is its sole value and also its structural empty-tuple type spelling.
Both denote one zero-sized Copy type, usable in ordinary arguments and generic
containers. `fnptr(void) -> void` takes one value; `fnptr() -> void` takes none.
Diagnostics use `void`; formatting preserves omission and either written spelling.
There is no builtin `Unit` compatibility alias. Sequential shadowing resolves an initializer before creating
the new binding and does not destroy the old owner or release its loans.

Records and enums are nominal. Record fields are private unless individually pub;
exporting the type does not export its representation. Constructors supply all fields
once in any written order, which is also evaluation order. `Record { field }` is
shorthand for `Record { field: field }`: ordinary local lookup and Copy-or-transfer
acquisition apply, including in generic constructors. It introduces no implicit
borrow or ownership repair. Formatting preserves the shorthand. Enums may mix
unit, positional, and named-field cases: `enum Event { Idle, Exit(int), Ready { row: int, count: int } }`.
A named case uses braces, with the same initializer order and shorthand as a
record: `Event.Ready { count: 1, row }`. Its fields inherit enum visibility.
The active payload is destroyed in declaration order, not initializer order.
Public signatures, fields, variant payloads, bounds, and aliases cannot expose
inaccessible nominal identities. Private fields may contain private types.
Declaration order does not affect visibility.

`check`, `build`, and `run` look for the nearest `vero.toml` above the canonical
source target, independent of the working directory. To omit the source target,
set `entry` to a directory or `.vro` file relative to `source-root` and run the
command from within the project. `source-root` is relative to `vero.toml` and
defaults to `"."`. An explicit target replaces the default entry. Use
`--project PATH/vero.toml` to select the project explicitly, including from an
unrelated working directory. A nested
project is a separate boundary; relative imports cannot enter it. With no
project declaration, the commands retain the standalone file-based route.
That route cannot import individual files from a declared project.

With `--source-root ROOT`, `check`, `build`, and `run` select the target directory
(or the containing directory of a `.vro` target) as the entry module. Each reached
module includes its immediate regular `.vro` files, with shared declarations and
privacy but file-local imports. Quoted imports name relative directories within
`ROOT` after canonicalization. There is no required entry filename. This route
supports build-time local source dependencies. In `vero.toml`, `[dependencies]`
entries such as `records = "../records"` map a local import name to a project
folder, relative to the manifest. The dependency must declare a `name` in its
own `vero.toml`; two loaded projects cannot claim the same name. `import records`
(or `import records as rows`) exposes only the public declarations in the
dependency's `source-root` module, not its default entry or internal directories.
If an import reports no selected source files at that root, set
`source-root` to the directory that exports the API, or add a public façade
at the existing root. Changing only `entry` does not change imports.
Aliases for the same project share type identity. A project module can expose a
public declaration from an imported module with `pub import implementation.Row`
or rename it with `pub import implementation.Row as Record`. The module alias
must be imported in the same file; the export is visible throughout the exporting
module and to its callers. This does not change the declaration's identity,
visibility of its fields or methods, or the private module's accessibility.
Group members with `pub import implementation.{Row as Record, parse}`.
Without `pub`, `import implementation.Row` and `import implementation.{Row, parse}`
bind members only in the importing file. The prefix can be a file-local module
alias, a declared dependency name, or a standard module such as `std.text`.
A file-local alias takes precedence over a dependency name. Selecting members
does not bind the module name for use in expressions or types. Standalone sources
can use standard member imports such as `import std.text.Text`. A standard-root
group such as `import std.{text, alloc.AllocationError}` binds `text` and
`AllocationError`, but not `std` or `alloc`. In a directory
module, a grouped relative import can name a child directly, for example
`pub import .index.{Index, parse}`. One leading dot starts at the current
module, and each extra dot moves up one directory. Braces delimit the members,
including for a one-member group. Ungrouped relative dotted paths are not yet
supported; quoted directory imports remain available. `main`
cannot be the export name.
There is no registry or version solver. Projects can declare tests with
`tests = ["tests/parser", "tests/output"]` in `vero.toml`. Each path names a
separate module directory relative to `source-root`. `vero test` runs the declared
modules in order, without arguments and with the manifest directory as their
working directory. Each must have a `main` that exits zero on success. By default
it stops at the first target failure. With `--keep-going`, it reports each target
failure, runs the remaining modules, and prints pass/fail totals. The command
exits nonzero if any target failed. `--filter TEXT` selects declared test paths by
case-sensitive substring, without loading or building unselected source graphs.
The manifest's target directories are still validated, and no match is an error.
`vero test --list` prints the selected paths as declared, one per line in manifest
order, without loading the test sources or invoking the native toolchain.
It accepts `--filter` and `--project`, but not `--keep-going`.
Use `--project` to select the manifest from elsewhere. Declaring a test does not add its files to
the application graph. Files ending in `.test.vro` are included only in the
module selected as a test target, not its imported modules. They share the target
module's private declarations. A library can supply its test `main` in one of
these files; an application with an existing `main` should use a separate test
module. There is no per-function test discovery.

For native macOS and Linux builds, `[source-os]` selects ordinary or test source
files by host OS. For example, `"app/macos.vro" = "macos"` includes that file
only on macOS. Keys are existing `.vro` files relative to `source-root`; filenames
have no platform meaning on their own. A listed path must belong to the declaring
project and cannot traverse symlinks. Unselected files are not parsed, even if
their declarations conflict with selected files. Unlisted files follow ordinary
discovery; the `.test.vro` rule still applies. `check --list-sources` shows the
result. This is host selection, not cross-compilation.

`--source-root` is for source trees
without `vero.toml`; it cannot absorb a declared project. `--source-root` and
`--project` are mutually exclusive.
Use `check --list-sources` to print the actual checked input paths instead of a
count. On-disk paths are canonical; embedded standard sources are shown as
`<std/...>`. When a project declaration was used, the command prints its path
to stderr.

Imports use quoted relative paths and filename-stem aliases, optionally `as name`.
The loader canonicalizes/deduplicates and registers the graph before body checking;
cycles are allowed because imports run no initialization. `import std.text`,
`std.core`, `std.alloc`, `std.bytes`, `std.io`, `std.iter`, `std.num`,
`std.option`, `std.process` and `std.slice` select keyed embedded source,
not package search. The prelude loads core, alloc, option and slice once; explicit
imports reuse those identities. Ordinary filenames or aliases cannot gain the
standard module's trusted primitives. In-memory checking
supports shipped modules; relative imports need a project path. There are no build
scripts, top-level executable initialization, or package discovery.

`type` aliases are transparent: no new identity, conversion, Copy, or cleanup.
They preserve visibility and every declared bound, including phantom/erased arguments.
Recursive alias expansion rejects even through indirection. Constructors and patterns
may use aliases without changing nominal identity. Public aliases obey visibility.
Type expressions and retained bounds are limited to 65,536 expanded nodes before
argument duplication; this is an implementation resource limit.

## Generic declarations and applications

Aliases, records, enums, functions, and supported methods can declare mixed type/origin
binders in written order, with Copy and type/origin-outlives bounds. Nominal field
well-formedness contributes instantiation requirements independent of active variants.
A phantom argument adds no storage or cleanup but still obeys bounds and must resolve.
Function headers require explicit type arguments; local annotations/constructors/
patterns may infer them. `_` requests type inference; `origin _` requests origin inference.
Public/unused applications still validate bounds and privacy. Declared generic
defaults and const parameters belong to the
[accepted design](spec/05-generics-and-traits.md#check-once-generics-inference-and-defaults), not current support.

Each explicit vector belongs to its written declaration: `Type[origin owner].method[T]`
keeps nominal/implementation arguments separate from method arguments. Elided input
origins are inferred, not hidden explicit slots. With no top-level origin arguments,
written arguments supply only the type parameters: `Holder[T]` can infer its origin.
Any top-level origin, including `origin _`, maps the written prefix to the full
declaration-ordered vector; intervening positions cannot be skipped. Nested origins
inside a type argument do not select that mode. Mapping never retries after rejection.

In an expression, brackets on a declaration apply type/origin arguments; brackets
on an ordinary value select one List/Slice element using a native int expression.
A nearer value binding wins even when indexing that value is invalid. Callable fields
and function-pointer locals are values, not generic declarations. Chained indices
are allowed; applying the same declaration twice is not. Type arguments cannot
contain executable blocks or calls.

Calls, constructors, local annotations and named function values infer unwritten
suffix arguments. An absent list, `[]` and explicit `_` holes use the same local
inference: `Holder[]`, `List[]` and `Result[T]` can obtain missing types from their
uses. Unconstrained or erased parameters still must resolve; bounds do not choose a
type. Named interfaces instead supply all required type arguments explicitly.
Omitted origins retain their context rules, including input elision; fields, alias
definitions and implementation heads still name their origins. A local name may
shadow a prelude name, but reserved primitive/builtin names cannot be declarations
or imports.

### Generic functions

```vero
fn identity[T](value: T) -> T { value }
fn reference[T](value: ref T) -> ref T { value }
fn copied[T: Copy](value: ref T) -> T { deref value }
fn discard[T](value: T) -> void {}
fn choose[T](first: bool, left: T, right: T) -> T {
    if first { left } else { right }
}
fn overwrite[T](target: mut T, value: T) -> void { deref target = value }
fn main() -> i64 {
    var data = choose(true, Bytes.new(), Bytes.new())
    overwrite(mut data, Bytes.new())
    discard(data)
    let n: u8 = identity(7)
    i64.from(copied(reference(ref n)))
}
```

`Sized` is an intrinsic layout requirement, written `[T: Sized]` or `where T: Sized`.
There is no universal implicit bound: reference-only and unused type parameters stay
unrestricted. Owned parameters/results, inline fields and List/Result formation
publish their Sized requirements from the whole written interface before body
checking. Transparent aliases preserve these requirements. A body-only need, such
as `swap` through two `mut T` parameters, requires an explicit bound. Copy implies
Sized, not the reverse. Callback value positions place their requirements in the
callback's invocation domain, not the enclosing function's assumptions.
`Slice[T]` is an unsized referent with Sized elements. Reference-only generics can
instantiate T with a slice; owning T positions cannot.

Every declaration is checked under rigid parameters, including unused functions.
Unknown T grants no Copy, arithmetic, equality, or arbitrary members. Acquisition,
receiver adjustment, pattern acquisition, and reachability are frozen at declaration
checking. A generic body's transfer remains a transfer when T later becomes Copy;
an owned opaque T specialized to an exclusive reference does not gain a reborrow.
Specialization does not recheck source or rescue an invalid body/partial match.

In the current whole-value subset, mandatory results can preserve an entire finite
inventory of opaque inputs. Both `fn forward[T](value:T)->T` and a helper returning
two T inputs in a two-field `Pair[T]` must return every supplied affine occurrence:
they cannot project T or destroy and recreate it. Whole values may be reordered;
the interface does not promise their original positions. Records add their stored
occurrences, and variants require only what every possible result case contains.
Each type parameter is checked separately. An initialized mutable whole-value slot
counts once before the call and once on return. Thus
`fn exchange[T](slot:mut T,value:T)->T` preserves both T occurrences across its
result and continuing slot, without promising which goes where. The reference is
not an additional T owner. Shared references and nested reference inventories do
not qualify. A Copy bound needs no such conservation because it excludes custom
Drop and exercisable Exclusive contents.

When a parameter has equal fixed mandatory input and output ports, the checker
also retains joint descriptor facts for complete whole values at that boundary.
Hidden components move together, equal occurrences keep their multiplicity, and
ordinary copies do not separate their choices. This narrower fixed-port case
excludes optional, unbounded, recursive and Copy inventories of that parameter;
preservation alone does not establish it. Within this case, component facts and
current pointee observations share the whole-value selection. Finite canonical
reads, selected replacement, and hidden publication retain those choices rather
than independently merging every possible source and destination. Unbounded and
Element effects remain limited below.

Qualifying calls do not invent hidden descriptor writes or discard pointee observations.
This permits generic product/enum wrapping, unwrapping and repeated forwarding inside
concrete helpers. It is not purity: known wrapper hooks and unrelated effects still
run. Acquisition, retained loans, result checks and later destruction remain unchanged.
Known borrowed components retain declared storage effects even when every opaque T
is preserved. Conservation does not authorize access to a live child's storage.
A `List[T] -> List[T]` helper may discard members, and a `T -> Result[T,E]` helper may
discard its T on an error return, so neither has this preservation promise. A result
with both a mandatory T field and an extra List[T] can still preserve its one T input.

Closed opaque operations can exercise hidden contents only through actual owned Drop
hooks. An occurrence with no transitively owned hook adds no hidden mutation, whether
it is passed whole, stored behind a reference, or occurs inside a List. Plain reference
cleanup never dereferences its referent. Known mutable T slots can still be replaced:
declared storage effects, whole-value suppliers and all real loans remain checked.
This permits hook-free handles to compose through generic pair forwarding, borrowed
replacement and disposal without inventing writes into their borrowed storage.
Known wrapper hooks and independent families remain checked; this is not purity.

A separate disposal rule applies when neither results nor continuing slots
can retain an affine opaque occurrence, including an unbounded input population. For example,
`fn consume[T](left:T,right:T)->void` and `fn consume_pair[T](values:Pair[T])->void`
cannot splice hidden fields between their
original whole values. Their hidden writes are therefore bounded by each captured
occurrence's own reachable graph, even if the body swaps whole values first.
Occurrences with owned hooks still need ready inputs. Possible writes can
invalidate tags and container shape. Loans in surviving slots remain. There is no ready-on-void or
release-on-Drop promise. Unqualified reference inventories and possibly retained affine
outputs do not qualify for this occurrence-isolation rule.

With one owning operand, void result and no declaration-visible reference ports,
complete generic disposal uses the actual type's checked cleanup interfaces.
`fn dispose[T](items:List[T])->void{}` therefore composes with borrowed-Exclusive
lease collections, including generic wrappers with borrowing child hooks and imported
helper calls. The pools keep published backing loans; held getter views still prevent
acquiring the collection. This does not qualify partial `List[T] -> List[T]` survival.

A finite choice also supports `fn choose[T](first:bool,left:T,right:T)->T`.
For affine T, one original whole value survives and the other is destroyed. The
checker keeps each value's hidden fields together and holds the result throughout
the other's checked cleanup. Other parameters must be known Copy and borrow-free;
reference ports and additional owners do not qualify. Imported helper chains,
wrappers, payload swaps and repeated calls preserve subsequent pool reuse without
ending retained backing loans. T may itself be a List: selecting between two whole
lists is not partial survival within one `List[T] -> List[T]` operation.

The same finite bound supports one or two direct T inputs and a two-variant result
with exactly one direct T payload. Examples are `Result[T,i64]`, `Result[i64,T]`, and
`enum Maybe[T]{Kept(T),Empty}`. The other payload, when present, must be known
borrow-free and need no cleanup; it need not be Copy. All other parameters must be
known Copy and borrow-free. One original whole T survives in its payload while every
other original receives complete checked destruction, or all originals are destroyed
before the absent variant returns. With two inputs, both complete disposal orders are
checked; the public interface does not promise a private order. For example:

```vero
fn choose[T](keep:bool,first:bool,left:T,right:T)->Result[T,i64]{
    if keep{Ok(if first{left}else{right})}else{Err(0)}
}
```

A concrete Copy input supplies an acquired copy, not ownership of the caller's original.
An empty List or an inner inactive variant is still a possible whole T; missing
reference leaves never establish the outer result tag. Imported and repeated helpers,
wrapped leases, both disposal orders, and optional whole collections have native coverage,
including mirrored payloads, nominal result hooks and pool reuse in a borrowed absent
arm. Retained leases, outside shared copies and republished backing loans still prevent
conflicting access. Both inputs require ready acquisition even with a literal false
control; the private body and caller bool do not select the caller's effect summary.

One direct owned T input may also return this optional payload beneath nested record
shells, so extracting a literal wrapper construction into a helper preserves cleanup:

```vero
struct MaybeBox[T]{value:Result[T,i64]}
fn pack[T](keep:bool,value:T)->MaybeBox[T]{
    if keep{MaybeBox{value:Ok(value)}}else{MaybeBox{value:Err(0)}}
}
```

Each record shell must have no own Drop hook and exactly one field leading to the
optional T payload; sibling fields must be Copy and borrow-free. The sum and control restrictions above still
apply. The checker retains or destroys the entire T, including a whole lease List,
without selecting a fate from the private body or a literal bool. Affine errors such
as `enum Unavailable{Empty}` qualify without adding Copy: `Pool.new(T)->Pool[T]`,
with `Pool[T]{free:Result[T,Unavailable]}`, preserves the same whole-T cleanup as
inline construction. This constructor route alone does not qualify outer-pool checkout;
borrowed-slot/result composition has a separate bound below. Concrete lease collections
drawn from possibly empty backing pools also support forwarding and complete disposal
before checkout resumes. Retained wrappers or lease collections and published backing
loans still prevent conflicting access. Multiple owned inputs, alternates with borrowing
or cleanup, and shell hooks do not qualify for this constructor route; it does not
extend the optional-input or continuing-slot cases below.

Hook-free owned sums and record products also compose when their alternatives
contain different numbers of opaque owners. The general finite case supports two
coexistent owners; three direct owned inputs of the same generic type also support
up to three coexistent results in hook-free shells. For example:

```vero
struct Diagnostic{code:i64}
struct Rejected[origin diag,T]{item:T,state:T,diagnostic:ref[diag] Diagnostic}
fn attempt[origin diag,T](good:bool,diagnostic:ref[diag] Diagnostic,item:T,state:T)->Result[T,Rejected[origin diag,T]]{
    if good{let _=state;Ok(item)}else{Err(Rejected{item,state,diagnostic})}
}
fn recover[origin diag,T](input:Result[T,Rejected[origin diag,T]])->T{
    input catch Rejected{item,state,diagnostic}=>{let _=state;let _=diagnostic.code;item}
}
```

The public result permits either original T on success and both originals in either
position on refusal. Recovery retains one present whole T and destroys the others;
it does not promise which original survives. Source and result alternatives stay
separate: three written T paths in this result represent at most two simultaneous
owners. Distinct rigid type parameters remain distinct even when instantiated with
the same resource type. Closed plain metadata—scalars and cleanup-free, borrow-free
record/sum combinations of them—adds no owner.

Shared references to this metadata also add no owner, including fields in input
and result envelopes. They use ordinary declared origins and reference suppliers,
not the opaque T suppliers. An unrefined outcome above retains the diagnostic loan;
after recovery the diagnostic may be mutated while the returned T lives, unless T
or another holder independently retains it. A copied diagnostic view can outlive
the carrier without borrowing the carrier's descriptor storage. A relay of
`Result[T,ref[diag] Diagnostic]` preserves the same distinction even when its incoming
alternative contains no diagnostic.

Builtin `ByteView` and `TextView` values also contribute no opaque owner, while
retaining their actual backing loans. Metadata records/sums can contain these views
and further Shared references to the same closed metadata. An affine diagnostic
record with a borrowed message can accompany the rejected Ts by value or through
`ref[slot] Diagnostic[origin data]`; no nominal Copy promise is needed. Copying its stored
message preserves the message's data origin, not a loan of the diagnostic's slot.
The copy can outlive the diagnostic and any intermediate Shared descriptor slots,
including when read through an optional metadata field.

Recovery or complete disposal ends only the invocation/carrier's metadata loans.
T, a copied message, or another holder may still retain the actual backing.
A surviving message view blocks backing mutation through its last use.
This includes validated text views; ending a carrier or diagnostic does not
invalidate a surviving view's UTF-8 guarantee. Interfaces with no opaque owners
use ordinary reference analysis rather than expanding finite owner cases, even
with an unused generic parameter. Alongside opaque owners, Shared-only metadata
subtrees also use ordinary guarded presence rather than multiplying owner cases
for every optional message field. Joint results remain usable across named helper
boundaries, including metadata supplied from static literals when all incoming
message fields are absent; this does not release old suppliers or parent loans.

The same rule covers top-level controls such as `good:ref bool` and `good:ref Decision`
for `struct Decision{allow:bool}`. The referent need not be Copy. These descriptors
still undergo ordinary acquisition and remain held through discarded-owner cleanup.
Only invocation-local descriptors end with the call: passing a shared copy does
not end its original holder. Borrowing a control from an owned argument still
prevents conflicting acquisition of that owner.

Exclusive references to the same closed metadata also add no opaque owner,
including fields in owned input/result shells. Their referents may contain Shared
message views or further Shared references, but no Exclusive descriptors, opaque
values or owning primitive resources. An affine diagnostic needs no Copy promise.
Ordinary scalar/tag writes and Shared-descriptor slot replacement still occur; they invalidate
prior presence observations and retain every eligible old/new supplier. A helper's
private replacement does not prove that the old message backing is released, nor
that an initially absent field stays absent. An `mut Diagnostic` can update its
counter and borrowed message while transferring resource owners, then end
independently of the returned T. Passing a named exclusive descriptor transfers
it; use `mut deref parent` to create a child when the parent must remain usable after
recovery.

Borrowed nominal metadata may have Drop while remaining within that Shared-only
field grammar. The reference does not acquire or destroy its referent. This admits
an observing diagnostic guard alongside opaque owners without keeping the guard's
exclusive borrow attached to a recovered T. The guard still runs its actual hook
at its own cleanup point; message backing remains borrowed even after its last
explicit read when that hook may observe it. Exclusive replacement can destroy an
old diagnostic and install a new one, without privately narrowing either eligible
message supplier. Ending the borrowed descriptor never certifies cleanup or release.
Owned hooked metadata shells remain outside this finite route.

This route transports each opaque T intact and checks actual discarded-owner cleanup
with all survivors held. It supports the imported two-pool lease program, nested
record envelopes, and a result retaining both originals or disposing both. Both
possible pools remain suspended while an unrefined same-family result lives; lease
cleanup republishes its actual backing rather than ending that backing loan. Empty
Lists, inactive inner variants and acquired Copy values do not erase ownership or
outside holders. Concrete reference-bearing forwarding entries and call-produced
sums with plain reference payloads also retain their result provenance; this does
not qualify general hook-bearing concrete producer summaries. Expansion uses the
existing alternative-work budget. Calls with no modeled returning owner image reject rather than invent
an empty result. Metadata referents containing opaque values or owning primitive
resources remain outside, as do Exclusive descriptors beneath either Shared or
Exclusive referents. Enclosing owned shell hooks, recursive or
unbounded structural inventories, and partial survival within an opaque List also
remain outside this route. Callable or trait-based extractors need separate
qualification: borrow-free and cleanup-free alone do not establish plain metadata.
An actual opaque T may still contain those resources and hooks.

Two already-optional owned inputs can use the same result type without unpacking
their payloads first:

```vero
fn choose_optional[T](keep:bool,first:bool,left:Result[T,i64],right:Result[T,i64])->Result[T,i64]{
    if keep{if first{left}else{right}}else{Err(0)}
}
```

Exactly two inputs must have the result's same two-variant sum type; the direct T
payload, alternate and control restrictions above still apply. Either original
whole sum survives, including an already-absent entry, or both receive complete
checked destruction before an absent result returns. Mirrored Result payloads and
nominal enums qualify. A retained nominal sum does not run its own hook early;
discarded sums run their root hooks and ordered post-hook fields. Imported/repeated
helpers, initially absent inputs, whole-List payload swaps under nominal Drop,
and borrowed absent-arm pool reuse have native coverage. Three or more optional
inputs, additional owners/references and different or nested sum shapes remain
outside this finite bound.

One continuing optional slot also supports this bound:

```vero
fn retain[T](keep:bool,slot:mut Result[T,i64])->void{
    if not keep{deref slot=Err(0)}
}
```

The only non-Copy or borrowing parameter must be that exclusive reference. Its
referent must have exactly two variants, with one direct rigid T payload and an
absent or known borrow-free, cleanup-free alternate; the result must be void.
Mirrored Result payloads and nominal enums qualify. On normal return the original
whole slot either remains unchanged or its old payload receives complete checked
destruction before
absent-variant replacement. An already-absent entry cannot manufacture T. Moving or
discarding the reference binding does not destroy its original referent.
Imported/repeated helpers, swapped lease pairs and whole lease collections have
native coverage, including nominal Drop hooks and pool reuse in a borrowed empty
arm. Hook execution and current post-hook field cleanup remain ordered; surviving
backing loans, external shared copies and suspended observing payloads retain their
ordinary restrictions. A literal caller bool or a void result proves no loan release.
Multiple optional slots, extra owner/reference inputs and other escaping results
remain outside this continuing-slot bound.

A coupled borrowed-slot/result route additionally supports outer-pool checkout and
returning filtering lenders over whole resource collections. It admits up to two
optional-T source sums beneath record fields, reached through writable references;
other inputs must be references or Copy, borrow-free controls. Each source has a direct
T payload and a borrow-free, cleanup-free alternate. Actual T must be concrete, and
at least one actual family must contain a Drop hook. Original source storage must be
exact, nonrepeated and disjoint. Result records and sums may contain optional-T sinks
and known references, including hooked Lease/Frame shells. Mandatory-T results,
Element source routes, and result references lent through a Variant or Element remain
outside this route. Symbolic actual families retain the general modular checker.

One original whole optional value can continue in a slot, move into one result sink,
or receive actual checked cleanup; it cannot supply two destinations. An empty List
is still a present T, independently of its missing descriptors. Known references see
the resulting population, so an empty pool can remain borrowed without retaining a
payload that was destroyed. Cleanup uses the actual hook, post-hook fields and List
members; frozen destinations do not confer replacement authority. Public fates are
checked together, not selected from a private body or literal bool.

This supports imported generic Source.next/nonempty composition, predicate-helper
extraction, rejected-frame cleanup, retry, exhaustion, and later pool/backing reuse
with a hooked whole List of inner leases. Hooks on returned payloads remain delayed
until their actual owners end. Held frames and borrowed backings still reject
conflicting use. These are bounded whole-value routes, not partial survival within
one opaque List or general opaque factory support; executable evidence and remaining
qualification gaps are in [conformance](conformance.md).

Finite publication captures its prospective suppliers before the call and applies
each write only under its destination selection. Ending one forwarded carrier can
therefore release its backing while another carrier still publishes a different
backing; no original-pool identity is assumed. Outside the fixed-port, complete-disposal
and finite-disposition cases, forwarding and unbounded or coarse publication may still lose
that relation. These bounds
do not qualify arbitrary lease collections.

Owning acquisition in locals, aggregates, patterns, calls and results requires the
full usable envelope of every known actual type. Initialized exchange uses the same
rule for incoming and displaced values. Neither local relocation nor an opaque
parameter can hide a suspended embedded descriptor. Actual loans, readonly exposure
and caller-slot dependencies follow the acquired value. Shared inputs require only
shared exposure. Mutable calls also invalidate known tags
reachable through exclusive references hidden inside an actual T, including nested
references. Shared paths do not supply that mutation authority. Finite exact hidden
descriptor slots are now reconstructed from frozen caller-typed suppliers, including
unchanged contents and compatible inputs/lending paths. Caller origin assumptions,
access clamps, actual storage guards and descriptor validity constrain those suppliers.
Typed absence stops reachability through historical targets; old loaded copies keep
their original data. Unknown writes may populate an absent slot, but a missing
supplier does not prove valid contents. Hidden descriptor writes into collection
elements or imprecisely selected destinations beyond these finite cases report T010.
This bounded caller-effect model does not complete general descriptor validity from
public interfaces or general hidden descriptor effects.
Ordinary declared descriptor outputs can still merge supplier choices outside
transported whole-family graphs.
Finite whole-family outputs retain every declaration-compatible occurrence of the
same formal type parameter.
Changing-source branches are supported; T and U remain distinct even when their
closed types coincide. Producer-checked result promises supply ready result peers
and Slot-to-Result access, not general inverse access to continuing slots. Within
the opaque whole-value subset, affine source correlation also preserves peers
through distinct whole-T outputs/slots. Current typed pointee observations follow
that same whole-value selection: generic exchange of hook-free exclusive handles
can read both old/new metadata and recombine the handles. A write invalidates
affected observations; a set of possible targets is not a promise that each target
is usable.
This does not apply to a returned borrow of T. A private field layout does not narrow
retention; discarding one result may leave the other dependent on either original
supplier. Readonly Copy inputs retain their access clamp. New children still retain
their storage guards. A child of one exchanged handle no longer blocks its sibling's
distinct metadata merely because their separate possible-address sets overlap.
The checker relates the selected current contents to the same whole-value choice.
Replacing even equal contents invalidates observations of the previous stored value,
without retargeting old children or dropping their loans. Preserving these
relationships through general unbounded publication remains incomplete.
Unknown non-Copy T can now be discarded, chosen, or overwritten in the whole-value
subset without Copy/static/borrow-free bounds. This includes disposal inside supported
record, sum-payload, and List carriers. Cleanup checks the current owned occurrence
and real storage loans, preserves checked call dependencies, and still runs known
hooks and remaining fields in order. A generic void-returning call may publish loans
through its inputs; ending its argument owner does not release those surviving loans.
Supplier-backed finite variant family output and publication are supported,
including conditional absence, error propagation, and aliased alternative destinations.
The [bounded buffer caller](../examples/resources/main.vro) uses a hook-free
`Lease` with an explicit consuming `release()`. It can also detach the actual
item, leaving the pool empty. An explicit release of a borrowed buffer ends the
lease on the pool, but the pool still retains the backing loan. Dropping the
lease without release destroys the item and leaves the pool empty.
The standalone Result-based control covers checkout, shared and exclusive
getters, explicit release, and detachment. The [resident-lending fixture](../tests/fixtures/resident_pool.vro)
keeps each item in its pool throughout checkout. Its lease owns only an
exclusive reference to that pool. Opaque choice or disposal can end the
lease without returning an item or retargeting its backing loan. Finite
generic pair, sum, and List forwarding preserve these leases and allow
recheckout when access ends. If one pool dies, only its own backing becomes
reusable; the other pool still retains its resident. Collections with
borrow-free payloads, ByteView, and observing shared-borrow payloads also
compose with explicit release. A copied shared view retains its backing
independently of the lease and pool.
The published exclusive-buffer collection instead forwards its entire
`List[Lease[mut Bytes]]` through a single rigid `T -> T` call and releases
the leases explicitly. A named call of that shape can preserve known List order
for up to two members when the interface conserves the whole owner. A
`List[T] -> List[T]` interface does not conserve a particular list or its
membership. The pools still retain the original backing loans.
The [current-spelling Option-based Pool/Lease](../tests/fixtures/option_resources/pool.vro)
also runs through an imported caller: ordinary as_ref/as_mut/unwrap getters,
explicit release of ready borrowed resources, recheckout with mutations preserved,
and detachment that leaves the pool empty. Affine payloads with nonstatic keys are destroyed once.
Getter descendants retain the actual lease storage; ending a lease does not release
backing retained in the pool. This does not execute the full streaming pipeline or
qualify repeated opaque family effects.
Whole-family List[T] forwarding also supports plain concrete Exclusive member graphs
through results and writable member slots. Mutable generic helpers may forward,
insert, and exchange whole lists without Copy/static bounds. A whole-base call
updates the complete population envelope from every compatible supplier; uncertain
or selected-member destinations retain old alternatives weakly. Neither grants
indexed-member authority. Concrete Exclusive member referents may contain closed Shared
or Exclusive borrowing. Whole typed pointee populations retain their current-slot
identity without becoming exact indexed addresses. Returned populations also keep
typed observations of their pointee fields, including when an owned payload sits
beside borrowed metadata that may retain another payload. These observations do not
make every possible outside target ready. Unknown owned referent payloads and
Exclusive descriptors beneath a member's Shared shell remain restricted.
Concrete borrowing hooks compose with borrowing child hooks, including nested collections and variants.
Unknown owned payloads mixed with a known Exclusive frontier still need general
recovery. See [cleanup](#cleanup-and-execution-limits).
Coarse family destinations and Element/coarse hidden descriptor writes remain T010.
Grounded supplier-less finite empty/error outputs carry checked vacancy rather than
invented descriptor contents; source-less recursive proof cycles remain unsupported.
Mutable shape invalidation can conservatively forget vacancy. Generic whole replacement can also
use checked replace/swap within these limits.

A generic free function can recursively reborrow a single `mut Slice[T]` or
`mut List[T]`, including through another function with the same kind of interface.
The other arguments can be scalars or function pointers that take scalars or
shared references to `T` and return a nongeneric, loan-free value. The recursive
function's result must also be nongeneric and loan-free (for example,
`Result[void, IoError]`). The [quicksort fixture](../tests/fixtures/collections/recursive_quicksort.vro)
sorts affine rows by recursing on a split slice. A returning call, including one
that returns `Err`, leaves the original caller storage usable with its current
contents. The checker preserves loans and does not assume which elements remain,
that their order is unchanged, or that the function returns at all. This does not
admit recursive whole-family results, additional opaque suppliers, or mutable
callback inputs.

Current recursive function cycles must preserve type instantiations. Finite type-
changing cycles are conservatively rejected too. This is not the intended language
rule; the redesign separates symbolic source validity from finite native instance
closure. Native builds now discover calls, cleanup instances, and layouts from the
checked root main only; unused declarations are still source-checked but are not
native roots. Proven call/cleanup constructor growth and implementation resource
limits have distinct native diagnostics. Finite cleanup permutations/resets are
supported; they do not remove the source ordinary-call cycle restriction.
Recursively parameterized data, mutable or affine value captures, and general callable bounds
remain unsupported. [Trait bounds](#trait-methods-and-associated-types) can constrain
function type parameters. Trait method calls still need a known nominal receiver,
even if its arguments are rigid parameters. Finite borrowing function-pointer values
are implemented as described [below](#function-values).
Borrow-free nominal trees may recurse through List when inline layout is finite;
recursive borrowed schemas remain restricted.

## Types and access

Scalar type names are lowercase: `bool`, `int`, `uint`, `i8`, `i16`, `i32`, `i64`,
`u8`, `u16`, `u32`, `u64`, `f32`, and `f64`. The old capitalized spellings
are not aliases. The lowercase names also qualify scalar conversions and constants,
as in `i64.from(n)` and `u8.MAX`.

Other types include `void`, `never`, Bytes, List[T], Array[T,N], Slice[T], Result[T,E],
structural tuples, nominal records and enums, ByteView, TextView, shared and exclusive
references, and the builtin errors below. Text is an ordinary library record,
not a primitive. Slice[T] has no owned value layout: use `ref Slice[T]`
or `mut Slice[T]`, whose inline descriptors carry a data address and int length.
Even an empty slice is unsized; an empty Slice[never] is valid despite never having
no values. Box and full-domain callable contracts are not implemented. Finite
borrowing `fnptr` value types are supported.

Fixed arrays own inline scalar elements. `Array[u8, 3]` takes a nonnegative
`int` literal length. `[a, b, c]` initializes elements from left to right, once
each, with a common element type. An empty list of elements needs an array type annotation. `[value; N]` evaluates
`value` once and copies it into the array, even when `N` is zero.
Arrays of non-scalar elements, factory initialization, computed lengths, and
generic constant parameters are not implemented.

Option[T] is an ordinary shipped nominal enum from `std.option`, with None and
Some(T) variants. Option, Some and None are shadowable prelude names, not keywords;
qualified imports preserve the standard identity even when a user declares another
Option. `Some(7)`, `None[int]` and `let absent: Option[int] = None` use ordinary
constructor inference. Empty variant patterns use `.None` or `Option.None`;
a bare None or Some pattern binds a variable, just like any other bare name.

Option is conditionally Copy when T is Copy. A known None does not make an affine
Option copyable, and every application requires Sized T even when no payload exists.
`as_ref(self: ref Option[T]) -> Option[ref T]` and its exclusive `as_mut` counterpart
borrow the existing payload for the receiver origin; they neither acquire T nor
manufacture a payload for None. Some references and their descendants retain the
carrier's real loans. Ordinary consuming `unwrap(self: Option[T]) -> T` returns the
actual Some payload or invokes a defined trap on None, without unwinding. It grants
no descriptor-extraction privilege and adds no Copy or static bound. `?` propagates
absence to an enclosing Option. `catch` handles only Result.

`unwrap_or(self: Option[T], fallback: T) -> T` acquires both inputs. It returns
the Some payload and drops the unused fallback, or returns the fallback for None.
The fallback expression runs on both paths; use `match` to defer it. The adapter
adds no Copy bound, cloning, or allocation.

Ordinary `ok_or[E](self: Option[T], error: E) -> Result[T, E]` acquires both inputs.
The error expression runs eagerly even for Some. Some returns its actual T in Ok
and destroys the unused E before returning; None returns the actual E in Err.
The outgoing payload is protected through cleanup. No Copy/static bound, cloning
or allocation is added. Unused-error Drop can return a borrowed resource to continuing
storage: its backing remains borrowed there, rather than being globally released.
Dot calls and closed method function values use the normal preparation and type
application rules. Further adapters such as map are not delivered.

Tuples are by-value structural products: `(int, bool)` is a type, `(1, true)`
a value, and `(int,)` / `(1,)` singleton forms. Parentheses without a comma
group one type or expression; `()` is the same void type/value, not another
zero-tuple identity. Nested and multiline forms allow trailing commas. Every
component must be Sized, including in unused interfaces; references to unsized
Slice[T] components are allowed. Tuples have no nominal identity, inherent
implementation head, or custom Drop hook.

Fields use decimal positional selectors, checked against the known arity:
`nested.0.1` means `(nested.0).1`. Leading zeros remain decimal. Radix,
exponent and underscore spellings are not selectors, and an oversized ordinal
diagnoses rather than overflowing. Projection alone cannot infer an unknown
tuple's arity or expose a rigid T. Ordinary type constraints can resolve local
holes before projection. Neutral application brackets accept structural type
forms such as `identity[(int, bool)]((1, true))`, including nested singleton
and void types. The same tuple/void expressions used as runtime List/Slice
indices reject: indexing still requires native int.

Scalars and shared references/views are Copy. User structs/enums are affine by
default, including empty and scalar-only records. `@derive(Copy)` publishes a conditional
structural promise: all actual stored fields/payloads must be Copy and custom Drop
is forbidden. Known inherently affine fields reject the declaration. An unknown
stored T contributes its Copy predicate without requiring every application to use
Copy T; phantom parameters contribute nothing. Result and tuples are conditionally
Copy when all their components are Copy. Owning Bytes/List and exclusive references are affine.
A descriptor owns neither its referent nor its destruction, and copying a marked
borrowed aggregate preserves its embedded borrowing obligations.

Every parameter receives an owned value. Binding writability is separate from
reference access:

| Declaration | Behavior |
|---|---|
| `x: T` | Own T in immutable local storage |
| `var x: T` | Own T in writable local storage |
| `x: ref T` | Own a shared descriptor; access T through that descriptor |
| `x: mut T` | Own an exclusive descriptor; mutate T without replacing x |

Owning inputs copy when Copy is proved, otherwise transfer the whole affine owner.
Reference parameters bind the descriptor, not its target. Use `deref x` to access
one referent layer, or use automatic projection for fields, indexing and borrowed
method receivers. Replacing a parameter's own descriptor slot requires `var`;
replacing the caller's descriptor requires access to its actual slot (for example,
through a `slot: mut mut T` parameter). A descriptor does not own or destroy its
referent.

The compiler and formatter reject `ref x: T`, `mut x: T`, and their
origin-annotated forms in function, method and trait headers. Write the reference
type after the colon, as in `x: ref[a] T`. `move` parameter prefixes also reject.

Local bindings always name values, including reference descriptors. The
`let ref name` and `let mut name` prefixes are rejected. A binding annotation
constrains the descriptor type and does not request a borrow.

```vero
let shared: ref int = ref value
let child: mut int = mut deref parent  # lend the referent
let slot: mut mut int = mut parent    # lend the descriptor slot (requires var parent)
```

`let child: mut int = parent` transfers the descriptor. Shared descriptor
bindings copy it and retain its actual loans. `var` allows replacing the
descriptor; `deref child = n` writes the referent even when `child` itself is
immutable. Use `values.view()` or `values.view_mut()` to bind a borrowed List
slice. Binding a descriptor does not extend the life of its backing owner.

```vero
import std.alloc

fn size(input: ref Bytes) -> int { input.len() }
fn append(input: mut Bytes, byte: u8) -> Result[void, alloc.PushError[u8]] { input.push(byte) }
fn consume(input: Bytes) -> int { input.len() }
fn mark(var input: Bytes) -> Bytes { input.set(0, 65); input }
```

Write `append(mut buffer,65)` to lend and `consume(buffer)` to transfer.
An independently exposed `ref T` input also accepts bounded shared borrowing:
`size(buffer)` borrows the existing Bytes without transferring it. A matching shared
descriptor is acquired ordinarily; otherwise the compiler selects the nearest
matching target through safe shared/exclusive reference shells, then matching owned
storage. The type plan is fixed before checking access: a suspended parent or
readonly path cannot trigger a different route. If the public target is already
known to be `Slice[T]`, a `List[T]` can supply its shared view without an
explicit `.view()` call. The target may still infer T, but inputs must agree
on their element type. The resulting view borrows the list's backing storage
without acquiring any elements or extending a temporary owner's lifetime.
This shared rule never supplies exclusive access or an owning conversion.

The compiler applies this rule to free, qualified, intrinsic and function-pointer
calls, constructor fields and payloads, results, and assignment RHSs. A local
declaration initializer, including block, branch, and loop results supplying it,
uses value acquisition instead. Assignment
uses only the statically known destination type as context: the shared RHS view is
active before destination evaluation, and rebinding an independent descriptor there
does not retarget that view. Explicit type arguments, annotations and independently
supplied result contexts can expose a shared input;
operand-driven inference cannot turn an ordinary `T` slot into a borrow request.
For `observe[T](a:ref T,b:ref T)` with unknown T, both operands contribute their immediate
referent or storage type jointly. A `ref i64` and a `ref ref i64` therefore conflict in either
order; `observe[i64]` permits both views. Fresh owners use ordinary temporaries without
lifetime extension. Explicit `move` acquires the original operand before viewing it.

Owning scalar inputs do not copy reference targets implicitly. Write `f(deref reference)`
for that acquisition. At an independently known `mut T` input, an existing exclusive
descriptor place `p` lends a child for the call; `move p` transfers it. An already
computed descriptor transfers normally. Borrowing owned storage exclusively still
requires `mut place` (except for dot-receiver adjustment). Local initialization,
assignment, returns and bare generic `T` inputs do not implicitly reborrow.
Function and intrinsic calls defer exclusive activation for a direct outer `mut place`
argument (including parentheses), an implicit exclusive reborrow, and an exclusive
dot-receiver adjustment. Record and tuple literals also reserve a direct
`mut place` initializer for an exclusive field. They prepare fields in written
order and activate the reservations together after the last field. A nested
product activates at its own boundary; a block that returns a reference
already formed that borrow. Early exits cancel pending addresses before cleanup. A shared view of an explicit `mut` expression instead checks
that actual exclusive request before weakening it.
An independently known `mut Slice[T]` input also accepts `mut list_place` or
an existing `mut List[T]` descriptor. A direct `mut list_place` at a call
reserves the selected list before later arguments. An existing descriptor place
implicitly reborrows the selected list or slice; a computed borrow remains active
during later arguments. Outside a call, use `mut deref parent` to lend its target;
`mut parent` borrows the descriptor slot and does not project the list.
`set_to(mut n,n+1)` can read n while its address is reserved. Writes, moves,
conflicting active exclusives, and overlapping reservations reject; shared loans
must end before activation. An argument that retains access to the reserved
target through a borrowed descriptor slot also conflicts. A temporary read
through that slot is allowed if the resulting argument does not retain access.
All arguments complete before the call creates its exclusive descriptors.
Stored descriptors, nested returned references, and
conditional or block reference values remain active during later arguments.
Abandoning a call cancels its reservations before crossed cleanup, but preserves
acquired owners and actual loans. The address is captured once, even if an owned
local descriptor supplying it is later rebound.

If a local or helper computes the borrow before the remaining operands, the
borrow is already active. For a simple read, take the snapshot first:

```vero
let next = n + 1
let pair = (mut n, next)
```

Do not hoist an effectful operand as a mechanical rewrite. If it can change
which storage the borrow selects, evaluating it first can change the result.

Builtin mutable receivers use this same protocol: `items.push(items.len())` works
when the element type matches, and a Copy entry can be read from a List before
insertion into that same List. Builtin inspectors own shared descriptors or Copy
values; private byte-mutating intrinsics take explicit `mut Bytes` inputs.
Initialized exchange uses the same address preparation and activation protocol.
The old proposal to unify nonowning reads is superseded, not pending work to implement.

Bindings, constructor fields, arguments, returns, break/block results, ?, and
consuming matches ordinarily acquire values by copying Copy values or transferring
affine owners and eligible owned record fields. Explicit `move` forces transfer even
for scalars, shared descriptors, structural Copy products and `T:Copy` parameters;
it invalidates the original owned place. Borrowed Copy targets, non-taking indexed
storage, fields beneath custom Drop, and transfers conflicting with live loans reject.
A computed owned value forwards without another acquisition. This qualifies current
structural Copy, not managed retain/release or unique-backing recovery. Later use
cannot change an invalid transfer into a clone or borrow. Every acquisition must provide
the value's promised access: shared readability for Copy, full embedded exclusive
access where the owned type promises it. A suspended parent cannot be parked in
another local, constructor, pattern or explicit discard while its child survives.
Plain implicit descriptor cleanup need not exercise its referent.
Completed values must be jointly usable even before immediate field projection;
later component evaluation or cleanup cannot leave an earlier component suspended.
Ordinary reference creation checks its promised access immediately; direct call
reservations check it at activation. These checks retain actual children and storage
leases, not a permanent call-preparation holder.
An initialized affine record or tuple field can transfer from an owned local,
parameter, or temporary through statically resolved owned field edges. An immutable binding
may transfer fields; repair requires `var`. Strict ancestors must have no custom
Drop, while a whole field with its own Drop may transfer. Copy fields copy without
leaving holes. References, indexed elements, variant payloads and opaque generic
representations are not owned field edges. A consuming match can first bind an
owned record payload and then transfer its fields. Generic acquisition is fixed
when the body is checked: unknown T transfers even when a later instance is Copy.

Initialized siblings remain usable and separately borrowable. A partial record or
tuple cannot be read, borrowed, passed, discarded or moved whole until every required
field is ready on every continuing path. A moved subtree has no retained storage
for child repair: replace that whole subtree instead. Moving an empty affine
record does not leave a ready value. Whole-root replacement also works on a
partial owner and destroys only its remaining initialized fields.

Named field extraction leaves siblings owned until their owner's ordinary lexical
cleanup. Extracting from a fresh temporary instead leaves its remainder for the
ordinary full-expression boundary; it does not extend the lifetime of borrowed
temporary storage. Extracted descriptors retain actual loans and slot guards.
Disjoint fields have distinct storage, but their referents and cleanup effects
must still be compatible.

Assignment evaluates the complete RHS first, then its destination once, destroys any
old initialized value, and installs the new one. An early-exiting RHS skips destination
evaluation; completed RHS effects are not rolled back. A destination exit cleans the
prepared RHS normally. Installation rechecks RHS readiness after destination
preparation and displaced cleanup. Direct overwrite destroys the old value under its
actual cleanup requirements; it does not acquire that old value.
Joins and loop backedges preserve field initialization together with actual
borrowing alternatives. Repeated field extraction without proved repair rejects.
Replacement destroys an old field only on paths where it is present, then installs
the new value on every continuing path.
Primitive compound assignments (`+=`, `-=`, `*=`, `/=`, `%=`, `&=`, `|=`, `^=`,
`<<=`, `>>=`) are statements. Unlike `=`, they evaluate and reserve the written
place first. Then they evaluate the RHS, activate the exclusive access, and update
that same place. For example, `x += x` can read `x` on the RHS, but a conflicting
write or a loan still live at activation rejects. Rebinding an independent
reference slot during the RHS does not retarget the update. An early RHS exit
cancels the reservation before cleanup and leaves the update unperformed.

The place must have the exact primitive type: use `deref p += 1` to update a scalar
through an exclusive reference descriptor. Numeric types, mixed-width shift counts
and traps follow the corresponding binary operators.
User-defined [compound assignment traits](spec/05-generics-and-traits.md#fixed-operator-traits-and-scalar-const-fn) are
not implemented.

`replace[T](target: mut T,value: T) -> T` returns the initialized target's old
owner while installing the new owner without destruction. `swap[T](left: mut T,
right: mut T) -> void` exchanges nonoverlapping initialized storage. Use
`replace(mut value,next)` to lend owned storage, `replace(target,next)` to reborrow an
existing descriptor's referent, or `replace(move target,next)` to transfer the
descriptor. Exchanging reference descriptor slots uses `swap(mut first,mut second)`,
not a pointee exchange.

Exchange preserves invariant embedded origins; its outer reference origins are
independent. Incoming and displaced values must be ready, including their embedded
referents; there is no storage-only entitlement for suspended descriptors. A live
child still protects borrowed descriptor storage independently of referent access.
Exchange allocates/clones nothing and cannot repair missing storage. Pending inputs allow
reads such as `replace(mut n,n+1)`; writes to reserved storage reject. No exchange
occurs if preparation exits, and canceled reservations end before crossed cleanup.

### Named arguments

Calls to declared functions and methods may use `name: expression` after a
positional prefix. The names come from the selected declaration; a dot call
already supplies the receiver. Supply each required parameter once. Written
arguments are evaluated and prepared in source order, then delivered in
parameter order.
If evaluation exits before the call, prepared owners clean up in reverse
completion order. After invocation, parameters clean up in reverse parameter
order. Labels do not change borrowing or reservation eligibility.

Free functions, inherent members and trait requirements can declare boolean,
integer, floating-point, `ByteView` and `TextView` literal defaults, as in
`fn report(limit: int = 100, sep: TextView = ",")`.
The checker checks each literal against its declared type even if the function is
never called. A direct named call can omit that argument or supply an override.
To skip a slot before another supplied argument, name the later argument. A
default cannot determine a generic argument or run code. A view default borrows
from static data, not from caller storage. It does not end a loan supplied by
another argument.

`vero inspect` shows the checked default on the declaration. A pointer to that
function still has full arity: calls through pointers must supply every argument.
On an inherent dot call, the receiver is supplied by the call and prepared as
usual. Other slots can use defaults. A trait call with a selected concrete
implementation uses the requirement's labels and defaults, not the override's
parameter names. The override cannot declare its own defaults. Pointers,
intrinsics and variant constructors remain positional. Defaults do not enable
unsupported generic bound calls. Computed constant defaults are not supported.

### Explicit-slot pipes

A pipe prepares its left input once, then evaluates the right stage. Supply
exactly one whole `_` argument in a call that the stage evaluates eagerly.
The slot can be named or in a nested call; for example,
`bytes |> parse(input: _) catch error => { return Err(.Parse(error)) }`.
Pipes bind after binary operators and `catch`, and chain from left to right.
A marker in a conditional branch, the right operand of `and` or `or`, or
a nested block or function body cannot receive an outer pipe input.

The receiving parameter determines whether preparation acquires a value,
borrows the original input, or reserves an exclusive address. This happens
before the stage's callee, receiver, or other arguments run, even if the slot
is written last. Reaching the slot does not activate the call. If an operand
exits before activation, ordinary cleanup destroys prepared owners in reverse
preparation order. After activation, returned values and surviving caller
storage retain loans exactly as they do in an ordinary call.

### Function values

`fnptr(T1, T2) -> R` is an environment-free Copy value type. Its public invocation
contract determines its type, not the selected declaration or its local parameter
names. Calls are positional. Named free and qualified functions can form pointers;
generic functions select one type instantiation per binding, inferred from context
or written explicitly, such as `let f: fnptr(i64) -> i64 = identity` or
`let f = identity[i64]`. A later call does not reinstantiate that binding.
Pointers can be stored in fields, passed through generic helpers, and returned.

A typed `fn[]` literal converts to a known compatible `fnptr` where it is used:

```vero
fn apply(step: fnptr(i64) -> i64, value: i64) -> i64 { step(value) }
fn answer() -> i64 { apply(fn[](n: i64) -> i64 { n + 1 }, 41) }
```

Write the parameter and result types, without defaults. The literal can use
declarations and imports from its defining file, as well as enclosing type and
origin parameters and declared bounds. In an inherent or trait method it can
also name `Self` and the implementation's resolved associated types, but it
cannot capture the `self` value or any other enclosing local. See the
[sort example](../examples/basics/sort.vro).

Enclosing arguments stay fixed when the pointer is formed, unlike origins
elided in the literal's own inputs. The literal's `return`, `?`, and loops
belong to its own body. It adds no environment or source declaration. A known
`fnptr` destination is required. Enclosing signatures with unresolved
projections such as `I.Item` and bound method values remain unsupported.
A closure with captures does not convert to `fnptr`.

Omitted input origins are independently fresh at each invocation, including
omitted data origins in nominal arguments. They do not capture a loan when the
pointer is formed. Explicit outer origins stay fixed. Fixed components of a
callback's signature can constrain inferred origins in an enclosing call, even
when the callback also has fresh invocation origins. When a generic function
item shares one origin across invariant input and output components, a call
can infer that relationship without a separately typed pointer binding. The
callback must still adapt to the expected signature; inference does not export
an invocation origin or equate distinct named origins. Output elision uses the
pointer's own inputs and never introduces an output binder. For example:

```vero
struct Row[origin data] { key: ByteView[origin data], rank: i64 }
type Compare = fnptr(ref Row, ref Row) -> bool
type First = for[origin a, origin b] fnptr(ref[a] i64, ref[b] i64) -> ref[a] i64
```

`Compare` can compare rows with different backing-data lifetimes and can be reused
after an earlier row's scope ends. `First` preserves the first input relationship
rather than correlating both inputs. Invocation binder names are alpha-renamed;
the domain and input/result relationships are part of the contract.

A `for[...]` clause binds origins only. Its `where` clause and input
well-formedness requirements constrain invocation; they do not become promises of
the enclosing function. For example, `for[where T:Copy] fnptr() -> bool` requires
Copy(T) when called, not merely when stored. Output well-formedness must follow
from the input domain and independently established enclosing facts. Adapting a
named function or another pointer checks the published contract under those
facts, never the target's private implementation. A common-origin comparator may
accept two independently borrowed inputs by shortening them together; a
common-origin result cannot thereby become a result tied only to the first input.

A publicly uninhabited result can adapt to another result type: for example,
`stop[T](ref T) -> never` can form `fnptr(ref i64) -> i64`, with T inferred as i64.
This does not equate never with i64 or use a private body's divergence as proof.
Ordinary context still infers unresolved source arguments, including components
of an uninhabited result. Nested callback inputs adapt in the opposite direction
to results; reference referents and stored nominal/container arguments remain invariant.
A fixed pointer input can supply a whole generic type argument, including its
enclosing origins, when forming a named function value or passing a callback to a
generic helper. Those origins do not become fresh per invocation.

The implemented boundary includes finite borrowed reference/view/record contracts,
generic read-only shells such as `fnptr(ref T) -> ref T`, finite exclusive references,
owning Bytes/List and nominal values with Drop, structural tuple inputs/results,
and independent nested pointers.
Thus `fnptr() -> Bytes` is still an owning factory. Returned loans retain their
actual backing data; they need not retain an unrelated temporary metadata slot.

A function pointer's result can include a publicly impossible variant without
requiring borrowing evidence for that variant's payload. An entirely uninhabited
result publishes no value at all. These rules use the result type, not what the
callback happens to construct, and do not remove argument checks.

An imported generic helper can pass its whole owned parameters to a callback and
return the callback's result unchanged. An operand or result can carry a generic
owner directly or in a record alongside borrow-free fields without custom Drop,
such as an owned `Bytes` buffer. Result and nominal enum cases may carry
different generic owners, including in nested cases, as long as at most one
generic owner is present at a time. See the
[staged loader](../tests/fixtures/result_recovery/load_error.vro).
A helper can also match a returned Result by value and wrap each arm’s
whole owner in a record without custom Drop. Such a wrapper preserves the tag
and can add scalar literal metadata, as in `Refused[T]`. A fixed
[generic row step](../tests/fixtures/result_recovery/row_step/fold.vro) can also
pass one of three owned `T` inputs to a unary policy and return the selected
payload alongside the other two owners in either arm. The checker does not
infer which input or result field has which role from the helper body.
The result can carry a loan from a differently typed input, or be a fresh owner
with no input loans. The checker uses the instantiated callback contract, not the
selected target's body. See the [generic retry example](../tests/fixtures/result_recovery/row_step/generic_retry_main.vro).

T010 still identifies unsupported opaque producers, writable opaque families,
repeated descriptor outputs or writable slots, and nested contracts that depend
on an outer invocation binder. A named generic function taking only whole
owned type parameters can form a concrete pointer returning one of those types
or a `Result` carrying one such value per arm, with finite borrowed result ports.
A result arm may wrap that value in records without custom Drop, alongside
fields that carry no loans and need no cleanup, as in `Result[void, Refused[T]]`. The compiler checks whole-value publication
for each used result arm. This does not admit newly exposed writable ports or general
family-to-descriptor adaptation.
A shared indexed helper can call `fnptr(ref T, ref T) -> Result[bool, E]`
on two elements of its original `ref Slice[T]` and return `Result[bool, E]`.
The comparator borrows each row for that invocation; an error may retain
older backing but cannot borrow the fresh row address. The helper takes the
slice and comparator and can have other `int` inputs, such as indices.
At a concrete call the element and error layouts must have finite shared
descriptors. The compiler checks the possible element sources without knowing
which indices the helper will choose. The [sort example](../examples/basics/sort_algorithm.vro)
uses this route to check sortedness with `?`. A helper with only affine
element and error type parameters can also take an original `mut Slice[T]`
and return `Result[void, E]`. At its concrete call, the mutable slice must
identify one exact caller storage base. The continuing slice retains the whole
element population, but previously known positions and tags at an index do
not survive either result. The runnable insertion sort uses the same generic
error for retry and cleanup without a Copy bound on its rows.

A relay can also return `Ok(callback(...)?)` directly or extract bool with `?`
and immediately return `Ok` of that same binding. For `Result[void, E]`, a
relay can instead explicitly discard the bool (`let _ = callback(...)?`) and
return `Ok(())`, preserving the same error. This relay is separate from the
shared indexed helper above. A direct relay can
forward shared reference operands with matching fixed origins supplied by the
enclosing generic function. Concrete errors can retain loans from those operands.
A nullary pointer returning
`Result[void, E]` or `Result[bool, E]` can produce a fresh E through a direct
relay, without a caller-supplied E. These are
implementation limits, not language restrictions. Recursive targets use the same
normal-return contracts as named calls; merely forming an unused function value
does not constrain unrelated returned data.

The callee is evaluated and its pointer copied before arguments are prepared
left to right. Later arguments cannot retarget an already selected call.
Direct and indirect calls share acquisition, activation and cleanup: moving an
owner still respects its live loans; a failed argument destroys acquired prefixes
without invoking the target. An exiting callee does not evaluate arguments.
See [callbacks.vro](../examples/basics/callbacks.vro) for owning callbacks and
[borrowed_callbacks.vro](../examples/basics/borrowed_callbacks.vro) for reusable
borrowed-record comparison.

A record or enum with a public inherent receiver method named `call` can be
invoked directly: `budget(work)` uses the same receiver acquisition, argument
labels and defaults as `budget.call(work)`. It does not turn the receiver into
a function pointer. A private method, trait method, or associated function
without a receiver does not enable this syntax. The [budget fixture](../tests/fixtures/nominal_callables/budget.vro)
shows an exclusive receiver, an error carrying the refused owner, and cleanup
when a later argument exits with `?` before invocation.

The sections below describe supported captures and generic callable bounds.
Named pointer arguments and general opaque or higher-ranked callable contracts
remain unfinished.

### Local snapshots and shared captures

```vero
fn score(key: int) -> int {
    let weight = fn[key](value: int) -> int { value * key }
    weight(3)
}
```

`fn[name]` copies a value from the enclosing scope; `fn[name = expression]`
evaluates the initializer there and stores its value under that name. Capture
initializers run from left to right. They cannot see the new capture bindings,
and later changes to the original storage do not change the snapshot. A
snapshot binding is read-only, even when another capture needs write access.

`fn[ref name]` borrows the original place for shared access under that name.
The [page search](../examples/fixed-page/main.vro) borrows a byte for its predicate.
Borrowing a place does not copy or consume the owner. Writing `[name]` when
`name` holds a shared reference instead copies the descriptor, not the referent.
Reassigning the original descriptor slot cannot retarget that capture. A live
environment or copy of it retains the captured loans until its last use.

For a scalar, `fn[mut name]` exclusively borrows the original place.
`fn[var name = expression]` owns an independent writable scalar;
`fn[var name]` initializes it from the enclosing binding of that name.
A closure that assigns to one of these captures or takes an exclusive reference
to it needs a writable receiver. A closure that only reads them can be called
through shared access. An exclusive capture still holds its original loan and
cannot be copied. A Copy environment with only owned scalar state can be
copied; each copy then updates its own state. The
[line cursor](../examples/basics/line_cursor.vro) keeps its position between
calls and reads a snapshot of the input descriptor without copying the bytes.

Write the input and result types, without defaults. The environment is stored
inline and supports direct calls. It can capture closed Copy values and
individual shared descriptors, including byte or text views. The target of
an explicit shared capture can be affine, but must have no embedded loans
or free non-static origins. A literal can use enclosing type and origin binders;
these arguments are fixed when the environment is built, not inferred fresh
from a later call. The enclosing signature can use an associated type such as
`W.Error`; that type does not need to appear in the literal's own interface.
Writing a projection such as `W.Error` in the literal's parameter or result types
is not yet supported. A local type in the literal body can use the enclosing
type parameter's trait bound.
Invocation origins elided in the literal's written inputs remain fresh.
Inferred captures, exclusive captures of non-scalars, and arbitrary affine
value captures are not implemented.

### Shared callable bounds

A generic helper can invoke a shared callback through its declared contract:

```vero
fn accepts[F: fn(ref Slice[u8]) -> bool](test: ref F, input: ref Slice[u8]) -> bool {
    test(input)
}
```

The same bound can appear in a `where` clause. Omitted input origins are fresh
per invocation; `for[origin a] fn(ref[a] Slice[u8]) -> bool` writes that domain
explicitly. The compiler checks the supplied callback against the whole domain,
not the particular input used in one helper. A callback pinned to an enclosing
origin does not satisfy a fresh input origin.

This route calls through `ref F`. A capturing closure, public nominal `call`
with a shared receiver, or compatible `fnptr` can supply the callback. Nominal
witnesses cannot introduce extra type parameters, public argument or result
layouts must match. Inputs may be scalar, shared views, shared references to
closed loan-free types, or `ref T` for a type parameter of the enclosing
function. In the [row search](../examples/basics/find_row.vro), one helper
applies three kinds of predicate to shared borrows of opaque elements. The
result borrows from the slice, not from the predicate. When the type of a
function pointer fixes a stored origin, an explicit type argument can name
the matching element type and origin.

The callback result can be scalar, `void`, or `Result[S, E]` with scalar or
`void` success and a concrete, sized error that contains no loans. The error
may own resources; a refusal transfers that owner to the caller. The
[page scan](../examples/fixed-page/main.vro) catches a predicate refusal and
records its offset so the caller can retry from the refused page. Owning opaque
inputs, opaque errors, and borrowed callback results are not supported by this
bound.

### Mutable callable bounds

`F: mut fn(i64) -> i64` lets a generic helper invoke or forward a mutable
callback. A helper with no additional trait or shared callable bound on `F`
can take the original `mut F` in any parameter position. Its other parameters can be
scalars, references to closed borrow-free data, or shared `ByteView` or
`TextView` values. Its result must be closed, borrow-free, and without custom
drop hooks. The callback's own arguments and result must still be scalar or
`void`. The receiver must have a finite layout with no embedded exclusive
references. It can be a closure with private writable scalar state, a public
nominal `call` method with a compatible shared or exclusive receiver, or a
compatible function pointer. This does not make a mutable callback eligible
for a shared bound.

The [indentation example](../examples/basics/indentation.vro) calls the same
bounded helper twice, advancing one cursor without copying its captured view.
The [UTF-8 batch control](../examples/text-records/README.md#reuse-a-policy-across-batches)
forwards a continuing plan alongside a borrowed document, shared text and
mutable scan totals. A later argument that exits cancels preparation without
invoking the callback. Generic adaptation from a shared callable bound,
general mutable callable effects, affine captures, and consuming bounds
remain unqualified.

### Patterns and partial ownership

Owned record and tuple patterns acquire their head, install named bindings, and
dispose of residual owners. Tuple patterns require exact arity, including `(item,)`
and `()`. They compose with records, variant payloads, alternatives, guards, and
early-exit declarations under the same reference adjustment and cleanup rules.
For example, `let (var first, second) = pair` makes only first writable;
`let (slot,) = mut descriptors` lends the stored component's actual slot,
without flattening a component that is itself a reference. Constructor patterns recurse through single payloads and record
fields, as in `Ok(Err(code))` or
`Holder { r: Watched.Item(n) }`. Declaration alternatives such as
`let Ok(item) | Err(item) = value` without else must jointly cover the head's public type.
A single constructor declaration without else requires all other variants to be publicly
uninhabited and its payload pattern to be irrefutable. All declaration patterns accept a head annotation, for example
`let Ok(item): Result[i64, never] = Ok(7)`. The annotation supplies ordinary
initializer context, not an emptiness assumption. This proof follows ordinary inference; it never infers never to make
a declaration valid. Nested patterns and one `..`
remainder per record are supported; field names may be rebound or discarded with _.
Leaves are introduced in written order; remainder leaves follow declaration order
at the remainder position. A declaration headed by `var` makes all named leaves
writable. An explicit `var name` leaf makes only that local writable, as in
`let Pair { left: var left, right } = pair` or `Ok(var item) => { ... }`.
A whole `var name` match arm is a writable catchall. The modifier requires a name,
not `_` or a record subtree. Writability controls the new slot only: it changes
neither acquisition nor reference access. A writable `ref T` slot may be rebound but
cannot mutate T; an immutable `mut T` slot may mutate T but cannot be rebound.
Root match arms and scalar leaves in record or variant payload patterns support
integer literals/ranges and bool literals, including nested decompositions such as
`Header { kind: 0..=9, ready: true, .. }` and `Ok(Header { kind: 0..=9, .. })`. Integer tests in declarations,
including nested record leaves, require joint coverage of the entire selected type when there is no else; without alternatives or else, each range must cover that type,
for example `let 0..=255 = byte` for u8. Their bounds must fit that type. Later uses can supply the width; without such context the
ordinary int default applies, not a width selected to make the range irrefutable.
A single bool/integer literal declaration or partial/empty range is refutable
and requires else; alternatives can cover the domain jointly, including `true | false`.
Range tests peel safe references and discard their inspected scalar projection;
they never destroy a borrowed referent or retain an unnamed resource. Recursive
alternatives use the same binding contracts and complete-candidate order in
matches and declarations, as described below. A declaration retains the selected
written binding order through later statements, shadowing, and nonlocal exits;
anonymous residue and initializer auxiliaries are cleaned before the next statement.

`let pattern [: Type] = expression else { ... }` and `var` declarations admit
refutable patterns, including recursive alternatives. The else block must have no
continuing edge under ordinary structural control flow and public type facts:
return, an enclosing-loop jump, divergence, or propagation whose success path also
exits. A possibly successful `?` alone does not suffice; a private body's apparent
divergence is not a never contract. Even an unreachable else is source-checked.
A publicly impossible success pattern has no continuing edge.

Parse the complete initializer first: an else belonging to its if remains part of
that if, including across a newline. Parentheses can close the initializer before
a declaration else; block/match initializers have no blanket grouping requirement.

The head evaluates and acquires once. Selection tests precede all binding acquisition
and disposal. Success installs bindings in the surrounding block and disposes residue
and head auxiliaries before the following statement. Failure disposes the whole
unselected head and its auxiliaries before entering else, without acquiring pattern
bindings. Else sees only earlier names, including an older shadowed binding in its
actual moved/borrowed state. Matching a reference ends that acquired descriptor on
failure, not its referent. Successful borrowed leaves keep their real backing/slot
loans; this syntax neither extends a head-local owner nor grants recovery permissions.
Use match when the rejected payload itself is needed for recovery. Guards remain
match-only.

Contextual `.Case`, `.Case(pattern)`, and `.Case { field, .. }` work in match and
declaration patterns, including nested patterns and guards. Named cases test the
tag before projecting fields; `..` covers the fields not named in the pattern.
Ordinary reference adjustment first
finds the tested enum; the existing binding/access rules still apply. The enum
identity must come independently from the scrutinee, annotation or ordinary public
type constraints, including later uses and selected guard/body parameter contracts.
Selection uses that already-applied enum's type/origin arguments and holes, without
creating a second nominal application. It never searches enums by case name,
falls back to a prelude constructor, infers never or changes numeric defaults to
obtain an identity. If identity remains unknown, qualify the enum or add type context.
Bare identifiers still bind names.

Contextual expressions `.Case`, `.Case(value)`, and `.Case { field: value }`
construct cases under the same independently determined enum identity rule. Local annotations, selected public
parameter/result contracts and later uses can supply it through nested constructors
and generic calls. Selection retains the applied arguments and requested holes.
Expressions do not implicitly borrow, dereference, lift a success or convert errors
to fit the context. An unconstrained `.Ok(value)` does not fall back to `Ok(value)`;
even `.Ok(value)?` cannot invent a missing error type. Payload evaluation,
acquisition and cleanup are the same as for qualified constructors.
A positional case also names a function pointer: `ParseError.Syntax`, or
`.Syntax` when the expected pointer's result determines `ParseError`. Later uses
can supply that type. Calling the pointer transfers its argument into the case;
empty cases are still values. The same rule covers `Some`, `Ok` and `Err` when
their applied types are known. This route requires an applied constructor with fixed origins. Its applied type
can contain a rigid type parameter in the finite whole-owner shapes described in
[function values](#function-values). A constructor pointer does not promise that
a particular tag or input owner survives an unrestricted indirect call. Invocation
with still-opaque results normally needs a checked relay and a concrete caller
boundary. When the checker knows the exact case from its formation or an
immutable local, directly calling that pointer transfers the whole argument
into the case even if the result is still opaque. An `if` can choose among
these constructors when every returning branch has the exact applied
parameter and result types and a known constructor target. The checked
`map_err` projection below can use the same evidence. This route does
not cover first-class generic constructor items, record constructors, or
named/multiple case payloads.

Match guards use shared provisional binding places, as described below.
Copy leaves leave their matched fields initialized; affine leaves transfer them.
The head follows ordinary acquisition: a Copy head copies, while an affine source
stays consumed even if every named leaf copies.
External patterns require every field accessible. A custom-Drop ancestor cannot be
made partial by transferring a non-Copy field. Copy-only and discard decompositions
are allowed: each intact Drop owner is destroyed whole at pattern completion,
running its hook before recursively cleaning its post-hook fields and active variant.
Omitted children are not disposed separately, and copying every field does not skip
the hook. Generic acquisition is fixed by declared or implied Copy evidence, not a
later specialization. Whole-leaf transfer remains allowed.

`let _ = expression` explicitly disposes of its acquired value at the full expression.
Discarded owned fields and omitted remainder components are destroyed in recursive
field-declaration order at pattern completion, before the next statement or arm body.
A consuming catchall destroys the whole acquired owner before its body, including
custom Drop. Named `_guard` bindings retain ordinary lexical lifetime. Borrowed
wildcards release descriptors without destroying referents. Cleanup must remain
compatible with named results and remaining destructor dependencies; discarding a
view of an expression-local owner is allowed, but naming that view does not extend
the owner's lifetime. Unlike named field extraction, consuming destructuring
disposes its unnamed remainder immediately rather than retaining it until lexical
cleanup.

### Inherent methods

Methods live in impl blocks in the nominal type's defining module. Members cannot
collide with fields/variants or each other. They are private unless pub. Associated
functions have no self argument; dot methods declare self first. Implementations
and members may bind type/origin parameters; their bodies are checked once under
their declared contracts, including closed generic owner instantiations.
Implementation bounds accept Copy, Sized and type/origin outlives requirements,
inline or in a where clause, just like function bounds. Members inherit those
requirements and the target's type-formation requirements. Dot calls, qualified
calls and unbound function values must prove them, even when the bounded parameter
does not occur in the member's value signature. Bounds do not affect other impl
blocks or make the nominal type Copy. Drop may repeat nominal bounds but cannot
add stronger requirements.

```vero
struct Cell[T] { value: T }
impl[T: Copy] Cell[T] {
    fn duplicate(self: ref Self) -> (T, T) { (self.value, self.value) }
}
```

Cell[Bytes] remains a valid affine type; only duplicate requires a Copy element.
Type/implementation and member applications retain their separate vectors.
Within an implementation's methods, including custom `Drop`, `Self` names the
exact implementing type with its declared arguments. It needs no application
of its own and cannot be changed by an expected result type. For nominal
targets it also works in record literals and patterns (`Self { ... }`), and
as the prefix of a variant or qualified member (`Self.Name`). Usual access and
member bounds still apply.

Dot receiver adjustment is separate from shared-input borrowing. Qualified calls
such as `Counter.peek(counter)` use the ordinary shared-input rule; qualified
exclusive calls borrow owned storage with `Counter.edit(mut counter)` or lend an
existing descriptor with `Counter.edit(parent)`.

| Receiver shape | Current dot adjustment |
|---|---|
| `self: ref T` | Copy descriptor or shared-borrow a T place |
| `self: mut T` | Reborrow writable T/an existing descriptor, or transfer a fresh/explicitly moved descriptor |
| `self: T` | Acquire T; Copy copies, otherwise a whole owner transfers |

Excess receiver shells may dereference to the declared type under access checks.
Readonly paths never grant exclusive authority; borrowed affine referents cannot be
extracted. Returned loans follow the adjusted referent, not a temporary receiver slot.
Taking an owned receiver acquires at `value.method()`; `(move value).method()` remains
explicit syntax. Dot calls do not automatically form bound method values;
use an explicit closure on a supported capture route.

### Trait methods and associated types

A trait can declare required receiver methods and ordinary associated types.
An `impl Trait for Type` supplies each method body and an equation for each
associated type. An override can inherit its parameter and result types from
the checked requirement. `Self` denotes the target type.
Equations can name `Self` but not sibling `Self` members; methods can use
`Self.Item` to name the selected equation for `Item`.
The compiler checks the requirement before the override and checks all method
bodies, including unused ones. A method override cannot add input requirements
or change the parameter and result types. Argument labels come from the trait,
not the override's local binding names. Use `pub trait` to export the trait;
its implementation methods do not repeat `pub`.

A declaration such as `type Iter: Iterator[Item = Self.Item]` requires the
implementation's `Iter` type to have an implementation of that exact
`Iterator` trait. Its `Item` equation must equal the enclosing implementation's
`Item`, including any origins. Omitting the brackets requires only the trait.
An equality can currently name a sibling `Self` member on the right; its
subject must have a checked implementation or an explicit trait bound that
supplies the required member. The checker verifies the relationship even if no
code calls the implementation. A member stored by value in a requirement,
such as `Iterator.Item` in `Option[Self.Item]`, must be Sized throughout the
implementation's domain. Merely borrowing a member does not require it to be
Sized. Text and JSON declaration inspection include declared associated bounds.

[An owning seed](../tests/fixtures/traits/once/conversion.vro) converts an
affine item into a cursor. [A document selection](../tests/fixtures/text/parsed_reload/conversion.vro)
transfers a cursor with its document origin. Both implement the traits from
`std.iter`. An explicit `into_iter` call is an ordinary consuming trait call,
not an implicit conversion.

The implementation must belong to the defining module of the trait or the
nominal type. Headed targets are records, enums, `bool`, the built-in integer
types, `List[T]`, and references. Implementations for built-in heads belong to
the trait's defining module. Shared and exclusive
slice references are distinct heads, as are `int` and `i64`, and `uint` and `u64`,
even on targets where the corresponding integer widths match. Aliases do not
change the owner or permit
another implementation. Each type or origin slot must use a distinct
implementation binder, and every binder must occur in the head. Binder order
can differ from the target's slot order. Equations must hold throughout the
implementation's domain. Forming the target still requires its existing bounds,
such as a slice reference's `T: origin data` requirement.

A record or enum implementation may require another trait on a type parameter,
as in `impl[T: Measure] Measure for Tagged[T]`. Neither trait can have associated
types on this route. The guard is a requirement for trait membership, not to
form the type: `Tagged[Bytes]` is still a valid type if `Bytes` does not implement
`Measure`. The impl body may use the guard; calls and applied function values
must prove it from actual type arguments or the caller's declared bounds.

Specialized heads are not supported. Two implementations of the same trait for
that head overlap regardless of binder names, order or guards.

A blanket implementation can target a single type parameter with one positive
trait bound and an optional Sized bound. Both traits and the blanket must
belong to the same defining module. Blanket chains and multiple blankets for
one trait are not supported. A type-specific implementation conflicts if its
head can also satisfy the blanket's premise, even if no call uses it. The more
specific implementation does not take precedence.

An equation in the blanket can project from the declared bound, using
`type[I as Iterator].Item` to name the exact trait. The standard
`impl[I: Iterator] IntoIterator for I where I: Sized` keeps `Iter = I`
and uses the same item type. The Sized bound lets conversion return the cursor
by value; conversion acquires the existing cursor without allocating or
stepping it.
Lists, slice references, and other sources that are not cursors still use
explicit conversions.

A reference implementation can have the form
`impl[origin d, I: Iterator] Iterator for mut[d] I`: its sole guard is the same
trait on the referent. Its equations can project from that guard. The standard
implementation reborrows the original cursor for one `next` and returns its
whole result, with the same `Item`. Trait resolution removes a reference layer
at each forwarding step. This head is separate from `mut[d] Slice[T]`, which
keeps its explicit conversion to an element cursor.

Dot calls prefer an inherent method, then a callable field, then an in-scope
trait method. A trait is in scope in its defining module or when its name is
brought in by a member import; a module alias alone does not activate its traits.
If more than one trait supplies a method, qualify the call (for example
`document.Iterator.next(mut cursor)`). There is no retry based on argument types,
expected result, or access failure. Dot calls use the usual receiver adjustment.
A qualified call supplies the receiver as an ordinary input and uses ordinary
argument preparation and evaluation order. For a `mut Self` requirement the
argument's referent is `Self`; `Iterator.next(mut link)` can therefore select
`Self = mut[d] I`. For a by-value `Self`, the entire receiver is the subject.
In contrast, `link.next()` can reborrow the cursor through an immutable
reference binding without borrowing the binding itself.

The [row cursor](../tests/fixtures/text/parsed_reload/row_cursor.vro) calls
`Iterator.next` from another module. Its [implementation](../examples/text-records/document/lib.vro)
sets `Item` to `RowView[origin doc]` without tying that origin to the fresh
exclusive receiver. The [owned cursor](../tests/fixtures/traits/once/main.vro) uses
`impl[T] Iterator for Once[T]` with `Item = T`. Both a direct call and an extracted
`pull[T](cursor: mut Once[T])` can transfer an affine item carrying its own loan.
The helper knows the nominal head `Once`; it does not need to know `T`.

A trait method may declare its own type parameters and project a member from
one of those parameters. An override can inherit those binders and the method
signature, or write matching binders and types. It cannot add a caller
requirement. Calls on a known nominal receiver infer method types from ordinary
inputs or accept them explicitly. On opaque trait-bounded receivers, only the
[projected writer route](#bytes-and-builtins) below admits method type parameters.

A named function can bound a type parameter with an unapplied trait. For
example, `fn keep[I: Iterator](cursor: I) -> I { cursor }` accepts a nominal
implementation or a caller's type parameter with the same bound. Applying this
function as a pointer also requires the bound. Public functions cannot name
private traits in their bounds.

A named function can use `I.Item` in a parameter or result type when exactly
one bound on `I` declares `Item`. The signature's projection subject must be
declared on the function itself, not inherited from an `impl`. At a call for
such a signature, write `I` explicitly or infer it from a separate input, such
as `cursor: mut I`. The selected implementation's equation fixes `Item`; projected
inputs wait for that equation before choosing how to borrow or acquire their
arguments. The compiler does not infer `I` from `I.Item`. Function-pointer formation
still requires an explicit `I` when the signature itself uses the projection.

A function body can name a projected type from a declared bound even when that
member is absent from the signature. `I.Item` selects the unique matching
bound; in a local type annotation, `type[I as Trait].Item` names it explicitly.
A helper can infer the same equation from the caller's bound and a separately
determined subject. These body-only uses add no call arguments or inference
requirements. They cannot make an unsized member storable by value. The
[local projection fixture](../tests/fixtures/traits/local_projection/helpers.vro)
exercises an unsized phantom argument, a callback body, and
`I.Iter.Item = I.Item` from the `IntoIterator` bound. A bound does not by itself
admit all operations on a projected type.
The [affine relay](../tests/fixtures/traits/projection/main.vro) transfers an item
carrying a loan without changing when the caller may mutate its backing storage.

A generic body can call a requirement with a shared `ref Self` receiver.
Additional inputs can be scalars, shared references to scalars, `ByteView` or
`TextView`. Results can be scalars, `void`, either view type, or `Result` with a
scalar or `void` success and one of those error types. A returned view needs a
same-type view input whose declared origin outlives the result. This subset does
not cover requirements that could supply the view from the receiver.

Names and defaults come from the requirement. Arguments are prepared in written
order, and an argument that exits cancels the call. The
[weighting helper](../tests/fixtures/traits/bound_shared/measure.vro) composes
calls and can itself be called from another generic function or through a fixed
function pointer. The [borrowed error example](../tests/fixtures/traits/bound_shared/borrowed_error.vro)
uses `?` between two bound calls. An application such as
`rule.trim[origin data](input, hint)` supplies written method origins; receiver
and other elided origins are still inferred. Exclusive inputs and associated
results are outside this shared subset.

A scalar helper such as `fn advance[C: Tick](counter: mut C, delta: int) -> int`
can call a matching `mut Self` requirement on its original receiver. The helper
has one type parameter, one opaque receiver in its first input, and only scalar
inputs and a scalar or `void` result beyond that receiver. Calls can compose with
other helpers of this shape on the same receiver. The prepared address still
has to satisfy the input type if another argument exits, but the loan is not
activated and the method does not run.

At a concrete call, the checker uses the continuing slot's type and captured
address. It does not assume each shared descriptor stays in the same field.
Both swapping two views and leaving them untouched have the same public call
effect; an extracted view may retain either compatible backing. This route
requires an exact caller slot with a finite layout of shared descriptors. It
does not open an exclusive-descriptor or repeated borrowed element layout or
expose an owned opaque value to mutation before returning it.

A writer helper can also preserve a checked associated error:

```vero
import std.io.Write

fn write_pair[W: Write](output: mut W, first: ByteView, second: ByteView) -> Result[void, W.Error] {
    output.write_all(first)?
    output.write_all(second)
}
```

The helper's signature identifies one matching requirement on its original
mutable receiver: one `ByteView` with an independent invocation origin and
a `Result[void, Self.Error]` result. The one mutable writer may appear anywhere
in the helper's parameter list. Other inputs can be scalars, byte or text
views, or shared references to closed, borrow-free values with independent
origins. The helper can choose the bytes to send, compose calls, or return
success without invoking the requirement. It can also carry `W.Error` in one
field of an error record with no custom `Drop`; the other fields must be
closed, borrow-free and need no cleanup. The [hosted report renderer](../examples/text-records/report/output.vro)
uses this to attach a Count/Sum stage without changing the writer's error.
At a concrete call the receiver and error need finite shared
descriptor layouts. The error may retain compatible backing reached through
the receiver, not the independent request's short loan. The compiler uses the
checked implementation interface, without reading the implementation body to
decide which calls or failures occur. The same subset works for user-defined
traits with the matching shape. Other associated-result signatures and
unresolved nested layouts remain unsupported.

A separate bound relay is available for an iterator-style requirement:

```vero
fn pull[I: Iterator](cursor: mut I) -> Option[I.Item] {
    cursor.next()
}
```

The signature must identify one matching requirement. Each returning path
either steps the original receiver once and returns the whole outcome unchanged,
or returns `None` without stepping. The helper can bind and move the whole
outcome through local blocks and choose between those paths with a condition.
A separate no-argument helper returning a scalar or an optional scalar can
supply the condition; propagating its `None` with `?` must precede the step.
The relay cannot unpack or discard the step result, use the receiver separately,
or step in a loop. A named call must fix an implementation; it
checks both the yielded item's loans and continuing cursor storage. The
[owning cursor](../tests/fixtures/traits/once/main.vro) and
[document cursor](../tests/fixtures/text/parsed_reload/row_cursor.vro) exercise
these rules with the standard `Iterator`; the same step shape also works
with a user-defined trait.

A consuming helper can relay the standard `IntoIterator` requirement:

```vero
import std.iter
import iter.IntoIterator

fn adapt[I: IntoIterator](source: I) -> I.Iter {
    source.into_iter()
}
```

The body moves the original parameter and returns the whole cursor. It cannot
add another step, use a bound that makes `I` Copy, or substitute a different
trait named `IntoIterator`. A named call fixes the implementation from the actual
source type and retains the selected conversion's loans.

A projection carries the trait bound declared on its associated member. With
`type Iter: Iterator[Item = Self.Item]`, a helper can step the projected cursor:

```vero
fn step[I: IntoIterator](cursor: mut I.Iter) -> Option[I.Item] {
    cursor.next()
}
```

The equality must identify the exact result member on the same `I`. A bare
`Iter: Iterator` lets a generic caller use the trait bound, but does not relate
the result to `I.Item`. The same single-step and untouched-`None` rules apply.
Name `I` at a call to `step`: the argument's cursor type does not identify which
source type produced it.

A relay can return another named relay's whole outcome, including an imported
helper. Pass the original parameter by its bare name: a step reborrows it and a
conversion acquires it. Both helpers must select the same requirement with the
same applied input and result types. Forwarding between two projected `step`
helpers works; forwarding from `step[I: IntoIterator]` to `pull[I.Iter]` is not
yet supported. Only the path that does not call the step leaves the cursor
untouched. An invoked step can update the cursor and still return `.None`.

Calling both `into_iter` and `next` through bounds in one generic body is not
yet supported. Other bound calls and function values of these helpers are
also unsupported. A [for loop](#expressions-control-flow-and-errors) can
select an explicit or blanket conversion for a known cursor type without
either helper.
Implementation parameters are matched by position. Names and `var` on an
override bind locals; callers use the requirement's parameter names and
defaults. Written types must still match the requirement, and an override
cannot strengthen its input bounds. If an inherited method origin has the same
name as an impl origin, the impl name remains in lexical scope. Write the
method binder with a distinct name to refer to that independent origin
explicitly.

Qualified projections outside local type annotations, blanket equations and
guarded reference equations, projections in generic bounds or nested pointers,
trait bounds on data
declarations, additional kinds of implementation guards, trait parameters,
default methods, and associated families remain unsupported.

### References and function origins

`ref T` and `mut T` are shared and exclusive reference types. Write `ref[a] T`
or `mut[a] T` to name an origin, or use `[_]` to request inference explicitly.
An origin bracket belongs to the type, not to the borrowing expression.
`ref place` borrows shared; `mut place` requires writable authority and creates exclusive
access; `deref reference` names the target place of one reference layer. Field/method
lookup follows references. Shared children
suspend parent writes; exclusive children suspend conflicting reads/writes. Last use
can end a loan without destroying storage. Relocation preserves children; replacing
a descriptor does not retarget prior children. A shared path cannot exercise an
embedded exclusive descriptor. Record fields can be disjoint; unequal collection
indexes do not by themselves prove disjointness. Coarse call-result footprints can
also prevent proving that two retained exclusive field loans are disjoint, even
when both are projected through one returned descriptor.

Origins express validity, not addresses or disjointness. Bind and apply them
with `origin a`, as in `fn keep[origin a, T]` and `ByteView[origin a]`.
The marker distinguishes origins from same-spelled type names. Apostrophes
are reserved for loop labels, not origin names. `origin a: b` means a outlives b;
`T: origin a` preserves embedded validity. Input well-formedness supplies implied bounds;
output requirements must follow from them, not strengthen callers by body inference.
Nominal definitions and alias definitions declare their origins explicitly. In
function inputs/results, records, enums and aliases can omit their origin arguments
while supplying required types, or omit the entire list when they have only origins.
`origin _` also requests inference in those positions. Each omitted input origin is distinct
and adds no explicit call slot; it does not select a nearby named origin. Fields and
alias definitions cannot introduce unnamed origins.

Before selecting an omitted result origin, declared bounds and input-implied
well-formedness facts identify origins equivalent to `static`. These do not compete
with nonstatic candidates or count as origin-bearing inputs. A result reference's
own origin uses a sole remaining outer parameter-reference origin, or otherwise
one distinct nonstatic origin across expanded input types. A result view's or
nominal argument's carried origin can use the outer borrow of its sole
nonstatic-origin-bearing input; otherwise it requires one distinct nonstatic input
origin. If none remain, a genuine expanded static input candidate supplies `static`;
an unused static bound or an erased alias argument supplies no candidate.
Thus receiver-only getters stay concise, but unrelated references do not take
priority over another data-bearing input. Multiple candidates require a named
result relation. Aliases expand before choosing, and repeated
occurrences of one omitted alias argument must agree, including retained validation
terms. Output bounds remain obligations, not extra input assumptions. Body checking
never retries a different default. This does not infer inner invariant relationships;
for example, `mut mut[data] T` generally needs the named inner data origin.
Static labels therefore do not make a borrowed result ambiguous. Filtering also
changes the formerly selected default when a static reference competes with a
nonstatic view: the result now follows the view. Name an explicit static result
to preserve independence. A local reference to a descriptor containing static data
still contributes its nonstatic storage origin; `T: origin static` does not make its slot
static. These are the [accepted named-interface defaults](spec/02-ownership-and-borrowing.md#origins-elision-and-variance);
closure/environment fallback is not needed by the supported empty environment and
is not implemented for captures.
Implicit parameter-storage loans are call-local and cannot escape. Actual static storage, not a type bound alone, is needed for a static
borrowed value. Shared borrowing of a non-place value, such as `inspect(&1)`,
materializes an owner for the current full expression. A view binding cannot retain
that temporary, and numeric literals are not promoted to static storage. Exclusive
borrowing still requires writable storage; `mut 1` rejects.

Nominal origin applications are currently invariant even where safe covariance is
accepted for the redesign. Simple shared descriptor copies may shorten. Mutably
borrowed slots retain their declared origin requirements. Copying a shared descriptor
retains its data origin without adding a dependency on its current slot. A child
lent through an exclusive descriptor in continuing borrowed storage retains that
slot, is limited to the outer storage origin, and prevents slot replacement or
destruction while live. Inherited storage dependencies survive later shared copies.
Whole `replace`/`swap` transport is different: a displaced owned descriptor keeps
its data origin. Lending from an owned local descriptor adds no guard on that local
slot; moving or rebinding it does not retarget existing children.
Implicit field and receiver access still loads the reference descriptor's storage.
A moved exclusive descriptor cannot be reused even when its referent remains alive
or a transferred descendant has ended.
Moving an aggregate preserves embedded obligations. Copies and reborrows keep
their captured validity and storage dependencies when the supplying descriptor is
rebound; references still observe their referent's current contents. When an
application origin gains a later bound, every value actually supplied to it must
still satisfy that bound, including suppliers replaced meanwhile.
Empty/cleared typed storage does not silently erase its type's outlives requirements
or permit arbitrary retyping. An absent alternative adds no competing borrow to a
value whose actual descriptors have stronger validity. Entirely absent payloads
still retain their declared lifetimes for hypothetical source checking; missing
information about descriptor contents alone does not establish absence.

Calls conservatively retain every compatible input allowed by declared result origins,
not the private body's chosen input. Private body permission matrices no longer grant
caller access. Finite known result capability routes, including through returned
references, must be jointly usable on every exit,
including against continuing caller slots. Returning a child while its stored parent
is suspended is allowed; returning that suspended parent is rejected even in an
uncalled definition. This grants no inverse permission to exercise caller slots while
holding results, and no special post-slot privilege for a void-returning helper.
Calls can preserve existing peer relationships when closed mandatory descriptor
storage permits only whole transport at the declared origins. Repeated helpers on
split borrowed parts can therefore retain those peers without returning the context.
This is not a blanket poststate promise: compatible replacements and extractable
variant/element slots, and opaque families, keep conservative lending alternatives.
An unrelated shorter optional slot supplies no longer-lived replacement. Finite
transitions preserve a current parent's permission to its ready child, never the
inverse permission to reacquire that suspended parent.
Overlapping pools of same-typed exclusive suppliers still lose permutation precision.
Owning named records can return jointly usable peers explicitly. Returning a
reference to a suspended descriptor is not an escape from this obligation. Result
projection guarantees belong to that returned view, not to every underlying slot.
Writes invalidate affected projections; unchanged sibling fields keep theirs. A
later reborrow still creates its real storage guard and suspension.

Exclusive results and writable descriptor slots have a checked interface
minimum for validity and entitled lineage whenever present on normal return.
Finite shared results and writable shared-descriptor slots likewise promise
conditional validity, without exclusive lineage or permissions. Producers validate
these contracts on every cleaned exit; named and pointer calls use the same
contracts and retain every compatible actual supplier. Recursive calls may assume
the normal-return contract, not termination, physical presence or supplier identity.
Independently established publication remains grounded: a source-less recursive
cycle does not establish extra descriptor validity or lineage merely by being well
typed. Repeated shared-descriptor validity and whole-value promises retain their
existing proof limits; recursive borrowed schemas remain staged. The complete modular interface policy is
not implemented. Origins alone supply neither actual data nor usable authority.
Unknown mutable calls invalidate affected refinements, not actual loans.

Shared paths may alias a finite resource containing exclusive descriptors, including
through aggregate construction, helper results, generic transport, and finite address
choices. Their observations identify current descriptor values, not independent
exclusive peers. A later exclusive child still suspends reads through those views;
readonly exposure grants no write authority. This does not identify collection members.

Finite owned exclusive fields/variant payloads, including through references, are
supported within current checks. Inactive payloads and empty collections create no
physical descriptor or permission; conditional proof is not manufactured presence.
After a slot-limited child ends, its continuing mutable slot may be replaced.
Whole displaced descriptors retain their original referents independently of that
slot. Storage guards are checked separately from access permissions. Finite conditional
joins preserve whether a guard-holder and target can coexist, including a returned
parent versus a child stored only on the opposite branch. A new borrowed-slot load
adds its guard unconditionally; it cannot reuse that earlier absence guarantee.
Grounded, supplier-less generic outputs such as
`fn empty[T]() -> Result[T, i64] { Err(0) }` and flat `List[T]` factories now work
through whole-value wrappers and cleanup, including borrowed T. This proves only
that the T occurrence is vacant; it imports no private tag, fabricated descriptor
contents or supplier. Real supplied values and later population still retain their
backing loans.
Whole-family collection forwarding such as `fn pass[T](values: List[T]) -> List[T]`
now works for opaque T, borrow-free graphs, and captured Shared descriptors, including
through Result and `?`, without Copy/static bounds or a ban on Drop. Every eligible formal
supplier contributes its full graph, loans, guards, and call obligations.
Opaque generic code may wrap, forward, and destroy a ready Ex-bearing actual without
projecting T or rechecking its specialized body. Its outer call still checks the
actual input envelope and accounts for cleanup and any ordinary caller-slot effects. Mutable generic helpers
may also forward, insert into, and exchange a whole `List[T]`, including supported
known Exclusive member graphs and nested whole-T collections within the limits above.
Complete population updates keep every eligible supplier, rather than a private
chosen member. Ambiguous destinations retain unselected old alternatives weakly.

Exclusive frontiers, including generic and borrowing referents, remain jointly usable through
mutable helpers when their last storage receivers have the same declared
origin and the callee's rigid bounds cannot prove that it outlives their embedded
data origins. Declaration-proved equivalent storage origins also share this limit;
equal caller substitutions do not.
This includes independent receivers, multiple fields, and repeated members below
whole collection receivers. For example, an ordinary helper can repeatedly exchange
two borrowed descriptor slots without making their referents appear to alias:

```vero
fn exchange[origin s, origin data](left: mut[s] mut[data] i64, right: mut[s] mut[data] i64) -> void {
    swap(mut deref left, mut deref right)
}
```

Producers check the complete eligible group after cleanup on every normal exit,
including its finite declared pointee capabilities and descriptor-storage obligations.
Joint referent usability alone does not discharge a real descriptor-storage loan;
the separately checked compatibility belongs only to the qualified current values.
Receiver identities and addresses remain separate. This also covers concrete nested
descriptor lists through repeated and imported helpers:

```vero
fn forward[origin p, origin data](xs: List[mut[p] mut[data] i64]) -> List[mut[p] mut[data] i64] {
    xs
}
```

The same header could return an empty list; it promises neither a member count nor
which pointers survive. If a call may update several possible slots, joint
compatibility also has to hold for untouched old alternatives and every exposed
argument. Acquiring the result is directional: those old alternatives must be able
to hold the actual inputs, but need not be exercisable while the inputs or result
are held. This weaker guarantee does not restore access to suspended parents.
Imported packet helpers now exercise this distinction through whole-value generic
forwarding and repeated concrete calls in a loop. Readonly getter paths and live
views still prevent mutation or carrier consumption. Opaque family effects and
general nested resource publication remain limited.
Owned Exclusive result leaves also join each eligible current storage group when
its rigid receiver origin cannot outlive the result origin. The compiler checks
each combined group independently after cleanup; a short result that borrows
through current storage does not qualify. This does not equate unrelated groups.
The promise supplies neither missing descriptor contents nor exact member addresses,
and does not release outside children or make suspended values generally usable.

Grounded concrete empty-list and error factories also compose through helpers,
insertion, and cleanup within the borrow-free-referent boundary, including composed
Drop-bearing members. Calls retain checked conditional validity and lineage without
predicting a private tag or length.
Independently rooted output data has an opaque alias footprint, not an invented physical
address: new owned backing remains independent, while incoming sources, outside loans,
and unknown provenance remain conservative. Actual inserted or supplied references
retain their own backing dependencies.
Indexed affine elements remain nontaking. No population envelope proves that two
indices identify independent referents or supplies an exact member holder; a shared
access path still clamps embedded exclusive references to shared access.
Source-less cycles cannot bootstrap established collection/family proofs;
unconditional bottom-result factories remain restricted. Results without raw suppliers remain conservative when an unresolved
opaque incoming family could supply data. General resource-bearing Exclusive collection
members beyond the admitted concrete referent shapes, recursive borrowed schemas,
and Element/coarse hidden descriptor writes remain restricted. Mutable calls and
nested collection-summary widening may conservatively forget vacancy. Current implementation rationale is in
[compiler architecture](compiler-semantics.md), not an accepted API-summary language.

Loans and initialization join only continuing control paths. Loop fixed points include
entry/backedges; reused sites do not equate old/new descriptor identities. Finite
chosen exclusive roots can direct assignment/calls to one of several destinations
without retargeting earlier results; more general correlations remain conservative.
Each reference layer has its own origin and access contract. For example,
`ref mut T` is a shared reference to an exclusive descriptor. Retain a nested
reference by borrowing a named descriptor (`let p = ref value; let nested: ref ref i64 = ref p`),
not by storing `ref ref value`, whose inner descriptor is temporary.

## Expressions, control flow, and errors

Calls, operands, and record initializers evaluate left-to-right; Boolean `and`/`or`
short-circuit. `if` and `match` are expressions with agreeing continuing result types.
`else if` is nested branching. Group record constructors in control-flow conditions
or scrutinees whose braces would otherwise open the required body.

Each `if`/`while` condition and each evaluated `and`/`or` operand has its own temporary
region. Acquire and freeze its bool, then destroy remaining auxiliary owners before
entering a branch/body, exiting the loop, or continuing the logical expression.
Cleanup can mutate the bool's source, but does not change that frozen decision.
Only that region ends: earlier prepared outer arguments remain alive. Ordinary
bool-valued arguments do not gain an early-cleanup boundary. Loans published by
cleanup remain in their surviving holders.

`while` requires bool and a void-valued continuing body; `loop` takes its result from
agreeing break values and has a void continuing body. With no structurally reachable
break it is never. While breaks carry no written value. Apostrophe labels select
outer loops; break/continue unwind only crossed lexical/expression regions. Constant
branches still check: `while true` remains void and an `if false { break 1 }` still
contributes a structurally possible loop result. Diverging operands skip the unfinished
operation while preserving earlier completed effects. An expression of type `never`
produces no dummy value.

`if let PATTERN = VALUE { ... } else { ... }` uses ordinary match pattern
selection, with bindings visible only in the then block. A failed pattern
cleans the acquired value and supporting temporaries before the else block.
A successful pattern disposes ignored owned parts before the body but keeps
supporting temporaries through the surrounding expression. An omitted else
requires a continuing then block to return void. A proved irrefutable pattern
warns and the written else is still checked.

`while let PATTERN = VALUE { ... }` evaluates and matches `VALUE` at the start
of each iteration. A failed pattern cleans the head before leaving the loop.
On success, bindings are scoped to the body; they clean up before the head's
remaining support on fallthrough, `continue`, `break`, or return. As with `while`,
a continuing body must be void, `break` takes no value, and loop labels work.
An irrefutable pattern warns and cannot itself end the loop.

`for PATTERN in VALUE { ... }` evaluates `VALUE` once and calls the standard
`IntoIterator.into_iter` on it. The loop calls the standard `Iterator.next` on
its cursor until `None`. The item pattern must cover every item; its bindings
are scoped to the body. The cursor is destroyed on exhaustion or when control
leaves the loop, after cleaning up the current item. A yielded row can retain
its document loan after the cursor is gone. The body and labeled jumps follow
the same rules as `while`.

The applicable implementations are selected statically. An inherent method
or an unrelated trait with the same name does not change the protocol. No
import is needed at the loop site. See the [owning loop](../tests/fixtures/traits/once/for_loop.vro)
and [document loop](../tests/fixtures/text/parsed_reload/for_loop.vro).

Use `for item in list` to consume a `List[T]` and take ownership of each element
in index order. The cursor takes over the list allocation without allocating or
shifting elements. Each step moves one actual element without requiring `T: Copy`.
If the loop exits early, the cursor destroys only the unvisited suffix, in order.
A yielded item can retain its own backing loans after the cursor ends. The
[pool helper](../examples/resources/explicit_pool.vro) uses an owning loop to
release a list of leases explicitly, in insertion order.

Use `for item in list.view()` to walk a shared slice in index order.
`ref[data] Slice[T]` yields `ref[data] T` without copying or moving elements.
Each reference can outlive the cursor and retains the slice's backing loan
until its last use. The [histogram caller](../examples/pgm-inspect/README.md)
uses this directly. The [affine-element example](../tests/fixtures/traits/shared_elements.vro)
shows the equivalent explicit `iter.elements` adapter.

Use `for item in list.view_mut()` to edit elements in order. A
`mut[data] Slice[T]` yields disjoint `mut[data] T` items. The cursor retains
only the unvisited suffix and does not own any elements. You can keep items
across steps or return one from the loop. Ending the cursor does not end those
loans: removing elements or growing the list still conflicts while a yielded
reference is live. See the [mutable row example](../tests/fixtures/traits/mutable_elements.vro).

Use `for item in mut cursor` to step a known cursor without consuming it.
When the loop exits, it drops the temporary reference, not the cursor or its
unvisited items. The caller can resume with `cursor.next()` or another loop.
A returned item can still retain its own backing loans. The [ByteMap test](../examples/byte-map/map.test.vro)
breaks after the first entry and reads the second from the original cursor.

The current `ByteView` type is distinct from `ref Slice[u8]`. Loops in a generic
body over a type known only by a trait bound are not yet supported.

An arm body is an expression or a braced block. A comma separates an expression
arm from the next arm; it is optional before the closing brace of the match.
Braced arms may also be separated by a newline. Both forms use the same binding
scope, result preparation, and cleanup. For example, `match x { Some(n) => n,
.None => 0 }` returns the payload or zero. `vero fmt` preserves the written arm
form. Matches are exhaustive, with an optional last catchall. Duplicate variants, multiple
catchalls, or arms after a catchall diagnose. Without catchall every inhabited variant
must appear. A whole binding whose name matches an empty variant of the
scrutinee's enum reports W003, including in a final arm and through borrowed
scrutinees. It still binds and catches all remaining values; write `.Case` to
match only that variant. Impossible written arms still check but add no
continuing edge/result.
Records and tuples need inhabited components, enums an inhabited alternative,
references an inhabited referent; empty lists are inhabited. Empty match requires a proved uninhabited value.

Matching follows ordinary acquisition:

| Form | Behavior |
|---|---|
| `match value` | Acquire the scrutinee: Copy or ownership transfer; owning leaves bind by value |
| `match ref value` | Shared inspection; structural patterns peel reference shells and bind leaves by shared reference |
| `match mut value` | Exclusive inspection; leaves bind by exclusive reference |

Structural patterns peel reference shells only to reach the tested shape; a
whole/wildcard pattern does not implicitly dereference. Through a shared parent a
field binds `ref T` even when T is Copy, and a stored `mut[data] T` binds
`ref[slot] mut[data] T`; an exclusive parent yields `mut[slot] mut[data] T`. Shared
shells clamp nested access read-only. `match reference` acquires the descriptor
itself before structural matching, so an exclusive descriptor is transferred;
write `match mut deref reference` to reborrow when the original must remain usable.
Pattern bindings freeze at declaration checking: specialization does not turn a
transfer into a copy or add a shared-to-exclusive upgrade. Newly borrowed patterns
retain type-validity evidence; transferred reference patterns use the ordinary
validity-region relation. Nested records and tuples inherit the adjusted access.

A binding leaf names the resulting value. For example, `if let Some(item) =
values.get_mut(0) { deref item += 1 }` acquires the exclusive descriptor returned
by the accessor. The same `Some(item)` on a borrowed Option instead binds a
reference to its payload slot. Record patterns use `field: name` (or shorthand
`field`); no leaf uses a `ref name` or `mut name` prefix. Use `var name` when
the slot itself must be writable. Alternatives must agree on binding permissions.

Custom Drop prevents ownership-removing field transfers through that ancestor, not Copy-only
decomposition. Residual owners and consuming catchalls use immediate disposal as
described above.

Current arm syntax is a record pattern `Record { field: pattern, .. }`, a constructor
path, a bool or integer literal, an inclusive integer range `low..=high`, `_`, or a whole binding name (optionally
`var name`), optionally followed by `if condition`. bool matches require both literals or a final unguarded catchall; duplicate unguarded bool
arms diagnose. Integer matches require every value of the selected type covered
by literals/ranges or a final catchall. Bounds are integer literals of that same
type, including negated signed literals and decimal/hexadecimal/binary spellings.
Native int/uint additionally require a final wildcard or whole binding, even when
ranges cover the current target's domain. Both bounds must fit even in an empty
or unreachable arm. Literal magnitudes do not select a fitting width: ordinary inference and the int default still apply.
Ranges overlap in source order, so `0..=9`, `10..=15`, `0..=255` is an exhaustive
u8 match. Reversed ranges are empty. Fully covered and empty arms still undergo
source checking but contribute no continuing type or state. Open-ended, floating,
and computed bounds reject.

An unguarded whole binding acquires the scrutinee without dereferencing it and must be the
final arm. It may follow constructor arms: their tests inspect the same acquired value, but
neither transfer payloads nor destroy components on a failed test. A catchall on a
reference preserves every descriptor layer, even after a constructor test peeled
those layers. bool and integer tests likewise inspect through references without
changing a catchall's descriptor type. Root record patterns and scalar leaves in
nested record or variant payload patterns can have bool or integer literal/range
tests. A record's tests form a conjunction; exhaustiveness covers combinations of field values, not
each field independently. Repeated constructors retain separate remaining payload
cases: `Ok(0..=9)` followed by `Ok(item)` covers the rest of Ok, not Err.
Variant payloads are inspected only after their tag succeeds; root records require
no tag test. All scalar tests precede binding acquisition and disposal. Failed
candidates leave the acquired head whole for later arms. Whole-payload bindings
preserve the original payload's descriptor layers. Nested constructor tags are
tested before their payloads, and an impossible nested case does not erase an
inhabited sibling. A wildcard-only match
discards the scrutinee without dereferencing it.

Match patterns admit recursive alternatives: `Ok(item) | Err(item)` or
`Record { field: (Case.A(item) | Case.B(item)) }`. A nested field/payload choice
must be parenthesized. Every alternative binds the same names with one type,
writability and owned/borrowed acquisition kind per name. Overlap within an arm
is allowed; duplicate-arm diagnostics apply across unguarded source arms.
Selection considers complete candidates in written order, with earlier nested
choices varying more slowly. A failed candidate transfers and destroys nothing.
Only the selected candidate installs bindings in its written order, disposes
anonymous residue in aggregate order, and runs the body. Named cleanup reverses
that selected written order, including returns, `?`, break and continue. The
lexical body has one checked type solution; each candidate's borrowing and cleanup
must satisfy it. Declarations retain that same selected order until their original
lexical scope ends; they do not introduce a new source scope. Their alternatives
must jointly cover the head after ordinary inference and numeric defaulting unless
an early-exit else handles failure.
A guard, `pattern if condition => { body }`, runs only after all of that candidate's
predicates succeed. Its condition must be bool. Pattern names retain their prospective
body types but expose shared places: Copy reads, shared borrows and Shared receiver
methods work; affine moves, consuming calls, mutation, replacement and exclusive
borrows reject. This includes bindings whose body types are exclusive references.
The body regains its ordinary binding permissions after selection.

An owning name aliases the actual matched storage. A borrowed name exposes a
provisional reference descriptor: borrowing its slot cannot escape the attempt.
Dereferencing it instead addresses the real matched place. Real owner and stored
exclusive-descriptor leases remain; shared descriptor copies retain their independent
data origins. No provisional slot is promoted into the body.

The bool is frozen before guard-expression cleanup. False retries the next complete
candidate in the same arm, then later arms, without acquiring bindings or discarding
residue. Real side effects, outer-owner moves and loans surviving cleanup remain and
constrain those attempts. Overlapping alternatives can therefore run the guard again;
a repeated move must be valid on each actual path. True acquires bindings and disposes
residue before the body. Supporting temporaries from the scrutinee stay alive
through the surrounding full expression, including an immediate outer consumer
of a borrowed match result. They cannot back a view that escapes that expression.
Earlier prepared outer arguments remain independent of the match. Returning,
propagating an error, breaking or continuing from a guard cleans the still-whole
scrutinee, not uninstalled binding owners, and cleans support on the crossed exit.

Guarded arms contribute no exhaustiveness, even for a literal true condition. An
unguarded arm must cover each remaining case. Guards belong only to match arms, not
declarations. Predicate, guard and body replay share the explicit pattern-work budget;
checked/native code and frame size can grow with distinct retry histories. No cost
improvement or arbitrary-input stack-safety claim follows.

Record decomposition in declarations, root arms and variant payloads follows safe
reference shells at each record node, including reference-valued fields. A shared shell
clamps all deeper bindings to shared access. Peeling stops at every binding leaf:
Copy scalar fields are still borrowed, and a stored reference leaf keeps its
reference layers. Moving a holder containing an exclusive descriptor can lend its
referent without a new lease on the consumed holder slot; borrowing that holder
retains the real descriptor-slot lease. Each decomposed record needs visibility
and the selected access, even with no leaves. Owning decomposition preserves
intact custom-Drop nodes for whole cleanup; inspecting a referenced Drop-bearing
record never destroys that referent.
Explicit nominal arguments and aliases constrain the inspected record, not the
reference shells around the initializer.

Result has explicit Ok/Err construction. `?` acquires a Result once and yields its
actual success payload in the surrounding expression region. If public type facts
prove its error uninhabited, extraction also works in functions returning plain T
or void. Generic errors without that proof remain possibly inhabited: they require
an enclosing Result with the same physical error type, allowing ordinary safe
origin adaptation. A known Ok tag, private body or favorable specialization does
not supply an empty-error proof. Ordinary inference must determine the operand's
error type; `?` never invents never to make extraction apply. A proved-empty error
needs no conversion or error-return destination, but acquisition, borrowing and
cleanup still apply under the [extraction rule](spec/04-control-and-errors.md#result-first-error-handling).

`option?` acquires a standard `Option[T]` once. Some yields its actual T in the
surrounding expression region; None returns None from the enclosing function
with ordinary return cleanup, including cancellation of any such interrupted call.
The enclosing return type must be a standard Option, but need not have the same
payload type. Aliases of the standard Option work; an unrelated enum with the same
name or variants does not. A known Some does not waive the destination requirement.
Use `ok_or` or a match to choose how absence becomes an error in Result code.

`result catch pattern => { body }` recovers lexically from an owned Result. It
forwards the actual Ok payload; on Err it binds the actual error with an
irrefutable pattern under public type facts. Names, `_`, `var` leaves, records,
constructors and full-domain integer patterns use the ordinary pattern rules.
Guards and or-patterns are not allowed. A known Ok value or private producer body
does not excuse a selective error pattern. A reference is not an owning Result;
explicitly dereferencing a Copy Result uses ordinary acquisition, while affine
extraction from borrowed storage rejects.

```vero
fn recover[T](value: Result[T, T]) -> T {
    value catch error => { error }
}
```

On failure, catch disposes ignored error components and cleans operand
auxiliaries before entering the handler. On success, supporting temporaries
remain in the surrounding expression. A temporary-backed success payload can
reach an immediate consumer even if a continuing handler selects a different
backing, when the checker proves each view's backing is initialized on the paths
that retain it. Neither path extends a temporary beyond the surrounding expression. Earlier prepared outer arguments and
reservations remain until their ordinary call or abandonment. The handler is not
a callback: it acquires outer owners only along its executed path. Return, `?`,
break and continue retain their enclosing targets, including exits inside the
operand; catch handles a returned value, not a throwing scope.

Continuing branches use ordinary result inference. Publicly empty success permits
recovery to a different type; an unknown success type is not assumed empty.
Expected results and continuing handlers may fill source type holes, but ignoring
an unresolved error does not infer never. Impossible written handlers are still
checked. Catch clauses associate left and bind after binary operators. Group the
whole recovery before a later call, projection or binary operator. A following
`|>` starts another stage. Prefix `try` is not implemented; propagation uses
postfix `?`.

No implicit success lifting, From conversion, error union, or boxed error is
implemented. Affine Results cannot be taken from shared storage. Result and other
directly marked nominal values, including transparent aliases, require handling,
binding, return, propagation, or explicit discard; a
semicolon is not acknowledgement. The marker does not propagate through fields,
payloads, List elements, references, or substitution of an abstract T. Unused unmarked
non-void values receive the separate general warning. Affinity alone does not require
use or binding: an expression statement acquires its value and cleans it up at the
full expression. Copy sources remain initialized; affine sources transfer and cannot
be reused. Borrowed affine storage still cannot transfer. Marking a Copy type changes
neither copying nor cleanup; directly marked generic nominals retain their marker.
Whole-value generic cleanup follows the same disposal rules within the limits above.
`Result.unwrap()` consumes the Result and returns the actual Ok payload. On
Err it disposes of the selected error and traps, without unwinding the caller.
Use `?`, `catch`, or `match` when failure is recoverable. Like `Option.unwrap()`,
this is an ordinary method and cannot extract affine contents from borrowed storage.
If the checker already knows the input is Err and the declared Ok type is inhabited,
its finite whole-owner analysis can report T010 instead of admitting the call.
An explicit `match` or `catch` can handle that input without the generic call.
`Result.map_err(convert)` consumes the Result and prepares `convert` after the
receiver, on either tag. It returns the original Ok payload unchanged or calls
`convert` once with the actual Err payload and returns `Err` of its result.
The success payload may be generic. A generic forwarding helper with
`Result[S, E]`, `fnptr(E) -> F` and result `Result[S, F]` (three distinct type
parameters) can return `input.map_err(convert)` or forward to another such
helper. It must pass both original operands and return the entire result
without other work. At a caller outside such a relay, an unrestricted converter
still needs concrete error input capabilities, no opaque result family, and no
fresh invocation origins. A unary case, such as
`cap(document, limit).map_err(.Limit)`, can wrap an opaque owner through the
admitted fixed-origin pointer shapes. Its exact applied input and result types
must match the converter. A local `if` can choose among such constructors, and
copies and moves between immutable locals preserve that evidence. Mutable
storage, pointer parameters, and results of other calls do not carry it.
`value.map_err(.Syntax)?` works when `?` supplies the enclosing error type.
An origin-bearing result may need an explicit method type argument and a
fixed-origin pointer. The concrete error can contain an owner with borrowed
state and custom Drop; its loans and cleanup still follow the actual value.
An inline [typed `fn[]`](#function-values) can map concrete errors through the same
pointer contract. Use a consuming `match` when the handler needs other owners.

## Numbers and conversions

Native and fixed-width integer operators require matching types except independently
typed shift counts. bool is not numeric. No implicit numeric/reference conversion,
mixed arithmetic, user operators, or chaining of comparisons. Precedence is postfix
calls/fields/?, then prefix, multiplicative, additive, shifts, bitwise &, ^, |,
comparisons, Boolean `not`, `and`, then `or`. For example, `not a < b and ready`
means `(not (a < b)) and ready`. Group a negation used as an operand of a tighter
operator: `a == (not b)`. `!=` remains inequality. Postfix binds before minus; use `(-1).method()` for a negative
receiver. The formatter groups bitwise/comparison mixtures.

Integer literals support decimal, 0x, 0b, and separators between digits. An
adjacent integer type suffix, as in `1u64` or `0xffu8`, fixes the literal's type
in expressions and integer patterns. A suffixed literal cannot change type to
match a caller. Literal negation is considered before range checking: `-128i8`
and `-(128i8)` denote the i8 minimum, but negating an already stored minimum
traps. Negative unsigned literals, including negative zero, diagnose. Local
constraints are solved before defaulting unsuffixed integers to int and
unsuffixed floats to f64. Unsuffixed integer literals may select a float
without a runtime cast.

`int` and `uint` are distinct from i64 and u64, even where their layouts coincide.
The current hosted target is 64-bit: int has bounds -2^63 through 2^63-1, and uint
has bounds 0 through 2^64-1. There is no 32-bit target checking/lowering yet.
Every integer type provides typed MIN/MAX constants through its primitive or alias
prefix. Size-typed matches require a wildcard or whole binding; finite ranges do
not establish portable exhaustiveness or declaration irrefutability.

Scalar byte literals such as `b'A'` and `b'\xff'` instead have fixed type u8 in
expressions and integer patterns, including range bounds. They accept exactly one
printable ASCII character or a supported escape; the
[byte spelling contract](spec/07-numerics-and-text.md#defined-numerics) defines the complete
grammar and invalid forms. They do not widen, select a float, or retype a rigid
parameter. Byte patterns can constrain an unresolved local to u8 after ordinary
reference adjustment, but cannot change an already selected integer type. Ordinary
numeric range bounds can share that u8 context. `b'\xff' + 1` is checked u8
arithmetic; widen explicitly before adding to produce 256. A borrowed scalar literal
has ordinary temporary storage, not a byte string's static backing. Named constants
and generic defaults remain unimplemented, including their byte-literal witnesses.

| Primitive operation | Current contract in all build modes |
|---|---|
| +, -, *, signed unary - | Exact result or overflow trap |
| / | Truncate toward zero; zero divisor and signed MIN/-1 trap |
| % | Dividend-signed remainder; zero divisor traps; MIN%-1 returns zero |
| &, \|, ^, ~ | Fixed-width bit operations |
| <<, >> | Count in range; left discards high bits; signed right sign-extends |

Negative or at-least-width shift counts trap. Wrapping shifts/rotates reduce
nonnegative counts modulo width; negative counts still trap. Wrapping add/sub/mul/neg
reduce modulo width; saturating forms clamp. Wrapping MIN/-1 is MIN; saturating is
MAX; neither permits a zero divisor. `try_add/sub/mul/div/rem/neg/shl/shr` return
NumericError instead of the specified trap. Unsigned try_neg succeeds only for zero.
NumericError variants are Overflow, ZeroDivisor, OutOfRange, InvalidShift, Inexact.

Integer destinations offer from (trapping representability), try_from (typed range
error), wrapping_from, and saturating_from for integer sources. Negative-to-unsigned
behavior follows the selected policy. Destination types do not choose source width:
`u8.try_from(300)` converts a default int literal rather than rejecting a u8 literal.
bool and references are not numeric inputs. Collection/text lengths, counts, indexes,
offsets, capacity requests, argument indexes and file limits use int, with no implicit
conversion to or from fixed-width integers. [search.vro](../examples/basics/search.vro)
calls a generic shared-Slice lower-bound module with native int arithmetic and a
comparator function pointer, without boundary conversions. Its int caller and the
[affine borrowed-row caller](../tests/fixtures/shared_search/main.vro) use the same
algorithm; neither T nor K needs Copy, and reference-only K may be unsized.
[sort.vro](../examples/basics/sort.vro) adds a bounded stable mutable route using
an indirect comparator with a concrete error and `Slice.swap`. The comparator's
refusal leaves the actual initialized permutation in place. An opaque generic
error from the indirect comparator is not supported. These examples do not
deliver the complete trait-based algorithm specimen.

f32/f64 use IEEE binary formats, nearest ties-to-even, gradual underflow, signed zero,
infinity, NaN, and ordinary IEEE comparisons; these values do not trap. No implicit
reassociation, fusion, or fast-math. `mul_add` explicitly fuses. NaN payloads are not
portable. `%`/bitwise are integer-only. INFINITY/NAN constants use type prefixes.

Floating literals require digits around the decimal point, a decimal exponent,
or an adjacent f32/f64 suffix on a decimal whole number. Examples are `0.5f32`,
`12e-3f64`, and `1f32`; `.5` and `1.` are not float literals. An integer suffix
cannot follow a fraction or exponent. In a hexadecimal literal, `f` is a digit,
so `0x1f32` is an unsuffixed integer. Round directly to the selected format,
not through a wider intermediate. Finite literal overflow diagnoses; underflow to signed
zero is valid. Large mathematical integer literals can select float without clipping
to a machine-integer intermediate.

| Conversion | Contract |
|---|---|
| Integer to float round_from | Nearest rounding allowed |
| Integer to float try_from | Exactness required |
| Float to float round_from | Round, permitting overflow to infinity |
| Float to float try_from | Finite overflow OutOfRange; precision loss/NaN Inexact |
| Float to integer from_trunc / try_from_trunc | Truncate first, then finite/range check; trap/typed OutOfRange |
| Float to integer try_from | Check original range first, then fractional Inexact |

Exact floating results preserve signed zero and same-signed infinity; NaN is not
exact. Either floating zero converts exactly to integer zero; infinity/NaN fail
integer range checks. `u8.try_from(-0.5)` is OutOfRange but try_from_trunc succeeds
with zero. `u8.try_from(255.5)` is OutOfRange, 1.5 is Inexact. Source literals in
`f32.round_from(0.1)` default to f64; an f32-typed literal rounds directly to f32.
Float printing is not implemented. Numeric operations lower with guarded casts and
without silently accepting LLVM poison/undefined arithmetic as source behavior.

## Process arguments

`std.process.args()` returns an `Args` value for the user arguments, excluding
the invocation name. Construction and `args.len()` do not copy argument bytes
or allocate. `args.get(index)` uses a zero-based `int` index and returns
`Option[Bytes]`: `None` for a negative or out-of-range index, otherwise an owned
copy of the selected argument's exact Unix bytes. The invocation name is not
exposed by this API.

## Decimal integer input

`std.num.parse_int(input: ByteView) -> Result[int, ParseIntError]` parses the
whole byte view without allocation. It accepts an optional ASCII `+` or `-`
followed by one or more ASCII decimal digits, including leading zeroes. It
rejects whitespace, prefixes, separators, and other bytes. Empty and sign-only
inputs return `MissingDigits`. Otherwise the first invalid byte or first digit
that overflows the signed range returns `InvalidDigit(offset)` or
`Overflow(offset)`, respectively. Offsets are zero-based byte offsets into input.

## Standard input and output

`std.io.read_file(path: ByteView, max_bytes: int) -> Result[Bytes, IoError]`
is an ordinary named function. Import it or qualify it through `std.io`; it is
not a free prelude builtin. Use `.as_bytes()` to pass a `TextView`. It accepts
Unix path bytes without normalization and rejects an embedded NUL with
`IoError.InvalidPath` before opening the file. Exact-limit reads succeed.
A negative or unaddressable limit, or a file exceeding the limit, returns
`IoError.TooLarge`. The operation reads at most `max_bytes + 1` bytes.
Open/read failure returns `IoError.Open`/`IoError.Read`, with no partial
`Bytes` result. Neither result arm keeps the call's path loan. The
[UTF-8 records CLI](../examples/text-records/README.md) validates the loaded
owner before borrowing its rows.

`std.io.read_stdin(max_bytes: int) -> Result[Bytes, IoError]` reads from the
current position of standard input through EOF, returning exact bytes. It
uses the same length bound as `read_file`: a negative or unaddressable
limit returns `IoError.TooLarge` before I/O. If input exceeds the limit, it
consumes at most `max_bytes + 1` bytes, discards them, and returns `TooLarge`.
A read failure returns `IoError.Read`; consumed bytes are not rewound.
This is a bounded whole-input convenience, not a streaming reader.

For incremental input, `std.io.stdin()` supplies an affine handle to process
stdin. `read_into(buffer: mut Slice[u8]) -> Result[int, IoError]` writes into
initialized caller storage without allocating a buffer. A short successful
read changes only the returned prefix. On a nonempty offer, zero indicates
EOF. An empty offer is a no-op, interrupted reads are retried, and other
read errors return `IoError.Read`. No buffer loan escapes. The [streaming PGM
inspector](../examples/pgm-inspect/README.md#read-p5-in-chunks) reuses one array
and checks EOF separately from image completion.

`std.io.Write` is the minimal byte-writing trait. It takes a mutable receiver
and a `ByteView` and returns `Result[void, Self.Error]`, with no flush operation.
`Stdout` and `Stderr` implement it with `Error = IoError`; a user-defined sink
can choose its own error. A qualified call such as
`Write.write_all(mut output, bytes)` selects the implementation for a concrete
receiver. The [projected-error subset](#trait-methods-and-associated-types) also supports
generic `W: Write` byte helpers such as the CSV report's diagnostic prefix.

`std.io.stdout()` and `std.io.stderr()` produce separate affine handles
(`Stdout` and `Stderr`). Constructing or dropping a handle performs no I/O. On a
mutable handle, `write_all(input: ByteView) -> Result[void, IoError]` writes exact
bytes to the selected process stream without adding a newline or formatting.
Empty input succeeds without I/O. A nonempty write returns `IoError.Write` on
refusal, which can follow a written prefix; it does not report a retry cursor.
These handles write to the current process descriptors without duplicating them
or buffering in userspace. Closed descriptors and broken pipes return
`IoError.Write` for nonempty writes. Success does not imply durability. Both handles also provide
`write_int(value: int) -> Result[void, IoError]` for signed decimal with no
added newline. Unlike the standalone `print_int`, the caller chooses the
stream and supplies any separator. For a sink supported by the projected
writer interface, use [`std.io.write_i64` or `std.io.write_u64`](#bytes-and-builtins).

### Exact write progress

`std.io.ProgressWrite` is separate from `Write`. Its `write_some` returns
`(int, Result[void, Self.Error])`: the exact accepted prefix of the current
`ByteView` offer and the status, even when the offer was accepted in full.
The request's fresh loan cannot survive in the writer or its error.

`std.io.write_all_progress(mut writer, input)` skips empty input, advances on
positive short success, and returns the cumulative accepted prefix in
`WriteFailure.accepted`. The cause is `WriteStop.Sink(actual_error)` or
`WriteStop.NoProgress` for zero success on a nonempty offer. An out-of-range
count traps before changing the cursor, even if the status is an error. The
helper neither retries an error nor completes the writer. A caller that
chooses to retry must retain the actual writer and offer only the unsent bytes.

Generic helpers can forward the original writer slot and a byte view using this
count-and-status requirement and the finite projected-error route. The sink error
can retain backing reached through the writer, but not through the request. This
does not admit forwarding an opaque writer nested in another generic owner.
`Stdout` and `Stderr` remain plain `Write` sinks.

The [buffered report test](../examples/text-records/tests/delivery/main.vro)
uses a concrete `flush` method on the extracted writer. That method advances
its own downstream cursor without re-offering accepted report bytes. Neither
acceptance nor `Drop` calls it. There is no general `std.io.Output` or scoped
output-completion API yet.

## Bytes and builtins

`std.bytes.view(input: ref Slice[u8])` returns a same-origin `ByteView`
without allocation, copying, or validation. It keeps the actual backing bytes
borrowed through the view's last use, including through helper calls.

`std.bytes.equal(left: ByteView, right: ByteView) -> bool` compares exact byte
contents. It does not require shared backing storage, decode UTF-8, or allocate.
Unequal lengths reject immediately; otherwise comparison stops at the first
unequal byte. It is not a constant-time comparison.

`std.bytes.split_once(input, separator)` returns `Some((before, after))` at the
first matching byte or `None` if absent. It excludes the separator, allows empty
parts, and scans at most the input length. Both views borrow from `input` with
its origin; there is no allocation, copying, or UTF-8 decoding.

`std.bytes.lines(input)` returns an affine `Lines` cursor that implements
`Iterator`. Use `for line in lines(input)` for a single pass, or
`for line in mut cursor` if you need the cursor after stopping early.
`cursor.next()` also works without importing `Iterator`.
Each step returns the next `ByteView` without the terminating LF, or
`None` once exhausted. It yields an empty view for a blank line, includes an
unterminated final line, and does not add an extra empty line after a final LF.
All other bytes, including CR, are unchanged. Each call scans at most one line
and allocates nothing. Returned views retain the input's origin, not the cursor's
mutable borrow, so they can coexist and outlive the cursor.

Double-quoted text literals are static UTF-8 TextView; `b"..."` literals are static
ByteView. Neither allocates. Escapes are newline, carriage return, tab, zero, backslash, quote,
and two-digit hexadecimal bytes. Decoded text must be valid UTF-8; arbitrary byte
literals are allowed. No locale, normalization, or replacement decoding is implied.
Byte lengths/offsets are int, not scalar/grapheme counts. `"é".len()` is 2;
count_scalars scans explicitly. `.as_bytes()` is constant-time, preserving origin.
Scalar byte literals such as `b'A'` have type u8, unlike byte-string views.

TextView.validate scans a ByteView once, returns a same-storage view with the input
origin or Utf8Error.InvalidSequence(offset), and allocates/copies nothing. The int
offset locates the first invalid sequence's start, including truncated-final-sequence
failures. Reject overlong encodings, surrogates, and values above U+10FFFF. Success retains the source loan;
errors retain no input. Already validated text is not silently rescanned. Alias
origin constraints cannot turn nonstatic input into a static view.

Slices are end-exclusive. Native int bounds `0 <= start <= end <= len` are checked
before forming a subview address. Text then checks UTF-8 boundaries at start before
end, including empty slices; end-of-view is a boundary. `.slice` traps; `.try_slice`
returns SliceError.Bounds or Boundary(offset), with an int offset. No new view is
formed on error and no intermediate text scan, allocation, or borrow erasure occurs.

| Free operation | Current result |
|---|---|
| assert(condition) | bool input, void on true; defined trap on false |
| print_view(view) | Result[void,IoError], exact bytes then flush |
| print_i64(value) | Result[void,IoError], signed decimal plus LF then flush |
| print_u64(value) | Result[void,IoError], u64 decimal plus LF then flush |
| print_int(value) | Result[void,IoError], native signed decimal plus LF then flush |
| print_uint(value) | Result[void,IoError], native unsigned decimal plus LF then flush |

Use `List[T].new()` or `Bytes.new()` to construct an empty owner without allocating.
`List[_].new()` lets the ordinary local constraints determine the element type.
`Bytes.new` can form a function pointer; to take a pointer to List construction,
wrap the builtin in an ordinary function. The old prelude `list()` and `bytes()` operations no longer exist. Bytes and List[u8]
remain distinct in the current implementation; their alias unification is not yet
delivered. The accepted prelude's unqualified `print` exact-byte convenience is not
implemented; use `print_view` and the typed decimal printers listed above.
A [manual `std.fmt.Debug` implementation](../examples/basics/debug_row.vro)
can format a concrete nominal value through `debug[W: Write](self: ref Self,
writer: mut W) -> Result[void, W.Error]`. The formatter borrows its receiver
and uses the caller's writer slot. For a supported writer, a refusal preserves
its actual error and backing, not a loan of the formatted value. This route
requires the same finite projected writer layout as generic `Write`. The
receiver may be loan-free or a concrete nominal value whose only loans are
byte or text views with origins independent of the writer. This does not require
Copy: a [row with an owned buffer and a borrowed label](../tests/fixtures/traits/generic_debug_affine_row.vro)
can use its buffer after refusal, then run its destructor before releasing the
label's backing. The [summary example](../examples/basics/debug_summary.vro)
uses one `T: Debug, W: Write` helper on two nominal types. In this bounded route,
the helper borrows its first input as `ref T`, forwards its original `mut W` slot
and returns `Result[void, W.Error]`. The dot call infers its writer type.
At a direct call, a helper with only those two inputs and independent, implicit
borrow origins also accepts closed values whose stored loans are all byte or text
views. A function pointer still requires a loan-free shared input. Generic
forwarding keeps the same writer and refusal family. An argument that exits
cancels the invocation but not effects already performed.
A [generic report formatter](../examples/basics/debug_list.vro) can also
implement `Debug` for a nominal type with one type parameter and no origin
parameters. It borrows each element through `ref T` and sends it to the same
writer without requiring Copy. Alongside loan-free elements, direct calls
can handle a closed report whose stored loans are all byte or text views.
This path requires independent, implicit receiver and writer origins; it
does not admit embedded exclusive references or pointer formation with a
borrowed report. The [borrowed report control](../tests/fixtures/traits/generic_debug_borrowed_report.vro)
shows that a refusal stops the traversal without consuming a row or
retaining its input loan. If the writer also borrows the row's backing,
that writer loan still prevents early reuse.
`bool` and all built-in integer types implement `Debug` through the same
route. Booleans write `true` or `false`; integers use decimal without a newline.
Each sends one borrowed view to the writer without allocating, flushing, or
retrying. `std.fmt.bytes(view)` returns a borrowed presentation adapter.
Its `Debug` writes a `b"..."` literal, escaping quotes and backslashes and
using lowercase `\xNN` for octets outside printable ASCII. It streams each
plain span directly and stops on the first writer refusal. The adapter keeps
the original byte-view loan; the refusal keeps the writer's backing, not the
request's. It does not copy the bytes, validate UTF-8, or change the `ByteView`
type.

`@derive(Debug)` on a record implements standard `Debug`, regardless of local
imports or a different trait with that name. Every stored field must already
implement `Debug` for all applications of the type. Unused type parameters do not
need `Debug`. This route does not yet generate conditional implementations for
fields that require new bounds. The implementation writes `Type { field: value }` in field
declaration order, including private fields, and stops at the first writer
refusal. It uses the same checked calls as a manual implementation, without
allocating a formatting buffer. Use a manual implementation to hide fields;
adding one alongside the derive is a coherence error.

Enums use the same derive. It writes only the active variant, as
`Type.Case`, `Type.Case(payload)`, or `Type.Case { field: value }`, without
moving the payload. Named fields print in declaration order. A missing payload
implementation is reported at the relevant declaration. Float formatting and
formatting packs are not implemented.

### Streaming text with `Display`

`std.fmt.TextSink` takes `write_text(self: mut Self, text: TextView)` and
returns `Result[void, Self.Error]`. `std.fmt.Display.display(value, mut sink)`
uses a shared receiver and the original mutable sink. The checked route has
one projected writer port: a text request has its own fresh origin, not one
that the sink may keep in an error or in continuing state. An error may
still borrow its actual independent sink backing. This is the text counterpart
of the finite projected `Write` route, not a general multiple-writer protocol.
For a trait that already exposes a unique projected byte port, an otherwise
eligible text method on the same trait does not displace that port.

`std.fmt.hex(value: u64, min_digits: u8 = 1) -> Hex` constructs a copyable
presentation value. `Display` writes lowercase hex with no prefix and no
newline. It always writes at least one digit; `min_digits` adds zero padding
without truncating the value. The adapter allocates nothing and uses bounded
scratch. On refusal it returns the actual sink error without retry, flush or
rollback. Fragment boundaries are not part of the API.

`TextBuilder` implements `TextSink` using `try_append`, so one `Display` can
stream to a custom sink or accumulate recoverable owned text. See the
[page diagnostic](../examples/fixed-page/diagnostic.vro) for both calls and an
explicit stdout adapter. Ordinary `Display` implementations for text and
numbers, generic byte-writer adaptation, `print_to` and owned interpolation
are not yet implemented.

`std.io.write_i64(output, value)` and `std.io.write_u64(output, value)` format a
signed or unsigned decimal value for any qualifying `W: Write` sink.
They send one byte view from a fixed inline buffer, without a trailing newline,
allocating, flushing or retrying. `W.Error` is the sink's own error and does
not borrow the formatting buffer.

IoError variants are Argument, Open, Read, TooLarge, Write. Callers can use
Argument when a required process argument is absent. Path bytes are preserved
on Unix.
File limits detect an excess byte rather than silently truncate. A negative limit,
or limit+1 exceeding int.MAX or addressable storage, returns TooLarge before opening.
An empty file succeeds with zero limit. The cap bounds accepted bytes, not peak memory.
Printing success is exact output/flushing, not atomicity: failure can follow a prefix
or a failed flush after all bytes were written. No progress count exists; retrying the
original input may duplicate it. Structured native causes/writers are not delivered.

| Method | Current receiver/result |
|---|---|
| len() | Bytes/ByteView/TextView/List/Array and shared/exclusive Slice references -> int |
| as_bytes() | TextView -> same-origin ByteView |
| count_scalars() | TextView -> scanned int count |
| at(index) | Bytes/ByteView, int index -> u8 |
| view() | Bytes -> borrowed ByteView; shared List/Array -> ref Slice[T] |
| view_mut() | Exclusive List/Array -> mut Slice[T] |
| slice/try_slice(start,end) | Bytes/ByteView/TextView -> same-kind view or typed slice error |
| slice/try_slice(start,end) | Shared `Slice[T]` referent -> `ref Slice[T]` or typed bounds failure |
| get(index) / get_mut(index) | Shared/exclusive List[T] or Slice[T] -> Option[ref T] / Option[mut T] |
| split_at_mut(mid) | Exclusive Slice[T] referent -> (mut Slice[T], mut Slice[T]) |
| get_pair_mut(first, second) | Exclusive Slice[T] referent -> Option[(mut T, mut T)] in argument order; None on equal or invalid indices |
| pop() | Mutable `List[T]` -> `Option[T]`, owned tail or `None` |
| push(value) / try_push(value) | Mutable List[T] -> void (hosted) / Result[void, alloc.PushError[T]] |
| reserve(additional) / try_reserve(additional) | Mutable List[T], int additional count -> void (hosted) / Result[void, alloc.AllocationError] |
| push(value) | Mutable Bytes -> Result[void, alloc.PushError[u8]] |
| reserve(additional) | Mutable Bytes, int additional count -> Result[void, alloc.AllocationError] |
| set(index,byte) | Mutable Bytes only, bounds-checked u8 replacement |
| extend_from_slice(source) / try_extend_from_slice(source) | Mutable `List[T]` with `T: Copy`, `ref Slice[T]` source -> void (hosted) / `Result[void, alloc.AllocationError]` |
| extend_from_slice(source) | Mutable Bytes, ByteView source -> Result[void,alloc.AllocationError] |

List and Array views borrow the original sequence storage. To slice an array,
first call `.view()`. Slice `.len()` reborrows through
the reference, not its local descriptor slot; an immutable binding holding
`mut Slice[T]` can therefore call it and be explicitly reborrowed with `ref deref view`.
Copies, helper results, and stored slice references retain the actual owner loans.
A helper returning a shared `Slice[T]` can borrow from a compatible List,
Array, or slice input, including an exposed sequence field. Reading an element
through that result retains its actual backing loans, just as with inline
`.view()`. The signature does not reveal which eligible input supplied the
slice, its range, or its length.
Reference-storage leases still constrain children reached through `mut mut Slice[T]`.
Ending a view does not destroy elements, and an int length result retains no view loan.

`List.pop()` moves the last initialized member into `Some`, or returns `None` for
an empty list. It neither allocates nor shrinks capacity, invokes no element
cleanup, and leaves the other members in order. A live List view or element loan
blocks it. There is no `T: Copy` or `T: origin static` requirement.

For a known ordered population, the checker transfers the tail's loans and keeps
only the peers' loans in the list. See the [explicit-release caller](../examples/resources/explicit_list.vro).
A whole move into another local can preserve an inventory of up to two known
members. When order is lost, for example after an indexed update or opaque
mutation, the checker can still separate the returned owner from its peers
but may retain more than one possible backing on either side. A plain wrapper signature does not expose the
primitive's exact extraction or empty-on-`None` promise. Borrowing payloads need
a whole-list address (one per selected address world); source-indexed inner
lists and indirect borrowed repeated-slot calls still have qualification limits.

`List.clear()` drops the initialized members in ascending index order, leaving
an empty list with its existing reservation. The operation itself does not
allocate. It requires exclusive access; neither a view nor an element loan
may stay live across it. A direct clear of an exact list retires that list's
member loans, not loans in owners already extracted or returned on refusal.
A plain wrapper signature does not expose this empty-list postcondition.

`List.remove(index)` extracts the actual element and shifts later elements left
in order. `List.swap_remove(index)` fills the hole with the former last element,
unless the selected element was already last. Neither allocates, shrinks
capacity, copies an element as a source-language value, or runs its destructor.
Both trap on a negative or out-of-bounds index, after evaluating the index
and before forming its element address. A live list view or element loan
blocks both operations. Direct calls on an exact list with a known ordered
population separate the selected member's loans from its peers for literal
indices. For dynamic indices or unknown order, the checker can partition the
actual owner from the remaining members without identifying a single backing
to release. An ordinary wrapper need not expose that same postcondition.

`Slice.get_pair_mut(first, second)` checks both indices against the slice length
and rejects equality before splitting. On success both mutable element borrows
can be passed to the same helper. It doesn't move, copy or allocate an element.
Use it for two run-time indices; an `if first != second` guard alone doesn't
make two separate indexed borrows of the same slice legal. The
[trip example](../examples/route-query/README.md#move-a-bike-between-stops)
uses the pair to move a bike between stations without exposing indices to the
transfer helper.

List and Slice `get(index)` and `get_mut(index)` are ordinary `std.slice` source
methods. The List methods forward through a view of the same storage. They
return None for negative, high or empty-sequence indices before forming any
element address; Some borrows the selected T without moving, cloning or destroying
it. They require only intrinsic Sized T, not Copy or static. Dot calls capture the
sequence referent before index-argument effects, unlike place indexing's late
metadata read. Replacing an independent owned descriptor does not retarget a returned
reference; actual borrowed descriptor-slot leases remain and shared shells cannot
call get_mut. Ordinary associated paths also work. Function values such as
`Slice[int].get_mut` and `List[int].get_mut` fix the element type while borrowing
the receiver anew on each call. You can omit the element type (`List.get_mut`)
when a call or annotation determines it.

The [imported generic cursor](../tests/fixtures/lookup/cursor.vro) composes Option,
replace, matching, split_at_mut and get_mut. It takes out its ready remainder,
reinstalls only the tail, and can return successive exclusive elements while earlier
ones remain live. Native callers cover affine Drop, nonstatic shared/exclusive-reference
rows, logical ZSTs, empty never slices and tuple elements. This is an ordinary helper,
not an Iterator trait or for-loop implementation.

The [imported nested Link helper](../tests/fixtures/lookup/nested.vro) replaces a
stored exclusive descriptor with a ready spare and lends from the displaced value.
Its caller retains successive results with nonstatic shared/exclusive fields, also
through a same-interface helper that swaps inner descriptors. The actual old inner
slots remain protected after both carriers end. Without displacement, a child still
retains the continuing receiver's lease; a suspended parent cannot be reinstalled.
This qualifies the finite declared frontier, not general opaque-family lending or
nested resource publication.

Slice `slice(start, end)` and `try_slice(start, end)` return shared,
end-exclusive windows without copying or dropping elements. Both check
`0 <= start <= end <= len`. The first traps on invalid bounds; the second
returns `Err(SliceError.Bounds)` with no result loan. Empty windows are valid.
A successful subslice keeps the backing borrow and any inherited lease, not an
independent local view binding. Both unbound methods preserve the same input
and result origin through function pointers.

Slice `split_at_mut(mid)` checks `0 <= mid <= len` before forming child addresses,
then returns jointly usable exclusive references to [0,mid) and [mid,len).
It allocates nothing and neither clones, moves nor destroys T. T is invariant and
needs only Slice's intrinsic Sized requirement, not Copy, static, borrow-free or
Drop bounds. Empty endpoints are valid; empty halves still trap on any indexing.
Zero-sized elements retain logical positions even when their addresses coincide.

Dot splitting reborrows the sequence referent before evaluating mid. An immutable
binding holding an exclusive slice can split; var is needed only to replace its
descriptor. `view.swap(left, right)` requires an exclusive slice and checks both
indexes before exchanging initialized elements. Equal valid indexes are a no-op;
invalid indexes trap, even when equal. The standard method splits the slice and
uses a separately checked exchange helper. It does not copy, allocate, or drop
an element. Direct indexed `swap` across sibling slices can use their disjointness
for borrow-free elements; tracking separate stored borrowers through coarse
indexed places remains limited.

Nested splits, tuple field moves/destructuring, generic transport and
named public wrappers preserve actual ancestry and the checked result's joint access.
For example, this generic helper can return both children after its local descriptor
slot ends:

```vero
fn halves[origin s, T](data: mut[s] Slice[T], mid: int)
    -> (mut[s] Slice[T], mut[s] Slice[T]) {
    data.split_at_mut(mid)
}
```

Ordinary free-function inputs still transfer exclusive descriptors; write
`halves(mut deref parent, mid)` to reborrow one. The backing owner and conflicting parent
access remain blocked until the actual children and descendants end. Implicit
plain-reference cleanup need not dereference a suspended parent.
An actual lease through `mut[slot] mut[data] Slice[T]` remains slot-limited;
it cannot export children freely for data or permit retargeting that borrowed slot.
A direct owned descriptor slot gains no artificial lease, so replacing its metadata
does not retarget old children. Shared shells never grant exclusive splitting.

Named helper function values support finite result ports, including int and closed
affine Drop elements. Borrowed repeated-descriptor or opaque writable ports still
diagnose T010 at the existing function-value boundary; named generic borrowed-row
helpers work. Coarse Element writes can also lose peer precision: after replacing an
embedded exclusive descriptor in one half, reloading it while a child of the other
half survives may reject. This is a current storage-summary limit, not an element-type
bound or a consuming-split requirement.

Bytes still has a dedicated representation, not List[u8] alias semantics; ByteView
is not an alias for ref Slice[u8]. `at` remains a Bytes/ByteView operation and `set`
remains Bytes-only; List.at is removed.

`sequence[index]` is a checked Array/List/Slice element place. Reading an element by value
requires Copy; `ref sequence[index]` and `mut sequence[index]` do not. Exclusive borrowing
and initialized indexed assignment require writable access, and assignment destroys
the displaced element. Affine elements cannot move out, even through an exclusive
reference. Dynamic indices do not prove disjointness for two exclusive references.
Generic helpers can return shared/exclusive indexed references while retaining actual
owner and stored-reference dependencies; no Copy or static bound is needed to borrow.

Indexing evaluates its base first and its native int index exactly once. A place base
preserves its identity and containing storage, without borrowing all sequence contents
early. After index effects, checking and native execution use the current initialization,
descriptor, length and buffer before forming the element address. Thus
`xs[{xs.push(value);0}]` can grow xs, while `xs.view()[{xs.push(value);0}]` conflicts
with the already formed view. Replacing a local slice reference during the index changes
which sequence is indexed; earlier children still borrow their original sequence.
Nested containing buffers cannot be invalidated while their element-slot address is
captured. Nonplace bases are ordinary frozen values/temporary owners in the existing
full-expression region, with no lifetime extension. Indexed assignment evaluates its
RHS before the base and index. Method receivers still prepare before their arguments;
indexing creates no call reservation by itself.

Current-data demand accounts for strong stores to owned local fields. Some safe
retargetings still reject when a field is reached through a reference or an ancestor
has an observing Drop hook: the checker can retain old dependencies across a
guaranteed future field store. These are precision gaps, not an early contents-borrow
rule for indexing.

List/Bytes empty construction allocates neither payload nor owner metadata; empty
copy/append likewise need none. First nonempty insertion may allocate. All logical
counts and object byte extents are bounded by int.MAX, including zero-sized List
elements whose counts and cleanup are independent of payload bytes. Nonzero storage
must also fit the target's allocation layout. Negative or out-of-range indices and
at/set arguments trap before element address formation or mutation. Empty sequences
provide no element permission, including when the element is zero-sized.

Bytes.reserve is ordinary checked std.alloc source over a private runtime primitive.
Fallible incremental growth is amortized; no exact capacity or growth factor is promised.
Negative additional counts violate a precondition and trap, including reserve;
they are not CapacityOverflow refusal. Positive requests beyond the remaining count
or layout limit return CapacityOverflow before allocation. OutOfMemory/CapacityOverflow
refusal preserves owner/content/capacity. Success changes no length and guarantees
room for the requested additional byte insertions without another allocation,
including metadata. Zero reservation allocates nothing but still
requires exclusive receiver access. OS process termination is not recoverable refusal.

`List.try_reserve(additional)` uses the same typed errors, bounds the logical count
and element layout by int.MAX, and reserves any owner metadata as well as element
storage.
It leaves length unchanged and preserves contents and their embedded loans on
success and failure. Capacity is unchanged on failure. Even a zero request requires
exclusive access: no element reference may remain live across the call. Direct
calls to the standard method preserve this member information in the checker. An
ordinary wrapper or function pointer does not carry the same effect in its type.
Successful reservation admits that many additional `push` or `try_push` calls
without another allocation, including for zero-sized elements.

`List.reserve` and `List.push` return void. They terminate without unwinding
on allocator refusal or count/layout overflow, and negative reservation counts
trap for both forms. Direct hosted push has only the successful insertion
effect on normal return; it does not construct a Result or destroy the item.

`List.try_push` acquires the item once. Success appends that item. On refusal the
list, its existing elements, and its capacity are unchanged; `PushError[T]` returns
the same acquired item, including its loans. Neither path runs an element's Drop
inside the operation. A direct call checks the append and refusal paths together.
Matching its result can retain this distinction through a local binding and move:
after dropping the refused lease, its pool can be checked out while the earlier
members remain in the list. This works for the lease examples with either owned
or borrowed buffer payloads. A failed first push also permits normal cleanup
of the still-empty list on early return. When an exact local list has a known
prefix and the append would leave at most two members, matching the outcome
can also recover the order: success adds the tail, refusal keeps just the
prefix. The known order supports a later pop or local move into an explicit
lease drain. Selecting the tag does not undo intervening writes.
Replacing the result does not make the new tag evidence about the original call.
In the checked three-lease case, another direct append of an independent lease
can run before selecting the saved result; selecting the earlier refusal keeps
that later member live. The checker preserves a single binary population choice
across a fixed member addition, not arbitrary delayed effects. More complex
writes can still lose this precision. Ordinary wrappers and function pointers do
not gain the direct-call effect. The fallible results are must-use.

Both List bulk append forms require `T: Copy`. They reserve space for the entire
source before inserting any element, then append copies in order without further
allocation. An empty source allocates nothing. `try_extend_from_slice` returns
typed refusal with the destination unchanged; `extend_from_slice` terminates
without unwinding on refusal. Copied values retain their embedded loans, not a
loan of the source element slots. An overlapping source view is rejected.

`Bytes.extend_from_slice` reserves the complete addition, then copies the source
bytes in order without further allocation. Refusal inserts no prefix and preserves
the old owner, length, contents, and capacity. An empty source allocates nothing.
The source descriptor may be reused afterward. A destination-backed source view
conflicts with the mutable receiver, so self-copy rejects rather than snapshotting.
There is no `Bytes.try_extend_from_slice` alias.

`Bytes.push` reserves one byte before mutating, in one runtime call. Success
appends the byte; refusal preserves owner, length, contents, and capacity and
returns the uninserted byte in an ordinary public-field `PushError` record
`{ item: u8, error: AllocationError }`. Packaging the error allocates and
destroys nothing, and `PushError` has no `Drop`. Covered capacity performs no
further allocation. The result is must-use; there is no `Bytes.try_push` alias
or trapping byte push.

Both methods expose ordinary source interfaces without granting stronger caller-side
ownership effects. Bytes remains distinct from `List[u8]`.

### Owning text

Import `std.text` for `Text`, an affine owner of immutable UTF-8, and
`TextBuilder`, an affine buffer for building or editing UTF-8. Neither exposes
writable raw bytes. Both `new()` constructors allocate nothing.

| Operation | Current contract |
|---|---|
| TextBuilder.from_bytes(bytes) | Validate once without copying or allocating; `Result[TextBuilder, InvalidText]` |
| builder.reserve(additional) / builder.try_reserve(additional) | Reserve additional bytes; hosted `void` or `Result[void, AllocationError]` |
| builder.append(part) / builder.try_append(part) | Append a validated view; hosted `void` or `Result[void, AllocationError]` |
| builder.append_within(start, end) / builder.try_append_within(start, end) | Duplicate a range of the builder's current contents; hosted `void` or `Result[void, AppendWithinError]` |
| builder.into_bytes() | Consume the builder and return its original buffer |
| builder.freeze() / builder.try_freeze() | Consume and publish immutable Text without a byte copy; hosted `Text` or `Result[Text, FreezeError]` |
| Text.from_bytes(bytes) | Validate and freeze without copying; `Result[Text, TextError]` |
| Text.from_static(part) | Wrap a `TextView[origin static]` as Text without copying, allocation or a reference count |
| Text.from_view(part) / Text.try_from_view(part) | Copy a view into independent backing; hosted `Text` or `Result[Text, AllocationError]` |
| text.compact() / text.try_compact() | Copy only the current span into independent backing; hosted `Text` or `Result[Text, AllocationError]` |
| text.share() | Retain the same span and backing without copying or allocating; this is not Copy |
| text.try_into_bytes() | Return the original buffer for a unique owner of the full managed backing, or return the unchanged Text; no allocation or copy |
| view() / as_bytes() | On either owner, borrow a TextView / ByteView; the view does not retain the owner |
| text.len() / text.count_scalars() | int byte length / explicit int scalar scan |
| text.slice() / text.try_slice() | Borrow with the same bounds and UTF-8 boundary rules as TextView |
| text.range() / text.try_range() | Retain the backing and return an owning Text for the selected span; trap or return `SliceError` |

`InvalidText` returns the original `bytes` and the UTF-8 `error`. `FreezeError`
returns the original `builder` and the allocation `error`; reserving builder
capacity does not reserve this backing metadata. `TextError` returns the original
`bytes` on either `.Utf8` or `.Allocation` in its `cause` field. Refusal leaves the
buffer's contents and capacity intact. Builders without allocated storage freeze
without allocating.

The hosted builder and copy forms terminate without unwinding on allocation
refusal or capacity overflow. Negative reservation counts trap in both forms.
For `append_within`, invalid bounds or scalar boundaries trap in the hosted
form; `try_append_within` reports `.Range` before attempting to allocate and
`.Allocation` for allocation refusal. Successful reservation covers subsequent
appends up to capacity, not freeze metadata.

Neither view copy nor compaction retains a loan. An empty copy allocates
nothing. The recoverable forms report `.OutOfMemory` or `.CapacityOverflow`
without allocating the error. Compaction never just shares the backing, even
for a full-span or static source.

Use `Text.from_static` when a known static view needs to occupy an owning Text
slot. A literal is still a TextView; no implicit owning conversion occurs.
Sharing or taking an owning range of static-backed Text needs no reference count.
Recovery returns the unchanged static-backed Text as `Err`, even if empty:
there is no writable buffer to recover. A view obtained from any Text borrows
the handle; static backing does not change that public lifetime.

Owning ranges check bounds first, then the start and end scalar boundaries,
even for an empty range. Offsets and errors are relative to the current span,
not the whole backing. Successful ranges retain the backing without copying or
allocating; they can outlive the source Text. A view borrowed from a range still
requires that range owner to stay live. Use a borrowed slice when the owner can
stay in place, or `compact` for an independent copy of an owning span when the old
allocation must be released or reused. Even a unique partial range cannot
recover the original Bytes.

The [parsed reload fixture](../tests/fixtures/text/parsed_reload/main.vro)
combines these operations in an ordinary library record. It validates and
parses incoming `Bytes` into a `TextBuilder` and a `List` of offsets before
`replace` publishes the document. The old view can stay usable through
preparation, but its last use must precede publication or a call to a helper
that takes exclusive access to the document. On syntax refusal the caller can
edit and retry the returned `Bytes` without changing the active document. After
replacement the independent `Text.from_view` cache stays live through recovery
and reuse of the old buffer. This uses indexed metadata lookup, not the
iterator, observer, or writer routes in the full text-records specimen.

The same module's [row cursor](../tests/fixtures/text/parsed_reload/row_cursor.vro)
uses `Iterator.next` with an exclusive receiver and a separate `origin doc` for
its result. Successive calls return key/value views in input order, followed by
`None` at exhaustion. Both rows can outlive the cursor block or the helper that
owns the cursor: they borrow the document, not the cursor's storage. A later use
of either row still prevents exclusive access to the document, even if only a
later destructor uses the row. The extracted helper calls a one-step
`Iterator`-bounded function. It does not use `for ... in`.

Both append operations preflight the whole addition and do not allocate when
existing capacity covers the new bytes. `append(part)` takes an independent
validated view. `append_within(start, end)` takes byte offsets instead: it checks
bounds, then the start and end scalar boundaries, even for an empty range.
Errors are `.Range(SliceError)` or `.Allocation(AllocationError)` and leave the
builder unchanged. A valid empty range allocates nothing. A nonempty range
copies the selected entry bytes to the end, without a temporary substring or
UTF-8 rescan. Earlier formatter or observer effects are not rolled back.

A live builder view conflicts with either exclusive append receiver and
prevents consuming the builder to freeze it. Recovering bytes from Text
likewise requires ending its borrowed views. Managed backing is confined to
the current execution context.

Fallible interpolation remains outside the implemented subset of the
[text contract](spec/07-numerics-and-text.md#bytes-and-validated-utf-8-text).

## Cleanup and execution limits

Pattern planning and coverage have a bounded implementation work budget for
candidate construction, predicate domains and body expansion. Operational alternative
paths also share a per-function work budget, including nested choices, declaration
continuations and loop replay.
Exhaustion reports T010, not a nonexhaustiveness judgment; it does not select a
narrower type or emit a partial match. Candidate-specific checked bodies can increase
native code and stack-frame size; no compiler-cost or code-size improvement is claimed.

Normal exits, including typed errors and loop jumps, destroy initialized owners once.
Returned/break results transfer before cleanup. Locals use reverse declaration order;
owned parameters follow in reverse parameter order; record fields use declaration
order; List elements ascending index; expression temporaries reverse completion order.
Interleaved expression/lexical regions preserve prepared owners on early exits.
Wildcards/remainders dispose at pattern completion; named `_guard` bindings retain
lexical lifetime. A plain `let _` discard ends at its full expression. The
shadowable prelude function `drop(value)` takes an ordinary owned argument and
cleans it up on return. It applies the usual Copy-or-Move rule: dropping a Copy
place disposes of the copy, not the original. It does not expose `Drop.drop` as
a callable method or value.

These delivered boundaries do not qualify the complete
[temporary-region contract](spec/04-control-and-errors.md#deterministic-lexical-cleanup).
Its remaining, not-yet-implemented pattern-control forms are still migration work.

A defining module may implement the compiler-known Drop trait with
`fn drop(self: mut Type) -> void`. It makes the type affine and runs before automatic
field/payload cleanup. The hook owns an exclusive descriptor to the exact dying
storage, not ownership of Type. It cannot be directly called, extract the referent,
leave holes, or return an error; initialized replacement is allowed. Cleanup has
storage authority even for an immutable owner, never permission through a shared
reference or a suspended embedded descriptor.
Drop implementations may bind nominal type and origin parameters and must cover
all nominal instantiations under exactly the nominal requirements, with an independent
elided receiver origin. Conditional/specialized implementations are unsupported.
Closed generic hooks are instantiated for supported types and follow the same
whole-value cleanup rules.
The accepted [non-publishing rule](spec/04-control-and-errors.md#non-publishing-drop)
is enforced on the implemented store and call paths. Direct assignment
(including aggregates and opaque parameters), `List.push`, `List.try_push`,
`replace`, and `swap` reject in a hook when
there may be a loan-bearing write to surviving storage. Exchange checks
both destinations of `swap`. Local storage and fields of the dying owner
can still hold borrowing values; external borrow-free slots can still be
modified. Named and `fnptr` calls also reject when an argument, including an
owned record or collection, can reach surviving writable storage that may
hold loans. Shared access does not expose writable descendants. The check
uses the acquired argument types and reachable storage, not the callee body.
Implicit hooks still require their actual input loans to be ready, but no
longer synthesize stores through an embedded reference into a surviving slot,
even when that reference is hidden inside an opaque actual type. Stores in the
dying owner may still affect field cleanup. Cleanup distinguishes absent members
from suspended inputs and still accounts for possible shape changes to surviving
storage. Interior-mutability and erased-callable routes are not yet implemented.
Use explicit release to return a borrowing resource to surviving storage.

Public access views and narrowed Drop hooks are excluded from the
[chosen baseline](spec/02-ownership-and-borrowing.md#named-disjoint-regions-partial-self-borrowing), not pending
source features. Supported acquisition and initialized exchange now require uniform
readiness. This does not complete ordinary borrowing-resource delivery through
abstract families, captures, or the full modular interface boundary. Neither
restoration clauses nor universally releasing destruction are features to implement. Current Drop
conservatively uses the entire typed value, including borrowed
referents, even with an empty body. Those dependencies remain live until actual cleanup. A local
moved on only some continuing paths cannot be read, but any remaining initialized
value still retains its cleanup dependencies and is destroyed on those paths.
Whole-local replacement destroys any remaining old value before installing the new
one. Conditional moves into borrowed-Exclusive lease collections retain the relation
between remaining scalar owners and pool contents. Empty-collection cleanup does not
release those scalar loans; after their actual scope cleanup, the pools are reusable.
This composes with the bounded generic disposal route above, payload swaps, wrappers,
loops, and whole-local replacement. Generated field cleanup does not dereference plain descriptors. Finite shared/exclusive fields
and payloads preserve actual presence, readonly exposure, suspension, caller-slot
identity, and post-hook contents. Inactive roles need no fabricated descriptor; cleanup
uses the variant/tag after the hook. Shared-element collections may coexist with
separate exclusive fields, or be reached through an exclusive reference.
Exclusive members with concrete composed borrowing hooks also have cleanup coverage.
Each hook acquires its actual typed receiver while other members and outside retainers
remain held. Hook-free wrappers do not acquire unrelated plain fields. Automatic
cleanup uses actual post-hook fields and tags, including borrowing child hooks after
an enclosing hook changes or swaps their values. The
[writer batch](../examples/README.md#borrowed-writers-in-a-collection) demonstrates
the underlying concrete-helper path. Cleanup supplies no public
member mutation, index identity, or unconditional loan release.

Collection members may own opaque payloads alongside known Exclusive
descriptors. Their cleanup checks the owned payload's lineage separately from
any known hooks. In the [explicit List caller](../examples/resources/explicit_list.vro),
a generic helper drains `List[Lease[T]]` with `pop` and `release`, and early
exits still destroy the actual remaining owners. Releasing a borrowed payload
retains its backing loan in the pool. In the borrowed batch of the example,
the checker can prove that the two rechecked-out payloads are disjoint. This
route needs two known list members supplying exact, disjoint optional slots,
without custom cleanup or payload references into the pool metadata. It does
not infer whether a slot is full or which payload it receives. The example
keeps the known inventory through a local binding before the call. Larger
or unresolved populations still use conservative effects.
Shared member shells exposing Exclusive descriptors and general nested resource
recovery remain restricted.
The [owned-buffer lease collection](../examples/README.md#checked-out-buffers-in-a-collection)
uses borrow-free `Pool[Bytes]` referents.
The [shared-view lease collection](../examples/README.md#leases-of-shared-buffer-views)
instead uses `Pool[ByteView]`. Both examples forward the collection before
calling the pool module's generic `release_all`. Shared data may alias, and a
retained view still prevents conflicting backing mutation. The
[exclusive borrowed-buffer lease collection](../examples/README.md#leases-of-exclusive-borrowed-buffers)
uses `Pool[mut Bytes]`. It handles fallible appends, forwards the list as one opaque
owner, and releases the leases before checking out from both pools again. Legacy
fixtures separately exercise cleanup through each actual member's current metadata
pointer, payload permutation, and helpers that destroy their list before returning
an empty one. Returning a lease does not free the backing loan held by the pool.
General nested resource publication remains restricted.
Plain Exclusive descriptors still clean up without dereferencing their referents.
Repeated initialized replacement through concrete borrowed variants also works after
helper and Drop calls invalidate a known empty tag. For exact finite receivers and
Exclusive descriptors with borrow-free referents, calls preserve separation between
borrowed data and receiver storage when the callee's rigid bounds prevent its receiver
origin from outliving the data origin. Extending this separation to enclosing incoming
storage requires the same check against that storage root's own declared origin.
This does not predict a tag, restore general readiness, or release retained backing
loans. Ambiguous and repeated receiver addresses do not gain this qualification.
General recursive borrowed schemas and repeated hidden effects remain
limited as described above. Current detailed
proof/data-flow rationale belongs in compiler-semantics.md.

Explicit fallible finalization APIs are not implemented. Traps, host panic, allocator
termination, and process termination promise no cleanup/unwind. The shadowable prelude
`assert(condition: bool) -> void` is an ordinary eagerly evaluated std.core function,
not a macro. True returns void; false invokes a defined trap. Its function value and
qualified import follow ordinary calls. Argument cancellation occurs before invocation.
Source-defined hosted traps report best-effort reason and path:line:column
(byte column), then exit 70. Ordinary assert/unwrap wrappers report the checked trap
site in the embedded standard source, not an injected caller location. Executable
labels do not require reading source files at runtime. No test result qualifies
arbitrary unsafe runtime or native generated code.

`check` and the checking APIs accept library roots without main and check all bodies
and imports. Imported functions named main are ordinary functions, not entry points.
If the root declares main, its hosted signature is checked; native build/run require
that root entry before invoking native tools or replacing an output.

Current main has no parameters and returns void, i64, Result[void,E], or Result[i64,E].
void success is zero; i64 must be 0-255 or trap. E must be closed/sized and cannot be a
top-level reference/view, although aggregates containing actually static borrowing
are allowed. The top-level exclusion is a compiler limitation; the new contract permits
real static descriptors without a wrapper. A type bound alone is not static provenance.

Err reports its canonical qualified type and outer enum variant without payloads or
user formatting, then destroys the error and exits 1. Reporting is best-effort and
nonallocating; reporting failure does not change the status. A trap in Drop still exits
70. Applications choose richer explicit reporting. The internal runtime/ABI and target
limits are documented in [backend](backend.md); native routes remain source-specific.

## Accepted core work not yet implemented

The later design pass also replaces value-default inferred capture and eager successful
pattern-head cleanup, adds shared mapped packs/recoverable printing (including
separate stdout and explicit Write-only printing), constant parameter defaults
and paired plain/Result callback traversal APIs, and selects
checked BorrowCell storage plus stable API artifacts and declared build inputs.
Restricted scalar const functions remain design-only. The compiler already
[checks local dependency roots and root façades](#source-and-declarations);
that does not qualify the full build-input contract. The accepted acquisition
correction retains ordinary
Copy-or-Move descriptor acquisition in value positions and call-only reborrowing at
known exclusive inputs. Some correlated returned descriptor pairs still require explicit transfer for
joint exchange; independent exclusive operands can reborrow. Erased-object calls
are not implemented. The CheckedAdd capability and generic totals are also design-only;
none is qualified merely by those design edits.

The accepted migration replaces, rather than completes, the prior nonowning read-mode
proposal.

The 2026-11-16 [design corrections](core-design.md) also select bounded Array/List
slice-input views, guard-once per arm, uniform reference/carried result-origin
elision and success-transparent catch. The current rules and qualification above
still describe the older implemented behavior; adopting those contracts does not
change it. The [named Copy drop warning](spec/02-ownership-and-borrowing.md#values-storage-and-copy) and
[general affine managed handle APIs](spec/03-data-and-containers.md#single-threaded-shared-ownership-and-interior-mutability) are
separate from the implemented text-specific backing. The specification selects
`dyn` trait objects and erased callables; their storage and dispatch are not
implemented.

The [accepted allocation policy](spec/03-data-and-containers.md#allocation-policy-hosted-convenience-over-recoverable-primitives) pairs
hosted conveniences that terminate on failure with recoverable `try_*` APIs.
Text view copies, compaction, and TextBuilder growth and freeze implement that
split, as do List reservation, insertion, and bulk append. `Text.from_bytes`
reports typed refusal and returns its actual input. Bytes growth still reports
typed refusal under its existing names. Empty allocation-free constructors
remain plain.

| Area | Accepted replacement / unfinished work |
|---|---|
| Interfaces | Complete modular invocation/destruction without private-body privileges; retained-loan recovery; non-publishing Drop is enforced on supported store and call paths, and generic Drop is implemented for supported families; a Result-based generic Pool/Lease has bounded native coverage; general descriptor validity from public interfaces, resource-bearing Exclusive member envelopes beyond terminal hooks, and Element/coarse hidden descriptor writes remain unfinished |
| Call preparation | Bounded shared-input borrowing and implicit exclusive reborrowing at known inputs are supported on the implemented call routes. Explicit-slot pipes use those same supported routes. Erased trait objects are not implemented. Finite borrowing pointer domains do not qualify general opaque-family, repeated-port or dependent interfaces |
| Match/control | Postfix `?` supports Result and standard Option; named payload patterns and `let … else` are supported. Public Try/FromResidual and the complete iterator/lender protocols remain unfinished |
| Attributes | `Equal`, conditional `Debug` derives and broader structural derives; `@derive(Copy)`, `@derive(Debug)` when stored fields already implement it, shallow `@must_use`, and the general unused-value warning are supported |
| Generic ownership | General resource-bearing Exclusive member recovery beyond concrete hook composition, Element/coarse hidden descriptor effects, source-less opaque/repeated proof cycles |
| Borrowing | General recursive/opaque storage-validity routes, origin variance/domain checks, general disjoint element partitioning and conditional lending |
| Abstraction | Parameterized inherent impls with Copy/Sized/outlives bounds and generic Drop with type/origin binders are implemented; generic Drop supports whole-family member slots; general resource-bearing Exclusive member recovery, Element/coarse hidden descriptor effects, and source-less opaque/repeated proof cycles remain restricted. Generic trait requirements, wider coherent implementation heads, and origin-indexed associated families with public formation domains, demand-inferred borrowed/owned captures in stable declaration/path order, explicit value/borrowed/forced-transfer/private-writable entries and an optional value remainder, inferred shared/exclusive/owning literal invocation with explicit public bounds and optional forced consuming cleanup, full-domain function values, reachable private type identities with canonical constructor privacy, general opaque returns with precise dependency indices (including anonymous trait-method result families), [guarded public bounds](spec/05-generics-and-traits.md#coherent-traits-and-associated-members), and [dynamic dispatch and erased callables](spec/06-callables-and-erasure.md#dynamic-dispatch-dyn-trait-and-erased-callables) remain |
| Source/library | Ungrouped relative dotted paths, general grouping beyond the member and standard-root forms, block imports and generated-source integration; computed parameter defaults, typed packs, static generic function items/literals and conditional callable contracts; numeric suffixes/lowercase bounds, ranges and owned interpolation; shared-pack recoverable print/print_to and explicitly fatal stdout print_or_exit, remaining standard Display implementations, generic text adaptation over Write, and normal-exit standard-stream flushing. Named constants, payloads/arrays/const subset, operators, full iteration, function-pointer argument labels, record and unapplied generic constructor items, and Debug/bytes also remain incomplete |
| Sizes/resources | Generic byte/slice aliases, List lookup wrappers and further Option adapters; general-purpose shared/persistent storage, strong/weak leases and conditional payload cleanup, checked BorrowCell guard protocols; buffered/scoped completion and static descriptor entry errors |
| Tooling | Source excerpts and related move/borrow locations are implemented. `vero inspect` reports declarations and checked expressions (`--at`) in text and JSON. Stable API artifacts (`--api`)/diff, declared build inputs, structured diagnostics, fix-its, origin-elision/capture hints, and inspection of published regions, Send/Share, variance and operational ceilings remain unfinished |

Public structural output signature witnesses and residual type/const invocation-result
queries are superseded design plans, not compiler capabilities. Fully applied
queries, generated opaque families and universal known-output callable contracts
remain accepted design; this reconciliation qualifies none of them.

Old nonowning unified reads, no_copy opt-out, default-read match, callable-only opacity,
and u64-for-all-native-sizes are superseded plans. They are not features to implement
because an old document or test mentions them. The current compiler's different rules
remain facts until the complete corresponding slice is migrated and this reference
updated. General effects/transport contracts, reset/retyping, pinning, FFI, async,
hardware, and freestanding work have explicit later boundaries in the roadmap.
