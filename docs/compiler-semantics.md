# Compiler semantic boundary

This document specifies the Kero-owned information that must survive regardless
of how the opened Mojo compiler is integrated. For the general-program v0 it
also defines `kero.kir.v0`: a typed, target-independent, control-flow-explicit
semantic representation shared by the interpreter, native backend, and future
generated frontend.

KIR is not a target optimizer IR, a public ABI, or a replacement for MLIR/LLVM.
It deliberately leaves target layout, register/SSA policy, scheduling,
specialization, vectorization, and hardware lowering to the selected backend.
This gives Kero one semantic convergence boundary without recreating general
backend machinery.

## Pipeline

```text
Source bytes
  -> physical tokens and source spans
  -> layout tokens
  -> lossless syntax tree
  -> lowered Kero AST
  -> modules, scopes, and definitions
  -> Kero types and protocol selections
  -> ownership, initialization, region, and effect facts
  -> canonical elaboration
  -> Kero KIR (`kero.kir.v0`)
     -> seed interpreter
     -> native MLIR adapter
     -> `explain-lower` and serialized semantic artifacts
```

Future generated or self-hosted frontends must enter the KIR boundary. They may
use different parser and elaboration implementations, but they must emit the
same semantic facts and KIR invariants before execution or backend lowering.

Each arrow is a pass boundary with explicit inputs, outputs, diagnostics, and
invariants. A pass may be fused for performance after equivalence tests prove
that the inspectable boundary remains available through tooling.

## Stable identities

Compiler-local structures use dense typed IDs rather than object identity or
raw pointers:

| ID | Identifies | Stability |
| :-- | :-- | :-- |
| `SourceId` | one normalized source input | stable within a compilation graph |
| `SyntaxId` | one lossless syntax node | stable while its green subtree is reused |
| `AstId` | one canonical Kero syntax construct | stable for one source revision |
| `ModuleId` | one package-relative module | stable from normalized module path |
| `DefId` | one declaration | stable from package/module identity plus declaration key |
| `ScopeId` | one lexical/name-resolution scope | compilation-local |
| `TypeId` | one interned Kero semantic type | compilation-graph-local |
| `ProtocolImplId` | one selected conformance | stable from defining declarations |
| `PlaceId` | one ownership-analysis place/projection | pass-local but inspectable |
| `RegionId` | one inferred storage/borrow region | pass-local but inspectable |
| `EffectId` | one interned effect summary | compilation-graph-local |
| `OriginId` | one source-to-expansion/lowering chain | stable through backend handoff |

Serialized public artifacts use stable declaration keys rather than ephemeral
dense numbers. Compiler caches include schema, edition, target, toolchain, and
backend-adapter versions in their key.

## Representation and indexed arenas

The seed compiler stores each entity kind in its own typed, append-only arena.
`Arena[T]` returns an `Id[T]` whose type tag prevents a syntax ID from being
passed where a type or definition ID is expected. An ID is a dense index valid
only within one immutable compilation graph; slots are never reused inside
that graph. A changed source revision creates a new graph and may structurally
share unchanged green syntax subtrees by content hash.

Arena records contain values and typed IDs, never raw pointers, host addresses,
or backend objects. Interners are deterministic: the first occurrence in
source/package order wins, and equal canonical values share one ID. Facts that
cannot be computed after recovery are retained as `poisoned` records carrying
the originating diagnostic; later passes must not reinterpret poison as a
valid value.

The minimum record shapes are:

| Record | Required fields |
| :-- | :-- |
| `Module` | stable module key, package/edition, imports, visibility map, origin |
| `Def` | stable definition key, parent module/owner, name, kind, signature, origin |
| `Scope` | parent scope, ordered declarations, lookup policy, origin |
| `Type` | canonical type form, generic arguments, layout/trait conclusions, origin |
| `Place` | base definition, projection list, initialization and access state, origin |
| `Region` | lexical owner, parent region, allocation/borrow bounds, escape result |
| `Effect` | sorted requirements, allocation/suspension/unsafe summaries, origin |
| `ProtocolImpl` | protocol/type keys, witness members, safe/unsafe proof class, coherence proof, origin |

The records are deliberately semantic. A backend may store equivalent data in
native types, attributes, or side tables, but public Kero artifacts cannot
expose those private representations.

The source-only compiler workload uses the same boundary. `compiler_host.mojo`
provides explicit source-file reads/writes, movable arenas and name interners,
sorted deterministic maps, and a package workspace over the canonical build
graph. Child-process integration is represented by a request containing an
explicit program, argument list, working directory, and sorted environment;
an adapter returns a complete response with exit code and captured streams.
Ambient environment, current-directory discovery, and partial process results
are rejected before they become compiler facts. These are Kero-owned contracts,
not dependencies on Mojo compiler-private APIs.

The direct-MLIR scalar checkpoint lowers an integer literal or an expression
using unary `-`, `+`, `-`, `*`, `/`, `%`, and parentheses to textual `func.func`,
`arith.constant`, and the corresponding `arith.addi`, `arith.subi`,
`arith.muli`, `arith.divsi`, or `arith.remsi` operations. Every emitted
operation carries a Kero source
location; the external optimizer/translator/linker protocol is explicit and
Mojo-free. The pinned scalar suite verifies actual CPU execution. Literal and
computed integer bindings are lowered as KIR operations and preserve source
locations; unary `+`, zero-divisor expressions whose value is not proven by the
narrow constant analysis, typed bindings, non-integer values, assignments beyond
the existing literal `var` case, and general expression semantics remain
outside this checkpoint. The first owned-collection slice additionally lowers
one bounded `var` `List[I32]` literal through explicit `alloc`, `store`, `load`,
and `drop` KIR operations to static memrefs and affine indexed accesses. It
requires linear construction and explicit `drop`; one bounded mutation and one
three-block `Result` cleanup form are covered, while general collections,
implicit cleanup, and collection control flow remain outside the checkpoint.
Statically known zero divisors are rejected during direct lowering and
diagnosed by the seed runtime.

