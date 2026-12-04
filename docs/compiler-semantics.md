# Compiler architecture

> **V1 prototype status.** Compiler implementation is paused while the
> [V2 design](spec/README.md) finalizes.

The checker produces one `CheckedProgram` for source checking and native
execution. This document describes the current implementation;
[the V2 specification](spec/README.md) specifies the accepted language beyond it.

## Navigation

- **Frontend:** [loading/parsing/formatting](#loading-parsing-and-formatting),
  [standard modules and structural types](#standard-modules-and-structural-types),
  [local typing and function values](#local-typing-and-function-values),
  [aliases and generic headers](#type-aliases-and-generic-headers).
- **Call effects:** [generic classification](#generic-call-effect-classification),
  [origins/inference](#origins-and-inference), [call contracts](#call-contracts).
- **State and cleanup:** [access/acquisition](#access-and-acquisition),
  [loans/storage](#loans-and-storage-contents), [control flow](#control-flow),
  [owned shape](#owned-shape), [Drop](#custom-drop).
- **Operations and emission:** [methods/indexing](#methods-and-indexed-places),
  [numerics/text](#numeric-and-text-elaboration), [recursive data](#recursive-owned-data),
  [hosted entry](#hosted-entry), [lowering boundary](#lowering-boundary).

The sections describe machinery, not a second support inventory. Use the
[language reference](language.md) for admitted source shapes and
[conformance](conformance.md#coverage-and-evidence-navigation) for qualified routes.

## Pipeline

### Loading, parsing and formatting

`check`, `build`, and `run` share loading, parsing, resolution, and checking.
Only `build` and `run` invoke the native toolchain.

`src/parser/nesting.rs` owns the source-depth budget. Recursive grammar entries
check it before descending; an iterative syntax-tree walk checks constructed
subtrees before returning them or appending another Pratt/path node. Both are
needed: a long left-associative or suffix chain need not recurse during parsing,
but later traversal and error-path destruction do. Checking and formatting use
the same guards. This bounds source-shaped recursion, not every compiler graph
or arbitrary embedding stack.

Nested reference types and borrow expressions have a separate AST node and span
for each layer. Constructor patterns retain the same neutral bracket syntax.
Expression brackets retain a base and neutral origin/term arguments. Reference-origin
and function-pointer signature syntax have non-executable type-form nodes; ordinary
borrow expressions remain terms. Bracket contents are parsed once. Declaration head
lookup or the nearest value binding selects application versus indexing before argument
elaboration. Structural type reification is cached separately from inference revisits;
applied declaration segments retain separate vectors. Tuple type, expression and
recursive pattern nodes preserve singleton commas and grouping; empty structural
type forms normalize to the existing void identity. Numeric fields are decimal
ordinals rather than declaration/path names. Tuple terms reify through the same
once-cached bracket mechanism, without retrying application as indexing.
Named types cannot silently
flatten an applied prefix into a terminal type argument list. Named-type applications
retain absent versus explicitly empty argument lists; the parser does not erase
`Holder[]` into `Holder`. Declaration binder lists remain nonempty. The formatter walks
the neutral syntax structurally, without name resolution.

Named-function AST results retain written annotations as `Option<TypeExpr>`.
Header checking fixes an omitted result to `Ty::Unit` before bodies or callers are
checked; it is not an inference variable. The canonical source/type-display name
is `void`, identical to the empty tuple `()`, with no builtin `Unit` alias. The
formatter preserves both annotation presence and the written type spelling. Only
Drop is currently an admitted trait implementation; its selected result is also
void. General trait requirement inheritance remains unsupported.

`fmt` uses the same lexer and parser on one file, without loading or checking its
imports. Optional lexer trivia capture retains comment spans without changing
compiler tokens or allocating a comment list during ordinary compilation. The
parser consumes that token stream once; an AST-directed layout plan identifies
blocks, prefixes, and bitwise/comparison grouping. Rendering retains original
literal tokens and newline/semicolon boundaries rather than constructing a
second expression grammar. Delimiter pairing is performed only after parsing,
so malformed input follows the same diagnostic path as compilation. Formatting
has no executable representation or lowering route. Staged replacement preserves
inputs when parsing or staging fails.

| Stage | Implementation | Responsibility |
|---|---|---|
| Loading | `src/load.rs`, `src/stdlib.rs` | Complete file/embedded source graph, byte spans, canonical path and standard-module identity deduplication, header-first import cycles |
| Parsing | `src/lexer.rs`, `src/parser.rs`, `src/parser/nesting.rs` | Tokens, bounded source nesting, and braced AST |
| Declarations | `src/check/mod.rs`, `headers.rs`, `aliases.rs`, `methods.rs`, `types.rs`, `well_formed.rs` | Identity, visibility, mixed binders, frozen signatures, nominal templates and requirements |
| Lexical resolution | `src/check/flow.rs` | Binding IDs, declaration metadata, and jump targets |
| Function typing | `src/check/typing.rs`, `typing/`, `value_types.rs` | Expression contexts, resolved headers/members, raw origin terms, and numeric selection |
| Access and bodies | `src/check/bodies.rs`, `body.rs`, `body/`, `flow.rs` | Declaration-once scheduling, type-informed liveness, initialization, loans, cleanup uses, calls, and storage effects |
| Inference | `src/check/inference.rs`, `inference/applications.rs`, `body/applications.rs` | Application equality, read-only supplier eligibility, outlives obligations, final type canonicalization |
| Authority | `src/check/body/capabilities.rs`, `src/check/authority.rs`, `authority/proof.rs` | Current-value relationships, frozen access obligations, and grounded outgoing publication |
| Checked representation | `src/ir.rs`, `src/ir/` | Resolved operations, logical types, acquisition, loans, and storage components |
| Native instances | `src/ir/instances.rs`, `instances/` | Closed checked-template substitution, finite recursion validation, physical instance identities |
| Native emission | `src/backend/mlir.rs`, `src/backend.rs`, `src/runtime.rs` | MLIR lowering, runtime compilation, verification, linking, optimization, and installation |

Only the checker constructs the opaque public `CheckedProgram`. Lowering
consumes resolved operations and checked facts; it does not reparse source or
supply missing semantics. Unknown names and unsupported operations are source
diagnostics.

### Standard modules and structural types

`std.text` is embedded source with an explicit loader-owned module key. Its
records and methods use the ordinary declaration and body passes. Private
view/copy/append operations resolve only inside that keyed module before native
emission; neither a user filename nor an import alias grants access. Text's
private byte field and library constructors maintain UTF-8 validity. The trusted
view primitive accepts an explicit reference to that byte storage and preserves
its incoming loan, not the reference slot. InvalidText owns rejected bytes as an
ordinary record; generated cleanup and affinity need no Text-specific route.
There is no package discovery, source initialization, or alternate evaluator.

The loader also includes `std.alloc` in the prelude. Its ordinary checked
`Bytes.reserve`, `Bytes.push`, and `Bytes.extend_from_slice` methods and nominal
`AllocationError`/`PushError` records use the same receiver, Result, and cleanup
rules as user declarations. Each method delegates to a private allocating primitive
that reserves and mutates at one runtime boundary; there are no trapping `Bytes.push`
or `Bytes.try_push` aliases.
Bytes' member namespace belongs to the fixed library module, not an origin-binder
namespace. Each private allocating primitive receives the writable owner slot and
returns a scalar status; a failed payload or metadata allocation never publishes
a new owner. Backend lowering neither recognizes public error names nor reconstructs
library policy.

Direct calls to the standard `List.reserve`, `List.try_reserve`, `List.push`,
and `List.try_push` use checked primitives. In a custom Drop body, insertion
of a type that can carry loans requires every current target to be a local,
temporary, or part of the original dying receiver. Loading an embedded
descriptor does not inherit the receiver's dying-storage status. This check
does not yet extend to ordinary or indirect calls. Both reservations preserve
member graphs. Hosted push appends on its only returning path; fallible push joins
insertion and actual-owner refusal after argument activation. Only insertion
changes the collection. The checked standard declarations must delegate directly
to their own primitives. A saved outcome can select current correlated facts, not replay an
earlier storage state. For an exact local or temporary base with a known
prefix and at most two members after insertion, the checker keeps a conditional
ordinal tail. A storage-local tag observation shares the outcome's Current
choice. Inactive ordinals contribute absence at the join, not unknown DATA.
Resolving the tag makes the order available to pop or whole local acquisition;
later writes invalidate the observation rather than replaying a prefix.
`List.clear` checks destruction of the actual member population through the
activated receiver before installing the empty inventory. The native primitive
reuses the list's element destruction callback in index order but does not
consume the handle. Emptying a list invalidates its old ordinal and population
observations without dropping an independent saved refusal.
`List.remove` and `List.swap_remove` select a distinct owned occurrence under
the same activated access. A selected literal index can refine an exact ordinal
inventory using the prechecked numeric literal. Otherwise the checker partitions
one owner from the repeated population and discards its old order. Direct
calls encode the selected primitive and the original call span in the checked
program; native lowering does not locate the method or parse the index expression.
Overlapping an unresolved append with another append discards the ordinal
refinement before updating the canonical Element inventory. When cleanup of an
exact list finds a mandatory member
descriptor provably absent in every remaining world, there is no member hook to
check, even if the joined shape still describes possible members. Missing DATA or
an absent field behind a variant or nested collection is not this proof.
A repeated storage update that retains its old inventory and adds one fixed
supplier can overlay an existing two-row discriminant choice in place. It
unions each row with that supplier, keeps the same selector, and leaves the
existing permission checks intact. It does not form a cross product of
independent choices. Other weak writes still merge marginal inventories.
Function pointers retain ordinary interface checking.

The prelude also loads keyed `std.core`, `std.option` and `std.slice` once for memory
and file graphs. Option is an ordinary nominal enum, not a Ty variant or Result alias.
Unshadowed Option/Some/None resolve to that standard declaration; imports and user
names retain ordinary identity and shadowing. Bare-name patterns still bind, while
`.None` or a qualified case tests absence. Ordinary checked nullary-constructor facts
also drive Name/Bracket expression execution. Slice's inherent member namespace belongs
to the actual embedded slice module, not a filename or alias. Its get/get_mut bodies
use ordinary bounds conditions, indexed borrowing and enum construction; no lookup
intrinsic, native Option emitter or cursor-specific checking is added.

The shadowable assert prelude name resolves to the actual std.core function declaration,
including ordinary function-value formation. Its source body and Option.unwrap share a
private `_trap() -> never` primitive admitted only in those two keyed embedded modules.
Unwrap itself is an ordinary consuming enum match. Constructor lookup leaves registered
inherent members to function-value resolution, including through enum aliases; method
names are not mistaken for missing variants. Constructor-specific application-site
validation runs only after this member distinction, so a generic enum method can
have its own arguments after the method name, independently of the type prefix.
Actual variant paths still validate the enum declaration's argument site.
Option.ok_or is another ordinary consuming match, constructing Ok/Err and cleaning
up the unused error normally. Its distinct T/E owner colors use the existing closed
owned-envelope effects, even when instantiated with the same concrete type. It adds
no adapter intrinsic, specialized-body checking or cleanup privilege.

The trap lowers directly to the existing runtime trap ABI and an unreachable
terminator, with no placeholder result, caller cleanup or alternate evaluator. Hosted
precondition failure reports status 70 and its checked standard-source span. An explicit
std.core import reuses its prelude identity; source counts include that embedded file.

Structural tuples have a distinct `Ty::Tuple(Vec<Ty>)` identity, not generated
record declarations. Type-term substitution, numeric/component inference, origin
walks and invocation frames recurse through their components. Formation derives
each component's Sized obligations before body checking. Storage-shape fields use
the same positional component paths as records, so borrow leaves, incoming schemas,
family inventories, public suppliers, DATA roles and cleanup all share one product
representation. void retains its existing identity.

Copyability, cleanup requirements, embedded borrowing, and must-use obligations
are separate, memoized nominal properties. Tuples combine their components'
Copy, inhabitation, cleanup and borrowing facts; they do not propagate must-use. Nominals are affine unless `@derive(Copy)`
publishes a conditional structural promise. Applied types intersect that promise
with the Copy predicates of actual stored fields/payloads, excluding phantoms.
Declaration validation rejects a known affine stored type or custom Drop; unknown
parameters remain conditional rather than acquiring Copy evidence. The same
known-Copy check rejects impossible generic/alias bounds on unmarked nominals.
The `@must_use` attribute marks
records and enums; only a direct marked nominal or alias is must-use. Owned
field/payload and List-element classification does not propagate it, and Result's
built-in marker applies only when Result is the value's own type. References do not
propagate it. Abstract parameters carry no visible marker; applied nominal/result
types use their actual stored types. Transparent expansion preserves the underlying
obligation. This is the accepted shallow rule. Expression statements reject
inhabited marked types, independently of affinity; other inhabited non-void,
non-never statements emit W001 unless explicitly discarded or bound.
Unmarked values use ordinary checked acquisition, followed by full-expression cleanup:
Copy leaves the source initialized; Move transfers it into temporary owned storage.
Cleanup still checks referent permissions and retained results. Unknown non-Copy
destruction is checked within the supported whole-value closure described below;
the [language reference](language.md#generic-functions) owns its admitted source
shapes. Unsupported cleanup diagnoses rather than manufacturing a must-use
obligation. The attribute does not change Passing, native layout, or Copy eligibility.
Field and payload access instantiate templates from checked declarations. Nominal types retain their full typed argument vectors,
including phantom positions. Effective requirements combine explicit bounds
with well-formedness of every field and variant, independent of active payloads
or stored loans. Their finite closure precedes body checking. Body requirements
are obligations, not new assumptions for callers. Local annotations and nominal
or alias applications elaborate type terms without reading operand storage.
Their collected bounds and unresolved application origins are admitted at the
actual use site; they are not unconditional origin facts or loan suppliers.

### Local typing and function values

Each function elaborates its original AST before access checking. Local component
holes resolve through structural equations and deferred contextual demands in
`typing/components.rs` and `typing/constraints.rs`. Revisit lexical types while
constraints refine, delaying member lookup, Copy-sensitive bindings, and uncertain
continuing edges. Concrete aggregate contracts precede contextual scalar/argument
selection; a later never component cannot be prematurely fixed by a branch or
numeric operand. Occurs checks reject infinite inferred types; unresolved
components require annotations. Numeric defaults apply only after this resolution.
Private facts retain lexical declaration types, expression contexts, resolved
members and call contracts, and scoped origin obligations. They contain no storage state, DATA,
loans, or supplier evidence, and have no execution or lowering route. The access
walk consumes those facts in evaluation order. Lexical metadata exists even for
declarations whose initializers or enclosing operands never execute; only
returning initializers activate storage and register cleanup owners. Component
origins have distinct semantic sites; fresh inferred shapes still require all
operational supplier, outlives, and invariant-application checks. Remainder leaves
reuse their `(source span, field index)` local identities across lexical passes.
Delayed tuple patterns retain their provisional product shape and reconcile its holes
when a later lexical pass resolves the producer, including after generic transport.
No unresolved component or numeric variable enters the executable checked program.

Function values keep their structural pointer type separate from the selected
source declaration and its type/origin arguments. Lexical inference fixes one
instantiation per binding; native instances do not recheck that source body.
A typed `fn[]` registers a checked anonymous template in its defining file, not a
module declaration. Lexical resolution rejects outer value capture before checking
that template with its own locals, control targets and rigid binders. In a free
function, enclosing declaration bounds are remapped into the child binder space.
Formation applies the fixed lexical arguments, including body-only dependencies;
only the child's newly elided input origins become invocation binders.
`ir/function_pointers.rs` represents invocation binders with depth/index slots.
`check/invocation.rs` retains scoped input-domain and output-goal records through
alias substitution and type inference, including erased arguments. It closes each
interface after nominal properties and enclosing input assumptions are complete.
Nested frames close before their enclosing binder. Local interfaces close as soon
as component/numeric selection permits, before invocation opening; temporary
elaboration identities never select a runtime target. Alias-use identities remain
stable across lexical fixed-point passes. Closing rewrites all retained type uses,
not only the annotation that introduced a contract. Invocation opening itself
rejects temporary elaboration owners throughout the interface, including nested
types and domains; consumers cannot silently open an unfinished template.

Diagnostic type names retain invocation binders, domains and input/result
relationships. Synthesized labels avoid fixed-origin capture and preserve nested
scope structure. Pending templates display unresolved output origins as omissions,
not invented universal binders or checker identity edges.

`check/callable.rs` proves public adaptation using checked enclosing declaration
facts and the destination domain. Destination invocation regions are rigid and
source regions are existential forwarding choices. Independent nested proof frames
use distinct indices. Requested relations and source requirements are goals, not
new caller assumptions; neither proof regions nor tentative constraints escape.
The source contract remains distinct from a contextually expected destination.

`check/function_pointers.rs` admits finite borrowing interfaces after nominal
classification and lexical inference, including contracts hidden in aliases and
nominal fields. Source calls and pointer contracts share `CallHeader`, operand
preparation and effects. Pointer calls replay the same fresh origin vector selected
during typing. Anonymous output certificates identify the pointer contract, not a
fabricated declaration ID. Finite ports use the same normal-return validity and
Exclusive-lineage obligations as named calls. Formation validates the actual
producer's unspecialized descriptor-port mapping, not extra published facts.
For a named function taking only whole owned type parameters and returning
one such type directly or per Result arm, formation may discharge finite concrete
result ports with the checked whole-family publication fact for each corresponding
arm. Record shells may contain one borrowing field alongside metadata that
needs no cleanup. They must have no custom Drop. The checked path names the
family inside the shell, not the whole arm. This is an obligation
on the named item at formation; subsequent pointer calls use their structural
interface, not that item's lineage. Newly exposed writable ports do not use
this rule. An unused function value cannot gate an unrelated outgoing guarantee.
Every producer body is checked, including unused targets; no runtime certificate
or analysis of possible code-pointer targets is needed.

Fixed-origin opaque pointer operands can carry a single rigid owner through
hook-free record shells with cleanup-free, borrow-free metadata. Each live
case of a Result or nominal enum can carry such an owner. Admission of these
types does not establish owner identity. A direct relay must still forward
each whole operand and return the policy result; the concrete caller applies
the instantiated structural contract.

Opaque-family results outside the checked whole-value relay, writable opaque
families, repeated descriptor outputs/writable slots and dependent nested
invocation binders remain rejected. A nullary pointer can already produce a
fresh owner through a direct `Result[void,E]` or `Result[bool,E]` relay; a
caller-supplied E is not required. A bool arm carries no owner or loan and uses
ordinary result lowering. A direct relay can also forward shared reference
descriptors with fixed origins and matching operand types. The concrete call
uses the pointer contract for result loans. Fresh invocation origins and
propagation through a loop still need broader admission and checked result handling.
With a fresh-origin pointer, even `callback(left, right)` on shared parameters
prepares shared views at the selected invocation origins. It is not the existing
relay's exact descriptor forwarding. Extending the relay requires a checked
operand-to-port mapping that preserves those adjustments and their loans; copying
the enclosing signature's origin arguments into the pointer call or accepting
any checked borrow as a forwarded parameter does not establish that mapping.

For the generic sort route, separate the fresh outer comparison loan from the
ports reached through the input referent. A fixed E cannot name the chosen
invocation origin, but can contain data borrowed under an independent origin
carried by T. For example, a concrete comparator can copy a `Row[origin data]` key
through `ref[slot] Row[origin data]` and return it in `Refusal[origin data]`. The row slot
can end first; writing the key's backing before the error's last use still
rejects. A generic `E` must not be modeled as borrow-free merely because it
is independent of `slot`.

The existing opaque policy-result marker records whole-owner publication, not
these loan dependencies. The direct relay is safe to project at its caller
because its verified body has no intervening access. For a loop, check the
prepared call with its actual shared views and keep its error and success
edges separate. Protect any loans carried by E through propagation cleanup;
on success, no E survives and the temporary comparison views can end before
exchange. Derive the enclosing callable's result projection from the checked
edges, not from a scan of callback source or from the runtime permutation.
The [borrowed sort fixture](../tests/fixtures/function_values/borrowed_sort/main.vro)
uses the insertion loop with a concrete `Refusal[origin data]`. The typed
comparator fixes its data origin and leaves both row-slot origins fresh. Call
inference tentatively links free origins from invariant components, then commits
those links only if the pointer adapts under its checked invocation domain.
Refusal after one exchange leaves a partial permutation. The caller keeps that
refusal across a descending retry and disposal of the row list; writing the key
backing before the error's last use rejects with B002. The fixed-data exchange
route distinguishes the unknown part of a shared result's footprint from local
storage when the output origin is a rigid parameter of the current function. The
result still retains all known suppliers and cannot be assumed disjoint from
incoming data. The runnable basics example still uses a scalar error; the
borrowed fixture does not qualify generic E.

Outside the whole-input adaptation above, specializing an owned-family result
does not establish the missing descriptor-port publication mapping. These gaps do not justify bypassing ordinary
acquisition, input effects, returned-loan retention or cleanup.

### Type aliases and generic headers

Alias headers share declaration visibility and resolve their targets in the
owning module. Resolution memoizes canonical types, rejects expansion cycles
through any type constructor, and checks unused definitions too. Public alias
expansions pass the same nominal privacy boundary as other public contracts.
Declaration-owned alias templates retain rigid type parameters, origin parameters,
and bound obligations. `types.rs` chooses argument mapping before elaboration:
no top-level origin arguments supply only type slots; any origin argument selects
the full mixed vector. Omitted origins use the existing input/output/local rules,
not field definitions or body-derived relationships. `src/ir/parameters.rs` receives
complete declaration-ordered vectors, keeps the two rigid namespaces separate, and
substitutes typed arguments simultaneously. Typed requirements keep `Copy(T)`,
`Sized(T)` and direct `TypeOutlives(T, origin a)` terms separate. Each retains the actual
argument under substitution;
Copy is checked after final nominal/Drop classification, including field,
implementation-target, and unused alias obligations. Copy bounds do not change
MustUse or grant unknown templates operational authority. Type-outlives substitution reduces
closed dependencies to the existing origin graph without inventing a T origin.
Erased argument terms still undergo admissibility, visibility, and well-formedness
checks, including nominal requirement closure. Declaration/header type arguments
are explicit; local omitted vectors and `_` slots join the lexical component
solver. Alias holes have source-site identities, distinct from rigid parameters.
Erased holes remain registered and must resolve too. Inferred type terms close
before access checking, and Copy/Sized requirements use lexical declaration facts.
Type-outlives requirements survive closing, including erased arguments; the
access walk discharges them with checked region evidence and actual suppliers.
The alias size preflight follows component links without materializing repeated replacements.
Rigid parameters belong to alias, nominal data, and function templates.
Generic record/enum fields and payloads instantiate through the same typed
substitution. Their value properties follow actual owned children; phantom arguments do not add storage,
borrowing descriptors, or destruction. Declaration requirement closure remains
independent of source order and is validated after final Drop classification.
Dependency/property and template-admissibility traversal preserve shared instance
DAGs. Recursion through type arguments is included in the explicit unsupported
parameterized-data recursion check before schema expansion.
Alias expansion substitutes its parameters before consuming the underlying type;
checked operations, loan schemas, and native layouts have no alias identity.
Nested expansion carries extra origin bounds even when a parameter disappears
from the canonical type. Field declarations inherit them, input headers assume them,
output headers prove them, and local uses feed the existing inference obligations.
Constructors and patterns infer local declaration vectors or accept explicit typed
vectors without changing fixed origins. One AST application form, using the same type/origin
argument nodes as type expressions, serves calls, record
literals, variant paths, complete record bindings, and enum patterns. Its path
records which declaration prefix owns the arguments; a variant or module cannot
consume another declaration's vector. Explicit nominal/alias uses enforce the
same bounds and invariant applications as annotations. Patterns compare current
inference representatives when they anchor an unresolved scrutinee argument;
raw suppliers remain available for revalidation before Draft canonicalization.
Only origins in the expanded input type participate in output elision.
A type-expression size guard bounds exponential expansion of compact alias
DAGs and nominal argument applications, including retained argument/bound terms. Instantiation counts substituted
nodes before duplicating arguments; it does not impose an alias-chain or
nominal-recursion depth limit.

Function templates resolve once under rigid parameters and complete input facts.
Headers validate complete input well-formedness and conditional Copy requirements.
Intrinsic Sized kinds come from all written value positions, including results,
and type-formation requirements. Reference targets and phantom arguments do not
acquire an implicit kind. Only Sized requirements from outputs become header
assumptions; other output obligations still need proof. Inline nominal fields and
List/Result payloads and Slice elements propagate these kinds through aliases and
applications.
Copy entails Sized. Callback kinds stay in their private invocation frame, and
body-only layout operations prove Sized against the frozen enclosing signature.
Slice referents are unsized, with Sized elements; their shared/exclusive references
are Sized. Every owning acquisition proves the required kind, including an
unannotated dereference result, before native lowering.

### Generic call-effect classification

Source parameter ownership is structural, with no Passing flag in signatures or
local metadata. Ordinary value inputs match the complete written type; shared-input
view plans belong to typed expression facts, not a per-parameter adjustment flag.
`src/check/bodies.rs` elaborates every declaration before its access walk, then uses typed call
postorder to expose checked callee route proposals. Each original body is checked
once, including unused source; declaration IDs are restored before global
publication. Specialization does not revisit syntax, infer stronger bounds, or
reclassify patterns, adjustments, acquisition, or structural reachability.

Readiness decodes the inference-resolved actual type in every supported acquisition,
even when a call's formal declaration has an opaque T leaf. Known embedded
descriptors must provide their full coexistent envelope; local relocation and
initialized exchange have no transport-only exemption. Shared exposure remains shared.
In a custom Drop body, `replace` and `swap` check the activated destination
addresses with the same rule as direct List insertion. Both operands of
`swap` are destinations. This check uses the resolved slot type; replacing
a borrow-bearing slot with an empty variant is not exempt. The original
receiver's owned fields are dying; reaching a place through an embedded
reference does not give it that status. The check runs before either store and does not
change ordinary exchange or operand cancellation.
Preparation skips purely Shared referent type
paths, checks their concrete Shared descendants within the current operand, and
retains them through prepared roots during later operands. Frontier occurrence
identity and verified absence across fields preserve coexistence. The frame keeps
those exclusions independently of Q and carries them through descriptor transport;
replacement retires the destination's old exclusions. Nested storage guards remain
independent of Q. A shared type DAG need not become an expanded authority tree. This does not
prune declaration DATA suppliers or mutable effect schemas.

Declaration supplier schemas still stop at opaque T leaves rather than inventing
representative references, presence, or invocation DATA. Shape invalidation separately
interprets each captured actual family under its declared exposure. Before any slot
changes, it freezes writable regions through owned fields and exclusive reference
edges; Shared paths clamp traversal. Calls widen tags in those regions, invalidate
changed observations, and retire current shape/holder exclusions without retargeting
older loans. This includes nested hidden references and borrow-free sum targets,
except for preserved opaque inventories below.
`body/effects/reachable.rs` separately freezes finite exact descriptor destinations
and typed source graphs before invocation. An occurrence keeps its declaration family
anchor plus an actual suffix; the suffix never becomes an Incoming path through T.
Unchanged contents, compatible exposed inputs and legal lending paths contribute
caller DATA, lineage and inherited guards. Candidate queries use caller declaration
bounds and read-only type comparison, not callee origins or requested inference
obligations as assumptions. A declaration-compatible `List[T]` or `Array[T,N]`
is a fresh referent lending path to a shared `Slice[T]`, not a transported
sequence reference. The List root supplies the canonical `Element` population
when the referent contains loans. A subrange supplies no ordinal, extent,
member identity or exclusive authority. Other eligible sequence and slice
routes still participate; a named body does not select a source for its caller.
A shared slice borrowed through readonly exclusive descriptors cannot outlive
any of their slots. Copying an intervening shared descriptor ends the dependency
on its own storage, but not on its referent. Exclusive children from readonly
continuing storage need the slot's region and guard; whole Full displacement
keeps independent data validity.
Typed absence removes current supplier/reachability evidence without changing old
Frame histories. Supply tracks that shape evidence separately from DATA possibility:
lifetime-only evidence and conditional call validity do not prove absence. Loaded
ancestor DATA requirements still apply before absence can discharge an occurrence.
A newly possible slot with no concrete supplier has lifetime-only evidence, not
invented DATA.

One Frame invocation applies ordinary, family and reachable roles together, followed
by stores and final shape invalidation. A reachable boundary role identifies continuing
holder eligibility for the result minimum, not a fabricated DATA Port or
callee output annotation. All physical write destinations and component paths are
captured before invocation. Overlapping family, ordinary, and reachable writes
are applied weakly, retaining every alternative and old value rather than letting
the last modeled write erase a supplier. This includes ancestor/descendant overlaps:
virtual family output positions alone do not identify physical aliases. Overwritten
current roles lose refinements without retargeting old loaded values. Coarse family
destinations and Element/coarse hidden destinations remain unsupported. This bounded
reconstruction does not complete interface-only DATA or the readiness argument for
future projection/trait/callable effects.

`Suppliers::opaque_effects` classifies closed public whole-value effects as general,
preserved, consumed or finite whole-value dispositions. `check/families/inventory.rs`
counts stored opaque occurrences, not nominal arguments or concrete hidden leaves. Products add counts; inhabited
alternatives track minimum and maximum counts. An incoming population of affine T is
unbounded, while a result population contributes no mandatory occurrence. A direct
mutable reference parameter contributes its original whole-slot contents to the input
and its continuing contents to the output. It does not contribute another owned T
for the reference itself. Reference/view fields inside either inventory, shared
reference parameters, recursive inventories and count overflow remain unqualified.
Copy families need no conservation count: their declared property excludes custom
Drop and exercisable hidden Ex contents. Queries are cached after interface properties
freeze, without using caller substitutions or body refinements.

For preservation, every affine family's maximum input count must not exceed its
minimum count across results and continuing slots. Closed generic operations cannot
manufacture or duplicate T, so on each normal return the actual counts must coincide:
every supplied occurrence
survives whole. This permits permutations and finite product/enum transport, including
optional inputs whose empty case cannot return normally. It does not imply membership
for `List[T] -> List[T]`, preservation on an error alternative lacking T, or conservation
of one family when another can be destroyed. A callback input whose result can
produce an opaque family disqualifies these inventory fast paths: a concrete
target can destroy an input and return a replacement without changing the count.
A named call with one input and result of the same rigid T, and a preserved
owner inventory, can keep existing ordinal observations of an actual List up
to two members. The call still checks ordinary family transport of the canonical
Element inventory. The result carries the ordinal observations until exact
storage installation relocates them. It does not recover an order the input
did not have or give `List[T] -> List[T]` the same effect.
For checked whole-value policy relays, a symbolic policy result is distinct
from both an incoming occurrence and absence. The checker verifies the relay on
checked IR: it transfers the owned parameters to the policy and returns the
result directly or consumes it and wraps the owner in each arm. A transported
record can carry other borrow-free fields with builtin cleanup, such as `Bytes`.
They add no loans or custom Drop effects. The transport check visits every
inhabited payload of a sum, including nested sums. Distinct case paths can end at
different opaque families; it still rejects two capability-bearing fields that
could coexist in the same record. Wrapping keeps
the tag, forwards the whole original payload into the matching field path, and
adds only literal metadata in records without custom Drop. At a concrete call,
the ordinary indirect invocation analysis computes writes, cleanup effects and
result dependencies; the wrapper relocates each payload graph to its public
field path without recomputing its loans or presence. No selected target body
or specialized relay body is checked at the call site. For the bounded
three-owner step, check all choices of one policy operand and all placements
of the two carried owners and the policy result in the selected arm. Hold the
carried owners during policy effects. Seed the outer tag alternatives before
selecting an arm; join only jointly usable results, preserving their correlated
capabilities. Internal policy positions are distinct from the final output roles.

A conditional error relay has a different envelope: `Result[T, E]` and a
zero-invocation-origin `fnptr(E) -> F` produce `Result[T, F]` with three distinct
rigid families. Checked IR can match the acquired Result, forward the original
Ok payload, and invoke that same pointer once on the original Err payload. It
can also delegate to another conditional error relay, delivering both original
operands to their declared roles and returning the complete result. A saved
input or result and explicit return do not change the check; intervening
observation, cleanup, or other work is not part of the relay. Within that
definition the callback's output is symbolic, not an incoming owner. Every
delegate's body is checked, even if unused. The envelope describes normal
returns: a forwarding-only cycle without a base never returns. At the concrete
boundary, apply the instantiated pointer effects once instead of walking the
chain's bodies. Known presence and any current tag observation limit feasible
paths. The success payload may be opaque: the checker forwards its whole
graph without asking the callback to interpret it. On Err, an unrestricted
pointer still needs a concrete error input and no opaque result family. A checked
`VariantFunction` with matching fixed components proves a whole-payload transfer.
An initialized immutable local can retain that case from its exact checked
initializer, including acquisition from another such local. A join keeps the
fact only if all continuing paths agree. The checker embeds the original graph
under the case, including its family provenance, and selects the constructed
tag. An `if` whose returning branches all carry this proof preserves their
finite set of possible tags. Each tag encloses the same payload graph; the
cases do not coexist. An ordinary call through such a pointer uses the same
transfer after checking argument acquisition and preparation. A pointer's type alone
supplies no such fact. Both routes still invoke the prepared pointer normally.
When the acquired Result has temporary storage, the Err operand uses its exact
payload place through readiness and effect analysis. The owner's cleanup
descriptor is the same holder, not a second loan. The join
gives the returned tag its own observation, so
selecting it can recover the corresponding current storage state without undoing
later writes. The standard `map_err` method uses this same rule as a user-defined
relay.

Whole-family preservation skips opaque hidden shape invalidation and opaque descriptor
source/destination reconstruction. Known writable references still invalidate shapes
and retain their declared effects. Actual acquisition, whole-family publication,
result obligations, dependency transport and guards remain. Known wrapper hooks and
unrelated effects still execute; this is not purity, new DATA, readiness restoration
or a private identity route. Owners run their actual cleanup later.

When hidden reconstruction remains necessary, each captured opaque occurrence still
needs a transitively owned Drop hook to exercise its hidden representation. The
checker filters both hidden shape expansion and reachable source/destination expansion
using frozen `has_drop_hook`; references do not import their referents' hooks. This
bound does not require a finite or consumed inventory. It also applies to borrowed
opaque occurrences: whole-T slot replacement remains modeled, not hidden projection.
Complete inputs still drive declared storage writes, suppliers, DATA, dependency
transport and guards. Known outer wrapper hooks and independent owned hooks remain.

An unpreserved input inventory with an empty affine **maximum** across results
and continuing slots is consumed on normal return, even if the incoming population
is unbounded. An optional result or continuing slot containing T prevents this
classification even when some alternatives contain none. Generic code and generic
wrapper hooks can reorder whole values, but cannot supply one original occurrence's
hidden fields to another's representation-aware destruction.

A consuming interface with one or two by-value operands, void result and no
declaration-visible reference ports instantiates the actual checked cleanup of its
acquired temporaries. With two operands, both complete disposal orders are checked
and joined; the public interface does not select an order from the private body.
Each temporary remains the owner while hooks and current post-hook fields are
checked; collection cleanup uses the existing actual-member binder. This preserves
whole-member correlation across consuming calls, including `List[T] -> void`,
instead of copying one flattened hidden DATA value into every possible pool. The native callee still performs the
actual destruction: this summary adds no runtime cleanup and inspects neither private
body. Successful activation retires this call's preparation copies before effects,
while enclosing preparations and actual owners remain held.

Completed source calls project the frame onto current storage, their captured result,
active guard views and enclosing preparation roots, using the same transitive dependency
retention as loop boundaries. A transfer freezes actual descriptor DATA and relationships
before retiring only its source subtree's current roles. Remaining fields keep their
roles; lexical types retain the schema used for invariant checks on repair.
Dead hook/preparation coordinates must not distinguish future invocation histories.
Nested projection retains explicitly registered pending effect observations, including
captured input pointers, frozen destinations and prospective family images. These are
GC roots, not additional live exclusive holders or authority. Their scoped lifetime ends
when the complete enclosing effect has consumed them.

Closed owned-input interfaces have finite whole-value dispositions. Exactly two mandatory
direct T operands and a mandatory T result retain either original value and destroy
the other. One or two direct T operands and a two-variant result can instead retain
one original whole value in one direct T payload, destroying every other original,
or destroy all originals before returning the other variant. The other payload must
be absent or known borrow-free with `needs_drop` false; both Result and nominal
enums qualify. Affinity alone does not imply borrowing or cleanup: a nominal empty
error such as `Unavailable.Empty` need not be Copy. Cleanup-bearing alternates,
including Bytes and custom-Drop owners, remain outside this direct-optional route.
Exactly two operands of that same optional sum type can also return either whole
original sum, including an already-absent entry, or destroy both before returning
the absent variant. These shells carry no capabilities beyond their direct T payload.
Other parameters in these interfaces must be Copy and borrow-free.

For one direct owned T input, the optional result may also occupy a nested record
path. Each record on the path must have no own Drop hook and exactly one field
leading to the supported direct optional-T sum; every sibling must be Copy and
borrow-free. The classifier records the complete component path in
`FiniteEffects::Optional`, without extending optional-input/continuing-slot interfaces.
Mandatory preservation and complete consumption still take precedence, including
formal Copy families.

`effects/finite.rs` uses one transfer/cleanup/join operation for these owned interfaces.
It transports a surviving supplier's complete graph into its declared result port,
embeds any payload under that alternative, and transfers only the acquired temporary's
ownership. It holds the complete result through every discarded original's actual
checked cleanup and retention validation. With two inputs and an optional result,
the absent-result fate checks both orders of complete original-value disposal:
private containers and explicit disposal can choose either sequence. Each
declaration-permitted image is checked from the same entry snapshot, then joined
with its current external storage effects and result graph. Constructed optional fates
supply their typed result tag, not a tag inferred from descriptor absence: borrow-free T,
an empty List, and an inner inactive variant can still be retained whole. A wrapped
result transports the complete T graph to its Field/Variant port and selects presence
at the nested sum, not an enclosing record root; discarded-input cleanup keeps that entire result
held before ordinary readiness validation and joining. For an
already-optional input, family transport handles its direct T payload and replaces
that subtree in the captured whole sum, preserving the original outer presence.
Retention does not run the sum's root hook; disposal runs its ordinary hook and
post-hook fields, and returned sums retain their ordinary eventual cleanup. Concrete
Copy inputs dispose or return only their acquired copy. The callee's private choice is not inferred, fields do not choose independently,
and the ordinary native callee still performs cleanup. These whole-sum routes do not
infer private current tags.

`FiniteEffects::Owned` extends finite dispositions to hook-free owned sum/product
schemas with at most two coexistent opaque owners, or three direct owned inputs
of the same rigid family and up to three result owners. Candidate assignments and
cleanup orders are charged as they are generated. At least one source or result
case must contain an opaque owner; an unused or phantom generic parameter alone
does not select this route. Known-only descriptor interfaces keep ordinary symbolic
call analysis instead of expanding unrelated metadata alternatives. The classifier
counts products by addition and alternatives by maximum, retaining rigid parameter
identities rather than flattening all variant paths into coexistent owners. `effects/finite/owned.rs`
expands source and destination cases under the existing alternative-work budget,
charging incompatible candidate pairs as well as returning images. Entire Shared-only
metadata subtrees contribute one empty case; their ordinary guarded descriptor
presence does not multiply the opaque-owner source/result product. Owner-bearing
and Exclusive-bearing sum/product shells still select their public cases.
Each case enumerates color-preserving injections of whole sources into mandatory
result paths. Survivors are evacuated without destruction; `cleanup_owned_part`
keeps each discarded leaf's actual type, original temporary-root entitlement and
full cleanup observation path. Both possible two-owner disposal orders are checked.
Held survivors, cleanup retention and ordinary readiness precede synchronized
result/storage joining. An empty image set is an explicit implementation-limit
error, not an empty ready graph. Declaration-supplier-less output paths still carry
checked family vacancy certificates, including in written impossible arms.

`owner_metadata` recognizes one explicit grammar of scalars, records/sums,
builtin ByteView/TextView descriptors and recursively Shared references. An
Exclusive reference may occur at the root, with its referent following the
Shared-only grammar. Traversal tracks whether a node is owned by the port:
record/sum edges preserve that fact, while admitted reference edges clear it. Owned nodes
must be cleanup-free; borrowed nominal referents may have Drop. Disposing their
descriptor does not destroy the referent or erase its eventual observing cleanup.
An Exclusive borrower can nevertheless replace initialized referent contents and
destroy the displaced value; ordinary known-slot effects still account for that
access. No harmless-hook or private-body analysis is used. Exclusive descendants,
opaque stored values, Bytes/List and other owning primitives, owned hooked shells,
and open callable/extractor capabilities remain excluded. Closed, borrow-free
function pointers remain metadata under this classifier. Other callable contracts
are excluded here even when their runtime representation has no captures: their
signature dependencies are not a license to ignore extractor capabilities.
New operations or producer requirements must revisit the closure.

Each such subtree contributes one empty owner case, not a T supplier; builtin
views expose known byte/text data, not an extractor for concealed T. A reference's
referent may be affine. Ports can occur in input and result shells, including
borrowed or owned diagnostic records with borrowed message fields. Coarse inventory
failure can select this qualified Owned route without treating references as empty
in the earlier Preserved/Consumed classifiers. Known Exclusive inputs still use
ordinary mutable effects: `mutation_shapes` records their actual referent targets,
and call effects invalidate vacancies and widen presence after stores. Scalar/tag
writes are not suppressed by the exact opaque-family image. Ordinary known-slot
stores also run with a planned `FamilyImage`, accounting for Shared descriptor
replacement below an Exclusive root. They freeze candidate sources before updates,
retain old values and overlapping destinations weakly, and preserve ordinary DATA,
validity and storage-retention checks. Crossing a Shared edge makes its descendants
readonly. The Owned plan needs no separate opaque continuing-slot image because
its grammar excludes stored opaque T; an empty planned slot list does not suppress
known stores.

Before reading descriptors, `owner_image` projects each captured operand's presence
into its selected source case. Inactive fields retain absent declaration entries,
not stale positions already retired from Current. After whole-family transport,
a common `FamilyImage` accumulates the selected opaque outgoing descriptors and
images while ordinary call logic builds known result ports from declared origins
and candidate parents. One invocation transition publishes all sibling results,
including known metadata with no incoming supplier. Installing opaque results
first would incorrectly treat them as old outside holders during metadata
publication. This joint-result guarantee does not restore authority to old inputs
or outside holders. Opaque effects are not repeated. Result loan sites use
declaration-port ordinals, so filtering inactive fields never assigns one issuance
identity to different nested ports across cases.

Only this closed Owned grammar establishes that unconstrained T cannot supply a
known metadata descriptor by exposing its concealed contents. Common result and
known-slot provenance use that source-accounting fact rather than inventing unknown
metadata from a live opaque graph, including when a previously absent slot can
become populated. It preserves real candidates, conditional DATA, validity,
loans and contextual alias checks; it does not establish absence, static storage or
blanket disjointness. A possible result image with no incoming diagnostic supplier
need not be declared impossible. Exact family/slot disposition plans alone do not
establish this closure. Actual T cleanup can still publish its own hidden descriptors
through its retained storage, such as a lease returning a view to its pool; actual
cleanup accounts for that channel separately.

Ordinary acquisition still checks every operand. Since prepared holders end before
effects run, `owner_image` holds the complete result and all active known input
descriptors in `active_values` through actual discarded-owner cleanup and retention
validation, including descriptors acquired inside owned shells. It then releases
those invocation-only holds; ordinary post-call reachability pruning retires
unrooted descriptors without destroying referents or erasing original and outside
holders. Known Shared referents contribute their nested descriptor inputs through
the ordinary schema. Copying a stored message keeps its actual backing and data
origin, not a new loan of the diagnostic or intermediate descriptor slot.
Anonymous referent owners retain their full-expression region.

Fresh symbolic parameter/referent storage and plain reference-bearing call results
install public sum-shell alternatives in Current through `seed_sum_shapes`. Result
seeding excludes opaque families and transitive hooks: their coupled images must
not be factored into independent shell choices. General hook-bearing concrete
producer summaries remain outside this plain-result extension. The declaration schema
stops at opaque T and does not split coexistent Element members. Existing known
tags remain respected. A source case restricts incompatible descriptor observations
to their typed absent worlds before removing inactive storage, retaining external
publication correlations. Cases count opaque owners independently of descriptor
population: an empty List or inactive inner variant is not an absent T. No source
body is rescanned, and native lowering still executes the original checked callee.

A continuing-slot finite interface has one exclusive reference to a two-variant
Result or nominal enum with one direct rigid T payload and an absent or known
borrow-free alternate requiring no cleanup.
Its result is void; every other parameter must be Copy and borrow-free. The captured
reference identifies the original continuing storage, independently of later movement
or disposal of the reference binding. `finite_slot_effects` joins the unchanged entry
snapshot with ordinary checked replacement through that reference followed by typed
absent-tag installation. The unchanged fate preserves the whole sum, including an
already-absent entry: it does not assert a retained tag from missing descriptors.
Each fate keeps slot contents and external hook writes in the same Current world.
Receiver acquisition, replacement rights, nested cleanup, held values and retention
validation remain ordinary checks. This is neither ownership of caller storage nor a
void-result readiness reset. Wider borrowed interfaces use the separate coupled route
below when qualified; arbitrary subpopulations remain outside these finite cases.

`effects/disposition` handles coupled continuing optional slots and optional result
sinks from a public declaration. It admits at most two concrete actual-family sources,
with direct T payloads below field-only two-variant sums, exact nonrepeated disjoint
storage, and at least one actual hooked family. Receiver routes use Fields/Dereferences;
result planning visits bounded record/sum cases (at most 32). Other inputs are known
references or Copy, borrow-free controls. Mandatory-T and Element-family outputs decline
this route, as do known result references whose formal lending path crosses Variant or
Element. In particular, a reference into a payload cannot survive a fate disposing that
payload. Opaque/symbolic actual families retain General checking without specialization
or body rechecking.

The plan assigns whole original optional tokens injectively to continuing/result sums
or disposal, including both disposal orders for two discarded originals. Token presence
is independent of descriptor DATA: empty Lists and inactive inner payloads can still be
present T. Image construction freezes original graphs and destinations before cleanup.
Survivors remain actually held; discarded originals stay initialized through their
ordinary sum hooks and post-hook field/member cleanup. Original receiver capabilities
and certified storage holders authorize destruction; frozen addresses only identify
final destinations. A root hook is skipped only when it is already the public invocation
being summarized, never instead of its post-hook fields.

Cleanup-before-known-effects qualification walks the complete captured readable-reference
closure, including transitive Shared reads, whole Exclusive referents and validity guards.
Unresolved/opaque addresses fail closed. External cleanup regions must be disjoint from
known-effect regions and other originals; only the dying occurrence's own subtree is
confined. Guard retention is checked separately. This is not a mutation-summary proof.

Provisional final slots let known metadata observe the selected family population using
captured old addresses. Known and family outputs then share one public-minimum invocation.
Exact whole-sum images are installed after ordinary shape widening; actual result readiness
and cleanup retention precede the correlated storage/result join. Capture/output coordinates
include the complete enclosing CallSite and source port: nested generic hooks may share a
source span without sharing a captured descriptor. Disposal sites grant no cleanup ownership.
This route changes abstract checking only; native bodies still perform all real cleanup.

`disposition/members.rs` handles the separate two-member, hook-free collection
route. Exact moves through owned temporaries and locals can relocate the known
ordinal observations; they grant no exact address for a general Element. The named
void declaration must expose one whole owned T and one Exclusive reference
to a continuing optional T slot per member, with closed metadata otherwise.
The actual receivers must name distinct exact bases. Payload reach and
storage guards must stay outside those bases and the consumed owner.
The planner freezes the two owned items and the possible old optional
contents, then joins the complete injective assignments into the two slots
(including vacancy, at most 21 assignments). Each original retains its
Current relations, complete graph and validity. Per-slot images replace
current storage only after ordinary shape invalidation. The repeated Family
port still checks against the callee's declaration; neither ordinal order nor
body knowledge assigns an item to a slot. Unknown or larger inventories and
custom cleanup fall back to general effects.

Other consumed interfaces retain reachable reconstruction, with sources restricted
to each destination's full incoming anchor, including distinct field occurrences
inside one formal parameter. Their source graphs are captured before effects and
installed through the same combined invocation; anchors do not partition shared
canonical storage or actual loans. Shape invalidation through retained owned-hook
occurrences and ordinary known references remains. Neither route grants readiness,
DATA or loan release: publications, descendants, guards, availability and origins
still undergo ordinary cleanup checks. Prior forwarding may already have merged
alternatives within an anchor; occurrence isolation does not reconstruct those lost
incidences. Partial `List[T] -> List[T]` survival retains the general hidden bound.
Future operations or bounds exposing opaque T must extend this closure before using
these effect bounds.

Finite whole-family suppliers come from the declaration, not an all-exit private
identity route. All compatible occurrences of the same formal parameter contribute;
T and U never collapse because their closed types happen to match. Shared occurrences
supply owning results only under a declared Copy requirement, retaining readonly
exposure. Each cleaned exit checks every provenance alternative and its callee
dependencies against those suppliers. The bounded readiness argument relies on
ready ordinary inputs and whole affine transport/exchange with checked consumption.
Unknown T projection, traits and callable operations remain outside this closure.
`check/families.rs` lazily indexes all rigid parameters' eligible suppliers together
on the first query for a function. Calls, outgoing publication, and cleanup share
that index during body checking, after headers and nominal Copy properties freeze.
The index contains declaration routes, not caller state or private-body facts, and
is released before native-instance discovery.

Callers freeze supplier graphs before stores, conjoin DATA and retain all guards,
then construct output roles through ordinary invocation. Result peers and
Slot-to-Result minima come from the checked public promise; raw supplier Q copying
cannot establish them. Ordinary continuing slots gain no blanket inverse permission
or readiness promise. Whole-family roles retain supplier groups keyed by formal
Incoming identity. For distinct whole-T ports of the same rigid callee parameter, checked affine
acquisition forbids reusing one incoming whole occurrence in coexisting destinations;
Copy duplication exposes no exercisable exclusive owned frontier.
`body/capabilities/invocation.rs` preserves Q over distinct supplier groups. A finite
same-group source has at most one whole occurrence; a repeated same-group source
additionally requires its universal distinct-occurrence compatibility proof. It keeps
physical diagonals contributed by distinct groups, internal same-port ancestry,
other type-parameter colors, guards, and ordinary borrowed-result rules unchanged.
Before transport, the caller freezes current typed pointee observations of the
captured actual graphs. Invocation expands preserved whole-family observations
under the same Incoming supplier groups, so selecting a whole value also selects
its current pointees. DATA, guards, readonly exposure and canonical dependencies
remain attached. The observations participate in the existing transport proof,
not a new readiness rule; ordinary writes invalidate their canonical dependencies.
Replacing a pointer still discards its old observation before installing any
transported view of the new value.

This is the bounded whole-operation correlation, not independent slot havoc or a
claim about future projections/traits/callables. Guards of newly lent children
can still lose their address correlation with sibling metadata; these transported
observations do not complete general canonical-storage/publication incidence.

`Fact::Family` certifies conditional whole lineage for a port/exposure, not one
selected incoming identity or physical presence. Publication checks the current
result or original caller destination on every exit. Verified typed absence discharges
that occurrence; missing metadata does not. Error propagation embeds the entire
selected graph, including families and prior call dependencies. Source order and
recursive cycles cannot bootstrap established facts. The checker admits a separate
normal-return contract for the original element slot of a single direct
`mut Slice[T]` or `mut List[T]` parameter in a free function, with only scalar
or shared-observer inputs and no borrowing or opaque result. The eligible
family source is the input population. The whole graph is still captured and
transported, and all continuing exits (including refusal) validate slot lineage
and the ordinary loan obligations. Final validation can use that contract for
an earlier returning call; induction is on the finite returning invocations,
not on syntax or the publication fixed point. No result fact, vacancy,
physical authority, identity, or membership is seeded. Caller inputs distinguish an absent
enclosing address from an empty payload in reachable storage: the latter may be
populated. Supplier-backed finite variants and grounded supplier-less vacant outputs
are supported. Repeated whole-family transport also preserves opaque, borrow-free,
and captured Shared graphs. Element denotes every coexistent member: merging
conjoins their validity while retaining every loan, guard, exposure, and call
obligation. It neither selects a representative nor grants per-instance Q.
Captured concrete Ex graphs retain their population obligations and actual descriptor
class even through readonly views. An opaque family is not evidence that its eventual
actual contains no Ex: generic wrapping/transport/cleanup stays within the whole-T
closure, with the known outer input checked and its hidden effects retained. No body
is rechecked under specialization.

A writable member port describes ALL current members below its captured whole base,
not one selected Element. `memory::store_population` replaces that complete metadata
envelope at a validated exact whole base; its frozen supplier universe already covers
retained old members. Retaining a second pre-call snapshot as a coexisting owner would
incorrectly keep members moved into an exchange result. Ambiguous, overlapping or
selected-member stores remain weak and retain unselected alternatives. Shape
invalidation follows stores without reinstalling old tags, but does not erase new
value-population proofs. Actual replacement/forgetting and fresh invocation outputs
revoke affected proofs. Whole-family slot transport requires captured physical
destinations and exact addresses when the actual type may contain borrowing.
A concrete borrow-free actual can use an inexact address: lending stops at its
borrow-free enclosing region, and ordinary alias-aware metadata stores and shape
widening suffice without transporting an embedded loan graph. A single finite target
may receive a strong metadata store; multiple or Element targets remain weak.
The type proof is not inferred from empty current contents. Family contracts,
suppliers, acquisition and storage-retention checks still apply; borrow-free values
may own allocations and have effectful Drop hooks. This exception admits forwarded
collections of leases of owned Bytes. Shared-view leases use the separate Shared-only
member admission and still require exact borrowed-graph transport. Concrete
Exclusive borrowed-buffer leases additionally use the member's current metadata
pointer and checked long-result/current-frontier relationship described below.
Canonical Incoming pointee populations retain unselected old values through weak
writes. Element/coarse hidden descriptor-write reconstruction and general opaque
family destinations with borrowing actuals remain staged.

`Borrowing` stores proof-bearing whole-occurrence vacancies separately from supplied
families, descriptor graphs, and concrete `Presence` tags. A checked Full-family
contract with no declaration-compatible formal supplier cannot produce that T on a
returning execution. Its vacancy records the contract, not a private constructor
choice, DATA, a loan, or a representative value. Missing captured suppliers still
reject; an empty borrow-free graph is a real possible value, not vacancy. Whole-graph
wrapping, projection, and calls carry those obligations. Alternative joins retain
vacancy only when every alternative excludes the occurrence; strong replacement
retires it and weak writes join it with all possible real values. Mutable shape
invalidation conservatively forgets affected vacancy, rather than preserving a
private unchanged-state promise. Proof-only vacancy is not physical borrowing:
borrow-free inexact stores and reference-origin compatibility do not require loans
for an absent occurrence. Collection insertion joins against the old population;
recursive owned wrapping widens vacancy at the same single all-member summary level
as presence, forgetting deeper certificates so loop snapshots converge. Grounded
publication still rejects source-less recursive cycles and ungrounded unconditional
bottom-result factories.
Unknown non-Copy destruction is a checked leaf operation within that whole-value
closure. `check/families.rs` shares the ownership proof with outgoing publication:
require the expected rigid parameter, nonempty declaration-compatible alternatives,
Full exposure, and every recorded call contract, or separately validate all contracts
of a vacant occurrence. Readonly exposure is accepted only
with Copy evidence; it does not waive provenance or call contracts. Copy families
have no custom destruction.

Cleanup visits a family only when its current shape may contain it, after any
enclosing hook, and checks its real storage loans/destination rights. Known siblings
and post-hook fields still execute in order. The body cannot project opaque T into
new typed stores; the enclosing invocation reconstructs all permitted hidden writes
from actual inputs even for void results. This is not a uses-only or harmless-body
summary. Owner expiration or installation retires the destroyed occurrence, not
supplier history or loans now retained by surviving caller storage. Borrowed-resource
publication therefore does not become a universal release or readiness reset.

### Methods and indexed places

Inherent members register before function headers and bodies. Each implementation
owns its origin template and bounds in the checked program; it does not borrow a
nominal or function namespace. Targets must prove well-formedness from declared
implementation bounds. Method signatures reparent implementation origins into
leading function parameters, followed by method binders and elided inputs.
Receiver checks compare the complete instantiated nominal target, not only its ID. Their defining module owns a single member namespace; aliases retain
the canonical owner. Header checks reject foreign implementations, collisions,
misplaced self parameters, and incompatible receiver types. Members share the
ordinary function signature/body pipeline and resolved function IDs; private
member lookup precedes explicit argument evaluation. Candidate alias lookup
reads its template without creating an application or new inference variables.

`check/traits.rs` registers ordinary trait declarations and both headed and
blanket implementations. A headed implementation maps binders to its type and
origin slots. A blanket binds the entire subject and requires membership in one
co-owned trait and, if declared, Sized on that subject. A source trait may not
itself have a whole-subject blanket.
A guarded exclusive-reference head proves the same trait on its referent,
strictly decreasing the subject. It is distinct from the slice heads, which
bind the element, not the referent. Coherence checks the complete registry for
potential overlap before checking method bodies. Associated equations must
prove formation under the target's domain; a new obligation does not narrow it.
Sized constraints from storage in trait requirement types are proved at the
equation, not deferred to a method call. A bound supplies those layout facts to
its projections; callback and other method-local requirements do not become
witness premises. Bounds on associated members name a trait identity and checked
member indexes. After registration finishes, each affected witness proves those
bounds against the complete registry. A projection from a blanket or reference guard has a rigid slot
keyed by its binder, trait and member. It is inherited by methods, not supplied
by callers. `ir/traits/projections.rs` normalizes those slots with the same
budgeted substitution for associated equalities, applied signatures and
bound method selection. A template's private projection table is separate
from its signature and never grows the argument list. Local typing and
applied signatures share the table and reuse checked sibling equalities.
Native instantiation closes only equations used in checked terms or call
arguments; discovery and rewriting share that environment. A phantom
argument is not itself a layout or cleanup root. Projection preserves type
and origin permutations and never infers the subject from an equation. The interface view retains the
constraint; emission needs neither the syntax nor a second proof. Trait
requirements share the header pipeline, but their rigid `Self` and associated
slots live in a namespace separate from executable functions. Conformance substitutes
the implementation's checked types, aligns method origin binders, and proves that
the override adds no preconditions.
Lookup selects a checked function ID from the receiver type and the lexical
or qualified trait identity. Qualified lookup opens the receiver shell declared
by the requirement; dot lookup still adjusts a borrowed receiver through
references. This also works for a rigid application
such as `Once[T]`: the head selects the implementation, while its argument
inference and ownership proofs remain ordinary generic checking. The call uses
the substituted requirement and the existing preparation, effects, and native
instance machinery. There is no trait-specific lowering or runtime dispatch table.

A supported whole-outcome relay selects a checked requirement from its declared
signature. The bound invocation uses the requirement's input and result types,
with its `Self` and associated slots mapped to the relay's rigid binders. Its
invocation origins open against the relay's declared domain. The prepared call
must use the original parameter. Borrowed step bodies use ordinary checking for
acquisition and cleanup. A bounded proof over checked operations keeps each
continuing path's invocation and whole-result source together through locals and
blocks, and verifies explicit, tail, and admitted propagation exits. It grants
no ordinary family lineage for an opaque item and does not replay source at the
caller. The consuming relay still requires exact forwarding. Header checking
adds the trait declared on an associated member as a requirement on its rigid
projection slot. A projected step reads the member's checked equality to
identify the result's sibling slot on the same subject. Its bound dispatch
uses the cursor slot, not the original source's slot. Both step forms join
the selected override's public effects with the unchanged receiver and
`None` transition. The standard `IntoIterator` relay moves the owned parameter
and applies only the selected override's effects; it has no receiver loan or
idle transition. Both validate the instantiated override domain at the caller.
An exclusive-reference step proves an additional reborrow through the original
descriptor before returning the whole outcome. Its effects follow the activated
argument into the actual descriptor slot and reborrow the continuing pointee
with its DATA and slot guards. Further forwarding witnesses reduce the reference
depth. The leaf's effect applies to that pointee, not the outer descriptor slot.
Native closure substitutes the same checked override identity; it does not
inspect the relay body to choose an effect or recover a type.

The parser elaborates `for` into a lexical scope holding the cursor, with
ordinary qualified trait calls and a match on each `next` result. It requests
the canonical embedded `std.iter` module under an internal alias; the standard
loader deduplicates that import with written imports. The formatter traverses
only the written pattern, iterable and body. The AST marker supplies statement
diagnostics and formatting, not a native instruction or separate loan-checking
path. The existing loop and match machinery handles jumps, the item and cursor
cleanup, and loans on values transferred out of the loop.

Associated-function type prefixes constrain the implementation target before
argument preparation, independently of the function's result type. These
constraints and inherited bounds enter the ordinary origin solver, not DATA or
incoming grants. Associated-function alias arguments and function arguments use
distinct source sites. A bound on a phantom alias parameter cannot anchor an unrelated function
origin merely because both applications occur in one call.

`typing/inputs.rs` owns bounded shared-input elaboration for calls, constructor
fields/payloads, initializers, results and assignment RHSs. Assignment supplies the
statically elaborated target type without evaluating the destination. Receiving
schemas register before operand equations vote. Public reference contexts can fill producer argument holes without
asserting that a pending producer returns. The fixed point freezes shared-constructor
eligibility before ordinary operand equations, solves data inputs before contextual
results, then snapshots shared targets jointly. An unknown target uses immediate
referent/storage contributions; a known target selects exact shared-descriptor
acquisition, nearest matching safe-reference target, or matching owned storage.
Candidate matching does not mutate inference state. Access failure cannot select a
second route, and specialization cannot replan the frozen dereference depth.

Typing retains each raw producer type separately from its adjusted input result.
Pending `Expression` and `Input` variables cannot establish each other's returnability
from a requested type. Public numeric contexts can constrain a pending match head's
width without binding its producer. Each lexical walk refreshes active input equations
and view facts; numeric pattern refinement can remove a formerly reachable result
before that result is checked. Liveness keeps the raw producer's component-precise
storage recipe across every receiving route.

`body.rs` evaluates a view producer without adding an owning acquisition at that
input, then replays the frozen safe dereferences and shared borrow. An explicit
Move still acquires its original source while evaluating that producer. Fresh owners
retain normal temporary cleanup and cannot gain a longer life.
An explicit exclusive source feeding a shared view is checked before weakening; it
is not an inspectable pending reservation. For a call, the lexical pass also freezes
whether the input has an independently known exclusive reference shell before the
operand contributes type evidence. Only descriptor places on that route receive a
reborrow recipe. An unfixed generic input remains owning even after inference
substitutes a descriptor type; explicit moves and computed references remain owning.
`body/preparation.rs` uses the recipe to capture one referent address without
acquiring the descriptor. At activation, ordinary argument graphs also contribute
reachable referent places (not just their directly held addresses), so a shared
borrow of a descriptor slot cannot smuggle access to the reserved target.

Dot receiver adjustment remains separate and retains read-only clamps and original
descriptor-slot identity. Source borrows and implicit adjustments have distinct loan,
current-value and inferred-origin identities even when they share a source span;
no fabricated span is needed. The adjusted receiver is the first prepared argument
in the ordinary call path; outgoing authority,
all-supplier checks, hypothetical suffix isolation, and native ABI are unchanged.
No executable method wrapper or hidden bound-method environment is introduced.

`typing/brackets.rs` records indexed sites in Typing. Flow resolution visits bracket
terms to assign lexical uses/bindings; backward liveness visits only the terms classified
as runtime indices, not generic type arguments. `typing/places.rs` supplies one typed
owned-local component recipe for reads, indexed metadata and stores, stopping at
reference edges. Locally stored sequence metadata contributes demand for its selected
component after index effects, not a frozen snapshot of the old descriptor.

`flow/live.rs` represents current-data demand as per-local trees with inherited
boolean defaults and normalized child overrides. Whole-value uses demand all components;
exact whole-local or static owned-field stores end the overwritten subtree's old demand,
including within a whole-value continuation, without ending sibling demand. Destination
address evaluation does not itself read old owned-field contents. RHS reads, index
metadata loads and through-reference address loads contribute their own demand in
RHS-first order. Branches, guard retries and loop/jump edges union component demands;
coarse Element writes cannot strongly kill coexistent members. `held_positions` retains
the demanded current descriptor positions plus independently required cleanup data,
then follows their referents into current canonical storage. Initialization, ownership,
prepared values, observing hooks and descriptor-storage leases remain separate checks.
`body/indexing.rs` checks bases without an early owning acquisition or whole-content
borrow. Thin indirections capture their address and current-role observations; a final Slice dereference retains its fat
metadata-slot recipe, including an explicit source dereference. After index effects,
current storage contents refresh both descriptor loans and metadata before element
projection. Nonplace bases use ordinary frozen-value and full-expression cleanup;
fields of unnamed temporaries also retain their prepared contents' loans.
Containing Element prefixes protect captured slot addresses against invalidating owner
mutations, but do not prevent growth of a nested List's own buffer. The resulting
checked Index is a place, uses the existing coarse Element projection, and grants no
disjoint-index evidence or affine extraction.

`CheckedProgram::storage_shape` separates borrowed storage projections from destruction:
Slice exposes Element without acquiring ownership, cleanup obligations or a value
layout. Borrow leaves, incoming schemas, presence and public lending candidates use
that shape. Generic indexed references therefore preserve stored-reference and opaque-T
backing relationships through the ordinary interface; source bodies are not rechecked.

Checked replace/swap operations own explicit exclusive reference inputs under
initialized-storage contracts, not ordinary full-referent invocation. They share
pending address preparation, activation, and cancellation. Target contents retain
validity through later operands without exercising embedded referents; activation
uses current contents rather than an obsolete payload snapshot. Descriptor loads check storage reads independently of referent
access. Invariant type/origin checking precedes relocation. Snapshotting both sides
before stores preserves old loan roots and current-value permissions across exact
or weak storage updates. Captured address roles are separate from displaced payload
positions; freezing old payloads cannot overwrite the pointers used for installation.
Noncontinuing preparation uses the existing Sequence and
hypothetical suffix path and never publishes an exchange. Native lowering performs
raw loads/stores and initialization-flag transfers without destruction or allocation
between displacement and installation; ordinary assignment still destroys its
old value. Primitive identity and concrete operand types are checked facts, not
native spelling dispatch or a generic-body specialization.

### Numeric and text elaboration

Numeric syntax retains unsigned digits, radix, and integer/floating literal
class without machine-range clipping. Expression minus is an ordinary prefix AST
operation, so postfix precedence does not depend on whether its operand starts
with a literal. Elaboration folds negation of a direct literal before range
selection, including harmless parentheses, while restricting its type to signed
integers or floats; mathematical negative zero cannot admit unsigned negation. Function elaboration owns one finite
numeric constraint graph and its mathematical literal facts, independently of
origin evidence.
Annotations, assignments, operators, and declared signatures constrain one type
per binding before defaulting open integer literal variables to int and floats
to f64. Integer literals may select a floating type; concrete runtime integers
cannot. Literal magnitudes do not choose a fitting width. Integer-pattern bounds
join the same numeric equations with an integer-only domain. Width-dependent
catchall/exhaustiveness decisions wait for selection: if lexical and contextual
equations stall, only the controlling numeric heads are defaulted, in dependency
order (mutually dependent heads together), and elaboration resumes before literal
validation. Arm-result and downstream head variables remain open for newly available
contexts, including escaping loop-result equations withheld by a provisional arm.
Such a loop remains provisional; dependencies retain its eventual result variable,
not an early break-type snapshot or never. An already-admitted break still
constrains that provisional result, so later uses reach its established type.
Catchall-only matches have no
width-dependent tests and need no such deferral. Size-type ranges cannot prove
portable exhaustiveness or irrefutability. A supplemental product proof omits
complete candidates with native integer literal/range tests; unguarded candidates
without those tests must cover all remaining field/tag combinations. Actual
selection and retry domains still use the target's finite bounds. Declaration
irrefutability is frozen separately from target failure reachability, so a full
native range with else neither invents an escaping path nor warns W002. Selection
and range checking finish before access checking, including literals in discarded
operand suffixes. The numeric graph is then immutable. Hypothetical access checking
restores runtime facts and conditional origins, not lexical numeric selection.
One Draft canonicalization then
publishes concrete widths, signedness, and bit patterns. The checked program
contains neither numeric variables nor mathematical literal nodes. Typed unsigned
unary negation diagnoses; signed integer negation remains checked.
Decimal literals parse directly in their selected format using Rust's specified
nearest, ties-to-even [FromStr](https://doc.rust-lang.org/core/primitive.f32.html#impl-FromStr-for-f32).
Binary/hexadecimal mathematical integers use selected significand, guard, and
sticky bits, without a machine-integer or other floating-format intermediate.
Validated literal facts become cached bit patterns before Draft canonicalization;
source strings and numeric variables do not reach native lowering. Finite literal
overflow diagnoses; underflow preserves the written sign of zero.

Text and byte literals have separate lexer/AST forms and checked descriptor
types. UTF-8 validation applies to decoded text literals, including hexadecimal
escapes; arbitrary bytes remain legal in byte literals. No coercion crosses the
TextView/ByteView boundary. Explicit `.as_bytes()` preserves the source origin,
loan retention, and readonly access while changing the checked descriptor type.
TextView parameters, aliases, fields, and Results use the same origin contracts
as other shared descriptors. Runtime validation retains raw byte suppliers
through the successful Result component; errors carry no descriptor DATA.
TextView output candidates include compatible raw-byte storage under the frozen
header, never private callee-body selection. Type-alias prefixes and validation
input/result origins have separate inference sites and conditional obligations.
Slicing preserves the checked descriptor kind and source loan. Fallible slices
embed that loan only in Ok; bounds and boundary errors contain no borrowing.
Native descriptor construction follows bounds and, for text, endpoint checks;
valid text is not rescanned to form a slice.

Primitive methods retain resolved operations and policies. Conversion calls
freeze their numeric destination and conversion policy while typing the source
independently within that policy's family. They preserve type-prefix privacy and
value shadowing and accept one owned numeric argument. Native lowering uses the selected scalar width,
signed or unsigned overflow/comparison/division operations, and safe normalized
counts and divisors before operations that could otherwise produce LLVM poison.
Integer conversion range comparisons use internal i128 mathematical values;
these introduce no public primitive or runtime ABI. Fallible methods and
conversions return ordinary Results with a distinct NumericError type. Builtin enum declarations
in `src/ir/builtin_enums.rs` own names, variants, and ordinals for IoError and
NumericError; constructors, aliases, matching, and lowering share those identities.

Intrinsic headers specify owned inputs directly, including complete reference
types. Their checked acquisition uses the same Copy/Move rule as other owning
positions. Inspectors take shared references or Copy values; mutators, including
private byte-growth primitives, take exclusive references. Shared intrinsic inputs
use the same bounded borrowing plans as source calls; exclusive inputs require an
explicit request or dot-receiver adjustment.
Collection/text builtin headers constrain lengths, counts, indexes, slice endpoints,
capacity requests and UTF-8/slice error offsets to int. I/O argument indexes and
file limits also use int.
`print_u64` accepts u64; `print_i64` accepts i64; `print_int` and `print_uint`
accept the distinct native integer types. On the current hosted64 target their
lowering reuses the corresponding signed/unsigned 64-bit runtime printers without
source coercion. Fixed-width/native mismatches require explicit numeric conversion;
no call adjustment or native cast supplies one. Negative indexes fail runtime bounds
checks; negative reserve requests trap rather than becoming recoverable refusal.
Negative argument indexes and file limits return IoError.Argument/TooLarge. These
resolved builtins lower to scalar runtime entry points, retaining their signedness
contracts even though LLVM i64 is signless.
Native lowering builds typed IoError results from runtime status and opaque
owned output; numeric conversion failure remains a numeric error or trap.

Float arithmetic lowers with no fast-math flags; comparisons distinguish ordered
equality/order from unordered inequality. `mul_add` has a distinct resolved
Builtin and uses LLVM fma, not optional contraction of ordinary multiply/add.
Integer MIN/MAX and f32/f64 infinity/NaN constants resolve through numeric type
prefixes with the same alias visibility/bounds and value-shadowing rules as integer conversions.
Floating conversions share the resolved conversion identity and ordinary Result
construction. Integer-to-float exactness compares a guarded integer round trip;
a rounded u64 maximum can become 2^64, so this cast also needs validation.
Float-to-integer casts receive a sanitized zero on every invalid path before
LLVM fptosi/fptoui executes, rather than masking poison afterward. Truncating
conversion checks the truncated value; exact conversion checks the original
mathematical range before classifying fractions. Float-to-float exactness
rejects NaN and distinguishes finite narrowing overflow from precision loss.
Signed zero and same-signed infinity survive exact floating conversions.

## Access and acquisition

Source parameters always own their values. `var` controls local binding writability;
reference types control access to referents. Every native entry creates local
parameter storage, including descriptor slots. Borrowed caller storage is reached
only through explicit reference values, not an alternate parameter ABI.

Calls and abandoned-expression prefixes store one checked `PreparedOperand` per
expression: an acquired owned value or a delayed exclusive-reference recipe.
There is no borrowed-place call operand or alternate parameter ABI. Matching
acquires the scrutinee ordinarily and adjusts structural patterns through reference
shells; bindings inherit the adjusted access. There are no
parallel expression/pass vectors.

Owned arguments carry their checked acquisition. The checker validates original
storage before freezing copied contents or borrowed addresses. Native instance
substitution preserves acquisition and operand storage, even when a symbolic transfer
specializes to a Copy type. Emission transfers already-acquired values into preparation
storage or captures recipe addresses; it does
not choose Copy from concrete copyability. A recipe remains canonical `Borrow(address)`
through origin coercion and specialization. Native preparation evaluates only that
address; activation materializes its owned descriptor after every operand completes. Caller-backed ByteView loans remain distinct from copied descriptor slots.

The checker emits Copy acquisition only after proving Copy. `body/acquisition.rs`
checks owned storage, subtree initialization, and the actual readiness envelope for
bindings, owning arguments, constructors, return/block results, consuming `match`,
and `?`. This predicate gathers obligations without retaining call-preparation
holders; call preparation separately freezes and holds its operands. Completed
values are checked after component ownership transfers, including before immediate
projection. Registration records an explicit owned-temporary identity on the completed
value, separate from its diagnostic span and source place. Coercion and operand
preparation preserve that identity; consumption retires that owner only. Repeated
completion of an already-owned value reuses its current slot rather than consuming
its children or registering another owner at a rewritten `move` diagnostic span.
Field/index/reference materialization and finite call disposal/transport use the
recorded owner as well. Block, match and loop producers install their frozen joined
result in the explicitly reserved output slot once; wrappers preserve it. A synthetic
Drop receiver has no such temporary merely because its diagnostic span matches the
aggregate being cleaned. Its real referent field is checked through the cleanup
storage and loan rules, without requiring already-destroyed siblings ready again.
Assignment holds its captured RHS operand through destination preparation and displaced
cleanup, then checks current readiness before installation in each selected-address
world. That validation does not treat the RHS's own preparation guard as a second
owner. Type coercion preserves a place's current capability identities until genuine
Copy/Move acquisition; adapting an origin is not an earlier snapshot.
Ordinary acquisition may choose Copy; explicit `move` selects forced transfer in
the same validator, including for Copy sources and rigid `T:Copy` parameters. It
still requires owned storage and retires the selected source subtree only after
freezing its actual DATA and guards. Fresh owned results forward unchanged.
Owning arguments acquire before reservation, so subsequent argument evaluation
observes acquisition before the call. Record fields and list elements denote storage
until checked acquisition. Transfer follows owned record/tuple-field edges only; borrowed and
indexed storage cannot acquire holes. A strict custom-Drop ancestor stays intact,
while a whole Drop-bearing field may transfer.

`body/ownership.rs` tracks sparse source-owned subtree defaults and field overrides
using boolean `Position::Initialization(Place)` facts in the existing current-value
relation. A complete owner starts with one root fact, not an expansion of every path
through its product type DAG. Untouched descendants inherit the nearest ancestor's
presence view; a selected move creates an override. Typed owned-field eligibility
stops at custom Drop, unknown parameters, variants and indirections, independently
of whether the path already has an explicit fact. Presence is distinct from readiness:
field-address selection needs present ancestors; reading/acquiring a subtree also
needs every descendant initialized. Missing subtrees require whole-subtree repair,
including empty affine leaves. Ordinary Copy acquisition leaves presence unchanged;
forced moves retire Copy leaves too. Local/parameter
binding and completed temporary acquisition reset the root and existing overrides
before emission; this state is independent of liveness demand and descriptor DATA.
Whole-subtree changes update their tracked overrides in one relational operation.
A subtree whose type has no possible hooks is retired without expanding untouched
inline paths; its actual runtime cleanup still follows typed destruction.

Moves retire exactly the selected subtree after freezing the new owner's actual
borrowing. Strong replacement restores all nodes beneath its destination.
[Control flow](#control-flow) describes correlated joins and conditional cleanup.
Named remainders keep lexical cleanup; temporary remainders keep their
full-expression region.

Exclusive descriptors are affine but need no destructor. Owning or taking one
authorizes exclusive referent access even through an immutable binding; a shared
read grants only shared access. Moving a descriptor preserves its obligations.
Replacing its slot never retargets surviving copies or children.
`body/references.rs::dereference_storage` checks descriptor-slot availability before
loading its current roles or querying the referent, including address-only implicit
field and receiver projections. A moved slot rejects B001 even if its old referent
remains alive; missing descriptor roles are not treated as an empty ready referent.

## Loans and storage contents

`src/ir/loans.rs` records issuance metadata and causal history for the checked IR
and diagnostics. Stable sites summarize loop instances; they do not own a current
value's addresses, validity, or permissions. The current value frame owns possible
referent places and their typed-route extent. An enclosing retention footprint is
not an exact subobject address, even when its source and result types match.
Canonical reads, writes, shape queries, and finite address choices use these current
facts rather than expanding issuance history. Exact routes still do not identify
individual List members or prove singleton addresses.

`src/check/validity.rs` owns frozen validity obligations: canonical storage,
incoming descriptors, static storage, and lifetime-only evidence, with unknown
evidence represented explicitly. Validity queries, copies, and joins share one
alternatives operation: verified absent alternatives supply no competing pointer
or guard when a non-absent source exists. If every alternative is absent, their
declared lifetime evidence remains for hypothetical source checking, without
runtime DATA. Missing sources are unknown; lifetime-only evidence is not absence.
Copying or reborrowing captures the actual value's ancestry; replacing its former
source does not retarget that ancestry.
Symbolic origins describe validity, not addresses or disjointness. A projected
field address is distinct from its retained parent scopes, so borrowing a field
need not retain every sibling's current descriptor contents.

Continuing borrowed descriptor storage has separate validity guards. Dereferencing
an exclusive descriptor loaded through a borrowed slot captures a shared storage
guard; an actual child loan retains it independently of its referent-access parents.
A shared descriptor copy adds no guard on its current slot, but preserves inherited
guards. The current value's validity snapshot retains those scopes and the actual
parent obligations; DATA and address projections do not acquire the guards' targets.
Relocation preserves the snapshot and joins retain possible obligations. Writes
check the frozen physical guards without granting new lineage or peer permissions.
Cleanup and loop exits validate guarded storage as well as referent storage.

A child cannot export the embedded descriptor's longer origin through a continuing
shorter slot. For calls, declared input/output origins determine whether a compatible
exclusive descriptor could supply a slot-limited child; that route retains its
actual caller slot. Whole displaced descriptor ownership remains eligible. The
supplier query in `src/check/body/inputs/lending.rs` distinguishes that transport
from fresh referent lending. Long fresh exclusive routes are pruned only for a
closed mandatory inventory without a compatible owning or slot-covered replacement
supplier. A writable variant/element candidate can reopen displacement through
extraction only when that same candidate supplies the required type/origin.
An unrelated shorter optional descriptor is not a spare. Opaque families remain
conservative about hidden replacements. These rules do not qualify general opaque or
recursive storage schemas.

Access checks recognize the exact current descriptor slot in local, incoming, or
temporary storage. Only its direct holder is exempted; sibling descriptors and
transitively retained data remain checked. Finite selections need typed current
identity under the same choices as DATA. Marginal address sets, collection
summaries, and frozen values retaining an old place do not supply that identity.
Conflicting live children suspend parent access. Stable sites summarize loop instances;
site equality or cyclic reachability does not confer authority. Relocating a
descriptor and exercising its capability have different checks. Prepared shared
reads of exclusive descriptors retain shared authority.

Recursive position, call-site, and member-scope subtrees in `src/ir/capabilities.rs`
are immutable and allocation-shared across checker snapshots. Equality and ordering
remain structural across separate allocations; pointer equality only skips redundant
comparison. This compiler-memory sharing creates no live descriptor, aliasing premise,
or source ownership relationship.

`src/ir/borrowing.rs` maps stored component paths to descriptor loan IDs and
current value positions. The frame's `capabilities/current.rs` stores current
assignments in an ordered finite relation over logical tuple choices. Positions
are constant observations or finite views of those choices. Single-source copies
share views; unary changes rebind only the destination's view. Neither operation
adds equality columns for every copied descriptor. Joins factor constant choices
and retain distinct binding layouts when aliasing differs. DATA and current-role
marginals are read-only derived caches. Total images refresh changed observations;
world unions rebuild all marginals. Pointwise images follow feasible choices in
the live relation and memoize residual functions. Read-only frontiers of existing
relation nodes skip unobserved prefixes while retaining every feasible suffix;
they do not intern restricted worlds or add authoritative state. Commutative
supplier inventories fold reduced images instead of retaining a complete supplier
tuple as recursive state. Closed whole-tuple transports supply their exact images
before any output observation or store, without first constructing unused weaker
inventory images. A set of source positions can
include coexisting population members, so copying that inventory does not select
one member or address. Case-qualified separation prunes impossible collisions;
it does not grant DATA, an Exclusive diagonal, or a storage-guard exemption.
Directed permissions remain separate published-guarantee requirements. Replacing
a descriptor does not retarget old children. Loan-site IDs remain issuance
metadata, not value identity or current retention evidence.

Trusted Slice splitting reuses this current-value relation rather than adding
intervals to canonical storage paths. Each half has its own result component
position and `Site::Partition(span, ordinal)` issuance metadata. Both borrow the
captured, activated receiver; supply, established grounding, validity and every
storage guard come from that actual input. Only the checked partition adds the
two directed sibling permissions. Typed pointee observations receive the same
joint-result minimum as ordinary ready results. This introduces neither DATA from
a type/origin label nor inductive evidence from a vacuous normal-return contract.
Physical footprints still retain the whole backing owner, including for empty
and zero-sized halves. Nested borrowing and ordinary public helper results
transport logical separation through Q; unrelated dynamic indexes add none.

Captured indexed storage uses joint place access when coarse physical containment
cannot distinguish those logical regions. A newly loaded descriptor-slot guard
likewise preserves availability toward a peer of its containing referent region,
but only when both the loaded value's existing guards and the region's inherited
guards already permit that peer. These are current relational proofs, not
split-specific guard exemptions. Backing-owner and actual descriptor-slot mutations
remain checked independently. Mutable Element writes still conservatively invalidate
coarse pointee observations; split does not add per-index canonical contents.

Loop entries and jumps retire evaluation coordinates not retained by continuing
storage, results, outer preparations, their observation dependencies, or canonical
DATA reachable through live pointers. A moved lexical owner may still supply that
canonical schema, including verified absent roles. Frozen storage guards retain
scopes without loading ancestor contents. Prepared
calls retain both acquired snapshots and the evaluated operands needed at
activation; the latter are liveness roots, not additional authority. Fixed-point
equality compares observable joint assignments, retirement, and current-role
provenance across different binding layouts and arena-local choice names, not
interning or query-cache growth. Joint separation queries fold
feasible assignments without interning restricted worlds.

A declaration with equal fixed mandatory ports for one affine type parameter can
transport a bag of complete descriptor tuples across its results and continuing
slots. Components of one outgoing whole value observe the same tuple choice;
equal tuples still retain multiplicity. Constant and single-column tuples use
atomic bags. Compound tuples retain their existing functions under a whole-source-port
permutation, without enumerating all internal tuple assignments. Every component
of an output uses the same row selector. Source-port labels identify captured input
occurrences, not runtime objects or permission. Both representations preserve the
joint external subrelation without temporary equality columns. Optional, unbounded,
recursive and Copy inventories of that parameter do not establish this fixed-port
image. Routed canonical reads and finite publication preserve these same choices;
this is not general Element or unbounded publication support.

`body/memory.rs` reads and updates canonical contents in local, incoming, and
temporary storage. References carry capability roots, not cached
referent contents. Routed reads select current canonical DATA under the same
choices as the pointer's address. Still-valid referent observations may supply
checked boundary metadata and Q, never stale DATA; canonical writes invalidate
those observations. Missing typed roles are completed independently per canonical
owner before merging. Typed incoming source routes in `src/ir/incoming.rs`
distinguish loading a descriptor from entering its referent; copying a stored
ByteView and borrowing its slot therefore retain different roots and origins.

A precise write to known local or incoming storage replaces only its component
subtree. A selected finite write retains the old value in unselected worlds.
Weak writes merge old and new only where selected; a MAY address set does not prove
that every represented target was written. Strong replacement requires a definite
target in that world. Wildcard, uncertain, and opaque shared effects merge possible
contents. Exact opaque exclusive slots replace the current descriptor while retaining
all signature-compatible address dependencies. Whole-family and caller-typed hidden
publication capture source functions before invocation or stores, carry them through
distinct static effect coordinates, and apply their logical destination masks afterward.
Declared family ports and hidden routes have separate coordinates. Ordinary declared
descriptor minima remain separate from these source images. Overlapping writes
accumulate applicable deltas from that common pre-call state. List insertion merges
under an any-element path; element projection selects that path before
Copy acquisition. Empty lists and inactive variants have no fabricated holders,
though their type arguments still satisfy nominal requirements.

Live descriptors retain scopes from their frozen validity and descriptors reachable
through their current referent contents. Only referent DATA recurses into current
canonical contents: a retained parent scope or storage guard does not load whatever
that ancestor or descriptor slot contains now. This retention is separate from
access lineage: reaching an inner descriptor does not grant additional authority. Temporary-owner markers prohibit retaining
references to temporary slots; loading an independently valid stored descriptor
retains its own data roots. Scope exits check live holders before ending local
storage, so another loop iteration cannot revive an earlier pointer. Caller-backed
slots and writable referenced components remain outgoing holders through the
callee, even after its last local pointer use. Their typed outgoing ports observe
original incoming storage, independently of taking or rebinding a local pointer.
Readonly reference routes do not expose writable component ports. A precise replacement releases displaced
loans; pointer liveness alone does not.

A store cannot retain a borrow of its own destination's owner, including sibling
storage or a payload displaced by whole replacement. Completed constructor
fields retain their loans while later initializers run. Field replacement
preserves siblings and revalidates the whole application's requirements.

## Origins and inference

Function origins are rigid. Declared bounds justify shortening; omitted input
origins are distinct. Named-header elaboration first expands result types with
temporary output holes, then freezes reference/carried-origin defaults from the
expanded input types before proving output obligations. Alias correlations and
retained argument requirements survive substitution; these holes never reach body
checking or native emission. The language reference owns the selection rules.
Local inference checks actual suppliers and uses rather than extending every loan
to its binding's lexical scope. Matching type spellings alone does not prove a
rigid validity requirement. Each signature records written type/origin slot order
separately from its type and origin namespaces, inherited implementation origins,
and elided input origins. Explicit call vectors populate their mapped slots.
Function type holes are allocated in the call-variable namespace during argument
elaboration, using type indices rather than source positions; nested alias/nominal
holes retain distinct source sites. This avoids remapping written syntax after
origin positions have been omitted.
Type-prefix applications constrain the implementation target independently, including
permuted origin parameters; receiver types supply the same constraints for
dot calls. Named arguments resolve in the caller's scope; `'_` uses the same
fresh argument or required static anchor as an omitted vector. All origins
instantiate the existing signature bounds, input/output types, and checked-call
origin map. Call instantiation consumes checked contracts and published facts;
it neither rechecks source nor manufactures borrow suppliers or permissions.

List, Result, nominal, and reference-referent applications are invariant,
including phantom arguments. Invariant constraints can equate inferred
arguments; a one-way outlives relation cannot equate rigid ones. Opening a
standalone shared descriptor may shorten its root without reopening its
invariant referent arguments. Supplier eligibility uses the same structural rules
with query-local tentative links: it cannot anchor caller origins or make candidate
order affect later evidence. Repeated invariant arguments must still agree within
one query; obligations are not additional declaration assumptions.

Every actual supplying value must satisfy a later rigid anchor. Coercion freezes
its validity evidence before application equality, so canonicalization or descriptor
replacement cannot erase earlier suppliers. Inference retains snapshots, not loan
IDs to expand later: unrelated issuance growth cannot add a supplier's obligations.
Deferred call bounds remain obligations while their endpoints are inferred.
Transitive demands validate every captured supplier when a region becomes rigid. Requested relations cannot supply missing header bounds;
a static demand needs static provenance. Unresolved phantom arguments diagnose.

Typed outlives demands remain separate from validity witnesses. A successfully
checked borrow records its referent type's validity for that region, only after
availability, storage, and access checks. It supplies actual roots, not a fabricated
T origin or family authority. Reference coercion relates a source validity region
to a destination only when opaque-type proof needs that relationship; current
concrete descriptor contents may outlive their old standalone type spelling.
Relation consistency and supplier demands validate before typed proof uses the
constraints. Rigid typed demands are checked during the walk; inferred targets
remain pending until strict finalization. Hypothetical exits finalize their new
demands and restore both demands and witnesses. Declaration output well-formedness
still uses only its independently checked input/header facts, never later body
witnesses or newly inferred exported bounds.

## Call contracts

`body/preparation.rs` owns the lexical ledger of actual prepared positions and
pending function/intrinsic reservations. A direct outer exclusive borrow or an exclusive
dot adjustment captures the checked address, parent route, and storage guards;
it creates no exclusive loan during later argument evaluation. Prospective type
constraints do not fabricate DATA. Activation validates every target, retained
actual descriptor, and typed reachable component before minting exclusive loans
and supplying their origin evidence. Declaration-opaque families retain their
whole-transport rules rather than being rechecked as concrete referents.

Address capture preserves one-way authorization from its exact current parent,
including joins where that parent is unchanged or rebound to disjoint data. It
never grants reverse or peer permission. Slot guards remain independent and
cannot be waived by this route. Existing shared loans must end before activation;
actual exclusive descriptors remain active throughout preparation. Lexical ledger
cutoffs cancel only crossed calls before cleanup; surviving outer reservations,
actual descriptor loans, acquired owners, and held results retain their obligations.
Intrinsic inputs own their complete types. Mutable receivers use the same pending
address lifecycle; shared inspectors receive owned shared descriptors or Copy values.
Trusted collection effects query the declared referent without inventing a caller
descriptor-slot dependency. Initialized exchange uses this same lifecycle and
readiness predicate for incoming values and the current typed target contents.

`body/functions.rs` applies signatures; `body/inputs.rs` enumerates explicit
incoming descriptors and current referenced contents. Each component keeps its
own origin. `ref[slot] Row[origin data]` does not make a stored `ByteView[origin data]` depend on the
slot's lifetime, nor permit a reference to that slot to escape for `'data`.

Concrete descriptor returns and stores retain all signature-compatible candidates,
not a selection based on private body inspection. Opaque families use the fixed,
declaration-checked routes above while retaining their publication dependencies.
Implicit argument-slot loans are call-local and cannot escape. Prepared arguments
retain embedded loans through later
operands, including after their source wrapper has moved.

Finite descriptor ports have public normal-return postconditions: conditional
validity and, for Exclusive ports, entitled lineage whenever the role exists.
Every producer checks these on every cleaned exit. Named and pointer calls use the
same postconditions and conjoin every eligible actual supplier's readiness. Recursive
calls may assume this conditional contract; it proves neither termination nor a
physical supplier. A read after a nonreturning recursive call is well typed, not an
execution that acquires invented storage.

The checker keeps that readiness separate from independently established outgoing
evidence. `Supply.when_present` and `Outcome.validity`/`lineage` carry the normal-return
obligations. `Supply.established_when_present` carries the inductive proof used for
`Outcome.data`, `data_when_present` and `derived` publication. Actual eligible suppliers
preserve their established proofs; without them a named call requires an established
callee fact, and a pointer type supplies none. Thus direct, mutual and factory cycles
can be well typed without bootstrapping those facts. Verified typed absence can
establish a conditional fact vacuously; even an initialized root's DATA fact proves
neither physical presence nor supplier identity. Loan targets, origins, storage
guards and peer permissions remain separate. Repeated roles and opaque families
retain their existing grounded-proof limits.
Directed Q remains local checker state, not an exported body permission matrix.
Producers must prove supported result capability routes usable together and against
continuing caller slots on every
cleaned exit, including routes below reference shells. Invocation grants the declared
Slot→Result and Result→Result minimum to result-qualified views, not a general inverse
Result→Slot promise or a private Slot→Slot privilege. An independently rooted result
also preserves a caller capability jointly usable with every exposed argument; this
contextual nonexposure proof is not blanket external-data disjointness. General
repeated Shared DATA guarantees, opaque family promises beyond whole-value
transport/cleanup, and recursive borrowed schemas remain staged.
See [core design §3](spec/02-ownership-and-borrowing.md#origins-elision-and-variance).

Body checking freezes the complete declared result/caller-slot schema at explicit
returns, `?` exits, and normal fallthrough, before filtering any sparse evidence.
Verified inactive roles discharge conditional obligations; active lifetime-only
or unknown missing roles do not. Publication requires every real outcome, including
an earlier error exit. Functions with no continuing outcome publish nothing.

Calls introduce result and current-slot values simultaneously. Declared peer guarantees
apply among that invocation's new values. Relationships to retained older
values come from the before-call frame and every compatible input, not a reused
issuance site. Exact exclusive slots receive opaque current-value tokens even
when a callee leaves their pointer bits unchanged. Weak target reconstruction
keeps unselected old owners as unchanged holders, not fresh derivation suppliers.
Their original directed permissions survive without a peer-access requirement.
An unchanged current supplier permits its freshly lent child, but not the reverse.
Finite declared Slot pairs retain that direction when the held value is wholly
transported. Typed observations of the same current canonical descriptor share
this transition premise under the same relation choices; source-label equality
is neither necessary nor sufficient. All distinct underlying supplier pairs and
both transport proofs still check.
This grants neither sibling readiness nor storage-guard or DATA authority.
For two wholly transported
outgoing values, the invocation preserves every directed before-call supplier-pair
permission, conjoined with both transport proofs. This retains known peers even when
physical address summaries enclose the same owner; it supplies no fresh Slot→Slot
minimum. An overlapping supplier pool encounters the denied exclusive diagonal, so
affine permutation correlations remain conservative. Fresh derivation dominates whole
transport if either route contributes, including merged destinations. Formal transport
guarantees remain separate from exact physical port identity and conjoin across merged
targets. One opaque whole-family occurrence also preserves each eligible supplier's
internal variant exclusions: hidden components select the same whole supplier, not
independent Cartesian alternatives. Distinct ports do not receive those exclusions.
Prepared data and descriptor storage retain separate reservations through later
operands. The readiness predicate checks DATA and requested access for every actual
borrowed occurrence, including recursively referenced contents. Readonly routes
clamp nested grants to Shared. Function, intrinsic and initialized-exchange
reservations freeze addresses, not old payload shapes; activation checks current
typed referent contents and initialized writable target storage. Actual acquired
values remain frozen rather than reloading their source slots. Simultaneous
entitlement respects requested access: a shared child permits compatible parent
reads, not mutation. A retained exclusive child still suspends conflicting parent
reads even under shared exposure. Constructor prefixes retain ordinary value holders;
completion checks their joint usability rather than granting a relocation exception.

`body/capabilities/populations.rs` separately proves compatibility of distinct logical
descriptor occurrences across candidate populations. Ordinary exclusive Q(p,p)
remains false. Overlapping snapshots may describe the SAME transported occurrence;
unioning that knowledge is not inserting a second owner. Fresh borrows are distinct
occurrences and cannot inherit that snapshot permission. Typed input acquisition
supplies an entry premise; unknown memory does not. Copies freeze before replacement,
joins conjoin every continuing present world, and only verified absence is vacuous.

Whole-population entitlement is separate from an exact holder. It requires current
loaded roles matching either the complete owned component below a validated finite
base or all pointees opened by a repeated receiver in the captured typed schema.
An actual owned member may also observe its current pointee through its own
Exclusive metadata field. That field must be a finite current role of an active
private member binder, and the loaded roles must still match the canonical current
storage. Population Q accounts for the other occurrences; this does not turn a
canonical pointee population into one exact member address.
A selected Element address alone or frozen old bits cannot establish this identity.
Internal population compatibility, external Q, real guards and active arguments
still check normally; Shared observation gives no exclusive peer permission.

Returned typed observations also retain this multiplicity. `capture_referents`
freezes fields of all pointees opened by a returned population, rather than loading
an unrelated union of canonical MAY targets at the next use. A checked whole result
promises distinct-member compatibility for those projected observations. Producer
return checks still establish it from the actual state; they do not seed it.
Ordinary Exclusive Q(p,p) stays false, and canonical targets gain no population or
outside-readiness promise. Each observation keeps its current storage dependencies;
writes invalidate affected views, and loop joins retain only common evidence.
`ReferentWrite` freezes canonical write targets and existing observer owners proven
Q peers in both directions with every logical writer. This preserves disjoint
split-region observations despite overlapping canonical MAY targets; one-way
parent/child permission and direct canonical writes provide no exemption.
Call population stores keep their pre-call canonical destination separately from
this proof: a post-call logical route cannot reconstruct that captured address.
Before applying frozen invalidations, the caller revokes protection for all replaced
virtual outgoing positions, including projected whole-family observations, and old
reference positions below every canonical store target. Old pointer evidence cannot
protect a newly installed value at the same coordinate. Shape widening applies the
same revocation after stores, so transported contents cannot restore old refinements.
These observations grant no DATA, storage guard waiver or outside-holder readiness.
Opaque source bodies do not project T. At a concrete caller, whole-family transport
can preserve already captured actual pointee observations under its whole supplier
selection; it does not infer a private field route or reopen a specialized body.

Results must establish internal population compatibility. Continuing Ex frontiers,
including opaque and borrowing referents, have a declaration-derived joint minimum when
their last storage receivers share a rigid storage-origin class and that origin
cannot outlive any frontier's data origin. Repeated receivers obey this limit for
every coexisting occurrence. `joint_storage_origin` groups that lending limit,
including equivalence proved by declaration bounds. `fixed_data_receiver` and
`fixed_data_frontier` remain stricter finite, borrow-free metadata queries.
Caller substitutions cannot strengthen the group or equate receiver addresses.

Current in-place children retain the storage lease, so a child through any grouped
receiver cannot populate another frontier's fixed longer data origin. Detached
owners can lend longer, but a suspended parent cannot be installed alongside its
child. Producers check each eligible population, ordinary Q and descriptor-storage
compatibility across the finite declared reference frontier after complete cleanup
on every normal exit. The frontier includes current pointee observations, not just
the outer pointer. Calls can preserve
compatibility across independent receivers despite overlapping candidate pools.
Receiver/data outlives bounds still limit eligibility; unrelated storage-origin
classes remain separate.
Owned result Ex leaves may join each eligible group whose rigid storage origin
cannot outlive the result origin (`joint_result_origins` maps each result path to
its independent origin groups).
A child of current storage cannot reach that result origin; a detached owner can
lend longer, but its suspended parent cannot be reinstalled. Every cleaned exit
checks the combined current/result group, including both permission directions
and distinct-occurrence populations for each group independently. Eligibility belongs
to owned result leaves; their declared finite pointee observations participate in
checking acquisition, but are not independently eligible result ports. Opaque T is
not projected to invent additional guarantees. A second eligible class
neither erases the first guarantee nor establishes compatibility between the classes.

Calls apply this minimum to actual post-store current slots and qualifying result
positions. `joint_frontier` captures current pointee views and selects only finite
reference ports exposed by the declaration's schema. Actual type arguments may
supply observations, but never additional qualified ports hidden by opaque T.
Both Q and the separately checked absence of storage conflicts attach to these
current values. Guard sets remain intact: this is not a general waiver based on Q,
nor a promise about canonical MAY suppliers or outside holders. It grants no DATA,
exact address or external-loan recovery. Weak scatters additionally require the
old-target closure below; the directed result context is insufficient. Nested
whole-T transport keeps its enclosing occurrence scope rather than treating
independently apart leaves as independent whole suppliers.

An ambiguous store also retains unselected old slots. Its possible-address union
does not prove that every target belongs to the producer's checked population.
Before qualifying such a store, the caller closes the complete rigid-origin group
of old canonical slots or Incoming pointee populations, including their finite
declared pointee frontiers: they must be mutually compatible and compatible in both
directions with every exposed input. Closure checks actual descriptor-storage
obligations separately from Q; disjoint data regions cannot discharge inherited
slot guards. Repeated
coordinates additionally require distinct-occurrence population Q. Same-current
roles are a transition premise only, with population Q required for repeated roles;
every coexisting unequal pair still needs both directions of ordinary Q. The joint
query skips a case only when either occurrence is verified absent; missing DATA or
unknown roles do not establish absence. This preserves closure across possibly empty
pool states without granting ordinary Q between aliases or through an exclusive
diagonal. It does not authorize ordinary Exclusive access through coarse identity.
The closure must be unconditional, not an unresolved fact. Missing evidence, opaque families and ordinary Element
destinations decline this qualification.
Changed/changed pairs then use the producer's joint check; changed/retained pairs
use the closed input context; retained/retained pairs keep their original Q.
Weak stores still retain old candidates, DATA alternatives, loans and guards.
Mixed qualified/unqualified writes erase the certificate, and metadata separation
still requires a non-weak finite receiver. No collection membership state or
private-body promise that a helper preserves its elements is introduced.

Acquiring a result needs a weaker, directed premise: each untouched old alternative
must be able to hold every actual captured input. It need not be exercisable while
those inputs are held, nor compatible with every other old slot. Changed actual
destinations receive the producer's original-destination Slot-to-Result check.
`BoundaryRole::ResultContext` records only this result-acquisition guarantee when
the bidirectional closure fails. It supplies no joint-slot or population promise,
DATA/lineage port, finite-slot privilege or metadata-separation certificate.
Unqualified alias writes erase it.

This directed check uses ordinary Q toward the actual input observation, not a
claim about all canonical values it might denote. Finite same-current identity
remains a transition premise; coarse identity, missing input evidence and opaque
families do not qualify. A result can therefore be acquired while an old parent is
retained without permitting access to that parent while the result is held.
Header-equivalent descriptor-rebinding helpers may return different actual owners
without narrowing their possible suppliers.

`body/capabilities/footprint.rs` separates nonphysical provenance from `Value.places`,
which continues to hold known storage sources. A grounded result without an eligible
incoming source or unresolved opaque family route may carry qualified external data.
It can coexist with this frame's directly owned local, temporary, or member storage,
but is not generally disjoint from incoming or other external data. Its certificate
requires conditional DATA and, for Ex, lineage. Reborrows inherit it; unions and joins
retain both opaque and known components, including after insertion. Unknown metadata
remains unknown. Pairwise Q uses this footprint even when physical sources are empty;
address resolution and storage holders do not. This grants neither physical presence,
Ex diagonal permission, nor parent/child peer permission.

Exact finite call effects can additionally preserve separation between an opaque
Exclusive referent and captured receiver metadata. The callee's rigid last receiver
must be unable to lend into that fixed-data field; the referent must be borrow-free.
Extending separation from a projected receiver to its enclosing canonical Incoming
root requires an independent query of the CURRENT function's rigid root reference
and actual leaf type. Whole typed
acquisition establishes initial metadata/data compatibility, and the root's origin
limits fresh borrowing of its owned metadata. Equal, transitive, or static bounds
that let the root outlive the data suppress this enclosing-root qualification.
A dereference starts a different canonical root; the shorter enclosing reference
cannot qualify it. Certificates name captured storage, not a rebindable pointer.
They cover only that storage subtree and only the opaque component: exact overlapping
sources still conflict, and opaque/opaque aliasing stays uncertain. Alternatives
retain only common certificates; unknown metadata erases them. This preserves
ordinary replacement after an empty variant is widened by a helper or Drop call,
without waiving storage guards, current-data readiness, child-hook acquisition,
self-retention checks, or outside backing loans.

Access and exit obligations freeze readiness, lineage and family proofs at
evaluation points, independently of later retention updates. Finite normal-return
postconditions are checked separately from least-fixed-point publication of
established facts, independently of declaration order. A recursive type contract
does not establish an extra published fact.
Call effects revoke old vacancy before installing checked writes, then widen only
physical shape. This keeps a new whole-family vacancy without importing the callee's
chosen tag. Cleanup checks that vacancy's contracts before skipping an absent owned
occurrence; it must not execute phantom hook effects. Nonvacant hook receivers complete
sparse canonical descriptor positions without supplying missing DATA.
Native lowering receives only completed checked functions, not temporary frames,
guard-availability relations, or publication obligations.

Each current capability value also freezes its physical storage-guard footprint.
A separate directed availability relation records that a holder's guards cannot
conflict with a target when both exist. Joins conjoin that relation in each continuing
world, with verified absence vacuous; they do not flatten mutually exclusive guards
into coexistent ones. Copies preserve supplier conjunctions, including self-pairs,
and replacement retires old identities. Borrow projections preserve availability
only within their source regions. A fresh borrowed-slot load contributes an
unconditional guard on a distinct loaded view, invalidating conflicting availability
even at a reused site. Result storage availability is producer-checked separately
from Q. Neither relation supplies DATA or waives a real coexistent storage guard.

Returned references preserve projected addresses for later content queries.
Typed referent observations have owner-relative identities, distinct from owned
copies and actual borrows. Capture branch-local observations before joining so a
selected child does not become an uncorrelated union of stored parents and children.
Copies freeze their observation graph under the new pointer identity; reusing a call
site cannot retarget an older result. `body/capabilities/identity.rs` keeps
current-value role sets separate from Q. Role provenance belongs to each Case under
the same choices as DATA; its union and completeness are derived projections.
Only typed current observations carry it. Copies freeze their checked nonreflexive
relations before clearing those roles; equal roles do not become independent
Exclusive peers. Generic fact copies and new children do not inherit current-role
identity, and equal-DATA replacement still revokes it. Conditional writes
revoke only affected worlds, without erasing frozen DATA, loans or guards. Incomplete
provenance still retains its remaining dependencies for collection. Shared
observations of one descriptor are compatible reads, not two exclusive peers; a
later child still suspends an older observation. Every distinct underlying current
role retains its original directed checks. A revoked Loaded observation cannot
recover identity from the canonical source encoded in its name.
Observed descendants inherit the enclosing pointer's verified absence, not invented
presence or DATA.

Result qualification supplies projection permissions, not stronger permissions
on the underlying caller-slot tokens. Later loans derive their ordinary suspension
against those snapshots. Fresh descriptor loads still add their unconditional guards.
Each observed descriptor field retains its own slot dependencies. Deeper fields
invalidate their own observations without revoking unchanged ancestor pointers. Stores retire affected observations across aliases; disjoint
siblings survive, and joins retain only observations valid in every continuing world
where the pointer exists. Decoding the footprint does not require actual DATA, mint
a borrowed-slot guard, or certify an opaque family. Entirely Shared type graphs need
no nested authority observations; type reachability queries visit each type once.
Supported-type validation similarly memoizes successful checks with their collection
context, without hiding recursive or exclusive-element restrictions.
Matching uses the same invariant application equality as coercion, including
mutually equivalent header origins. Borrow-free subtrees may conservatively
retain an enclosing address; memoized reachability avoids expanding shared
schema DAGs.

Sparse projections without a current supplier retain lifetime-only evidence. This evidence preserves the raw declared
origin through copies, descriptor opening, nested loads, and opaque calls; it
neither infers phantom arguments nor supplies DATA or outgoing peer guarantees.
Actual static descriptors remain supplied values even without an owned address.
An empty candidate set alone never proves static data.

Current descriptor state distinguishes possible DATA, universal supply, and
DATA whenever a particular role physically exists. Lifetime-only or unknown
missing roles prove neither guarantee. Verified inactive owner payloads prove
conditional DATA vacuously, but supply no possible DATA. Copies, borrows, weak
writes, aliasing call effects, and joins intersect the appropriate proofs.
Each branch qualifies its current storage and result roles before shapes merge;
missing frozen/prepared/exit roles do not acquire another owner's absence proof.
Projection that loses the enclosing context remains conservative. Origins and
retention obligations survive vacuous DATA unchanged.

A completed standalone reference is initialized whenever its expression executes;
its conditional supply proof can then discharge the DATA guard. Calls require the
actual occurrence's presence before using the same rule. Immediate rejection of
an exclusive role without any possible DATA remains, including through read-only
routes. A real branch cannot repair an active lifetime-only alternative lacking a
valid conditional contract. DATA guards do not prove exclusive entitlement or peer independence.

Publication observes the complete declared result/caller-slot schema on every
continuing exit, before filtering absent/lifetime-only authority roles. Conditional
facts are true only for verified inactive current shape or supplied roles whenever
present. Shared Element facts require DATA for every coexistent member instance;
alternative and member obligations both conjoin, never choose one valid supplier.
Unconditional DATA discharges the typed occurrence guard: matching tags at each
payload step, or an initialized root if execution returns. A selected root can
therefore discharge its earlier payload guard without proving that execution returns.
Original caller slots remain distinct from rebound pointers. The finite validity
and Exclusive-lineage minima described above are normal-return contracts, not
inductively established facts. Repeated Shared DATA and whole-family facts retain
grounded positive publication; no source-less cycle can bootstrap established
evidence. Directed permissions are not published facts. A DATA fact alone creates
neither physical presence, provenance, derivation nor permission.

Call substitution includes every eligible supplier occurrence, even absent payloads
and nested routes behind absent references. Eligibility follows the signature's
origin, access, passing, and lending rules before filtering actual roots. Universal
supply still requires every supplier. Conditional DATA combines every eligible
input's when-present guarantee with the checked boundary contract. Finite Shared
and Exclusive ports use their public normal-return minima, including calls without
eligible suppliers. Independently established publication still requires actual
candidate proofs or the named callee's grounded guarantee. Repeated Shared ports
retain that grounded guarantee for readiness too.
Well-formed actual inputs justify an output only within those contracts. Verified absence
discharges only that conditional obligation; unknown/lifetime-only evidence remains
unproved. Descendants require the conditional validity of every reference ancestor.
The empty conditional conjunction proves no output absence or physical candidate.
Shared static provenance still requires no eligible formal supplier, not merely
missing actual candidates. Weak updates also include the old destination's supply;
exact replacement uses the whole-port guarantee without turning baseline retention
into a new DATA alternative. No rule predicts an opaque call's selected tag.

Finite owned payloads combine conditional DATA, DERIVED, local directed Q, and
independent storage availability. Preparation checks every declared descriptor's
conditional validity before filtering
verified inactive occurrences from physical access and reservations. Empty roots do
not establish absence. A selected payload or initialized reference discharges its
DATA guard when execution reaches it; this may consume a valid conditional proof
without creating possible DATA, an address, or static provenance. Unknown missing
DATA remains an access obligation and fails grounded publication.

Match and `?` complete sparse owned sums before projecting payloads, while the
current enclosing tag can still distinguish inactivity from missing supply. Exact
finite Variant destinations receive callee certificates at their original caller
slot. Their old-role obligations are qualified by pre-call shape before opaque
invalidation; displaced children keep their frozen relationships. Ambiguous and
Element destinations do not receive exact-port authority.

Writable explicit references receive signature-permitted weak referent stores.
All candidate sets are computed before effects are installed. A referent store
excludes new borrows from that same formal reference's own referent, which no
checked callee can install. Other inputs keep every candidate even when their
caller-side addresses share an owner; actual self-retaining RHS values still
diagnose. Direct insertion and outgoing stores also reject temporary owners.

A nonreturning argument prevents invocation and outgoing-store effects. A call
with an uninhabited result still executes, but has no completion state or output
publication. Native uninhabited-result functions return void and calls terminate
with `llvm.unreachable`, without materializing a result.

Record binding and variant-payload syntax share recursive irrefutable patterns.
Constructor heads distinguish qualified paths from contextual case names in the
pattern AST; leading dot never performs value-namespace lookup. After
reference adjustment, the contextual selector shares applied enum/Result/builtin
member selection with qualified constructors, without instantiating a new nominal
application or reselecting arguments. Its closed type use retains the ordinary
well-formedness and actual origin obligations.

A flexible source type defers contextual selection in the lexical fixed point.
Incomplete subtrees register stable payload component and binding variables, not
invented tag tests or acquired locals. A payload component is distinct from both
a computed-result producer and an unresolved binding's acquisition kind. Complete
siblings, guards, bodies and later statements can still provide independent public
type equations. No partial plan enters coverage: pending declarations withhold
irrefutability/failure proofs, and pending matches withhold selection-dependent
result and escaping-control equations. Nonforcing result-producer hints can fill
independent source argument holes from a public result contract without asserting
a returning edge or rejecting a fixed mismatch on an impossible path. Each replay
recomputes pattern reference adjustment and member selection from the current type. Stalled contextual identities diagnose
qualification rather than relying on unresolved-component finalization or searching
case names. Only complete plans enter the operational checker and native lowering.

Expression cases retain a separate stable contextual identity hole and a provisional
computed result. Nonforcing hints carry public contexts through that result without
claiming that its payload returns. A determined type head supplies its already-applied
arguments, including unresolved holes; the case does not instantiate another nominal
application or freshen its selected origins. Pending cases still visit their arguments,
but neither case names nor payloads discover the enum. Once selected, contextual and
qualified calls share payload typing and operational construction. A pending operand
also withholds its enclosing call, aggregate, operator or reference result until its
returnability settles. Hints traverse computed producers inside descriptors and type
arguments without treating a fixed result mismatch as evidence on an impossible edge.
Nullary contextual values use the same checked construction path, with no receiver
adjustment or implicit conversion. For a bare case in pointer context, the expected
pointer's result supplies the applied enum. It may arrive from a later use or a
propagation constraint. The resolved unary constructor records its canonical tag and
its payload-to-result pointer type in checked IR. Formation checks canonical access
and application requirements; a fresh invocation origin cannot become a captured
nominal argument. The constructor can put a still-opaque whole owner into a
selected case; this needs no named-item descriptor publication proof. Pointer
invocations otherwise use the structural contract, not a known-tag or
owner-preservation promise from the selected target. The conditional error relay
uses the actual constructor operation only when it is directly supplied at the
checked call.

Typing resolves every nested nominal application, checks full field visibility
and coverage, and publishes written-order leaf projections, local identities,
and logical pass kinds. Projection paths distinguish record fields from safe
dereferences; dereferencing changes the storage root, not an aggregate component
path. Record-node facts preserve owning versus shared/exclusive inspection,
including empty nodes. Nominal context constrains the inspected record shape,
not the acquired initializer's reference shells. Pending control-flow results keep
pattern locals unresolved until their acquisition kind is known. Provisional result
identity survives unions with generic component holes. Potential break/join source
types carry structural hints back to their arguments without asserting that those
edges return or selecting a computed head's reference shells. Ordinary equations
and width-dependent arms settle before fallback hints. A proved-impossible result
can still infer missing source arguments from a matching known context, without
constraining the continuing context or rejecting fixed mismatches. Partial
inhabitation uses declaration fields and variants: an empty List or variant can exist before item holes resolve,
while a genuinely unknown payload stays unknown. Completed subtree results are
memoized; inline layouts were validated before this query. This lets contextual
generic factories compose through loops and branches without guessing a head's
reference shells. The lexical resolver records each local's writability:
a declaration's `var` default or that named leaf's `var` modifier, independently
of acquisition and reference access. Arm-bound local names are removed from
backward liveness before the match head. One remainder per record expands only
these checked facts: omitted fields receive anonymous identities in declaration order at the
remainder position. No executable AST is synthesized. Multiple leaves at one
real remainder span have distinct local, inferred-origin, and pattern-loan IDs.

Integer binding patterns share literal-bound syntax and formatter prefix handling
with root integer arms. Declaration leaves carry a type-only full-domain
obligation until numeric finalization: endpoint representability is checked before
coverage. Unlike arm selection, this proof does not control flow or require early head defaulting.
A proved range becomes an anonymous discarded leaf with ordinary checked
field/dereference projections and access; no runtime condition is emitted.
Root record arms and variant payloads instead carry an ordered list of checked
tag and scalar predicates, including those reached through nested records and
single-payload constructors. The parser shares
one record-pattern structure with declaration decompositions. Root records use a
single structural coverage case, not a synthetic enum variant. Record nodes check
nominal shape even for empty heads: value-bottom coercion cannot select an unrelated
representation's fields. Constructor nodes likewise constrain nominal shape.
Each predicate has its type, field/variant/dereference projection and clamped access. Predicate inspection checks DATA
and storage access without installing a binding loan. Coverage subtracts each
conjunction from disjoint remaining rectangles over all tested projection domains;
unmentioned axes span their full domains. Tag axes carry all declared ordinals;
inactive payload coordinates are proof-only padding. Invalid tag cells are removed
only under their ancestor-tag conditions, so an empty child cannot erase a sibling.
Before each candidate, current public inhabitation facts prune the possible
residual. A fresh known-inhabited view also excludes unresolved payloads; it is
rebuilt because inference can make a payload inhabited as well as empty. Filtered
candidates require a known intersection and settled selected-constructor readiness.
Candidate domains refresh after earlier arm bodies refine widths or payload types,
so later filters cannot gain context from stale domains.
A work budget charges schema, refresh visits (including scalar and sealed axes),
conditional masks, residual copies/splits and width queries. Exhaustion diagnoses
separately from nonexhaustiveness.
Whole-payload and root catchalls wait when their known remaining cases can disappear
on width selection or their payload inhabitation is unresolved. Remaining rectangles induce sets of candidate width assignments;
their union must cover every still-possible assignment, sharing dimensions for equal
numeric variables. Different widths may retain different rectangles. This bounded
query admits ordinary body context without selecting a width to earn coverage. Known inhabited
remaining variants also admit context independently of pending widths. An
unfiltered structural arm with known inhabited remaining values stays admitted. Native selection
tests a variant tag before projecting its payload, or projects the inspected root
for a record arm without loading a tag. It then tests every scalar predicate before
installing bindings and disposing residual components; failed candidates do neither.
Every nested tag dominates its payload reads. Single constructor declarations without
else retain the same checked predicates as proof obligations: after inference,
every unselected variant must be empty. Head annotations use the same initializer context and
operational type-validity checks as named declarations. These proofs emit no
runtime test or failure path.
Substitution closes predicate types without rechecking source or coverage.

Match alternatives enumerate selections in the original pattern tree, not synthetic
executable ASTs. Only active nested choices multiply candidates; earlier written
choices vary more slowly. Flow maps repeated common names to one local and one
canonical inference site, while checking each candidate's names and writability.
Preparation constrains common binding types and compares acquisition kinds before
checking the source arm's body once as a lexical type solution. Every installation
validates the actual projected value against that common contract using ordinary
coercion checks, including invariant nominal and nested-reference origins; a real
borrow witnesses its actual referent, not another candidate's type. Standalone
reference shortening still uses its actual suppliers. Coverage retains
source-arm boundaries: alternatives may overlap, but exact duplicate predicates in
different unguarded arms retain their diagnostics. Guarded candidates inspect the
residual without subtracting it; their bool expression is typed once using the same
common binding contracts. They cannot establish exhaustiveness.

Operational selection builds a checked decision graph against frozen Typing. Each
node carries one actual retry state and a domain of frozen public pattern worlds.
Each atomic predicate partitions that domain. Its failure edge keeps the state before
tag refinement and the failed-prefix domain; a false guard keeps its post-cleanup
state and matched domain. These edges are not merged: doing so could invent a move
or loan on a disjoint path. Head storage remains initialized through selection,
including heads without Drop. Its current contents and the pointer/storage routes
used by predicates remain held across guard cleanup and retries; tag refinement
removes inactive current descriptors rather than retaining stale coordinates.

Provisional guard names use shared place views, not owning pattern locals. Owning
views alias real head projections. Borrowed views have distinct attempt-local
descriptor slots. Ordinary dereference recognizes those slots even through indirect
loads: it omits only their artificial slot lease, preserving real referent and stored
exclusive-descriptor leases. Separate borrowed-view and body issuance/value positions prevent
provisional Shared metadata from becoming a selected Exclusive binding. Concrete
loads keep their actual current-holder roles; shared place access clamps them,
while opaque family exposure is readonly. The underlying storage is not poisoned.
Retained heads and provisional slots have explicit storage kinds, distinct from
full-expression temporaries. Guard-local borrows may use their real scopes; ordinary
expression-temporary retention still rejects. Expiration checks prevent slot promotion
or a retained head borrow surviving relocation.

After freezing the bool and finishing guard cleanup, true selection releases
inspection-only uses, installs the real bindings, disposes residue, completes the
head's auxiliary region and processes the original body. The head region is separate
from earlier outer preparations; selected bindings occupy the arm region above it.
Completing the head empties that region without changing active region indices.
Retained bindings and outer preparations must survive its effects and expiration.
Surviving guard loans remain in their actual holders. False removes
only provisional storage and continues selection; no pattern owner was installed.
Nonlocal guard exits clean the retained whole head. Real guard exits remain published
while impossible bodies are source-checked under control-isolated hypothetical state.
Backward liveness includes later guards/bodies and overlapping retries of the same guard.

Each actual decision node retains its own checked body and selected written owner
order. Continuing paths join only after named cleanup. Source-site loans are keyed by
a stable graph-node path as well as issuance site: distinct retry histories cannot
widen one another's targets, while loop replay converges. All actual access/outgoing
obligations remain required; repeated source warnings occur once. Schema, coverage,
guard/body expansion and cumulative operational replay share bounded pattern work.
No generic source is retyped under substitutions and no private body fact grants
caller permission.

Native lowering evaluates the head once, follows checked predicate/guard edges and
uses each selected node's ordinary regions. Every parent tag dominates its payload
reads. Guard aliases are borrowed addresses or temporary descriptor slots, never
initialized binding owners. bool bits freeze before temporary cleanup; only a true
edge installs bindings, discards residue and destroys head auxiliaries before the
body. Every decision node registers the same head owners; initialization flags
preserve actual ownership across retry edges and crossed exits. Match result storage
belongs outside the head region. Outgoing results move before selected binding
cleanup. No runtime cleanup selector or semantic source scan is required.
Declaration alternatives use the same original-tree selections and per-name
contracts. Their joint product coverage is proved after ordinary type/numeric
inference; unknown payloads remain possible, rather than becoming invented never.
Single-pattern declarations without else retain their existing irrefutability obligations.
Early-exit declarations instead retain an explicit failure path. The same public
product subtraction computes successful-candidate and residual failure reachability;
unknown rigid payloads remain possible. An empty success domain makes the declaration
noncontinuing. The else block is typed without an expected never constraint and must
be publicly noncontinuing after inference. Impossible else blocks cannot supply actual
escaping loop-result equations; width-dependent failure uses the existing deferred
numeric-control contexts rather than choosing widths to make the pattern exhaustive.
W002 uses this frozen failure coverage to report an irrefutable declaration with else,
unless the initializer's type is uninhabited. Current-value refinements and later generic
instantiations do not contribute to that decision. Alternative continuations deduplicate
by source span and code; loop replay retains only the stable pass's warnings. The else
still undergoes its ordinary checks.

The operational checker enters the original block once. At an alternative or early-exit
declaration it checks/acquires the initializer once, then replays the remaining
original statements per candidate against frozen Typing, without a new source
scope. Static type-use and Drop-ancestor checks run even when the initializer
diverges before selection. Ordinary declarations and selected candidate paths retire
the acquired head's old temporary before pure projections and binding installation,
as selected matches do. Bindings and residual owners carry its borrowing onward;
this does not execute destruction during candidate testing. Each path installs its
own bindings, destroys residue, and finishes the initializer region before the
continuation. It keeps the selected order and actual loans correlated through
subsequent statements, shadowing, loop exits,
and cleanup of all locals in that original block, including earlier locals.
Continuing paths join only after scope completion, against a baseline with the
same outside cleanup boundary. Outgoing values are frozen, transferred and
protected before cleanup, as for ordinary blocks. Candidate namespaces and the
per-function operational budget cover the whole continuation, not only selection.

Checked IR represents that completion as a distinct Declaration control value
in the original block's result position. Its candidates contain full-head tests,
binding plans and checked continuations; its result carries the joined borrowing
summary consumed by existing block-result machinery. This is not a generated
source AST, a new lexical scope, or a generic body checked under substitutions.
An optional checked failure block records its public reachability. Lexical resolution
visits else before introducing success names; liveness retains its entry demand across
initializer evaluation and failed-head cleanup. Operational failure starts from the
actual post-initializer state, destroys the whole head and auxiliaries, then checks
else. No successful binding is initialized on that path. Its real nonlocal exits
remain; hypothetical exits from an impossible else are isolated. A nonreturning
initializer still leaves written else source-checked.
Inference finalization, instance substitution, layout collection and call discovery
traverse the initializer, continuations and failure block.

Native lowering evaluates the initializer in its own region, detaches that
region's owner list, and emits complete-candidate tests before relocation.
The selected branch disposes residue and initializer auxiliaries before emitting
the continuation. Failed selection destroys the detached whole-head/auxiliary owners
before emitting the checked noncontinuing else. No binding installation or implicit
error conversion occurs on failure. Internal regions clean suffix locals, selected bindings in
reverse written order, then earlier locals. Earlier-local cleanup code may be
shared after the result's bits have moved out; the checker has already validated
it in each candidate state, not only in a merged state. These continuations can
expand checked/native code, with explicit work limits but no benchmark claim.
Guard and retry histories can also expand checked/native code and frame storage;
the work limit does not establish arbitrary-input stack safety.

A checked destructuring statement carries one acquired head and the complete leaf
projection list. Operational record/constructor-node checks run even without leaves and use
the same descriptor DATA, slot retention, and place access logic as ordinary safe
dereference. Acquisition relocates owning fields; crossing a reference establishes
borrowed storage for subsequent fields. Each leaf receives its actual projected
graph and current-value authority. Variant projection completes the sum's borrowing
before selecting its payload, retaining inactive evidence and actual stored-slot
leases. Standalone transferred descriptors get inferred
outer origins like ordinary local bindings. Record and variant binding plans
share the inspected whole-head root, with explicit variant steps to payloads.
Coverage filters remain case-relative until decision-graph construction.
Owning patterns acquire their fields, while shared/exclusive inspection lends each
leaf with that access, including Copy fields. A writable leaf changes neither its
pass kind nor its type.
Borrowed leaves address actual field storage and record the same checked
referent-type validity witness as explicit borrowing. Loading an exclusive
descriptor from continuing borrowed storage retains that slot's guards; traversing
an already-acquired owning field adds no lease on the consumed aggregate's slot.
Transferred descriptors relate their original projected source type to
the opened binding using ordinary reference-coercion validity rules; copying or
moving a descriptor does not manufacture a new borrow witness. Owning decomposition
rejects non-Copy named transfers through custom-Drop ancestors. Copy decisions use
the generic body's declared evidence, before native substitution. Each outermost
intact owned Drop node becomes one anonymous cleanup local; its descendant discard
entries are suppressed, preserving the hook and post-hook field cleanup as one
ordinary destruction operation. Borrowed nodes create no such owner.
Lowering installs named bindings and residual owners before disabling aggregate
cleanup. Plan entries explicitly identify named or discarded locals. Residual owners
expire in recursive declaration-path order before the statement/arm continues;
named owners retain reverse lexical cleanup. Arm-entry and post-statement liveness
protect named results during discarded hooks, including dependencies needed only by later destruction. The acquired head
is retired before those hooks, so its old contents do not remain a second owner. No user operation runs between projection and installation.
Traversed plain descriptors have no residual Drop; surviving children retain their
inherited loans and guards, not a secretly retained copy of the head.

Plain `let _` has a checked Discard statement and transient initialized local in the
full-expression region, not the lexical region. Discarded projections may use temporary
owners still in that expression, while retained named projections must pass the ordinary
escape check. Both disposal routes run checked destruction and surviving-retention
validation; plain descriptor expiration never destroys a referent. A cleanup hook
may rewrite its own dying storage while full-expression suppliers remain alive;
modular outgoing-store effects into surviving caller slots still reject temporary
owners. Own-destination and capability checks remain unchanged.

Lexical matching records each source arm's ordered checked candidates and their
reachability for operational checking. Finite tags and bool values use remaining cases; integers subtract
inclusive mathematical intervals without enumerating values. Empty/fully covered
integer arms contribute no continuing result, but still undergo source checking.
A final wildcard is checked against the remaining cases/intervals. It has no
constructor or payload projection. A borrowed wildcard ends the acquired descriptor,
not its referent. A consuming wildcard transfers the entire acquired value into
transient owned storage and destroys it before the body. Full borrowing/presence
state and any runtime tag survive until that destruction. Whole-value custom Drop
and Copy-only consuming constructor patterns preserve the same whole-owner cleanup.
Native lowering emits one default branch, installs the whole value before
disabling source cleanup, and never emits an impossible wildcard.

The parser represents `else if` as a nested if in an otherwise empty else block,
with the nested if as its value-producing tail. The implicit block has no source
braces; formatting distinguishes it using source delimiter spans. Checking and
lowering use ordinary branch typing, transfer, and cleanup.

Declaration-owned inhabitation is the least fixed point of record fields and
enum alternatives. References require inhabited referents; empty lists do not
require inhabited elements. Checked expressions retain their precise types;
noncontinuing blocks have type never. Checked match arms carry reachability:
impossible arms and bodies following an uninhabited condition undergo validation
in isolated memory and inference state, retaining access checks but discarding
hypothetical outgoing observations. The same isolation applies to operand
suffixes after a noncontinuing argument, initializer, or binary operand.
Completed preparations and exits during the terminal operand remain actual;
the enclosing operation is not invoked. Hypothetical paths supply no continuing
join or outgoing observation and are not emitted.

`?` validates only an inhabited escaping error component and coerces extracted
success without shortening a rigid Result application. Constructor guidance is
separate from whole-expression coercion so an impossible success/error alternative
does not change the operand's representation.

Finite record and enum/Result schemas support stored exclusive descriptors and
nested references. Exclusive incoming contents receive qualified derivation only when
their full route belongs to the typed writable-slot schema; readonly edges cannot
restore exclusivity deeper in that route. Canonical referent contents keep inner
origins and retention obligations independently of descriptor replacement.
Finite Variant routes admit exclusive descriptors both in owned values and inside
referenced storage. Exact lending preserves every Variant and dereference step;
ancestor DATA validity is checked independently at each reference boundary.
Owned Exclusive Element frontiers with borrow-free or Shared-only borrowing referents
support plain cleanup and composed concrete borrowing hooks. Unknown owned payloads
mixed with known Ex, unknown owned contents in Ex referents, and Ex beneath member
Shared shells remain guarded. Closed nested Ex pointees also support concrete
helper forwarding through their separate population identity and call closure;
general nested resource publication is not implied.
Recursive reference schemas remain restricted. Missing Ex components with
unknown presence carry declared lifetime evidence with no DATA or exclusive lineage;
dereference and call preparation reject them even through readonly routes. Verified
inactivity instead discharges conditional obligations without physical supply.

Loads through reference ancestors with pending DATA obligations create qualified
views of canonical descriptor state. Every loaded role retains all ancestor
conditional proofs; missing leaves are completed before discarding unqualified
shape, so even vacuous absence cannot hide a missing pointer supplier. Verified
absence removes DATA footprints, but retains loans and frozen validity. Unknown
lifetime-only evidence may still carry physical addresses and is not normalized
to absence. Independent canonical owner evidence is unchanged. Shared reads remain supported without
requiring all shared recursive producers to publish DATA. Copying/preparing a view
freezes separate positions; an unfrozen loaded view still identifies its one
current descriptor slot for exact-holder checks.

Before borrowed matching refines a tag, each canonical owner's missing schema roles
are completed independently. A Through route whose ancestor DATA is unproved
cannot refine canonical tags or erase independent owner roles; payload views retain
their conditional obligations instead. The checker does not write a merged read back into
all candidate owners. Borrowed bindings address those current slots; owned/copy
extraction completes the evaluated sum before projecting its payload.

A finite address choice may certify a set of current descriptor holders only when
loaded roles exactly match the resolved non-Element storage and physical footprint.
That evidence waives only the same current storage role, including its unfrozen
DATA-qualified view, never cross-candidate permission, children, or independent
argument reservations. Frozen bits cannot claim the waiver. An address view used
inside one replacement or invocation transaction retains its source's current-holder identity
only while that source is unchanged. Writes, forgetting, or transaction completion
revoke that identity. Joins union possible finite roles only when every continuing
present alternative supplies identity; verified absence is vacuous. Selecting an
address narrows an already-established observation identity without retargeting its
frozen DATA or loan footprint. Call transport freezes nonreflexive relationships
before invalidating current identities. This transports reflexive evidence, not a
peer permission; Element coordinates remain outside exact-holder evidence.

## Recursive owned data

Declaration facts use a dependency worklist: marked structural Copy is a greatest fixed point;
cleanup, owned-hook reachability, borrowing, and must-use are least fixed points.
Inline-layout edges stop at List and references. Infinite inline cycles diagnose,
rather than treating every recursive declaration as invalid.

Borrow-free owned cycles through List have finite loan schemas. Owned cycles
containing borrowed descriptors still diagnose before component expansion;
recursive referenced descriptor schemas remain guarded. Ordinary references
to a borrow-free owned tree retain the whole supplying storage conservatively.

Implicit cleanup checks the independently owned root's storage entitlement
before its hooks. The proof traversal preserves finite declaration order and
folds a recursive borrow-free edge: universal hooks have no lending or
borrowed caller-slot effects, and root ownership covers every descendant.
This is not runtime scheduling. Native cleanup visits every initialized element
and executes each hook before its fields.

## Control flow

bool conditions and short-circuit operands use explicit cleanup regions. Checking
acquires the bool before completing its region; native lowering loads the SSA bits
before emitting destruction. Each if/while condition and each evaluated `and`/`or`
operand completes before its branch, loop body/exit, or next logical operand/result.
Skipped operands execute no cleanup. An operand's outgoing bool and an if's eventual
result storage belong outside that operand/head region; earlier outer preparations
remain outside too. The right-operand path joins the skipped path after its own
cleanup, retaining actual publication and loans. Noncontinuing evaluation emits its
crossed cleanup and retires region bookkeeping without duplicate destruction.

Lexical Result recovery shares the match checking and native IR path, rather
than introducing a callback or exception scope. Parsing records the catch source
form alongside success-forwarding and error-pattern arms; formatting visits only
the written operand, pattern and handler. Typing requires an owning Result shape,
uses public coverage for error irrefutability, and retains ordinary success hints
without assuming unknown components empty. Match acquisition and cleanup then
protect the selected payload before finishing the head. Propagation keeps its
separate surrounding-expression region.

Lexical resolution assigns fresh IDs to sequential same-block declarations,
resolving each initializer before introducing its names. Shadowing changes name
lookup, not storage identity, initialization, loans, or cleanup registration.
Duplicate names diagnose within a parameter list or one recursive pattern group.
Backward liveness uses resolved lexical IDs and expression evaluation points,
with leaf-binding/write kills and target-sensitive loop fixed points. Jump targets
are resolved lexical identities, not reconstructed during lowering. Break
liveness follows the target exit; continue liveness follows its header, including
outer labels and jumps during while-condition evaluation. Joins include only continuing
predecessors. Joins synchronize current storage and expression-result positions,
union their possible addresses, and intersect conditional authority across EVERY
predecessor. Tracked product defaults and overrides have boolean presence observations
in the same current relation as descriptor DATA, including borrow-free and zero-field
owners. At schema joins, a missing field coordinate inherits the nearest ancestor's
actual boolean view; only a missing owner supplies false. Late path materialization
aliases that view, preserving its correlation with DATA and cleanup effects rather
than copying an initialized/uninitialized/conditional marginal. A partial parent's
presence remains distinct from whole readiness. Subtree
readiness requires definite presence of its ancestors and all descendants, not just
its root. Cleanup and retained cleanup loans require possible ownership of the
selected components. Component contents contribute only on their owned alternatives.
Conditional destruction restricts the whole relation to the selected node's
owner-present worlds before checking its hook and current fields, then joins those
effects with unchanged owner-absent worlds. Hook-free products visit their remaining
children in declaration order and retire each destroyed subtree. Outgoing values
remain held through these effects. Restriction also updates every other node's
presence and descriptor DATA; neither fact is an independent marginal authority. Neither retired descriptors nor
typed empty payloads certify that an owner moved. This does not make ordinary source
access legal. Replacement then installs its prepared RHS on every
continuing path. Expired or definitely uninitialized current roles contribute no
physical footprint; independently frozen values remain retained. Known absence discharges that predecessor's guard; unknown/missing
roles remain obligations. A directed relation retains branch correlation even
when merged tag maps no longer do: two roles absent on opposite branches receive
permission whenever both exist, without predicting either tag. Contradictory tags
justify this only within the same current owned sum occurrence, before any Element
summary—not across distinct fields, owners, or origins. Opaque substitutions and
referent observations retain their enclosing multiplicity, including through loads
and generated preparation/cleanup. Their inner paths do not restart a single-member
scope. A canonical non-Element address selection still identifies one current
pointee, not an indexed-member identity or holder waiver. Relocation freezes these
implications before source storage changes. A one-way child permission does not
establish peers.
Loops intersect entry and backedge relationships; same-call sibling facts do
not become permissions between old and new iterations.
Assignment obtains context from the target's lexical type without reading its
storage. It acquires and holds the RHS first, then evaluates the actual target
once in the resulting state. A whole-local or owned-subtree assignment can
reinitialize writable storage, including conditionally present contents. Every
strict ancestor must still have storage at that late access; a missing ancestor
cannot be rebuilt by writing its child.
For a custom destructor, `assignment.rs` checks the resolved slot type at
this prepared destination before installing the RHS. For a slot that may
hold loans, including aggregates and opaque parameters, `publication.rs`
requires every possible address to be local to destruction: a local, a
temporary, or a projection of the original dying receiver referent. A stored
descriptor's referent is not part of that dying owner. Unknown or missing
addresses cannot prove locality. Initialized exchange and List append share
this destination rule. Source calls check writable reach separately.

Type-informed liveness keeps target descriptors live across a returning RHS,
but does not retain a skipped target's demand across a nonreturning one.

A nonreturning RHS does not evaluate the target or perform replacement. If the
target exits after preparing the RHS, a checked sequence retains that initialized
prefix through ordinary exit cleanup. Hypothetical binding scopes retain all
activated declaration IDs, even when a nested join has removed their storage
states, so conditional types canonicalize before their origin links are discarded.
Nonreturning operands retain already
prepared values in a checked sequence, without invoking the enclosing operation.
Nonreturning conditions do not select branches or enter while bodies. Own
breaks during a condition can still continue the while; own continues feed its
header. The checked node freezes whether the loop can continue. Loop convergence
includes entry, fallthrough, all continue backedges, initialization, canonical
contents, the complete authority frame, loan revisions, and inferred-origin
constraints. Actual break states and result borrowing join at the target exit.
Jumps reject retained borrows into crossed owner scopes and prune ended storage.
Nested fixed-point replay discards provisional enclosing jumps. Hypothetical
checking suppresses jumps into existing targets without constraining their
result type; loops declared inside hypothetical code are still checked normally.
A next-iteration read needs initialized storage; constant conditions do not
excuse invalid branches.

## Owned shape

Initialized value state carries finite owned enum/Result tag possibilities alongside
its embedded loan evidence, including payloadless and borrow-free alternatives
relevant to cleanup. Construction selects a tag. Projection, relocation, frozen
values, exchange, and continuing-path joins preserve or union those possibilities.
References address separately tracked current storage rather than snapshotting its
tag. Borrow-free lending may retain only an enclosing owner; its explicit
coarsened loan target is not an exact subobject address, even when recursive
subobjects have the same type as the owner. Shape reads through it are unknown;
refinement cannot select the owner's tag as the referent's. Writes invalidate the
whole retained owner rather than install smaller-type bits. Physical conflict
footprints likewise retain that whole owner: appending a smaller referent's field
suffix could point at an unrelated owner field and permit destruction of live data.
Lazy incoming referents on an untouched branch contribute typed unknown state at
a join; one materialized write cannot establish a definite tag for both paths.
An opaque mutable interface invalidates the whole destination shape, even
when there are no borrowed descriptor slots; it cannot preserve a constructor tag
merely because descriptor effects are empty. Result error exits freeze their own
selected shape independently of the success edge.

The same typed shape map records verified empty collections where borrowing or
custom cleanup makes their contents relevant. The checked empty constructor
establishes emptiness; moves, fields, exchange, and alternative joins preserve it.
Unknown contents dominate at a join, including untouched lazy incoming storage.
Insertion into a known population records a bounded all-member shape envelope,
including descriptor-free members. Its tags union every possible member's tags:
an A member and a B member coexist, rather than contradict each other. Alternative
flow joins also union possible member shapes, but neither operation establishes
population, member identity, or distinct-instance entitlement. Inserting into an
unknown population cannot exclude any old member shape. Selected-member writes
union old and new shape, preserving unselected members.

Envelopes retain nested emptiness but widen nested nonempty member details to
unknown. This bounds shape growth through recursive owned graphs and loops;
it is not a recursive borrowing or occurrence-identity analysis. Opaque mutable
calls replace destination shape with typed unknown contents; private callee bodies
do not establish caller emptiness or member tags.

Presence is not DATA or authority. Verified emptiness excludes every Element
instance in that current owned collection, qualifying missing roles vacuously
without supplying DATA or addresses. An all-member envelope can similarly exclude
a payload from every member. A copied member may retain the envelope's tag bound:
if every possible member is B, a returning copy has B's present descriptor under
its ordinary DATA checks. This does not establish universal Element DATA.
Missing shape stays unknown; losing enclosing context does not turn vacuity into
a real supplier, and `contains_always` still excludes Element. Unproved ancestor
loads discard member envelopes alongside ordinary tags; retained canonical storage
cannot supply their missing pointer evidence. Source reachability remains structural.
Collection element schemas do not represent one selected tag or independent
instances; matching one indexed member never refines the whole collection. Plain
Exclusive populations use a separate compatibility relation, not shape evidence.
Concrete borrowing hooks, including hooks on their owned children, use the
cleanup-only member binder below. Broader resource-bearing envelopes and recursive
borrowed schemas remain staged.

## Custom Drop

The compiler-known Drop implementation registers one ordinary function ID on its
canonical nominal owner. Coverage checks reject specialization, repeated origins,
and additional bounds; nominal bounds reparent into its implementation scope.
Structural classification precedes registration; final memoized ownership
classification incorporates every hook before checking owning acquisition.
This also changes affinity in enclosing records, enums, and Results, without
changing their layout or must-use markers.

The hook must have exactly `drop(self: mut Type) -> void`, without additional
written method binders or bounds. Its elided receiver origin is independent of the
nominal origins; input well-formedness supplies the corresponding outlives facts.
Cleanup constructs a real exclusive descriptor after proving entitlement to the exact
dying subtree, independently of binding writability. Its descriptor loan/position and
inferred origin have destruction-site/captured-storage identities, separate from
source borrows.
Header substitution fills the outer receiver origin separately from nominal origins,
including phantom/permuted binders. Preparation follows that descriptor into current
contents and still checks embedded referent authority. Before checked effects run,
only this invocation's prepared receiver copy is retired, matching source-call
activation; enclosing preparations and actual loans remain held.

For named and `fnptr` source calls in a hook, `functions.rs` runs the
publication guard after argument activation and coercion, including when
the result type is uninhabited. The guard follows exclusive descriptors
through the prepared value and through writable slots proved exact and
local to destruction. Shared access stops the walk. Typed absence can
exclude an embedded descriptor; it cannot make a surviving writable slot
safe. An opaque family can hide exclusive descriptors unless its public
bound rules them out. `Copy` excludes that hidden writable reach but does
not make a surviving `mut T` slot borrow-free. This guard does not use the
callee body, or replace the precise checks for direct List operations and
initialized exchange. Implicit nested hooks still use legacy effect routing.

A public hook on an eligible optional sum can itself have finite continuing-slot
fates. Its `HookContents` destruction stage checks possible disposal of current
contents without recursively invoking the same root hook already being summarized.
It uses ordinary replacement rights and still visits every nested hook and field.
The enclosing complete destruction remains responsible for the actual root hook and
then its current post-hook fields. This distinction adds no runtime destructor or
private-body harmlessness assumption.

The native hook receives the
dying storage address as the reference value, then stores it in an ordinary owned
parameter slot. Its body uses the ordinary checker and authority publication
pipeline. Lookup rejects explicit calls before argument preparation.
Owning record and enum patterns reject transfers that make a hook-bearing ancestor
partial, but retain intact owners for whole cleanup after Copy binding acquisition.
Canonical nominal admission runs after Drop registration and final classification;
Drop checks coverage and bounds, not a second schema policy. Admission preserves
Element and borrowed-shell context along immediate owned components. Shared-element
collections may coexist with exclusive siblings or sit below an earlier exclusive
reference. Plain Ex member graphs and composed concrete borrowing hooks are admitted.
Admission follows owned structure, not the number or sequence of hooks: each hook
uses ordinary current-value acquisition before traversal resumes on its actual fields.
Exclusive member referents may contain Shared-only borrowing: multiple destinations
may conservatively retain the same Shared candidates without duplicating Exclusive
authority. This supplies no DATA, address, or separation proof. Transitive loans,
metadata conflicts, copied holders, and delayed observing cleanup remain checked.
Closed nested Ex referents also pass admission, but ordinary whole typed acquisition
and call-transition checks still apply; admission is not general recovery support.
Owned/borrowed cleanup context and Shared-shell context are tracked separately in
both open alias templates and closed applications. Unknown owned payloads mixed with
known Ex or stored in Ex referents, and Ex beneath member Shared shells remain
restricted.
Finite Variant paths, including referenced storage, remain supported.
Exclusive references use ordinary conditional DATA, simultaneous-entitlement, and
suspension checks; cleanup ownership never repairs referent authority. Cleanup retains
custom-hook dependencies independently of explicit-use liveness, intersecting
its use schema with actual stored evidence. An inactive payload or empty list
has no descriptor at some schema paths; the retention filter must not manufacture
one. A verified empty collection skips its child hook traversal after reloading
current shape following enclosing hooks; those hooks may populate it. Other
retention filtering does not suppress implicit hook checking. Ordinary signature
effects may populate possible schema paths with conservative candidate or
lifetime/static summaries; those do not assert physical payload presence or grant
exclusive authority. Implicit hooks check their receiver with the same storage
and input readiness machinery. Their call header only permits declared descriptor
and whole-family slot transport under the first dereference of `self`: following
another descriptor does not enter the dying subtree. Hidden actual-family
stores also require an extra dereference, so implicit hooks skip those stores.
Ordinary calls retain both transport paths. Shape effects are separate; a hook
may remove a caller's List member without publishing a loan.
Finite canonical enum/Result cleanup reads current shape
after the enclosing hook, checks each possible active payload in an isolated state,
and joins its effects before later siblings. Mutually exclusive payload hooks are
not checked as a sequence. Each child reloads contents after preceding effects.
Exact finite address choices use the same alternative traversal without refining
all possible owners to one selected tag. For assignment through a finite
reference choice, one current descriptor role owns the choice. Canonical addresses
may belong to distinct roots or one reborrow's multi-target root. When canonical
resolution and descriptor footprints agree, checking
splits the entire replacement: one address covers displaced-value cleanup, all
nested effects, and strong installation; unselected owners remain unchanged.
Selection first constrains existing relation cases to that possible address, keeping
an opaque whole value's other fields under the same supplier choice. Equal addresses
do not identify one supplier, and nonphysical provenance declines this partition.
It joins complete resulting states, rather than independently choosing a target
for each slot write. Original pointer DATA and exclusive entitlement remain
required, and the prepared RHS stays held throughout.

The same bounded selection applies to a call with one owned exclusive reference
through such a choice. Argument evaluation, DATA, simultaneous entitlement, and
reservations cover every alternative before the split. Each world selects only
that reference's root loans and positions; descendants follow its captured original
referent, never the callee's owned descriptor slot. Frozen reservations and other
operands remain unchanged. All stored and returned candidates come from one before-call
input graph, followed by one complete invocation and its queued writes. Complete
storage states and results join together. The checked selected view captures a
canonical base address; storage resolution and retained projections append their
suffixes to that base even if replay grows the original loan roots. Those roots
and dependencies still accumulate conservatively, and the captured address grants
no DATA or peer authority. An already-selected view cannot re-expand its original
multi-target roots into other address worlds. Multiple independently selectable arguments retain the
ordinary conservative effect path.

Initialized exchange selects both operands within the same effect world. Checked
bidirectional Exclusive Q can exclude overlapping pairs from finite, complete
candidate-address sets; marginal set overlap alone is not an actual alias. Without
that joint entitlement, overlap still rejects. Loaded payload snapshots have separate
coordinates from their reference-valued carriers, so exchanging T does not overwrite
the captured mut T argument's authority or lifecycle.

Pending reference addresses freeze during preparation, before later operands can
rebind their source descriptors. Address positions are separate from recursively
prepared descriptor roles: capturing an address cannot overwrite a reference-valued
argument's referent reservation or regain current-holder identity.

These transactions do not preserve a pointer's selection across later statements
or invocations, nor publish the identity of a pointer stored by the callee.
Non-root reference-argument choices, multiple loaded supplier roles, roots that
already summarize several addresses, enclosing-owner routes, and Element paths
retain conservative weak effects; no global loan restriction,
candidate-set alias equivalence, or same-port peer guarantee narrows them. General
ambiguous caller effects therefore remain unfinished. Element schemas retain
conservative shared-only traversal.
Structural cleanup alone does not read plain borrow descriptors, so it does not
add blanket lexical loan retention.

Completed owned temporaries locate their actual descriptors at current temporary
storage positions, not at the expressions which initialized their fields. Field
projection and argument preparation therefore identify exact current holders
without waiving children or independent reservations. A taking argument keeps its
temporary owner pending until invocation; later-operand exits still destroy it.
Full-expression cleanup uses post-store continuation demand, so a newly bound or
replaced descriptor keeps its child loan live even though initializer/target
liveness deliberately excluded that value before the store.
This identity does not manufacture a mutable source argument place. Frozen returned
values remain independent of slots subsequently overwritten by cleanup, and
surviving caller slots are checked after owner expiration.

Replacement checks the displaced value through the same implicit header-use
traversal before installing new contents. Its destination supplies ordinary
exclusive access, not scope ownership or an immutable-binding cleanup privilege.
Descendant hooks inherit that destination's entitlement, including hooks below
List elements; this does not grant writable source element access. A moved whole
local has no displaced initialized value. The new value's full DATA stays held
through the old hooks and installation. Cleanup may retire the displaced variant's
coordinates; installation completes the destination's typed canonical schema again
after cleanup, before applying a selected store.

Owner initialization, active variants, and member presence determine which hooks
can run. A verified empty population skips member cleanup; missing DATA or a suspended
reference does not prove absence. Cleanup checks the actual receiver through ordinary
input preparation. An embedded exclusive reference no longer starts a separate
destructor effect world for each candidate address. Instead, shape invalidation
covers the reachable destinations conservatively without installing loans into
surviving slots. Selection of an actual replacement destination, and ordinary
source-call address partitioning, are unchanged.

### Cleanup-only member scopes

When a member has a declaration-visible Exclusive frontier, cleanup captures one
canonical finite whole collection base in its current address world. A private member binder
represents one arbitrary actual owned occurrence; the original coordinates now
represent the residual other members. Projection transports existing DATA, guards,
lineage and shape, not a new typed-entry premise. Cross-member Q comes only from
the original distinct-occurrence population proofs. Same-member fields retain
ordinary Q and finite variant exclusion; nested Element paths stay repeated.

The binder has checker-only storage and scoped transient positions, included in
snapshots and continuing joins. Its identity includes the captured population
base. Nested keys retain their parent only through that base, not a second copy
through the destruction site. Ordinary hook preparation and interface effects
acquire the real typed receiver; a hook-free enclosing wrapper does not acquire
all its plain fields. Post-hook cleanup reads the current shape and fields.

Opaque owned fields beside the frontier keep their lineage in member-scoped
family positions. Their destruction uses the ordinary whole-family proof; the
binder does not promote hidden descriptors to known members or grant per-member
authority for them. Callers still account for the actual payload's cleanup
effects. Exclusive referents may contain opaque fields; writes and publication
through them still require the ordinary checked address and family effects.
Exclusive descriptors beneath Shared member shells remain restricted. Borrowing
parent and child hooks acquire the actual post-parent fields and tags.

A bound member's embedded reference can still observe one current pointee among
a canonical population using the population-holder check above. That authority
does not identify a public Element or discard the other pointees. Ordinary calls
that transport borrowed payloads keep their current-frontier checks. General nested
opaque-family publication in ordinary calls remains restricted; surviving loans and
guards do not depend on a private body's storage choices.
Borrow-containing actual families still require exact destination addresses;
the borrow-free transport exception does not apply. These are implementation limits,
not new core type restrictions or a void-return readiness promise.

Leaving the binder retires semantically private positions, including descendant
observations, but not canonical external storage lazily materialized during
preparation. Outside mutations and shape invalidations survive; cleanup never
restores a pre-hook snapshot. After checking every member, the finite whole
collection base loses its destroyed population's DATA and member presence.
Independent transported holders retain their own positions and loans. A true
scope-cleanup site permits temporary-backed rewrites of its own dying member
storage; replacement and surviving outside stores keep ordinary escape checks.
Native lowering still invokes hooks on actual runtime elements. No source local,
runtime member object, cleanup-specific source mutation privilege, or specialized
body check is introduced.

### Owned tail extraction

`List.pop` changes a whole collection, not a selected Element place. A canonical
collection can carry an ordered sequence of member observations after known
appends. These positions refine the Element inventory; only that inventory keeps
the list's loans live. Moving a whole list with at most two known members can
rebase those observations at the new owner, including a local binding or a
whole owned replacement. Retirement forgets the old coordinates. Weak or
selected writes cannot install order, and a join keeps it only if both paths
agree. On a known pop the checker freezes the outgoing occurrence before
rebuilding the residual inventory from the remaining observations. A reused
ordinal is not the old outgoing owner.

An unordered pop uses distinct-occurrence permissions to separate one whole
member from the other members. The result and residual may still both retain
possible backing loans. The checked Some/None join correlates descriptor absence
on the empty path without turning a saved tag into a later store. Opaque family
provenance follows the selected occurrence. The trusted standard wrapper is
verified against this primitive; ordinary wrappers do not publish its exact
population transition through a plain signature.

## Hosted entry

Checking resolves the entry function, void/i64 success policy, and canonical
error report labels into the checked program. Error types must be closed, sized,
non-reference/non-view values with static embedded borrows. Phantom origin
arguments are checked independently of actual borrowed components. Ordinary
return checking still proves every supplying borrow; a static annotation cannot
hide a local owner. Error conversion remains explicit.

Labels follow canonical files relative to the entry folder (absolute paths for
files outside it), retaining nested folders with `::`, not an import alias. Reporting uses only the
outer enum tag and checked static names. It neither formats payloads nor invokes
methods. The returned Result remains an initialized owner through reporting, then
uses the same cleanup machinery as other owners. Uninhabited errors have no
continuing error branch. Reporting failure preserves status 1; a destructor trap
does not unwind.

## Lowering boundary

`src/ir/instances.rs` constructs closed instances of checked function templates.
Machine identity is a declaration ID plus its physical type arguments; origins
erase from that key only after source obligations have been checked. Substitution
updates checked signatures, locals, expressions, and call IDs while declaration
proof tables retain their source owner. The checked hosted entry is the sole native
root; calls and cleanup hooks extend its instance graph. Layout and cleanup share
one type closure, including structural tuple components, nominal fields/payloads
and indirect pointees, but not
unused declarations or phantom call arguments. Drop vectors are recovered from the
checked implementation target's binder mapping.

The existing source checked-call SCC restriction still requires bijective type
coordinates whose composition around every cycle is identity. It rejects growth,
concrete resets, dropped coordinates, and duplication even in unused declarations
and preserved dead checked calls; this remains an implementation limitation, not
the intended generic language rule. Separately, native discovery proves a sufficient
class of unbounded call/cleanup constructor growth over selected templates and uses
distinct resource budgets for other expansion. Substituted nominal terms are charged
before construction; layout follows a shared iterative child-first graph rather than
recursive nominal descent. No instance performs source checking or operation selection.

Native storage distinguishes owned slots from borrowed addresses. Initialization
flags control cleanup, not transfer authority. Installing a prepared value
requires an owned source. Consuming a variant acquires its selected payload and
retires the parent. Owned record/tuple-field addresses carry the selected subtree's
cleanup flags; borrowed field and payload addresses carry no ownership. Only a checked Move
transfers field ownership and disarms that subtree's flags.
Checked loops carry an explicit resolved jump target, independent of their
expression's diagnostic span; instance substitution preserves it. Loop result
storage sits outside the target's cleanup boundary. A break
transfers its acquired payload there before unwinding crossed regions; a continue
unwinds those regions before branching to the header. Neither jump destroys
outer preparations or mutates the emitter's region stack for sibling paths.
Copy acquisition leaves its source and backing aggregate initialized.

Match arms carry frozen owning/shared/exclusive payload acquisition plans. The
checked inspection expression records the reference dereferences introduced for literal or constructor tests,
rooted in one acquired scrutinee. Tuple decomposition uses the same checked field
projections and leaf acquisition plans as records; it introduces no second owner or
implicit reference adjustment at binding leaves. Arm tests distinguish variant
tags, bool values, integer intervals, and catchalls. Scalar tests load the selected bool/integer width,
not an enum tag; interval comparisons use the selected signedness. Lowering evaluates
that root once, then projects its inspection address. Constructor payloads use that
address, while a whole-binding catchall acquires the original value with all reference layers intact. Failed
tests transfer and destroy nothing. Borrowed payloads address variant storage,
not an arm-local descriptor slot. Selection protects the acquired bindings,
disposes ignored components and ends remaining head auxiliaries before the body. This ends only the head region,
not earlier prepared outer operands. A borrowed payload cannot keep a head-local
owner alive; independently valid descriptors retain their actual external origins.
Pattern-owned or copied slots end at the arm boundary unless transferred out.

Borrow nodes materialize pointer descriptors; dereference nodes lend addresses.
A Slice place has no value layout. Its native lowering recipe retains the address
of an existing fat descriptor; reborrowing copies its address/length bits, not a
pointer to that descriptor slot. Prepared reference arguments freeze those bits
before later operand effects. Stored-value layout roots remain distinct from
unsized expression places; only a slice's element needs a value layout.
Origin coercions preserve representation, and layout erases origins only after
checking. Destructor selection follows checked cleanup requirements. A generated
drop function invokes the resolved hook on initialized storage before automatic
field or selected-payload cleanup. Existing region order and move flags govern
its invocation; there is no second cleanup scheduler. Scope cleanup supplies
writable access to its owned value; replacement uses the ordinary exclusive
destination. Neither changes source acquisition. Numeric operations retain
checked fixed-width semantics.
Resolved scopes and pass kinds determine evaluation and normal cleanup.

The in-process IR and hosted representations are not a public serialization or
portable ABI. See [language](language.md), [backend](backend.md), and
[verification](conformance.md) for supported behavior and qualification.