## Source and origin model

A source span is `(SourceId, start_byte, end_byte)` over normalized UTF-8 source
while retaining a mapping to original line endings. Offsets are half-open and
validated at construction. Line and display-column information is derived,
never stored as competing truth.

Every AST, semantic fact, expansion, and lowering operation carries an
`OriginId`. An origin is a bounded chain containing a primary user span plus
zero or more expansion/call/default/derive/backend frames. Cycles and unbounded
chains are invalid. Diagnostics select the nearest actionable Kero span and use
other frames as related information.

## Lossless syntax boundary

The syntax tree retains every token, comment, whitespace range, missing-token
recovery marker, and parse error. It is immutable and structurally shareable.
The formatter consumes syntax plus comments, not semantic symbols. The Kero AST
then removes trivia and normalizes syntactic alternatives while preserving
origin chains and syntax back-pointers.

Postfix `[...]` remains a neutral bracket-application syntax node until name
and type resolution classifies it as generic arguments or indexing. Recovery
nodes never silently become valid semantic constructs.

The source-only Mojo checkpoint materializes this boundary as a token-preserving
`SyntaxLexResult` plus a `SyntaxTree`. Physical tokens retain their exact text
and UTF-8 byte spans, virtual layout tokens are interleaved by source offset,
and each node records its parent and token range. Layout and parser diagnostics
remain in the same ordered bag so later passes can preserve recovery provenance.
This representation is deliberately compiler-independent; it is a seed for
the full grammar parser and formatter. Suite nodes now retain lossless
block-item ranges with starter classifications (`let_stmt`, `if_expression`,
`return_stmt`, and related forms) without resolving expressions or names. This
is not a replacement for the eventual opened Mojo/MLIR integration boundary.
Matched `()`, `[]`, and `{}` delimiters are represented as neutral group nodes;
`bracket_group` is intentionally not classified as indexing or generic
arguments until later name/type resolution. Missing or mismatched delimiters
produce explicit recovery nodes and parser diagnostics.
Nested suites are children of the statement that introduces them, so a later
formatter or AST pass can preserve control-flow ownership without reconstructing
indentation from flat source ranges.

The source-only Kero overlap also emits `kero.syntax.operators.v0` records for
recognized operator-token compounds and the lexical `as`/`consume`/`is`/`await`
words. Each
record retains a half-open source span and delimiter depth. This is deliberately
below expression precedence and contextual classification: punctuation such as
`.` or `=` may still be a different syntactic role, and malformed operator
sequences remain seed-owned until the complete lexer/parser port is executable.

The next source-only checkpoint emits `kero.syntax.expressions.v0` root facts.
Each non-empty logical statement expression keeps a half-open source span, its
tree ID, logical line count, header role, and conservative root shape. This
associates the lexical operator candidates with an owning source range without
claiming precedence, name resolution, semantic typing, or lossless AST
construction.

`kero.syntax.expression-operators.v0` associates the existing lexical operator
candidates with the owning expression-local root ID while preserving their half-open spans
and delimiter depth. It deliberately does not assign precedence, contextual
punctuation roles, or AST ownership.

The next `kero.syntax.expression-precedence.v0` record reclassifies those owned
candidates against the frozen v0 precedence table. It records tier, rank,
associativity, and an explicit context label; ambiguous unary/binary and
contextual forms are not guessed. This remains below delimiter grouping,
precedence parsing, and lossless AST construction.

`kero.syntax.expression-precedence-tree.v0` is the first bounded precedence
attachment handoff. It consumes only those frozen candidates and emits
source-located operator nodes with root IDs, delimiter depth, parent IDs,
operator role, and classified/ambiguous status, together with root, node,
attachment, and ambiguity counts. Tighter operators attach beneath looser
operators according to the frozen ranks and associativity; balanced groups and
closure delimiters remain explicit boundaries. This is not the lossless AST,
recovery tree, name-resolution graph, typed expression tree, or ownership
model: malformed input and unresolved contextual choices remain seed-owned.

`kero.syntax.expression-forest.v0` composes those source-preserving root,
balanced-group, precedence-operator, and atom-context facts into one bounded
parser input. It retains each embedded record and emits only two structural
edge kinds: group containment and precedence parentage. Atom records retain
their root, span, delimiter depth, and conservative context role, but receive
no speculative group or operand owner. This makes the next parser pass able to
join source facts without treating lexical adjacency as a semantic AST. The
forest is still not lossless, recovery-aware, name/type-resolved, or
ownership-sensitive; malformed groups and contextual operators remain explicit
or omitted according to their earlier contracts.

`kero.syntax.expression-tokens.v0` is the next source-preserving parser input.
It joins the existing `kero.tokens.v0` records to expression-root spans in
source order, retaining token kind, deterministic expression-local ID, root
ID, and half-open byte origin. Exact spelling remains recoverable from the
source span; whitespace and comment policy, malformed-token recovery, and
token-to-AST ownership remain seed-owned. This is a token-slice handoff, not
yet a lossless tree or semantic expression parser.

`kero.syntax.expression-token-groups.v0` joins those token slices to the
balanced-group spans and records the innermost containing group for each token,
or an explicit unowned value when no balanced group contains it. It preserves
the token kind, root, and source span and does not infer delimiter recovery,
operand ownership, exact trivia, or semantic AST nodes. The group pass uses the
same expression-local root IDs as the expression facts; logical statement IDs
are not interchangeable provenance keys.

`kero.syntax.expression-parser-input.v0` is the bounded join consumed by the
next lossless expression-parser port. It emits one source-order record per
expression token, preserving its kind, half-open span, expression-local root,
and balanced-group owner. Group parent/depth, exact-span precedence-node
association, operator parent/role/status, and exact-span atom context are
explicit annotations; unmatched annotations use `-1` or `none`. Every join is
root-and-span exact, so lexical adjacency cannot become implicit AST ownership.
This pass remains source-preserving and does not recover malformed delimiters,
assign operands, resolve names, infer types, or model ownership.

`kero.syntax.expression-terms.v0` partitions that parser-token stream into
conservative source-order term runs separated by already-owned operator
tokens. Each run retains its first/last token IDs, half-open span, root, a
group value only when all tokens agree, and explicit leading/trailing operator
IDs with role/status. Context is retained as a lexical hint and becomes
`mixed` when a run contains conflicting hints. The pass does not claim that a
run is an operand, parse precedence, recover malformed input, or assign names,
types, ownership, or AST nodes.

`kero.trivia.v0` preserves whitespace codepoint spans and comment spans outside
the authoritative token stream, while string contents remain opaque. The
source pass does not diagnose malformed strings or recover comments. The
derived `kero.syntax.expression-trivia.v0` record joins only complete trivia
spans contained by an expression root, retaining `whitespace`/`comment` kind,
origin, and root ID. Trivia outside a root remains source-level input for the
eventual lossless tree and is never assigned to an AST or semantic node here.
The derived `kero.syntax.expression-items.v0` stream then merges owned token
and expression-trivia records in source order. Token IDs are retained and
trivia uses `token=-1`; item order and origins are deterministic, but the
stream still does not assign AST ownership or malformed-input recovery.
`kero.syntax.logical-items.v0` applies the same merge to each non-overlapping
logical-statement span, covering declarations, bindings, control flow, and
multiline statements. Its token field is a deterministic source-token ordinal
and trivia remains `token=-1`; it likewise does not assign AST or recovery
ownership.

The `kero.syntax.expression-groups.v0` record adds balanced delimiter groups
inside those roots, preserving half-open spans, root IDs, parent group IDs, and
depth. It intentionally omits malformed groups instead of inventing recovery
nodes; the seed still owns delimiter diagnostics and the lossless AST.

The `kero.syntax.expression-nodes.v0` record derives a node inventory from
those roots and groups. It preserves embedded source facts and root/group
parentage as a stable handoff to the eventual AST builder, without claiming
lossless token ownership, precedence structure, recovery nodes, or semantic
typing.
The `kero.syntax.expression-tree.v0` record joins those root/group envelopes
to precedence nodes and conservative term spans. It emits exact container,
precedence, and term-span edges with deterministic counts and retained source
records. Terms remain lexical parser spans rather than operands, and the
joined tree does not claim recovery, name/type resolution, ownership, or a
semantic AST.

The `kero.syntax.expression-atoms.v0` record adds root-local lexical atom
spans for words and decimal-leading literals, with coarse lexical kinds. It
is an input to AST/name elaboration, not name resolution, type inference,
string/literal decoding, or semantic ownership.
The `kero.syntax.expression-atom-context.v0` record derives conservative local
roles and delimiter depth for those atoms. `primary`, `operand`, `argument`,
`callee`, and `member` are punctuation-adjacency hints; `literal` and `keyword`
retain their lexical categories. The record is still below name/reference
resolution, type inference, literal decoding, and semantic ownership.
The `kero.syntax.expression-references.v0` record keeps source-located word
candidates from those roots, excluding lexical keywords and literals, and
joins each candidate to the enclosing syntax-tree suite scope. It is a
name-resolution input, not a binding or lookup result: scope construction,
duplicate checking, captures, and unresolved-name diagnostics remain later
semantic passes. The import pass supplies simple top-level module bindings and
`from … import … [as …]` aliases as a separate bounded input.

The `kero.binding-candidates.v0` record is the corresponding source-origin
input for local and top-level binding statements. It preserves only the first
identifier-like pattern candidate, binding kind, enclosing suite scope, and a
deterministic `scope:name` join key; destructuring, aliases, refutability,
scope matching, ownership, and type inference remain semantic work.
The `kero.parameters.v0` record is the corresponding bounded input for
function parameters. It preserves one flat identifier candidate per parameter
with a source span, function name, and function-scope ID. It also records
spelling-level metadata: `ownership=plain|mut|owned|borrow|copy`, whether a
top-level type separator was present, and whether a default initializer was
present. These fields describe source markers only; tuple/struct pattern
expansion, generic parameters, captures, type checking, and ownership remain
outside this pass.
The `kero.names.matches.v0` record is the next bounded join input: it classifies
expression-reference candidates as `local`, `outer`, `parameter`, `module`, or
`unresolved` against the available binding candidates, top-level declaration
names, parameter candidates, and simple import aliases, retaining the
reference origin, enclosing scope, join key, and candidate ID. It is
deliberately not the resolver: complete patterns, shadowing rules, captures,
duplicate checking, ownership, type inference, and unresolved-name diagnostics
remain later semantic passes.

The `kero.names.resolution.v0` record is the first bounded resolution join. It
turns an exact local or outer match into a binding target ID, a parameter match
into a parameter target ID, and a unique module match into a definition target
ID, while a simple imported alias resolves to its stable import-binding ID.
Lexical candidates that the match pass marks as unresolved remain `deferred`,
while inconsistent or duplicate joins remain `ambiguous`; this preserves the
semantic gap instead of reporting incomplete reference data as a hard name
diagnostic. Complete pattern elaboration, captures, shadowing policy, module
graph lookup, visibility, and final unresolved-name diagnostics remain later
semantic work.

The `kero.syntax.expression-resolution.v0` record attaches each bounded
resolution target to an exact expression atom by source span and word, then to
the containing parser term when that term exists. Declaration/header references
may therefore have `term=-1`; this explicit absence is not a recovery or AST
failure. The record preserves source status, target identity, and reason while
leaving operand ownership, precedence semantics, literal decoding, recovery,
typing, and ownership to later passes.

The `kero.syntax.expression-operands.v0` record is the next parser/AST
attachment boundary. It joins source-order operator tokens to adjacent lexical
term spans while retaining each operator's precedence parent, role, and
classification status. Classified infix operators expose left and right term
slots; classified prefix and primary operators expose only a right slot; an
ambiguous operator leaves both slots explicit and unattached. These are leaf
operand attachments, not typed expression nodes: nested operator semantics,
literal decoding, recovery, name/type checking, and ownership remain later
compiler work.

The `kero.syntax.expression-operator-edges.v0` record is the next nested
attachment seam. It preserves the corrected precedence parent chain and emits
immediate operator children before falling back to lexical term or atom leaves;
postfix member operators additionally attach their receiver and member atoms.
Ambiguous operators retain both sides as ambiguous, and delimiter or lexical
operators retain unsupported sides. These are structural parser edges only:
they do not decode literals, assign types, validate calls, perform recovery, or
claim semantic ownership.

The current executable seed uses this boundary through a source-driven Mojo
host. `kero check` reads ordered workspace-relative sources and emits the
deterministic `kero.seed.v0` JSON view; `kero build` persists the same view. That
artifact is explicitly provisional and records the committed source-level fact
analyzers through FFI, including their deterministic counts and diagnostics. It
must not be consumed as the final `kero.facts.v0` schema until source digests,
complete serialized semantic facts, and the declared origin envelope are
present.

The source-only formatter now consumes this token boundary directly: it
normalizes physical indentation to four spaces and operator/delimiter spacing,
keeps comments and blank-line order, leaves multiline string payloads byte
exact, and guarantees a format-parse-format fixed point for the accepted corpus.
The source-only expansion view builds on the same boundary with bounded
`OriginId` records. It expands unambiguous literal indexing and postfix error
propagation into canonical Kero text; UFCS, optional chaining/coalescing,
trailing closures, defaults, test headers, and struct updates retain explicit
candidate origin kinds until name/type/ownership resolution can select the
meaning. No ownership-sensitive move or hidden allocation is applied by this
view.
The semantic expansion view consumes an explicit Kero `ExpansionFacts` input
from the name/type/protocol/contract passes. It materializes optional and
coalescing matches, unique UFCS calls, single-expression trailing closures,
const-default call arguments, optional types, and bare test return headers while
preserving the source span on every generated line. Missing facts produce stable
`X2001` diagnostics and ambiguity produces `X2002`; struct updates remain
unresolved candidates until ownership proves whether the base is copied or
moved.
Clause nodes for `else`, `nobreak`, and `catch` attach to the preceding control
item in the same suite. This preserves the surface relationship while leaving
branch typing, exhaustiveness, and valid-clause checks to later passes.
Match-arm nodes are recognized only beneath a `match_expression` suite, so
closure arrows and ordinary `=>` expressions remain neutral outside that
context. Pattern binding, guards, and exhaustiveness remain later semantic
responsibilities.
The source-only parser corpus test runs every positive syntax fixture and
checked-in example, and asserts the committed diagnostic code for every
negative syntax fixture. This is an executable recovery boundary; exact
semantic typing and ownership checks remain later passes.
The source-only name pass now materializes path-stable module records, lexical
scopes, definitions, imports, and typed lookup results over the lossless tree.
Module inputs are ordered by normalized module path, definitions by source
order, and duplicate/unknown/private/unknown-derive conditions produce stable
`N1001`–`N1005` diagnostics. Qualified lookup requires an explicit module
import; imported aliases retain their target `DefId`. Expression-wide binding
and overload/type selection remain later semantic passes.
The type checkpoint adds a Kero-owned interner for primitive/nominal, tuple,
view/fixed-array, function, ownership, optional, result, never, and dynamic
protocol forms. Unification is structural with explicit `Never` coercion and
source spans; finite-layout checks reject direct `dyn` values while allowing
the specified ownership indirections. These records are canonical Kero facts,
not guesses about Mojo compiler type objects.
The expression/control-flow checkpoint records source-ordered `FlowFact`s for
bindings, assignments, branches, matches, loops, cleanup, and early exits.
Branch composition uses structural type unification and explicit `Never`
coercion; unknown names remain poison/unknown rather than inventing numeric,
optional, result, ownership, or allocation conversions.
The ownership checkpoint records explicit `PlaceId` values, initialization
states, Copy-versus-affine conclusions, move/copy events, and reverse field-drop
plans. `consume`, plain non-`Copy` assignment, returns, and struct-update bases
are visible transfer sites; reads after moves, uninitialized reads, repeated
moves, and Copy/Drop conflicts produce stable `O4001`/`O4003`/`O4004`/`O4005`
diagnostics. `MaybeUninit` writes and `assume_init` transitions are explicit,
and duplicate initialization is `O4006`. Fallible `try_*` calls record which
consumed input is deterministically dropped on error, so allocation/error
lowering cannot lose a destructor obligation.
The borrow checkpoint consumes these places and records explicit anchor,
projection, exclusivity, and return facts. Function parameters default to
shared borrows; `mut` is exclusive and `owned` leaves the borrow graph. Shared
views created by recognized view-producing calls are tied to their local
owner, while `split_at_mut` is the only source-only disjoint projection
whitelist in this checkpoint. View provenance propagates as a finite anchor
set through tuples, enums, containers, boxes, shared owners, and user-defined
aggregates; a returned value with more than one external anchor is an
ambiguous borrowed return rather than an owning-wrapper escape. Conflicting
shared/exclusive access produces `O4101`, local-view escape is `O4102`,
ambiguous borrowed-return anchors are `O4103`, and exclusive access through an
immutable place is `O4104`. Local borrow liveness is last-use per control-flow
path, with implicit call-duration reborrows, two-phase mutable-call activation,
field/tuple disjointness, checked dynamic-index splitting, closure storage
boundaries, async await/join boundaries, and lexical-region exit as hard bounds.
Diagnostics expose the origin, last use, conflict, and one local repair. The
pass remains conservative about arbitrary user-defined disjointness,
multi-source hidden provenance, and backend lifetime objects; those remain
explicit inputs to later region/effects and Mojo/MLIR adapter passes.
The effects checkpoint computes closed source-level summaries for allocation,
verified `@no_alloc`, declared `blocking`, suspension, unsafe/foreign
obligations, named capabilities, fallible allocator calls, and active allocator
provenance. Calls
propagate known summaries to a fixed point; unknown calls remain conservative
inside `@no_alloc` (`E1105`) instead of being inferred pure. Region statements
create explicit region facts, bindings retain `binding@region` provenance, and
returns are checked after propagation so a region value cannot escape even
when allocation is hidden behind a checked callee (`E1104`). Direct or
transitive allocation in `@no_alloc` is `E1101`, missing named capabilities are
`E1103`, and calls to an `@assume_no_alloc` boundary require an unsafe context
(`E1106`). These are Kero summaries and diagnostics; they do not duplicate
backend effect IR or claim foreign behavior is verified.
The closure checkpoint records callable arity, explicit and implicit capture
facts, inferred `CallableOnce`/`CallableMut`/`Callable` refinement, the
compiler-supplied `AsyncCallableOnce` family, callable effect restrictions, and
non-escaping versus erased storage. Copy values may be captured implicitly;
mutable or affine captures require an explicit mode. Generic calls retain the
closure environment inline, while `Closure.new` is the only source-level
erasure/storage boundary and is rejected for async callables in v0. Ordinary
`Callable*` bounds accept only synchronous, nonblocking, capability-free
callables; blocking/capability-bearing callbacks need an explicit concrete API
contract. Arity, mutable-binding, repeated once-call, invalid capture,
effect-incompatible callback, async-storage, and borrowed-capture escape
failures use `C1001`–`C1007`. This pass records the callable facts without
inventing a runtime closure ABI; the later Mojo/MLIR adapter owns
representation and task-frame lowering.
The cleanup checkpoint elaborates each function's lexical actions and places
into inspectable normal, error, and (when applicable) trap exit plans. `defer`
and `errdefer` actions are validated as synchronous/nonblocking/non-fallible, ordered in
LIFO order, and kept separate from reverse-initialization `Drop` events.
`MaybeUninit.write` and `assume_init` update the place state so only initialized
owning values receive drops; moved values are omitted. Error plans include
`errdefer`, normal plans do not, and trap plans carry no cleanup guarantee.
Moved/uninitialized action captures are `C2002`, while suspension/failure in a
cleanup action is `C2001`. These plans are the source-owned schedule consumed
by later async epilogue and Mojo/MLIR lowering; they do not assume backend
unwind behavior.
The unsafe/FFI checkpoint records foreign declarations, their ABI class,
no-unwind promise, and C-ABI-stability result, then records raw and foreign
operations with the enclosing unsafe context. Raw operations outside `unsafe:`
produce `F1001`; non-ABI-stable C declarations produce `F1002`; foreign calls
outside `unsafe:` produce `F1003`; and synchronous C exports with async,
blocking, capability, fallible, or non-ABI-stable signatures produce `F1005`.
The pass
does not trust opaque foreign behavior, infer ownership across the boundary, or
turn a foreign failure into a Kero `Result`; the backend adapter must preserve
the declared no-unwind, access, no-capture, ABI-callback `unsafe`, and origin
facts. Direct calls through an unannotated foreign declaration are conservatively
`blocking`. Calls through `extern "C" fn(...)` pointers are recorded as foreign
operations and propagate their declared `blocking` marker; an unmarked pointer
may only originate from an audited `@assume_no_block` declaration or an
equivalent Kero export.
Unsafe blocks do not suspend ordinary initialization and move checking; an
FFI wrapper still has to complete `MaybeUninit` writes and `assume_init` only
after the ownership pass proves the path.
The task checkpoint distinguishes cold async calls from immediately started
`async let` and `TaskGroup.spawn` children. It records await/consume and join
facts, requires every started child to be completed before normal scope exit,
keeps executor-local captures separate from transferable group captures, and
propagates a child's `blocking` effect to the enclosing callable. Mutable
captures and group-owner captures in a transferable child produce
`T3002`/`T3003`; use of a closed group produces `T3004`; an unawaited cold task
or unjoined group produces `T3001`; and a blocking child in a nonblocking
enclosing callable produces `T3005`. The checkpoint models capture intent and
structured obligations without choosing an executor, frame layout, or
cancellation scheduler; async cleanup remains an epilogue contract for the
later runtime adapter.
The synchronization checkpoint records `Mutex.with_lock` scopes and atomic
memory-order facts without treating scheduler behavior as a proof. A lock
callback that suspends is `S3001`, a returned mutable view is `S3002`, and a
`Mutex[T]` whose `T` is not `Send` is `S3003`. Atomic operations require named
orders (`A3001`), reject operation/order combinations such as `Acquire` stores
(`A3002`), and enforce compare-exchange failure-order constraints (`A3003`).
These facts are target-independent; the backend supplies the concrete atomic
and mutex lowering only after preserving the order and scope contracts.
The cancellation/channel checkpoint records linked cancellation tokens,
explicit `cancel.check()` observation, causal join markers, channel element
`Send` requirements, capacity/backpressure inputs, and ownership commit points.
Channel sends record that cancellation before commit returns the value;
receives leave queued ownership untouched; and close operations preserve
drain/shutdown behavior. `H3001` rejects non-transferable channel elements,
`H3002` requires a declared cancellation provider, `H3003` requires typed
cancellation propagation, and `H3004` rejects borrowed channel sends. These
are source contracts, not a scheduler or queue implementation.
The lowering-preservation checkpoint turns the selected source facts into a
deterministic `explain-lower` view without introducing a second general-purpose
IR. It reports required origin, ownership, aliasing, effects, task/channel,
strict-numeric, and C-layout operations in a fixed order. A target that cannot
preserve one emits `B4001` and is rejected; it may not silently erase the fact
or substitute an approximation. This is the source-side gate for a future
Mojo/MLIR adapter, not compiler-private integration.
The protocol checkpoint materializes package-independent protocol records,
conformance pairs, associated-member/object-safety facts, and deterministic
dispatch candidate sets. It enforces orphan and overlap rules, fixed operator
protocol mapping, and explicit non-null `dyn` constraints without creating a
backend vtable or relying on import order.
The contract checkpoint records declared function/test obligations, normalized
const defaults, fallible/async/blocking headers, must-use results, capability requirements, and a
deterministic `kero.api.v0` text summary. Its separate
`kero.api.fingerprint.v0` view contains only public function headers, so private
implementation declarations and tests cannot create source-compatibility
changes. Postfix `?` is accepted only under a declared fallible boundary;
invalid defaults and propagation produce stable `E1002`/`E1003` diagnostics.
Both artifacts are Kero-owned interface data and remain separate from inferred
implementation effects or a C ABI fingerprint.
The static-semantic orchestrator now runs these Kero-owned checkpoints over a
deterministically ordered module graph and aggregates source, name, flow/type,
protocol, and contract diagnostics without retaining parser or backend objects.
Its module report exposes only counts and canonical API artifacts; the complete
resolution graph remains an inspectable Kero fact for later ownership and
effects passes.

## Semantic facts

Kero owns these facts even when their final representation is a Mojo compiler
type, attribute, operation, or MLIR construct.

### Names and APIs

- normalized package, module, import, visibility, and edition identity;
- deterministic scopes, definitions, overload candidates, and selected calls;
- orphan/overlap protocol coherence, selected conformance, and explicit unsafe
  conformance obligations;
- typed public interface, declared caller obligations (including `blocking` and
  type-level must-use results), guarantees, normalized defaults, non-exhaustive status,
  and C ABI fingerprint.

### Types and values

- Kero nominal identity and generic arguments;
- primitive, tuple, fixed-array, function, closure, optional/result, owner,
  borrow, dynamic-protocol, raw-pointer, and never types;
- finite-layout requirement and explicit indirection points;
- `Copy`, `TrivialDrop`, custom `Drop`, `Send`, and `Sync` conclusions;
- const value evaluated under declared target semantics.

### Ownership and storage

- place/projection graph and initialization state;
- borrow kind and anchor, exclusivity, and escape relation;
- explicit and implicit moves, including call-boundary `consume` requirements;
- destruction schedule and field initialization/drop order;
- active allocator provenance for owning storage and returned components;
- must-use category and conditional `Copy` facts for `Result`/`Optional`/`Task`
  values, including fixed `@must_use` type declarations;
- lexical region containment, promotion, and escape conclusions;
- no-alias/read/write/no-capture facts for safe views and FFI spans.
- foreign declaration ABI and no-unwind class, C-ABI validity, and unsafe
  operation provenance.

### Effects and control

- allocation (including implicit cleanup), suspension, host blocking, unsafe containment, caller-unsafe
  requirement, and named capability requirements;
- must-use diagnostics and explicit discard sites;
- explicit `Result`/`Optional` propagation and causal exit reason;
- closure call mode, capture mode, and escape/storage classification;
- cold task, `async let`, spawn/join, capture-domain, and structured-completion
  facts;
- scoped mutex access, `Send`/`Sync` conclusions, atomic operation order, and
  compare-exchange order relations;
- linked cancellation tokens, causal observations, channel capacity and
  shutdown, and send/receive ownership commit points;
- task domain, cancellation token relation, `Send`/`Sync` transfer, channel
  commit points, and structured teardown ordering;
- strict numerical requirements and explicit relaxed/hardware operations.

## Pass contracts

| Pass | Requires | Produces | Must not do |
| :-- | :-- | :-- | :-- |
| Source ingest | bytes, path identity | normalized source and line map | inspect host locale or environment |
| Lex/layout | normalized source | tokens, `NEWLINE`/`INDENT`/`DEDENT`, lexical diagnostics | resolve names or types |
| Parse | layout tokens | lossless tree and recovery diagnostics | consult a symbol table |
| AST lowering | lossless tree | canonical Kero AST and origins | perform ownership-sensitive moves |
| Module/name | AST, package graph | scopes, definitions, candidates | use file/import order as priority |
| Type/protocol | names, AST | types, selected conformances/calls, const values | infer public boundary types or hidden conversions |
| Ownership/init | typed AST | place graph, moves, borrows, drops | depend on backend scheduling |
| Effects/regions | typed ownership facts | summaries, allocator provenance, region/task constraints | trust unknown foreign behavior |
| Elaboration | all checked facts | canonical inspectable Kero form | erase source origins or cost boundaries |
| Mojo handoff | elaboration and selected integration API | compatible Mojo/compiler facts plus minimal Kero extensions | weaken a Kero guarantee silently |
| Backend verify | lowered program | preservation report and explanations | accept unsupported semantics by approximation |

Each pass is deterministic and total over recovered input: it may emit
diagnostics and poison dependent facts, but it does not crash or read invalid
state. Poison facts retain the originating diagnostic to suppress cascades.

Pass boundaries obey these additional invariants:

| Boundary | Required invariant |
| :-- | :-- |
| Source ingest → lex/layout | normalized bytes and byte spans are preserved; no host locale, newline, or environment choice changes tokens |
| Lex/layout → parse | layout tokens are ordered and balanced; every token has one source span |
| Parse → AST | the lossless tree is total over recovered input; every canonical node points back to syntax and an origin |
| AST → names | definition and scope keys are deterministic; lookup never depends on file traversal order |
| Names → types | public signatures have no unresolved or inferred-only boundary types; protocol selection is coherent |
| Types → ownership | places are typed and initialization state is explicit; no move or borrow is invented by recovery |
| Ownership → effects | destruction, region escape, allocator provenance, and task transfer are explicit before summaries are emitted |
| Effects → elaboration | canonical form preserves all source-visible cost, error, ownership, and origin facts |
| Elaboration → backend | the adapter either preserves each required fact or rejects the target; it may not silently weaken a guarantee |

## Diagnostics

A diagnostic record contains:

- stable code and severity;
- primary Kero span and origin;
- ordered related spans with semantic roles;
- structured arguments separate from localized prose;
- zero or more machine-applicable, maybe-applicable, or explanatory fixes;
- parent diagnostic for an intentional cascade;
- pass and invariant that produced it.

The compiler sorts diagnostics according to `docs/conformance.md`. Mojo or MLIR
diagnostics are translated through origin maps; untranslated generated-source
locations are a backend integration failure, not user-facing output.

## Deterministic serialization

Versioned machine artifacts use canonical UTF-8 JSON in v0. This is an
inspectability choice, not a requirement that the compiler use JSON internally;
private caches may use a binary encoding only when they round-trip to the same
canonical form. Object keys are lexicographically sorted, arrays use the
declared semantic order, integers are decimal, floating values are represented
as exact strings when needed, paths are workspace-relative, and hashes are
lower-case hexadecimal. Timestamps, addresses, thread IDs, host features,
unordered map iteration, and environment values are forbidden.

Every facts or lowering artifact starts with an envelope equivalent to:

```json
{
  "schema": "kero.facts.v0",
  "edition": "0",
  "target": "declared-target-triple",
  "toolchain": "pinned-toolchain-key",
  "adapter": "backend-adapter-version",
  "sources": [{"key": "package/module", "sha256": "..."}],
  "facts": []
}
```

Dense arena IDs are not serialized as public identity. References use stable
keys (or a deterministic local table whose order is explicitly part of the
artifact), and every artifact declares its schema version. An incompatible
schema, edition, target, or adapter is a cache miss rather than an implicit
migration.

## General-program v0 KIR

The general-program v0 semantic convergence artifact is `kero.kir.v0`. It is a
typed control-flow graph with explicit values, places, ownership actions,
cleanup edges, effects, and source origins. It is deliberately not SSA: mutable
locals and borrow facts remain inspectable, and an MLIR adapter may lower the
same graph to target-specific SSA or another backend representation.

Every KIR function has a deterministic entry block and a finite ordered block
table. Each block has typed parameters, zero or more operations, and exactly
one terminator. Every value, place, operation, and terminator carries an
`OriginId`; all references resolve to the same compilation graph.

The v0 record families are:

| Record | Required content |
| :-- | :-- |
| `KModule` | stable module key, imports, visible definitions, capability declarations, origin |
| `KFunction` | `DefId`, typed parameters/result, locals, entry block, block table, effect summary, origin |
| `KBlock` | deterministic block ID, typed block parameters, ordered operations, one terminator, origin |
| `KValue` / `KPlace` | type, storage/ownership state, defining operation or local, origin |
| `KOperation` | closed v0 opcode, result IDs, operand IDs, explicit type/ownership facts, origin |
| `KTerminator` | `jump`, `branch`, `switch`, `return`, or `trap`, with typed successor arguments and origin |

The initial opcode family is intentionally small:

- values and data: `const`, `copy`, `move`, aggregate construction, field and
  index read/write, and checked bounds operations;
- calls and dependencies: resolved direct calls, monomorphized static-protocol
  calls, and explicit capability requirements;
- ownership and storage: `borrow_shared`, `borrow_mut`, `end_borrow`,
  `region_enter`, `region_exit`, `alloc`, and `drop`;
- control: `jump`, `branch`, `switch`, `return`, and `trap`.

`match` lowers to `switch` or a sequence of typed branches. `?` lowers to an
explicit discriminant test and an early `return` of `Err` or `None`; it is not
an exception edge. `break` and `continue` lower to ordinary jumps. `defer`,
`errdefer`, and deterministic destruction lower to explicit cleanup blocks and
`drop` operations on each applicable normal-return or error-return path. A
backend may not invent a clone, allocation, borrow, or destructor edge that is
absent from KIR. Traps preserve the language's trap contract and do not acquire
an implicit cleanup guarantee.

KIR validation rejects:

1. undefined values, places, blocks, definitions, or protocol witnesses;
2. type or ownership mismatches at an operation, block argument, or return;
3. a missing or multiple block terminator;
4. an implicit move, copy, allocation, capability, or cleanup edge;
5. a borrowed value whose permitted anchor or region is absent or ambiguous;
6. a capability requirement not represented in the function effect summary; or
7. a missing source origin for a user-observable operation or diagnostic.

The seed frontend and future generated frontend must emit byte-equivalent
canonical KIR for equivalent source and compilation inputs, after only the
documented metadata normalization. The interpreter and native adapter consume
that KIR; parity compares values, diagnostics, exit status, origin mapping,
and the canonical KIR digest. A KIR artifact is a versioned compiler artifact,
not a stable package ABI.

The current executable subset covers scalar constants and arithmetic plus a
three-block `if integer > integer` control-flow shape with direct integer
returns. One preceding direct literal `let`/`var` binding may supply a
condition operand; source resolution lowers that name to the same KIR value
representation used by the interpreter and native adapter. A bounded nested
shape now carries an outer and inner `if integer > integer` through five KIR
blocks, preserving each branch origin and native `cf.cond_br` edge. It also
covers a bounded two-function direct call: one `I32` parameter, one integer
argument, and one `I32` result. The function table, `param`, and `call`
operations are validated before execution or native lowering. It validates
block and result IDs, branch targets, comparison values, call targets, and
bounded execution, then lowers the same KIR to MLIR `cf`, `arith`, and
`func.call` operations.
It also covers one- and two-value loop-carried `I32` block arguments with a
positive-step `while` condition over non-negative integer literals, bounded by
the interpreter step limit and explicit native backedge arguments. The
two-value form carries an index and accumulator through the same canonical CFG.
The first typed-failure form represents `Result[I32,I32]` as an explicit tag and
payload pair: `result_ok`/`result_err`, `result_tag`, `result_value`, and
`result_error` operations make `?` propagation a checked branch with a normal
error return, and native MLIR lowers the pair to `(i32, i1)`. One bounded owned
collection may be accessed, mutated, and dropped on both sides of an acyclic
integer branch; path-sensitive validation proves exactly one drop on every
reachable return path. The same ownership proof covers the existing Result
success/error successors. A bounded top-level source schedule
with one `defer collection.drop()` and the fixed non-fallible
`errdefer rollback()` action now
lowers to path-local `drop`/`cleanup` operations, with LIFO ordering preserved
in the interpreter and native call markers for the action. General local
values, overloads, closures, collection loops or joins, multiple allocations,
computed conditions, arbitrary cleanup calls or scopes, error conversion,
general result calls, and `Optional` composition remain later KIR slices.

## Minimal Kero backend-preservation boundary

KIR is the semantic boundary; the following operations are the only additional
adapter operations needed when a selected Mojo/MLIR representation cannot
preserve a Kero contract directly. Adapters may map each operation to native
operations or metadata; the names and invariants are the stable Kero side of
the interface.

| Operation | Meaning | Required preservation |
| :-- | :-- | :-- |
| `origin.anchor` | attach a Kero origin chain to a generated operation/value | diagnostics and debug locations resolve to Kero spans |
| `region.enter` / `region.exit` | establish and close lexical storage/borrow scope | nesting, escape result, allocator provenance, and cleanup order |
| `drop` | perform a specific deterministic destruction edge | exactly-once execution on every normal and error exit |
| `effect.require` | record a caller obligation such as allocation, suspension, or unsafe use | summaries and `@no_alloc`/capability checks cannot be weakened |
| `task.transfer` / `task.join` | transfer affine captures and join a structured task | `Send`/`Sync`, cancellation provenance, and join-before-scope-exit |
| `channel.commit` | mark the ownership handoff point of a channel send/receive | pre-commit cancellation returns ownership; post-commit cancellation does not |
| `foreign.call` | invoke an opaque ABI boundary with its declared contract | layout, access/no-capture promises, no-unwind behavior, and origin |

These operations are assertions and semantic boundaries, not permission to
smuggle unsupported behavior through a backend. A target that cannot preserve
one must produce a backend diagnostic naming the lost invariant.

## Inspectability

The frontend preserves deterministic token, tree, elaboration, semantic-fact,
KIR, and lowering views for compiler tests. These are internal test artifacts,
not promised v0 CLI commands or permanent public serialization formats.

User-facing tooling consumes stable source-mapped diagnostics through the
ordinary checker, JSON message output, and LSP. Advanced investigation should
prefer conventional emitted KIR/MLIR/LLVM IR or assembly and standard backend
profilers once those emission paths are supported. Human diagnostics are never
scraped as a machine interface.

## Mojo integration choices left open

The opened-compiler gate decides, with probes rather than preference:

- whether Kero uses or bypasses Mojo's parser infrastructure;
- which Kero types map directly to Mojo types;
- whether Kero facts attach as compiler attributes, a small dialect, side
  tables, or a combination;
- whether the boundary is an in-process API, package, plugin, generated source,
  serialized compiler IR, or child process;
- which Mojo runtime and libraries implement optional Kero platform APIs;
- how incremental caches and source origins cross the boundary.

The decision must not change Kero source semantics or the conformance corpus.
If no stable direct API exists, generated Mojo plus machine diagnostics is the
fallback while the same Kero-owned facts remain inspectable.

## Self-hosting constraints

The semantic boundary is expressible using Kero's committed v0 features. The
seed compiler may be written in Mojo, but no pass may require a Mojo-only
language feature without a specified Kero replacement. Self-hosting begins only
after Kero supports the compiler's own source, collections, diagnostics, file
IO, and deterministic build graph.

Stage-2/stage-3 comparison, archived seed inputs, and direct-MLIR independence
follow `docs/conformance.md`. Self-hosting is not complete merely because the
compiler source parses as Kero.

The `kero.selfhost.v0` ledger makes that distinction executable before a Kero
compiler exists. It rejects unpinned provenance, missing compiler stdlib
surfaces, non-Kero pass paths, reordered pass boundaries, and any pass that
does not preserve IDs, diagnostics, or origins. A valid ledger proves coverage
of the planned port, not stage-2/stage-3 bootstrap.
