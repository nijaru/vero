# Contract review against the corpus

This page owns comparative findings and their limits: what external models
demonstrate, what challenges a Vero choice, and what the evidence cannot falsify.
It does not adopt Vero semantics or rank languages. Per-language source, versions,
routes and failures stay in the [reference map](README.md#select-reference-models)
and each project's README; [roadmap](../docs/roadmap.md#open-design-evaluations) owns
unsettled Vero evaluations.

Evidence behind the matrices: 45 shared CLI cases per full port, each project's
focused controls and intended rejections, and the focused kernels. This comparative
route does not execute Vero; the manual Rust lowerings model individual operations,
not Vero syntax, reservation checking or native lowering. The separately labeled
syntax review below uses primary documentation, not new execution or measurement.

## Models

Two readings of the same implementations, split so the cells stay readable.

| Implementation | Owner and alias model | Static view invalidation | Cleanup |
|---|---|---|---|
| Rust | unique owner, lifetimes | yes | lexical `Drop` |
| C++23 | move-only + `shared_ptr` | dynamic generation | RAII destructors |
| Swift | noncopyable + ARC/COW | dynamic generation | ARC `deinit` |
| Mojo | origins, movable, RC | partial: origins block some moves, backing not frozen | `__deinit__`, RC |
| OCaml | GC | no | explicit release + GC |
| Haskell | GC + `IORef` | no | `bracket`/`finally` |
| Go | GC, all values copyable | no | GC + `defer` |
| Odin | manual, no affinity | runtime asserts | `defer` |
| Zig | manual, no affinity | ReleaseSafe assert checks | `defer`/`errdefer` |
| ATS | linear | linear use-once | explicit destroy (stored rows not freed) |
| Koka | RC + effect types | no | scoped `on-exit` |
| Pony | capabilities, actor-local | caps; raw aliases not revoked | tracing GC |
| Roc | persistent values | no (old snapshots stay valid) | no explicit release; runtime reclaims |
| Gleam | BEAM immutable + ETS | no | explicit release |
| Elixir | BEAM immutable + ETS | no | `try/after` |
| Bend 2 | affine `Type`, reusable `Data`, no references | no | match frees node; no hook |
| Granule | linear fields + graded modalities | no | interpreter/GC |
| Linear Haskell | linear arrows, GC | no | GC; no destructor |
| Hylo | scoped projection | yes (scoped `yield`) | scoped projection |
| Austral | linear | linear use-once | explicit destroy |
| Valen | owned | owned | explicit `release` |

| Implementation | Generic refused owner | Retained selected item | Callable receiver |
|---|---|---|---|
| Rust | yes | stable **no**, Polonius yes | closures, no nominal callable |
| C++23 | yes | yes | concepts, `bind_front` |
| Swift | yes | yes | closures, method capture |
| Mojo | yes | yes (owned/moved) | nominal traits |
| OCaml | yes | yes | functors, closures |
| Haskell | yes | yes | typeclasses |
| Go | yes | yes | method values |
| Odin | yes | yes | procedure callbacks |
| Zig | yes | yes | structural generics |
| ATS | yes | yes | templates |
| Koka | yes | yes | effect-polymorphic callbacks |
| Pony | yes | yes | closures; method call inside |
| Roc | yes | yes | closures |
| Gleam | yes | yes | function dictionaries |
| Elixir | yes | yes | callbacks |
| Bend 2 | yes (kind-generic) | yes (ownership transfer) | none (no traits) |
| Granule | yes | yes | ordinary functions |
| Linear Haskell | yes | yes | ordinary functions |
| Hylo | frontend-only | kernel-level | trait `given` with `self` access |
| Austral | per-universe; unified carrier rejected | kernel only | none observed |
| Valen | yes | kernel only | none observed |

Clean is not a matrix row: its snippet is a source-only note and no uniqueness
annotation was compiled.

## Contracts the corpus supports

- **Duplicability and affine transfer.** Copyable values are owned too. The full ports
  and focused affine kernels distinguish independent owning duplication from affine
  transfer (Rust `Copy`, Mojo `Copyable`, Swift `~Copyable`,
  C++ deleted copy, ATS linear, Bend `Data`/`Type`). The 45-case CLI observations
  belong to full ports; Bend 2 supplies a focused selection/refusal kernel, not that
  full route. Its reuse marking plus single-owner values work without borrowing,
  but the copy costs are not equivalent: reusable Bend heap data can be reference
  counted, whereas Vero's structural Copy promise has no user copy hook.
- **Returning the actual refused owner.** All ports return the supplied value or
  handle from a bounded store, including GC languages and Bend's kind-generic
  `Result`. In by-value models the return is a copy of the same value or handle, so
  identity is observable for pointer-shaped resources but exclusivity is not
  implied. Preserving refused identity does not require affinity; these programs
  establish a library dataflow obligation, not identical duplication costs or native
  allocator-refusal contracts. The local
  [Rust processor](rust/src/processing.rs) borrows source and target, leaving their
  progress/prefix caller-owned; [OCaml's mutable store](ocaml/store.ml) likewise keeps
  its accepted prefix in place, without static affinity or typed allocator refusal.
  Vero's [collection continuation](../docs/specimens/row-store/README.md#fallible-collection-and-continuation)
  instead deliberately hands ownership to the existing fold and returns prefix,
  actual failed item and tail together. It needs no new standard collect protocol;
  a borrowed loop remains a simpler alternative when ownership stays with the caller.
- **Candidate escape is a recovery policy.** The local
  [Rust Source](rust/src/source.rs) ties each frame family to its current borrow.
  [OCaml's selector](ocaml/pipeline.ml) explicitly disarms release on accepted-item
  transfer, whereas its scoped fold and [Koka's process-item](koka/process.kk) release
  the candidate on exit. A scoped/terminal handler remains simpler when nothing must
  escape. Vero's [lending collection](../docs/specimens/streaming-pipeline/README.md#collection-recovery-policy)
  chooses another application policy: parse/copy errors retain the candidate, but
  insertion sees only an independent owned row. Its actual E, not a fictitious
  source-plus-frame bundle, determines recovery after insertion failure. These source
  comparisons do not execute that new Vero route or qualify native allocator refusal.
- **Progress separate from failure.** Go's `(n, err)`, Zig's tagged progress, Odin's
  progress record, Rust's error-prefix accumulation and Roc's threaded state all
  independently arrive at "never lose an accepted prefix; never count old pending
  bytes as new acceptance". The guarantee is at the writer layer: several ports drop
  the count when wrapping a terminal pipeline error, which is safe only because that
  error ends the operation. This is strong, repeated evidence for keeping progress
  in ordinary library data rather than a language transaction effect.
- **Extracted helpers and named callbacks.** Go method values, Swift method
  references, Haskell typeclasses + `IORef`, Mojo named traits, and Koka effects all
  process items through extracted helpers without copying payloads. The corpus
  repeatedly rejects the idea that a scoped consumer is the only way to keep view
  safety: OCaml, Go, Zig, C++, ATS and Haskell all return items and document the
  guarantee they lack.
- **Argument preparation.** Rust's implicit reborrowing reduces edits when forwarding
  references or extracting helpers; that is a convention/composition trade-off, not
  only a character-count difference. This corpus does not compare a Vero reborrowing
  alternative under the same reservation contract. Automatic reborrowing of an
  existing reference and borrowing an owner are separate policies; neither inherently
  requires giving up direct-call reservations. Vero selects
  [bounded shared-input borrowing and target bindings](../docs/core-design.md#reference-inspection),
  while matching exclusive descriptors still transfer unless explicitly reborrowed.
  The [iterator source](../docs/specimens/stdlib/iteration/lib.vro) now shares the same
  target through direct, pointer, generic and pipe inputs without repeated ref/deref
  plumbing. Descriptor transport and metadata replacement remain distinct. This is
  a source-contract refinement, not measured runtime or authoring improvement and
  not compiler qualification; shorter spelling does not erase access or lifetime
  obligations.
- **Linearity is not borrowing.** Bend 2, Granule and Linear Haskell execute
  selection/refusal with single-owner values and no reference type. Inspection
  consumes or rebuilds values; retained views, lease invalidation, in-place recovery
  and borrowed Drop are absent by construction. Bend's explicit kind quantities
  and helper definitions for local matches expose the cost of no traits or inference
  in that kernel. ATS instead retains borrowing helpers and same-allocation recovery;
  Valen's owned kernel leaves borrowed routes unqualified. These are different
  contracts, not one reference-free ownership model.
- **Static view invalidation is a separate axis.** C++/Swift generation checks,
  Mojo origins and Hylo scoped projections preserve or reject views by different
  mechanisms. Noncopyable ownership plus runtime generation does not yield Vero's
  static backing guarantee, and Vero's loans do not supply their runtime reuse or
  reclaim-on-drop policies.
- **Storage reclamation and resource completion differ.** OCaml, Haskell, Go,
  Gleam, Elixir, Pony, Roc and Koka localize cleanup through scopes, defer, try/after
  or effects; those APIs supply contracts beyond storage reclamation. Lean's RC
  closes file handles when the last reference disappears, including escaped
  references, rather than promising Vero's lexical Drop order. Immutable storage
  (Gleam, Elixir, Roc) returns replacements instead of recovering an owner in place;
  Swift COW permits escaping slices and can move mutation cost later.

## Contracts the corpus cannot falsify

- **No-data results and empty tuples.** Primary-source review on 2026-11-11:
  [Rust's unit type](https://doc.rust-lang.org/std/primitive.unit.html) uses `()`
  and makes an omitted function result that fixed type;
  [Swift's type reference](https://github.com/swiftlang/swift-book/blob/main/TSPL.docc/ReferenceManual/Types.md#tuple-type)
  identifies Void with the empty tuple, distinguishing a single Void argument
  from no arguments; [Zig 0.15.2](https://ziglang.org/documentation/0.15.2/#void)
  gives ordinary void a zero-byte size, distinct from opaque and noreturn.
  These are viable countermodels, not measured Vero usability results. The
  [Vero contract](../docs/core-design.md#1-scope-and-source-conventions) uses the named
  spelling `void` and structural `()` for one type, with fixed no-data result
  omission outside trait implementations. Naming distinguishes roles in
  `Result[void,E]` and `fnptr(void) -> void`; tuple notation preserves structural
  composition without a special case for arity zero. An empty-tuple-only surface
  needs less vocabulary but makes these interfaces more punctuation-heavy.
  Keeping both does not require conversion, a second runtime type, or legacy
  Unit/unit keyword aliases. Formatting preserves the written choice. This is
  source/contract reasoning, not new execution or an authoring-superiority claim.
- **Uniform READY acquisition.** The ports do not exercise Vero's single readiness
  rule across all acquisition forms. Rust's check-once generic bodies provide
  precedent for preserving symbolic transfer under specialization, not qualification
  of Vero's complete acquisition boundary. Bend's explicit reuse binders offer a
  different authoring trade-off.
- **Borrowed-resource destruction.** The ports and manual lowerings do not qualify
  Vero's transferred-loan contract. Rust Cell-based ordering controls are not the
  same evidence as publishing a ready resource through an exclusive reference.
  Vero's [current conformance](../docs/conformance.md#coverage-and-evidence-navigation)
  owns the bounded source/native qualification, including the current-syntax
  Result-based generic Pool/Lease path. That does not execute the Option design
  specimen or establish the wider interface-only DATA and repeated publication
  boundary. Grounded finite vacant outputs are qualified separately; source-less
  recursive proof cycles remain restricted. Neither external execution nor generic hook instantiation
  establishes support beyond the qualified subset.
- **Implementation method contracts.** The local Haskell Message/Frame instance
  and Lean Selector/Threshold instance bind method arguments without restating
  their declared types; the Rust lease Drop implementation restates its receiver.
  [Haskell 2010 §4.3.2](https://www.haskell.org/onlinereport/haskell2010/haskellch4.html#x10-770004.3.2)
  excludes instance signatures already given by the class;
  [Lean instance fields](https://lean-lang.org/doc/reference/latest/Type-Classes/Instance-Declarations/)
  have their class-field types, while
  [Rust associated functions](https://doc.rust-lang.org/reference/items/associated-items.html#associated-functions-and-methods)
  repeat conforming signatures. Vero selects contextual completion from a unique
  trait requirement, retaining optional annotations for ownership visibility,
  method-binder names and explicit opaque output refinements. Full headers provide
  a useful edit-time conformance fence; all-or-nothing omission is simpler to read
  but couples one local type name/refinement to unrelated repetition. Selective
  completion needs contextual annotation checking with rigid method binders, not
  body specialization or a new runtime protocol. These are source/contract comparisons, not new external execution or measured authoring wins;
  their GC/borrowing/resource models are not interchangeable.
- **Byte-value notation.** The local Rust parser uses fixed-u8 byte literals; the
  Go and Zig parsers use contextual quoted codepoints; the OCaml parser uses numeric
  byte codes. The primary contracts distinguish
  [Rust's fixed u8](https://doc.rust-lang.org/reference/expressions/literal-expr.html#byte-literal-expressions),
  [Go's untyped rune constants](https://go.dev/ref/spec#Constants), and
  [Zig 0.15.2's comptime_int codepoints](https://ziglang.org/documentation/0.15.2/#String-Literals-and-Unicode-Code-Point-Literals).
  Contextual notation composes across more integer widths, but a non-ASCII codepoint
  is not its UTF-8 bytes. Vero selects fixed-u8 `b'A'` for its existing byte parser
  and formatter, retaining explicit widening and numerical wider constants. Typed
  ASCII constants/helpers remain viable without new syntax, but named constants
  are not literal range patterns; `b"A"[0]` is not a bounded const expression.
  This source-level comparison supports visible encoding intent, not measured UX,
  Vero execution, or a need for Unicode character types or a general constant evaluator.
- **UTF-8 edits and resumable delivery.** Rust's
  [String::extend_from_within](https://doc.rust-lang.org/1.87.0/src/alloc/string.rs.html)
  checks old-range bounds and scalar boundaries before delegating to byte-vector
  growth. This is a real countermodel to requiring a copied substring when a range
  is genuinely output-derived. Vero's renderer still has its original document view,
  so source reuse removes that dependency instead. TextBuilder.try_append supports typed
  refusal and continuing validated-prefix inspection without a final validation scan.
  [Go 1.25's strings.Builder](https://github.com/golang/go/blob/go1.25.0/src/strings/builder.go)
  can expose an immutable string alias without scanning/copying; its writes accept
  arbitrary bytes, the retained backing relies on GC, and allocation is not a typed
  refusal. The local Swift record slices similarly retain COW backing rather than
  impose Vero's owner loan. Neither warrants silently retaining Vero prefix views
  across mutation or adding a checked self-range operation without an actual need.
  These are source/contract comparisons, not a measured speedup. The local
  Rust/Go/Swift writers all track byte slices, and
  [Go's Writer contract](https://github.com/golang/go/blob/go1.25.0/src/io/io.go#L90-L101)
  explicitly counts bytes, not scalars; it requires an error on a short write, unlike
  the corpus's short-OK ProgressWriter. These contracts support byte-level progress,
  not scalar-aligned retries. The [Vero text report](../docs/specimens/text-records/README.md#resumable-text-delivery)
  combines retained owned Text, an interior-scalar cursor and separate flush retry.
  The ASCII comparison workload does not execute that combined UTF-8 case or establish
  Vero checking, allocator refusal, or a formatting-performance ranking.
- **Direct-call reservation.** Rust rejects the free-call `&mut` case Vero accepts.
  There is no external support for the rule, only internal evidence (tests and the
  witness).
- **Descriptor-slot versus whole displacement.** The corpus does not isolate lending
  through a stored descriptor for its storage loan versus exporting a displaced
  descriptor's data origin. External lifetime mechanisms are not qualification of
  Vero's distinction.
- **Must-use and unused-value warnings.** The corpus does not establish the authoring
  quality of Vero's direct-marker/general-warning split. The accepted rule no longer
  propagates must-use through aggregate fields; acknowledgement proves neither
  resource completion nor successful cleanup.
- **Generic fallback arbitration.** [C++ function-template deduction](https://eel.is/c++draft/temp.deduct.general#5)
  uses defaults for undeduced parameters, a substantive countermodel to eager
  defaults. Vero now likewise infers local arguments before fallback, while keeping
  check-once bodies and no overload search. Rust's surrounding hole inference and
  Haskell's generic helpers offer other local/interface boundaries; Bend's tested
  helpers explicitly supply quantities/types. None qualifies Vero's joint competing-
  default arbitration, default-unlocked contextual cases or reference-operand staging.
- **Lexical Result recovery.** Zig's [catch/try contract](https://ziglang.org/documentation/master/#catch)
  and [processing source](zig/processing.zig) keep error-only recovery flat. Its error
  sets are not arbitrary affine payloads, and explicit defer is not Vero head cleanup.
  [OCaml's result binding/scoped fold](ocaml/pipeline.ml) and
  [Koka's result/effect-polymorphic callbacks](koka/process.kk) are coherent alternatives
  for sequencing and scoped release; their local routes do not qualify Vero borrowing.
  [Swift typed throws](https://github.com/swiftlang/swift-evolution/blob/main/proposals/0413-typed-throws.md)
  places the failure type on the callable instead of the returned value. Vero keeps
  ordinary Result and adds a lexical, match-head branch—not an effect handler or a
  proof that a returned resource is retryable. The
  [loader and completion callers](../docs/specimens/error-composition/README.md)
  establish a source-level reason to avoid eager owning capture, not execution,
  measured authoring superiority or a new native qualification. The
  [fallible text observer](../docs/specimens/text-records/README.md#fallible-observers-and-cleanup)
  likewise composes ordinary Result callbacks, wrapping actual E rather than routing
  closure failure to an outer lexical handler. OCaml's scoped fold explicitly binds
  the callback result; Koka separately forwards effect rows and scopes release with
  on-exit. Neither route requires Vero to infer error unions or treat failed preview
  bytes as a resumable report; this is a source-contract comparison only.
- **Anonymous factory outputs.** Rust's [trait return-position impl Trait](https://doc.rust-lang.org/reference/types/impl-trait.html#return-position-impl-trait-in-traits-and-trait-implementations)
  provides an anonymous associated result without mandatory boxing; the local Rust
  at_least factory exercises only free-function opacity. Swift's nominal Selection
  and OCaml's named abstract Source.item show useful explicit representations and
  result names, not evidence that every factory needs one. Vero's
  [trait factory witness](../docs/specimens/closures/README.md#trait-factories) removes
  anonymous-return naming ceremony while preserving named outputs for extra bounds
  and equations. The external sources do not qualify Vero's hidden identities,
  dependency/domain checks or stronger implementation-bound visibility.
- **Callable access declared once with `self`.** Rust cannot implement `Fn` on stable,
  so no port has a nominal callable protocol with declared receiver access.
- **Deterministic cleanup order.** All 15 CLI programs pass the shared observations
  with lexical `Drop`/RAII, ARC or RC destruction, `defer`, `try/after`, `bracket` or
  explicit `destroy`. The corpus establishes that the *API* shape survives without
  lexical destruction; it never produces an observation that requires
  reverse-declaration order or a hook before field cleanup.

## Syntax and authoring evidence

**Primary-source review, 2026-11-12/13; not an authoring or performance study.**
The [source map](README.md#syntax-and-authoring-sources) identifies editions, rolling
pages and local counterparts. These observations constrain comparisons; they do not
replace the [adopted Core contracts](../docs/core-design.md) or settle the remaining
[open evaluations](../docs/roadmap.md#open-design-evaluations).

- **Names and abstraction need not imply wrappers.** Rust use declarations preserve
  identity through re-exports; Haskell export lists/module exports and OCaml
  signatures, inclusion and local opens offer different facade boundaries. Rust's
  argument-position impl Trait is an anonymous generic parameter, not mandatory
  boxing. Its explicit generic-argument surface differs from a named parameter.
  These are viable ways to reduce repeated qualification or bounds, not proof that
  their complete module/coherence/inference rules should be imported into Vero.
- **Propagation notation and failure policy are separate.** Rust postfix ? and Zig
  prefix try permit ordinary expression sequencing under different carrier/type
  rules. Either placement can express Vero's selected owner transfer without an
  inherent runtime penalty. That does not settle the reading/writing benefit of
  supporting both, their operand grouping, or their interaction with catch. Swift's
  try, try? and try! are not synonym evidence: the latter forms change failure
  behavior. Elixir's with guidance warns that flattened else handling loses stage
  context and recommends normalizing failures at their source. Explicit error
  wrapping can carry useful recovery information rather than being mere verbosity.
- **Callback syntax must preserve its control boundary.** Gleam use makes the
  remaining block a callback; its guide warns against excessive use. Swift trailing
  closures and Ruby blocks reduce call ceremony, but Ruby lambda/proc distinctions
  show why return destination and arity still matter: a nonlambda proc can return
  from its defining method or fail after that context has ended. Vero instead keeps
  [explicit nested callbacks](../docs/specimens/closures/README.md#explicit-callback-boundaries),
  not a second flat remainder surface. This gives up that indentation reduction;
  neither choice alone supplies capture, lending or deterministic cleanup.
- **Capture construction and invocation are different choices.** Go method values
  evaluate and save their receiver at construction; the receiver's value/pointer
  type affects what is retained. A mutating closure body does not by itself decide
  whether a language should borrow external state or own a snapshot. Vero's
  [inferred invocation access](../docs/core-design.md#contextual-closures-and-captures)
  does not infer capture ownership. Compare source reuse, escaped state and cleanup
  when evaluating a different capture policy, not just the closure body.
- **Output convenience does not determine an I/O failure contract.** Rust println
  [panics on stdout write failure](https://doc.rust-lang.org/std/macro.println.html).
  Swift's [print implementation](https://github.com/swiftlang/swift/blob/main/stdlib/public/core/Print.swift)
  supplies a nonthrowing, newline-default convenience, but that file alone does not
  establish the underlying stdout failure policy. Neither source chooses Vero's
  policy or proves allocation-free generic formatting. Compare message authoring,
  exact bytes, error handling and external completion separately.

### Reference transparency and source clarity

**Primary-source review, 2026-11-15; no new compiler runs or performance study.**
Reference transparency, parameter acquisition, reference identity and destruction
are separate choices. Fewer dereference markers do not inherently weaken safety;
more markers do not establish predictable cost or correct retained borrowing.

| Model | Ordinary source behavior | Boundary relevant to Vero |
|---|---|---|
| [Rust coercions](https://doc.rust-lang.org/reference/type-coercions.html) | References remain values; selected coercion sites, dereference coercions and receiver adjustments reduce spelling. Free calls do not universally borrow an owned argument automatically. | This is bounded contextual adjustment, not universal target transparency. Preserve the difference between an ordinary generic value and an explicitly borrowed input. |
| [Zig 0.15.2 pointers](https://ziglang.org/documentation/0.15.2/#Pointers) | Pointer reads/writes can spell `ptr.*`; pointer member access supplies selected convenience. | Explicit pointer operations are a viable clarity policy, not evidence that repeated dereference syntax is necessary for safety. Zig does not supply Vero's static loan/destructor guarantees. |
| [C++ references](https://eel.is/c++draft/dcl.ref) | A reference names its target; a reference-returning call can itself be an assignment destination. | Direct references cannot be rebound, and references to references and arrays of references are forbidden; reference collapsing is a distinct template rule. This is not Vero's first-class descriptor model or static lifetime checking. |
| [Goose reference §10](https://aardappel.github.io/goose/docs/reference.html#10-references-and-optionals) | Reads, arithmetic, comparisons and by-value arguments use targets. `=` writes the target; `.=` binds or rebinds a reference; `.==` compares addresses. | Ordinary inferred bindings copy fixed-size targets, while non-fixed values follow different reference rules. References to references are absent. Adopt neither that size-based acquisition split nor its root restrictions merely to obtain transparent syntax. |
| [Mojo variables](https://mojolang.org/docs/manual/variables/), [ownership](https://mojolang.org/docs/manual/values/ownership/) and [origins](https://mojolang.org/docs/manual/values/lifetimes/) | Reference bindings name targets without repeated dereferencing. An ordinary variable initialized from a returned reference instead copies if implicitly copyable, otherwise diagnoses. Parameter conventions distinguish default immutable access, mutable access, ownership and origin-parametric access. | The binding/copy distinction is deliberate, not fully transparent reference values everywhere. Default borrowed parameters and user-defined copying are separate policies from Vero's owning T and positive Copy. The documentation index identifies this review's current manual as 1.2.0; installed 1.1.0 comparison results remain separately versioned. |
| [Swift SE-0377](https://github.com/swiftlang/swift-evolution/blob/main/proposals/0377-parameter-ownership-modifiers.md) | Borrowing, consuming and inout parameters give target-oriented bodies; the conventions are represented in function types. | Borrowing a noncopyable value does not permit ownership transfer. The proposal requires explicit copying from borrowing bindings; this is not Vero's ordinary Copy target acquisition or arbitrary stored reference values. |
| [Hylo bindings](https://docs.hylo-lang.org/language-tour/bindings) and [parameter conventions](https://docs.hylo-lang.org/language-tour/functions-and-methods#parameter-passing-conventions) | Scoped projections and let/inout/sink/set access support target-oriented code; mutation has an explicit marker and copying is normally explicit. | Scoped projection is not arbitrary retained reference storage, and last-use lifetimes differ from Vero's specified lexical owner cleanup. Borrow the distinction between access and ownership, not an unqualified claim of less syntax everywhere. |

#### Mojo's evolution is part of the comparison

The [October 2024 proposal](https://github.com/modular/modular/blob/main/Mojo/proposals/resyntaxing-arg-conventions-and-refs.md)
is historical evidence, not the current manual. It records earlier borrowed,
inout and owned conventions; proposes read/mut naming, simplifies inferred ref
arguments, and renames lifetime parameters to origins. It also distinguishes the
explicitly dereferenced safe-pointer type, renamed from Reference to Pointer,
from language-level references. Those are different facilities.

Local reference patterns were future work in that document: their stated purpose
included eliminating element dereference syntax in iteration. Current documentation
now describes target-oriented ref bindings. The proposal also discussed first-class
ref types as future work; its implemented status explicitly excludes future
directions, so it is not evidence that every proposed facility subsequently shipped.
Likewise its tentative take spelling is not the current ownership spelling var.
The evolution supports examining the complete model over time, not freezing an early
Mojo comparison or treating a renamed keyword as a new ownership architecture.

#### Vero's selected boundary

Vero selects borrowed target bindings plus bounded adjustment at independently
known shared-reference inputs. The [semantic owner](../docs/core-design.md#reference-inspection)
defines type-plan selection, inference, temporary lifetime and access checking.
An owned value can feed a declared shared input without repeating ref; a borrowed
target name supports ordinary target operations without repeated deref. Plain
reference-valued bindings still preserve descriptors. This is not adoption of
another language's parameter defaults, reference restrictions, copying hooks or
destruction policy, nor universal transparent target-value acquisition.

Transparent access does not alone settle ordinary value acquisition:

- **Target-value acquisition** makes a borrowed target name behave like other
  value names. A scalar snapshot can outlive its source loan; a Copy managed value
  instead retains backing, and a copied view still carries its original loans.
  Acquiring an affine target through a borrow must reject, not clone it. Reference
  transport and metadata replacement then need an explicit regular route. Otherwise
  simpler scalar code is purchased with accidental copying or awkward forwarding.
- **Reference-value acquisition** preserves reference type and identity through
  inferred bindings, value captures and generic helpers. It avoids an implicit
  target snapshot, but retaining an alias can prolong borrowing or backing storage;
  explicit target selection may still be needed for an independent value. Target
  mutation and descriptor replacement must not become ambiguous as convenience is
  added. Rust's ordinary reference bindings and move captures illustrate this side;
  its ordinary closure captures separately infer borrowing.

Neither policy makes a value copy a deep copy, proves it cheap, or makes an unknown
T reference-shaped during specialization. A reference-returning helper must compose
with its inline expression under the selected access rules. Bindings, call operands,
operators, captures and returned values need one specified adjustment policy, not
independent conveniences chosen after permission checking fails. The acquisition
choice is reference-value preservation for ordinary bindings, value captures and
generic identity, with target bindings for convenient target access. That keeps
generic forwarding and retained-reference costs visible rather than requiring a
reference-transport escape at every such use. A value input does not silently copy
through a reference: an int annotation or generic fallback is not a snapshot request.
A shared input may instead select a view under its independently exposed type;
this distinction applies equally to direct calls, function values and initializers.

For exclusive call borrowing, an explicit mut request has a narrower benefit than
memory safety: it exposes authority at the call site and makes an input-access
change visible during review. A signature-directed borrow can be equally statically
safe and requires fewer markers. Both require the same loan checks. Vero retains
explicit non-receiver exclusive borrow requests while revising routine target
access. Existing reference transport and implicit dot receivers remain distinct;
no mut marker is a claim of purity, absence of allocation or guaranteed mutation.
This is a readability/correctness trade-off for human and generated code, not a
measured agent-success or runtime-performance result.

The combined iterator/resource controls remain qualification obligations, not a new
benchmark: target mutation; binding a snapshot versus retaining an alias; generic
identity and helper extraction; capture acquisition; stored reference replacement;
and a predicate inspecting an exclusive-reference item without acquiring it.
Reference-returning calls must compose with both direct expressions and named
bindings under the same public input contract. The plan is selected by type before
access checking, preserving opaque and rigid generic inputs and ordinary owned T
without Copy. Broader transparent operators or implicit target snapshots remain
unchosen alternatives, not additional interpretations of this boundary.

Any selected shorthand must preserve actual shared clamping, parent suspension,
descriptor-storage leases and cleanup publication. Neither a marker nor its omission
proves a host/device transfer, a deep copy, a retain-free path or target eligibility.
Device address spaces, remote loads and asynchronous retention make those boundaries
more important, not a reason to require CPU-style pointer plumbing everywhere.

### Printing, defaults and callable contracts

Python's [print signature](https://docs.python.org/3/library/functions.html#print)
combines multiple values with separator/end/file/flush defaults. Its
[function defaults](https://docs.python.org/3/tutorial/controlflow.html#default-argument-values)
are evaluated once at definition, including mutable defaults: familiar call syntax
does not imply that evaluation policy is desirable for affine resources.
[Kotlin's call rules](https://kotlinlang.org/spec/expressions.html#function-calls-and-property-access)
provide the contrasting explicit-operand written order followed by default evaluation.
Vero's selected invocation-time policy belongs to Core, not an inferred Python rule.

Swift's [print source](https://github.com/swiftlang/swift/blob/main/stdlib/public/core/Print.swift)
uses Any variadics and separator/terminator defaults; its
[typed pack proposal](https://github.com/swiftlang/swift-evolution/blob/main/proposals/0393-parameter-packs.md)
and [pack iteration](https://github.com/swiftlang/swift-evolution/blob/main/proposals/0408-pack-iteration.md)
show a different mechanism retaining element types. Neither observation proves
Vero's proposed static expansion allocation-free. Node's
[console documentation](https://github.com/nodejs/node/blob/main/doc/api/console.md)
documents ignoreErrors=true and platform/stream-dependent behavior; easy syntax is
not evidence for adopting error suppression.

Python [f-strings](https://docs.python.org/3/reference/lexical_analysis.html#formatted-string-literals)
provide familiar expression interpolation, distinct from a deferred borrowed plan.
Its [exit documentation](https://docs.python.org/3/library/sys.html#sys.exit)
identifies buffered cleanup failure as an exit-status failure. That motivates checking
late output errors, not adopting Python's numeric status or proving a Vero runtime.

[C++ defaults](https://eel.is/c++draft/dcl.fct.default) are not part of ordinary
function-pointer types. [Rust function items](https://doc.rust-lang.org/reference/types/function-item.html)
identify selected generic arguments. These are coherent countermodels, not requirements
that Vero discard defaults or binders when an ordinary helper becomes a value.
Naming/access and type identity are also distinct in
[C++ access control](https://eel.is/c++draft/class.access.general); this does not
justify exposing a private capability constructor. Vero must keep canonical
construction rights even when type identity is reachable through inference/aliases.

Polymorphic callable types do not alone settle default-family quantification.
Scala 3's [polymorphic functions](https://docs.scala-lang.org/scala3/reference/new-types/polymorphic-function-types.html)
retain type binders; its [dependent functions](https://docs.scala-lang.org/scala3/reference/new-types/dependent-function-types.html)
add result refinements. Neither page establishes retention of implementation-provided
default arguments. OCaml's [optional-argument types](https://ocaml.org/docs/labels)
retain omission and support forwarding, but default application interacts with
currying/partial application; that is not Vero's affine heterogeneous callback model.
C++ also forbids potentially evaluated use of another parameter in a default argument,
so directly lifting Vero's owned-threshold initializer is not a faithful C++ control.

Rust's [anonymous associated return types](https://doc.rust-lang.org/reference/types/impl-trait.html#return-position-impl-trait-in-traits-and-trait-implementations)
are a narrower representation countermodel. The [focused native control](rust/README.md#anonymous-result-family-control)
uses a generic factory with an owned, non-Clone threshold and nonstatic borrowed log,
preserves repeated applied identity and checks capture cleanup. Returning the closure
as an arbitrary caller-selected F rejects. This supports distinguishing a stable
provider family from universal choice, not adopting general higher-kinded source
syntax or qualifying Vero's dependent-result interfaces. The control has no value
defaults and measures no allocation or editing cost.

These reference facilities do not execute or qualify Vero defaults, the guarded
checker, interleaved default cleanup, UTF-8 Display or native output shutdown. Required outcomes remain in
[design witnesses](../docs/design-witnesses.md#default-preparation-callable-shapes-and-everyday-output).
No whole-language soundness or measured authoring/optimization conclusion follows.

### Naming provider results

Rust's [return-type notation RFC](https://rust-lang.github.io/rfcs/3654-return-type-notation.html)
shows downstream bounds on anonymous method results without naming environments.
Its accepted scope is bounds/where clauses and direct `impl Trait`/async results;
field types, ordinary `u32` outputs and nested `Option<impl Trait>` are not covered by
that scope. Method lifetimes become higher-ranked bounds; type/const higher-rank
support is prospective in the RFC. The [unstable book](https://doc.rust-lang.org/stable/unstable-book/language-features/return-type-notation.html)
still lists `return_type_notation` as unstable at the 2026-11-13 source review.
An accepted RFC is not stabilization or evidence that Saved[C,T] can use that
notation as a field type today.

C++ [decltype](https://eel.is/c++draft/dcl.type.decltype) supplies the broader
unevaluated-type countermodel: a queried prvalue need not have result storage or
run a destructor. The [native result-projection control](cpp/README.md#result-projection-control)
uses an applied std::invoke_result_t alias to store an anonymous callback in
Saved<C,T>, require copy construction only for a scalar capture, distinguish two
literal identities and destroy an actual noncopyable owned payload once. Naming
the types executes no producer. C++ auto-return deduction may instantiate a template
body, however; this is not Vero's checked-once public-scheme rule. The control has
no value defaults or static origin system, allocates its payload explicitly and
establishes no Vero identity-uniformity, opacity or allocation guarantee.

The current C++ draft's [reflection queries](https://eel.is/c++draft/meta.reflection.queries)
separately provide parameters_of, parameter type_of, return_type_of and
default-presence queries. parameters_of requires a function or function type;
this does not infer an unknown template specialization from a dependent default.
It is a source-level countermodel for signature metadata, not Vero's public-label,
privacy or checked-once inference contract. The 2026-11-13 draft review is not a
compiler-availability claim; the C++23 native control does not exercise reflection.

Swift's [opaque-type guide](https://github.com/swiftlang/swift-book/blob/main/TSPL.docc/LanguageGuide/OpaqueTypes.md)
distinguishes stable opaque identity from boxed any and permits a generic underlying
return type while requiring producing paths to agree. That guide establishes
identity/representation abstraction, not the field-type projection or conditional
Copy contract needed here; it is not evidence of Vero's affinity rules.
TypeScript's [ReturnType examples](https://www.typescriptlang.org/docs/handbook/utility-types.html#returntypetype)
provide a different warning: extracting from `<T>() => T` yields `unknown`, and an
overloaded function uses its last signature, not an argument-selected application.
Its [Parameters examples](https://www.typescriptlang.org/docs/handbook/utility-types.html#parameterstype)
also extract `[arg: unknown]` from `<T>(arg: T) => T`. Raw parameter or return
extraction need not preserve the applied relationship a generic cache needs.
These are documentation comparisons, not local TypeScript execution or affine
ownership evidence.
GHC's [type-family guide](https://ghc.gitlab.haskell.org/ghc/doc/users_guide/exts/type_families.html)
provides the broader named type-function alternative, including normalization
restrictions and possible divergence when those checks are relaxed. Those facilities
are not all needed to name an existing checked invocation result.

For the complete Vero factory/default programs, named associated outputs remain a
useful API choice. An ordinary generic F already supports storage and downstream
bounds when the API carries that F. Projection instead lets an alias, field or
result name the provider's selected type without threading another F through its
interface; it is not a prerequisite for every generic callback container. General
typeof could also work, but type-only fields need hypothetical typed operands and explicit receiver relationships; it still needs
canonical public selection and opacity rules. The applied signature projection
avoids those runtime-expression questions for this use case. Its explicit type[T]
witness requires public identity uniformity: absence of a receiver loan alone cannot
prove equality of origin-indexed opaque identities.
The [cache](../docs/specimens/numeric-report/application/cache.vro) exposes the
limit of result projection: an unchanged void installer with a type-selecting
inline default has no result carrying that default's type. Vero chooses a named
producer and ordinary applied result family instead of parameter/default metadata.
Its declaration-only value defaults cannot select an omitted F or publish an
omission equation. This is a real API restructure, not a lossless way to name the
old inline default.

PolicyCache stores Selection[C,T], its producer C and policy P. install constructs
a selection before calling full-arity install_with; the supplied path accepts that
same family directly and has no unused minimum owner. Replacement destroys the
old selection before the checkpoint, and field cleanup ends the installed selection
before its producer and policy. Removing the unused minimum deliberately changes
construction/destruction and policy-call counts; the [application expectations](../docs/specimens/numeric-report/application/README.md)
record those changes rather than claiming equivalence with the old installer.

Fixed-T storage/forwarding uses MakeCall[T], not a universal producer requirement.
The generic drive_maker separately requires a public family across scalar and affine
T. A scalar result's Copy promise belongs to CopyPreservingMaker's guarded output
bound, not to C itself; the affine result need not be Copy. An opaque producer must
publish this conditional guarantee rather than leak a private property. A fresh
receiver origin is excluded from SnapshotMaker's result identity, while actual
captured data dependencies remain checked. Named producers supply that family
without arbitrary implementation search or new default reflection.

### Factory identity and conditional properties

The integrated [factory/cache source](../docs/specimens/numeric-report/application/cache.vro)
compares an exact named producer and an actual opaque producer through the same
driver. A callback must survive its local maker while retaining a borrowed affine
threshold, and a scalar callback must remain copyable when its public contract
promises that fact. Replacement destroys the actual old callback and retains the
new callback through a checkpoint; there is no unused supplied minimum. These
requirements distinguish family identity and cleanup from merely matching function
signatures or shortening their spelling.

For opaque identity, Rust's [precise-capture reference](https://doc.rust-lang.org/reference/types/impl-trait.html#precise-capturing)
and [RFC 3617](https://rust-lang.github.io/rfcs/3617-precise-capturing.html) distinguish
hidden-type dependencies from outlives requirements. Phantom parameters count even
without stored references. The current Reference still requires all in-scope type
and const parameters, including trait context; it does not establish full selective
Vero indexing. Swift's [SE-0244 uniqueness rule](https://github.com/swiftlang/swift-evolution/blob/main/proposals/0244-opaque-result-types.md#uniqueness-of-opaque-result-types)
supplies the coherent all-generic-arguments alternative.

Vero selects explicit dependency indexing: an opaque[T] method result is independent
of an unlisted receiver origin, while the whole hidden scheme must respect that
promise. The prior all-arguments identity could instead retain H[a,T] and publish a
separate uniformity equation with a common representative. That separates capture
and equality controls, but makes this producer state its intended independence
twice. Precise dependencies make the existing boundary do useful equality work.
The cost is a stricter whole-scheme check and listing both the origin and referent
type for a generic borrowed capture; canonical Self context grants no hidden-use
permission. Full application domains and actual loans remain separate from identity.

For conditional properties, an exact nominal Copy predicate is a strong simple
alternative when publishing representation identity is acceptable. Opacity cannot
silently inherit private Copy, and unconditional opaque Copy would exclude affine
thresholds. Vero therefore uses an explicit guarded public bound, shared with
ordinary type/witness bounds rather than an opaque-specific flag. GHC's
[quantified constraints](https://ghc.gitlab.haskell.org/ghc/doc/users_guide/exts/quantified_constraints.html)
illustrate public conditional evidence and its overlap/termination costs; they are
not evidence of Vero Copy or destruction semantics. The selected finite positive
guards introduce no new binders or negative reasoning. They still add proof and
diagnostic work that must be qualified, not declared free.

For the unknown input family, Rust's [associated-family rules](https://doc.rust-lang.org/reference/items/associated-items.html#associated-types)
and GHC's type families supply the strongest broader named alternative. A named
Keep[T] can be clearer when multiple real operations share that concept. A
parameterized InstallAt[T] trait can instead carry an ordinary associated Keep,
with a quantified requirement over T. Neither alone automatically forms the family
for an unchanged generic function or anonymous literal. Requiring per-provider
implementations merely moves the authoring burden. Structural named-family
matching can avoid it, but needs the same independently grounded witness formation
plus rules distinguishing structural contracts from ordinary nominal traits.
The selected producer's public call signature grounds its result family for this
one-operation program; broader named families remain revisable when they eliminate
concrete multi-operation friction.

Naming a producer does change the old void installer and gives up retroactive naming
of an inline default. That cost is accepted with the simpler fixed-shape default
model, not dismissed as equivalent syntax. It also makes construction a reusable
operation with its own declared ownership and result identity. Neither that result
family nor a named associated type provides a general executable omission-forwarding
decorator. Value defaults belong to direct declarations; complete callable interfaces
and ordinary wrappers do not copy or forward arbitrary initializer code.

These are source/contract comparisons, not measurements of authoring speed,
normalization cost, performance or whole-language soundness.

### Import spelling, scope and file splitting

The word import is common to Python, Go, Swift, Kotlin, Java, JavaScript/TypeScript,
Haskell and Gleam. Rust uses use, C# using, OCaml/F# open, and Zig @import. Spelling
alone predicts neither loading effects nor privacy. Vero's choice and grammar belong
to [Core](../docs/core-design.md#declarations-modules-and-lookup).

[Rust use declarations](https://doc.rust-lang.org/reference/items/use-declarations.html)
show canonical aliases, grouped paths, explicit re-exports and wildcard precedence.
[Gleam modules](https://tour.gleam.run/basics/modules/) and
[unqualified imports](https://tour.gleam.run/basics/unqualified-imports/) recommend
qualified module calls as a readable default while permitting selected names.
[OCaml module examples](https://ocaml.org/manual/5.4/moduleexamples.html) demonstrate
open-induced shadowing, local opens and include; opening everything is not cost-free
name lookup. [C# using](https://learn.microsoft.com/en-us/dotnet/csharp/language-reference/keywords/using-directive)
distinguishes file/global import scopes and also reuses the word for resource syntax.
[Elixir](https://hexdocs.pm/elixir/alias-require-and-import.html) distinguishes alias,
lexical import, macro require and use-driven code injection. None is evidence that
Vero needs import-time execution or several synonymous import keywords.

[Go organization](https://go.dev/doc/code) provides a same-directory package model;
Go's larger module concept is different. Rust's
[module model](https://doc.rust-lang.org/reference/items/modules.html) is a contrasting
explicit tree, not a prohibition on cross-file inherent implementations. Directory
privacy makes helper-file splitting stable but loses implicit one-file isolation.
The specimen migration preserves intentional old module boundaries as directories;
the report application demonstrates several files inside one module. This is source
organization evidence, not qualification of build discovery or package distribution.

## Effects, failure control and suspension

**Assessment: 2026-11-15; Result-first direction adopted.** Use ordinary recoverable
outcomes, concise explicit propagation and lexical returned-value recovery as the
whole-language baseline. Do not add a second normal throwing-function model or general public
effect rows from this assessment. Choosing Result does not automatically select
every Try/FromResidual conversion rule. The propagation protocol, temporary regions
and supported carriers must obey the same value, interface and cleanup contracts.
This is comparative rationale, not compiler qualification or a semantic owner;
[Core](../docs/core-design.md#11-errors-hosted-entry-and-io) owns the accepted
contract. Independent behavioral effects and resumable-control questions remain
in the [open evaluations](../docs/roadmap.md#open-design-evaluations).

The strongest case for effects is not shorter error punctuation. Effect-polymorphic
algorithms can forward independent failure channels without choosing their combined
carrier; resumptions can continue a recursive producer after a contextual request
without restarting it. Neither benefit follows from merely putting IO in a type.
For the existing loader, owned fold and completion policy, however, the actual
recovery data and cleanup boundaries remain necessary under all these models.

### Cohesive failure-model comparison

The reference languages do not converge on one error mechanism. Newer systems
languages often expose failure values, but typed raising and effect-oriented
languages provide serious countermodels. A language's age, popularity, native
backend or punctuation is not evidence that its error model wins.

| Reference | Relevant model and limitation |
|---|---|
| Rust, Zig, Go, Odin | Explicit failure values with different propagation, error-type and cleanup policies. Go/Odin-style progress plus error need not be an exclusive success/error sum. Zig's try/catch acts on error-union values. |
| Swift, Mojo | Typed failure channels with ordinary Result/data conversion. [Mojo's rolling nightly manual](https://mojolang.static.modular.com/nightly/docs/manual/errors/) documents one typed raises channel, Never and parametric propagation, lowered as alternate returns rather than traditional exception unwinding. This is documentation evidence, not a Vero ABI or performance measurement. |
| Goose | [The rolling tutorial](https://github.com/aardappel/goose/blob/master/docs/tutorial.md#12-errors-and-return--from) combines application-chosen return conventions with statically checked nonlocal return and library exceptions. Whole-program call-graph checking, nonescaping blocks, scope-reset storage and no destructors are material differences from Vero. |
| Bend 2, Lean | The pinned Bend library returns actual file owners alongside IO/Result outcomes. [Lean's EIO/Except model](https://lean-lang.org/doc/reference/latest/IO/Logical-Model/) combines typed carriers with structured control. Neither establishes native Vero costs or requires monadic surface syntax. |
| Roc, Gleam | Ordinary success/error values and composition. [Current Roc documentation](https://www.roc-lang.org/docs/main/langref/errors/) uses Try and structural tag-union errors; inferred union composition is a separate type-system benefit, not an automatic consequence of Result. |
| Koka, Effekt | Effect polymorphism and handlers address contextual operations and control abstraction beyond failure. Their contracts do not supply Vero's affine cleanup, suspended-loan or publication guarantees. |
| Haskell, OCaml, Elixir, C++ | Mixed models: result-like values coexist with exceptions or other control. Haskell IO exceptions, OCaml effects, Elixir supervision and C++ RAII are different resource/control contracts, not one vote for exceptions. |
| Pony | Statically checked partial calls require explicit call-site markers. Its payload-free error path alone cannot carry Vero's actual refused owner or completion state. |
| ATS, Austral, Hylo, Granule, Linear Haskell, Clean, Valen | Linear/unique/scoped models inform conservation and cleanup; narrower probes do not qualify an entire error system. [Austral](https://austral-lang.org/tutorial/errors) models recoverable conditions and allocation refusal as values, while contract violations abort. |
| Jai | The pinned public application exposes early-return constraints in particular transaction macros and separately registered crash cleanup. It is source evidence about those APIs, not a complete language failure contract. |
| Python, Ruby, JavaScript/TypeScript, Java, C#, Scala | Exception-based application code demonstrates convenient sequential control. These languages differ in checked effects, error typing and resource policy; familiarity does not establish Vero's required static contracts. |
| Futhark, Taichi, Triton/Gluon, Helion, Slang, StableHLO, JAX Pallas, CUDA/HIP, SYCL, OpenMP and HPC offload | Device legality, representation, synchronization and reporting boundaries remain explicit concerns. Neither a Result return nor raising syntax makes arbitrary host operations or owned payloads device-compatible. |

Mojo's choice should not be reduced to Python familiarity. Its
[vision](https://mojolang.static.modular.com/1.1.0/docs/vision/) explicitly combines
Python-family usability with native heterogeneous compute. Its error manual
specifies alternate-return lowering, optional typed errors and parametric raising.
Together these support familiar sequential control without requiring traditional
exception unwinding. This explains the fit with its documented goals; it is not a
historical Result-versus-raising decision record or evidence that familiarity
outweighed better alternatives. Typed failure contracts and error polymorphism are
not inherited from Python.

Hardware portability also has multiple layers. The primary
[StableHLO overview](https://openxla.org/stablehlo), checked 2026-11-15, describes
an operation-set boundary between ML frameworks and compilers, not universal
execution of arbitrary systems code. The current
[Pallas overview](https://docs.jax.dev/en/latest/pallas/index.html) documents shared
GPU/TPU kernel concepts with distinct hardware-specific APIs. These are concrete
countermodels to both a CPU-only core and a single universal per-thread dialect.
Vero should preserve common source contracts while evaluating target legality,
representation and specialized control separately; neither reference is a selected
backend or a performance-portability result for Vero.

Surface syntax does not settle the model. Zig-style try/catch operates on returned
error unions; Result-based recovery need not be limited to match or callback chains.
Likewise, typed raising need not imply erased errors, heap allocation or unwinding.
A scoped Result-producing block is a separate control-design option, not a reason
to introduce a second callable channel. It would need explicit propagation-target,
return, inference and temporary-cleanup rules before adoption. Error-type unions,
erasure, behavioral effects and resumptions remain separate choices under either
failure model.

The recommendation rests on the complete value model, not on preserving existing
APIs or minimizing feature count. Result uses the same ordinary return, variant,
layout, origin and ownership rules for immediate failure, stored outcomes, batch
validation, refused resources and deferred completion. One origin-indexed lender
item can itself carry an outcome; failure need not introduce a second indexed
call channel. Public function types retain one ordinary output schema. An API can
choose Option, Result or another progress record without separately classifying
which negative outcomes deserve automatic abortive control.

Typed raising is also coherent. Its strongest advantages include direct success
returns and uniform pure/fallible higher-order composition, including callbacks
whose ordinary output is itself Result data. A Result model pays for that distinction
with explicit lifting or separate adapters; it must not conceal the cost with
context-dependent output wrapping. Ordinary data calls plus per-operation propagation
and local handlers keep imperative code usable without forcing functional chaining.
General carrier support is a separate protocol decision, not justification for
implicit error conversions or arbitrary reflection.

Both models can carry arbitrary owned recovery state and lower to explicit branches.
Neither inherently requires heap boxing, native exception unwinding or rollback.
Result therefore has no intrinsic speed or safety victory. Nor does either solve
independent error-type composition by itself: nominal packaging, structural unions,
erasure and explicit mapping are distinct policies. General structural unions would
need a coherent ordinary-data design, not an error-only inference exception.

The adopted trade-off keeps recoverable outcomes ordinary values and makes
propagation convenient, while retaining defined traps for bugs and explicit API
policies for fatal allocation or output failure. It replaces the draft's typed
channel, not the existing ownership or cleanup obligations. A new Result-producing
block is not adopted with this choice. General resumable control remains a separate
question with stronger obligations, not an assumed destination. The
existing corpus and primary-source review support this recommendation; no new
execution or performance comparison is claimed.

### Separate guarantees and competing designs

| Strategy | Useful change | Cost or limitation in the existing programs |
|---|---|---|
| Result-based control | Ordinary stored errors and explicit actual-state recovery; no captured execution | Fallible traversals interpret a carrier; independent errors need explicit packaging/adaptation |
| Public effects without handlers | Modular restrictions such as no host IO, with callback-effect polymorphism | Must include implicit cleanup, defaults and indirect calls; does not make ordinary map stop on an Err |
| Typed abortive failures | A callable forwards its declared failure without wrapping ordinary success; row-based variants can forward independent channels | A single-E design still needs explicit error composition; crossed frames clean up, so local recovery must preserve actual owners |
| Scoped one-shot handlers | Contextual repair and push-to-pull control inversion without replaying completed work | Suspended loans, reentrant handlers, abandonment and frame storage need new contracts even without escape |
| General resumable handlers | Stored resumptions, backtracking and checkpointing | Duplicating captured affine ownership is not stack-byte copying; internal state restoration does not undo external IO |

Read-only access is not purity. Public behavioral bounds, available capabilities,
algebraic operations, and compiler-internal transformation facts answer different
questions. An operation interpreted by an in-memory handler need not perform host
IO; conversely, a callable with no unhandled operation requirement can already
capture an IO capability.

[Koka's book](https://koka-lang.github.io/koka/doc/book.html), identifying 3.2.8 at
review time, gives row-polymorphic map and explains duplicate labels, divergence,
local-state encapsulation and handler layering. Its mutable-state allocation label
is not a guarantee that immutable list construction performs no backing allocation.
The independently qualified [local Koka 3.2.9 program](koka/README.md) already uses
[effect-polymorphic writer callbacks](koka/writer.kk) and
[generic selection](koka/source.kk). It also retains explicit progress/results and
release policy. Those executions qualify that program, not Vero borrowing or a
performance comparison.

[Effekt's contextual polymorphism](https://effekt-lang.org/docs/concepts/effect-polymorphism)
is a stronger source-level alternative than mechanically threading row variables
through every helper: a scoped block can use capabilities from its lexical context
without each traversal naming them. Its
[effect-safety contract](https://effekt-lang.org/docs/concepts/effect-safety)
explicitly says an empty requirement set does not make a callback referentially
transparent. Returned/stored computations expose captured capability dependencies;
the [boxes paper](https://plg.uwaterloo.ca/~e45lee/publication/boxes/boxes.pdf)
explains this trade-off. Capability scope is not exclusive-borrow safety, and this
typing distinction does not itself imply heap allocation.

### Actual recovery, not just transparent propagation

The complete [loader](../docs/specimens/error-composition/main.vro) owns Bytes and
an affine Ticket. On invalid UTF-8 it returns those actual bytes with the same state;
on parse failure it recovers the actual source storage; validation returns the
actual Document. The caller edits or revalidates that owner, and Ticket drops once.
An abortive UTF-8 operation carrying only InvalidText cannot simply pass through
finish to an outer handler: finish still owns state, which crossed cleanup would
destroy. It must package that state before aborting, handle locally, or change the
API to keep state caller-owned. The last option is legitimate but changes ownership
and failure responsibilities. Effects do not eliminate this choice.

The [owned fold](../docs/specimens/numeric-report/fold/lib.vro) similarly returns
remaining iterator, accumulated state and actual callback E. An effect-polymorphic
fold that merely lets callback failure escape would destroy its owned iterator and
state before the outer handler runs. Preserve them with a local recovery policy or
a different borrowed-state interface; do not call the two contracts equivalent.
For a traversal borrowing caller-owned state instead, independent parse and write
failure operations can pass through a callback without teaching the traversal their
error vocabulary. The same effect-polymorphic algorithm can accept a non-failing
callback without success wrappers, rather than requiring separate ordinary/fallible
traversals. These are real benefits of abortive effects, not ownership counterexamples.
Compare them with a Result callback whose explicit error enum wraps both causes,
retaining each actual input/progress payload.

A stronger owning alternative intercepts failures *inside* the fold and transfers
its recovery record. In illustrative notation only:

```text
step: mutable callback(S&, Item) -> void raises R
fold: (I, S, step) -> S raises FoldError<I, S, Failure<R>>
```

Here Failure<R> would be a row-derived tagged carrier preserving each channel's
actual payload, not a universal boxed error or a conversion between error types.
It is not an existing Vero type facility. Suppose the callback acquires item 1,
changes state from 0 to 1, then fails with item 1 in its payload. Protect that error,
finish callback-invocation cleanup, and catch locally before destroying the fold's
iterator/state. Transfer the actual remaining iterator, state 1 and error into
FoldError; destroy the owned callback environment once before the outer handler
receives the record. The returned iterator next produces item 2. No work is replayed,
and no state is rolled back. This retains the existing ownership policy while
potentially removing handwritten aggregation at failure-producing boundaries.

Current Result forwarding helpers already abstract over an ordinary E: adding a
cause does not inherently require editing every helper. The stronger alternative
must therefore demonstrate benefits at leaf composition and ordinary/fallible API
boundaries, not claim that all current forwarding code repeats error enums. It also
needs typed row reification and local interception rules. A callback capturing a
fixed lexical outer failure capability is not automatically intercepted by a newly
installed inner handler; the effect must support catchable abort propagation or an
appropriately abstracted capability. Cleanup must remain compatible with every
protected payload and recovered owner. This is a plausible competing design and
preservation trace, not adopted syntax or a proof.

[Swift SE-0413](https://github.com/swiftlang/swift-evolution/blob/main/proposals/0413-typed-throws.md)
provides a useful middle model: one typed failure on a callable, generic propagation
and explicit Result conversion, without general resumable handlers. It is implemented
in Swift 6.0; the rolling proposal separates deferred closure-inference work from
that implementation. It deliberately does not supply arbitrary error unions.
[SE-0437](https://github.com/swiftlang/swift-evolution/blob/main/proposals/0437-noncopyable-stdlib-primitives.md)
leaves noncopyable Error/throw/catch integration as further work; these proposals do
not establish Vero's arbitrary affine error-payload contract.

If Vero later selects abortive control, choose one normal propagation/handling
model and explicit reification to ordinary Result at storage and foreign boundaries.
Do not layer implicit throwing over today's ? and catch: ? currently exits its
function through Try, while catch handles a returned value and ends its head
auxiliaries. Replacing either with a throwing scope changes control and temporary
lifetimes. Specify outgoing payload protection, abandoned call reservations, partial
initialization, handler selection during cleanup, and a failure raised by cleanup.
Drop cannot silently acquire a new recoverable-abort path that skips remaining
normal destruction. Typed abortive edges could use explicit return/cleanup blocks;
they need not use host unwinding or change the no-unwind trap contract.

The [retained completion program](../docs/specimens/streaming-pipeline/retained/lib.vro)
is already a control-inversion alternative with a precise live state: Pending owns
the actual successful U and failed output. Two failed flushes followed by success
run the body once and emit byte 9 once. A handler can encode this policy too, but
resuming or retrying the whole body is not equivalent. An Err that accepted a prefix
must advance that attempt's cursor before retrying only its suffix on the same live
output. Abandonment discards pending bytes; neither cancellation nor Drop certifies
flush, release or external completion.

### Public effects must account for destruction

This complete illustrative baseline program never invokes its callback, yet prints
`unused callback` on normal completion. This is a source-level expectation, not a
compiler-qualified specimen:

```vero
struct Trace { label: TextView[origin static] }
impl Drop for Trace {
    fn drop(self: mut Self) { print(self.label) }
}
fn visit[F](items: ref Slice[int], callback: F)
where F: fn(int) -> void {
    var index: int = 0
    while index < items.len() {
        callback(items[index])
        index = index + 1
    }
}
fn main() {
    let items: Array[int, 0] = []
    let trace = Trace { label: "unused callback" }
    visit(items.view(), fn[trace](value: int) {})
}
```

A row relating visit only to callback *invocation* would miss environment destruction.
The same issue occurs for replaced accumulators, unused defaults, partial output and
discarded error payloads. A useful public restriction must include type-dependent
cleanup or a conservative allowance; borrowing the callback instead is a different
ownership interface. Construction, invocation and destruction are separate effects.
Neither a capability set alone nor a private optimizer summary establishes a public
no-IO/no-backing-acquisition guarantee.

A rows-only comparison should start with a generic numeric scan requiring those
specific guarantees, not an undefined pure marker. Include unknown T destruction,
a closure that logs only on Drop, a fallible allocating callback, an opaque callable,
trait/function-value forwarding, and recursive helpers. Public bounds must determine
acceptance after extraction, including supplied versus omitted defaults; inference
must not silently widen a closed exported promise. A stored callable needs its
latent invocation and cleanup facts, not just the effects of constructing it.
Traps, divergence and local mutation need separately stated policies: no IO is not
termination, no allocation, or permission to reorder defined traps. Compare actual
annotation/diagnostic burden and checking cost, not just an attractive map signature.

### Suspension retains resources and pending execution

A discriminating scoped program starts with an external buffer B and a surviving
pool P. Inside the producer, a Lease owns exclusive access to B and a return slot in
P; its Drop logs and publishes that descriptor into P. After mutating a byte, the
producer pauses and intends to use the lease again. Compare a scoped handler with
an explicit lending generator/state machine on this same protocol:

- While suspended, the continuation retains the lease, initialized locals and
  prepared operands. The handler cannot resize B or reacquire P merely because the
  producer stopped running. It gets the operation's actual payload, not the saved
  computation's authority. Explicitly transferring a ready capability in that
  payload is a useful alternative, with a corresponding reply/cancellation policy.
- Resuming consumes a one-shot continuation, but does not release its loans. A new
  pause can reenter the same handler while its previous clause still holds borrowed
  handler state. One-shot continuation use is not one-shot handler invocation.
- Normal abandonment must destroy actual initialized ownership once, in defined
  order, without running the ordinary post-pause body. If Lease.Drop publishes into
  P, B remains borrowed after the continuation is gone. Trap is not cancellation
  cleanup. Cleanup that itself performs an operation needs a defined handler context.
- A yielded view into suspended frame storage blocks incompatible resume, movement
  or disposal. Escaping resumptions retain backing and handler dependencies; moving
  them across threads adds transfer/sharing obligations, not merely a one-shot flag.
  Partial aggregates and reserved outer calls must survive suspension or be cancelled
  only on actual abandonment. A continuation is not automatically an ordinary ready
  value merely because its stack can be relocated.

[Affect](https://robbertkrebbers.nl/research/articles/affect.pdf), POPL 2025, is strong
positive evidence for statically checked one-/multi-shot control, higher-order
mutable cells and control inversion. Its references model Cell-like storage, not
exclusive Vero borrowing; affine weakening discards continuations without supplying
Vero's observable ordered destruction. Its mechanized calculus result is not a
proof of these extra contracts. The
[2026 OBEff abstract](https://prg.comp.isct.ac.jp/papers/bibtexbrowser.php?bib=prg-e.bib%3Bthesis-b.bib%3Bthesis-m.bib%3Bthesis-d.bib%3Bprg-j.bib&key=peien-ppl2026)
directly investigates borrowing with handlers, but its linked paper was inaccessible
at review time; no rule or proof claim here rests on that abstract.

The [OCaml 5.4 manual](https://ocaml.org/manual/5.4/effects.html) demonstrates useful
push-to-pull conversion and segmented-stack resumption without copying frames. It
also leaves eventual continue/discontinue to the user, documents resource leakage
otherwise, provides no static effect safety, and prevents propagation across
caml_callback. Discontinue injects an exception at the suspended operation; it is
not evidence for Vero's destructor-only abandonment or trap unwinding.

### Costs, boundaries and decision reversals

Efficient implementations are real, but their fast paths have conditions.
[Generalized Evidence Passing](https://www.microsoft.com/en-us/research/wp-content/uploads/2021/08/genev-icfp21.pdf)
(ICFP 2021) specializes handler evidence and tail-resumptive operations while
retaining general-control yield checks/continuation construction.
[Effekt's LLVM implementation](https://steuwer.info/files/publications/2025/ICFP-Multiple-Resumptions-and-Local-Mutable-State-Directly.pdf)
(ICFP 2025) supports constant-time unique capture/resumption with movable segments
and stable prompts, copying shared continuations and traversing discarded ones.
Neither establishes allocation-free Vero execution, bounded refusal behavior,
lexical Drop order, or numeric-loop performance. Its state indirection and rejection
of resuming a still-running continuation also matter; that restriction is distinct
from nested invocation of a handler with a fresh continuation. General one-shot use
is not automatically a tail-resumptive fast path.

Rows-only might erase at runtime, but adds inference, recursive constraints,
interface compatibility and diagnostics. Handler lowering additionally needs defined
frame storage/address stability, allocation refusal, stack traces and code-size
behavior. Measure direct Result branches, scoped callbacks/generators and handlers
on the same complete loop/producer with optimized and debug paths; do not extrapolate
external benchmark rankings. Compiling to C or LLVM does not make arbitrary native
frames captureable. A foreign callback needs a checked non-suspending boundary or an
explicit supported bridge; abortive failures can instead be reified as return data.
Freestanding and device targets need explicit supported operations, not a universal
capturing runtime inferred from ordinary function syntax.

Confidence is high that the current recovery/completion witnesses do not require
general continuations, and that at-most-once use alone is insufficient. Confidence
is lower that the current source trade-off will remain preferable for recursive
visitor inversion or APIs requiring enforceable no-IO/no-allocation guarantees.
The strongest next authoring comparison is typed abortive forwarding with local
owned recovery, including its potential to unify ordinary and fallible traversal
APIs; public no-IO/no-allocation contracts are a separate question, not preparation
for an assumed general-handler destination. These are reasons to retain bounded
evaluations, not to claim effects cannot coexist with affine ownership. Reopen the
choice when complete alternatives materially improve source/refactoring while
preserving actual recovery and cleanup; a coherent contract can justify adoption
before compiler delivery. Native measurements qualify
cost claims, not permission to make that language decision.

## Writer progress invariants and native schedules

Checked on 2026-11-03 with Z3 5.3.3 and the Rust route documented in
[rust/README.md](rust/README.md). The
[standalone checker](check_writer_progress.py) uses only Python's standard library
and the installed Z3 CLI. It is separate from the 45-case runner and requires no
change to Vero source syntax or ownership policy.

For a fixed message, the central invariant is:

```text
downstream-accepted bytes ++ this buffer's pending bytes
    = message prefix accepted from the caller
```

Downstream acceptance is logical: another buffer may still own those bytes. It is
not device delivery, flush or durability. The input remains fixed and retries keep
the same logical writer state. Primitive writes are assumed to accept exactly an
in-order prefix and report a count within the offered slice. The model does not
establish that an arbitrary Writer implementation honors this assumption.

Eight SMT obligations check initialization, cumulative prefix/count arithmetic,
strictly decreasing remaining bytes on continuing iterations, suffix selection,
buffer acceptance, pending-prefix splitting, drain preservation and exact downstream
bytes after complete acceptance and draining. Sequences contain arbitrary U8 values;
lengths, positive capacities and the representable maximum are symbolic, not finite
test bounds. Two independently checked sequence lemmas are reused explicitly; each
obligation's premises must also be satisfiable. `unknown`, unexpected solver output
or a missing solver fails the check. Z3 and the encoding remain trusted; this is not
an independently checked proof certificate or a proof extracted from source code.

Five false variants must admit counterexamples: restarting at byte zero, forgetting
earlier successful progress on error, continuing on zero-count success, charging an
old drain to new input, and treating full caller acceptance as completed draining.
The rank obligation concerns continuing loop iterations **when calls return**. It
proves neither that an individual I/O call returns nor that repeated retries
ultimately succeed.

The real [Rust writer tests](rust/src/writer.rs) provide a separate bounded connection
to code. For each prefix of one six-byte canary message, they enumerate every valid
single-attempt schedule: positive short successes ending in full success, an error
with any bounded accepted prefix, or zero-count success. That gives 310 direct
attempts; their retries use a repaired sink. Another 50 cases enumerate the first
two-byte-buffer drain under those input lengths, then repair subsequent writes.
They check the byte invariant, per-input progress coordinates, empty writes, actual
retained suffixes and completion retry after one downstream flush failure. These
replace the earlier two selected schedules while retaining their cumulative-error,
full-acceptance-on-error and zero-progress protections.

Disposable mutations of the native implementation were rejected for forgetting
cumulative error progress, reporting old drain progress as new acceptance, and
replaying the wrong input slice. Both debug and optimized Rust gates passed. These
controls do not exhaust repeated failures across later drains/retries, nested buffers,
other payloads/capacities, malformed primitive reports or machine-limit executions.
They do not qualify Vero compilation, its text-owner/cursor workflow, cleanup/release,
native allocator refusal, external I/O or backend correctness. The SMT model's
unbounded local obligations do not remove those source-correspondence gaps.

## Storage, staging, and optimization review

This review combines source/documentation analysis with the native reload/cache
controls identified below, checked on 2026-11-03. It adds no allocation measurements
or performance ranking. It asks different questions from the borrowed-buffer corpus
rather than requiring every alternative to reproduce Vero's selected lifetime contract.

### Persistent data and document reload

The [Vero document](../docs/specimens/text-records/document/lib.vro) returns borrowed
views; the [Swift records](swift/Sources/Records.swift) returns ArraySlice values
that retain COW backing. Swift's [ArraySlice source documentation](https://raw.githubusercontent.com/swiftlang/swift/main/stdlib/public/core/ArraySlice.swift)
explicitly warns that a small retained slice keeps the whole backing allocation alive.
The [Lean kernel](probes/lean/Kernel.lean) separately demonstrates old array snapshots
and shared mutable cells: reusable values do not by themselves imply deep immutability.
[Perceus (PLDI 2021)](https://www.microsoft.com/en-us/research/wp-content/uploads/2021/06/perceus-pldi21.pdf)
provides a substantive RC/reuse model for mostly immutable data; its garbage-free
result is scoped to cycle-free programs, not arbitrary shared mutable graphs.

A distinguishing workflow retains two selected values, attempts a typed document
reload, uses old results and the new document independently, then releases old
retainers. Vero's design-only [reload_with_copied_cache caller](../docs/specimens/text-records/README.md#document-reload-and-retained-copies)
anchors the selective-copy route: refusal returns the actual incoming bytes without
publishing a replacement; success permits mutation and disposal of the old input
before either cached copy ends. This source has not been compiler-checked or run.
These are separate guarantees:
the existing Rust and Swift parsers return only a diagnostic after consuming malformed
input. Their native controls qualify preservation of current/cache state, not recovery
of that rejected input owner. The successful alternatives differ:

| Alternative | Successful replacement and retention | Cost or changed guarantee |
|---|---|---|
| Affine document plus selective copies | Copy escaping values while their old views are valid; end those views before replacing the document. An initialized replace can separately retain the whole old version. | Copies selected payloads; retaining one old owner alone does not provide independently owning views. |
| Explicit shared immutable backing and owned ranges | Each range retains backing independently of the current document; replacement does not invalidate old ranges. | Explicit handle duplication, RC and full-backing retention; mutable recovery needs uniqueness, copying or typed refusal. This is a candidate library design, not an existing Vero API. |
| Opt-in reusable managed values | A selected shared-value type retains on ordinary owning acquisition; unrelated owners can remain affine. | Requires a public duplicability/cleanup contract beyond today's structural Copy, including a coherent recovery policy; does not require changing every generic domain. |
| Reusable managed data by default, affine resources separately | Ordinary data acquisition retains snapshots without per-use sharing operations. | Changes default type/acquisition policy; whether unconstrained generic T also excludes affine resources is a separate choice. Native-resource release still needs a distinct policy. |
| Region/version owner | Keep old and new version owners, querying ranges inside each owner's validity. | Coarse retention; independently escaping results must retain/transfer an owner or copy data. |

The existing corpus does not choose among these defaults. Compare the same reload,
refusal, callback/cache and release flow, including small slices of large inputs,
retained bytes and editing burden. Do not count failure to provide Vero-style static
view invalidation as proof that snapshot semantics are worse, or treat persistent
snapshots as a substitute for exclusive scratch reuse and explicit completion.

#### Native reload/cache controls

The existing [Rust records tests](rust/src/records.rs) and
[Swift focused controls](swift/Tests.swift) use an 8192-byte old document containing
values `old` and `keep`, plus a large unselected padding field. Both reject
`a=broken` at byte 8 before publishing a replacement, keep the old lookup/cache
results, then install `a=new\nb=fresh\n` and use old/new values independently.
Per-project [Rust](rust/README.md#reload-and-retained-snapshots) and
[Swift](swift/README.md#reload-and-retained-snapshots) pages own tool versions,
commands and qualification.

| Control | Retention and recovery observation |
|---|---|
| Rust copied values | Two explicit value copies retain seven selected payload bytes after the old input/index is released. Releasing that cache leaves the current document intact. |
| Rust `Rc<Index>` versions | Two cache owners re-query the same old version. One remaining owner retains all 8192 input bytes and the index metadata; a Weak probe stops upgrading after the last strong owner is dropped. This is a whole-version control, not a minimal owned-range implementation. |
| Swift `ArraySlice<UInt8>` values | Live-buffer address comparisons establish shared input backing before mutation. Consuming the old index and mutating/reparsing its recovered array preserve the cached values through COW. Releasing one cache leaves the other usable. The slices retain backing, not the index's span array. |

A separate Rust control attempts `Rc::try_unwrap` while a cache owner remains:
refusal returns the actual shared owner; after the cache is dropped, extraction
recovers the original byte allocation and permits mutation. Swift instead permits
mutation while old snapshots survive, with COW semantics and its ordinary allocation
policy. Neither route qualifies native OOM recovery. Swift cache clearing is not a
measurement of physical reclamation or a promise of lexical ARC lifetime.

Seven versus 8192 counts logical selected/input payload, not resident memory,
allocator calls, capacities, control blocks, metadata size or peak memory. Weak
observes logical version liveness, not when the allocator returns pages to the OS.
These controls show why retention granularity and mutable recovery deserve explicit
API contracts independently of the language's acquisition default.

These controls distinguish a compact-copy boundary from retaining ranges, including
refusal that preserves the actual snapshot. Vero's selected immutable managed data
and explicit compaction contract are separate design decisions: the foreign workflow
alone does not establish implicit duplication across generic calls, containers and
captures. Rust's explicit Rc operations do not simulate a managed-data default, and
Swift's noncopyable index plus reusable slices is not such a default for every
application type. No Vero runtime, allocation-count or performance qualification
follows from adopting that model.

#### Snapshot acquisition through helpers and captures

In the accepted design, owning a lookup result is not itself a missing capability.
[Text.from_view](../docs/core-design.md#text-storage-and-views) already specifies
an independent compact copy with fatal allocation; TextBuilder.new, try_append and
try_freeze provide the recoverable copying/freezing path. The borrowed Document.find result is an API choice.
Neither copied Text nor an independently owning shared handle must become Copy
merely to support repeated read-only calls or an owned, repeatably invoked reader.

The new generic composition controls in the same Rust/Swift test files separate
observation from a genuine ownership fork. A borrowed observer reads twice; the
Swift case uses an actual noncopyable Lease. Rust also moves a non-Clone Index into
an owning closure and invokes that reader twice. A cache-and-keep helper, by contrast,
must create a second owner: one goes to cache admission, the other becomes an explicit
owned capture in a deferred reader. Acceptance and policy refusal are both exercised;
refusal returns the actual shared snapshot. Releasing cache/refusal owners leaves the
reader usable, and releasing its final owner ends the observed snapshot/version
object lifetime. This is not a physical-storage measurement.

| Generic model | Duplication and domain |
|---|---|
| Rust `cache_and_keep<T: Clone>` | Writes `item.clone()` at the ownership fork. Borrowed observation and the owning reader factory need no Clone bound. The concrete Rc clone shares the existing version. |
| Swift ordinary `cacheAndKeep<T>` | T has the default Copyable requirement; its ordinary parameter permits implicit copying into admission while returning an owned value. This is not an unconstrained affine-resource domain or an explicitly consuming parameter. |
| Swift `cacheAndKeepOwned<T>` | The same Copyable domain with a consuming parameter writes `copy item` at the fork. |
| Swift `unprovedFanout<T: ~Copyable>` | Suppressing the Copyable requirement admits affine resources but cannot justify `copy item`. The negative control rejects even with a Copyable UInt8 call argument. |

The consuming-parameter variant without `copy` was rejected during investigation.
[SE-0377](https://github.com/swiftlang/swift-evolution/blob/main/proposals/0377-parameter-ownership-modifiers.md#using-parameter-bindings-with-ownership-modifiers)
disables implicit copying on explicitly borrowing/consuming parameter bindings;
[SE-0427](https://github.com/swiftlang/swift-evolution/blob/main/proposals/0427-noncopyable-generics.md#suppression-of-copyable)
separately defines the generic Copyable default and its suppression. The native controls
verify these distinctions on the recorded Swift toolchain. Swift's reader factory
remains default-Copyable; it does not qualify Rust's broader unbounded-T capture path.
Ordinary parameter policy, type duplicability and generic-domain defaults must not
be conflated.
[Bend's Data/Type split](probes/bend/README.md) is a different coherent countermodel;
[Lean's reusable values](probes/lean/README.md) also show why reusability is not a
guarantee of immutable contents. Neither route gains new execution qualification here.

Vero now selects compiler-defined retaining Copy for managed values alongside
structural field copying; this is not an arbitrary user copy hook. The current
compiler's structural Copy support does not implement that managed contract. The
[semantic owner](../docs/core-design.md#managed-backing-and-recovery) specifies
strong/weak claims, payload/storage leases, conditional final-payload cleanup,
overflow, cycles and recoverable owner-preserving operations. Those are language
and library decisions, not conclusions established by the foreign native controls.

Unique recovery must consume the actual named claim: `(move shared).try_unwrap()`.
Ordinary acquisition of a named Copy handle would retain another claim, preserving
the original and preventing an assumed uniqueness success. Source last use and
consume-callability do not force transfer. Fresh results flow without an artificial
second claim. Recovery still checks full compatible backing and outstanding loans;
forced move is not permission to extract through a live borrow.

Immutable persistent data beside affine mutable storage preserves the latter's
explicit reserve/recovery guarantees. No implicit COW allocation is inserted into
an already covered push. A copied handle or owning range can retain a large backing;
independent compaction remains an explicit copy. The same cache/callback refactors
therefore remain useful qualification controls, without assuming every read needs a
clone or that the selected model is faster. They establish neither a Vero runtime
implementation nor performance or soundness of its managed cleanup.

### Reusable static computation

[Rust's const-function contract](https://doc.rust-lang.org/reference/const_eval.html#const-functions)
separates explicit eligibility from ordinary runtime calls. Julia's
[value-specialization discussion](https://docs.julialang.org/en/v1/manual/performance-tips/#man-performance-value-type)
shows both the utility and code/compilation costs of specializing on values. Neither
establishes that Vero needs unrestricted staging or source generation.

For the current decimal/report program, one named bound 20 and ordinary arithmetic
`2 * 20 + 12` remove capacity duplication without an evaluator for user functions.
An explicit, closed-scalar const-function capability remains a candidate when a
consumer needs the same computation at runtime and in static layout. Its design
would need whole-body eligibility independent of actual arguments, path-sensitive
execution, distinct constant-dependency cycles and function recursion, target
numeric rules, evaluation limits and transitive body invalidation. Symbolic f(N)
normalization is a separate commitment, not implied by closed-call evaluation.
The operator-only constant subset remains the accepted contract; no const-fn syntax
or eligibility inferred from ordinary private bodies is adopted by this review.

### Optimization and allocation observability

[MLIR's effects/speculation rationale](https://mlir.llvm.org/docs/Rationale/SideEffectsAndSpeculation/)
separates memory effects from undefined behavior and nontermination. Vero's defined
traps must also remain explicit: absence of writes does not authorize speculation
or checked-arithmetic reassociation. Its callback and destruction protocols constrain
fusion and parallel execution even when storage can disappear.

[Rust's GlobalAlloc contract](https://doc.rust-lang.org/std/alloc/trait.GlobalAlloc.html#the-global_allocator-attribute)
explicitly permits allocation elision and warns against relying on allocation counts
or failures. Vero's adopted [hosted-storage policy](../docs/core-design.md#optimization-effects-and-hosted-storage)
allows changed contingent OOM outcomes when physical storage needs change, while
preserving deterministic validation, actual ownership and reservation/publication
boundaries. Remaining necessary backing requests cannot simply be assumed infallible.
This does not authorize skipping user destruction, moving an allocation failure into
a covered push, or treating future custom allocator effects as unobservable. Native
qualification of those transformations remains separate from this contract review.

## Per-implementation verdict

| Implementation | Best evidence for | Cannot test |
|---|---|---|
| Rust | the target guarantees themselves, including the returning-filter rejection and the Polonius counter-route | Vero's source spellings, reservation, borrowed-Drop publication |
| C++23 | RAII + move-only composition of refusal and completion; generation-checked views | static invalidation, generic check-once proofs |
| Swift | noncopyable generics without experimental lifetime features; ARC view invalidation | lexical order, exclusive sink ownership |
| Mojo | origins + nominal traits + typed completion owners; the `-O3` owned-capture lifecycle failure | frozen backing, origin-indexed lending family |
| OCaml | modules/functors and functional result binding as an alternative to new effects | static lifetimes, affine consumption |
| Haskell | typeclass abstraction plus scoped IO cleanup; explicit success disposal | view invalidation, bounded allocation |
| Go | `(n, err)` progress, method-value callbacks, `io.Writer` contract separation | any static lifetime guarantee |
| Odin | `defer` + polymorphic procedures + progress records | stale raw aliases, generic Drop |
| Zig | structural generics, tagged progress, allocator-failure discipline | abstract check-once lending proof |
| ATS | real linear ownership through refusal, helpers and completion; documented row-list leak | borrowing, lexical destructor hooks |
| Koka | effect-polymorphic callbacks and scoped cleanup without a new effect system | affine leases, view revocation |
| Pony | capabilities and actor-local access as a different boundary | lending lifetimes, stale raw aliases |
| Roc | explicit state threading with persistent snapshots through failure | exclusive mutation, deterministic release |
| Gleam/Elixir | BEAM dataflow, explicit release, copying cost disclosure | static invalidation, native cleanup |
| Bend 2 | affinity + reuse kinds *without any borrowing*; kind-generic refusal; explicit quantity/type instantiation | every view, lease and in-place recovery contract |
| Granule | linear list elements, graded scalar reuse, actual-owner refusal | borrowing, cleanup order, native route |
| Linear Haskell | linear arrows and list elements, `%'Many` payload reuse, actual-owner refusal | views, destructors, multiplicity-generic containers |
| Clean | uniqueness/destructive update as a model note | not executed; no loan contract |
| Hylo/Austral/Valen | scoped projection, linear destruction and refusal as kernels | whole-CLI composition, Vero qualification |

## Source verification

Every port's application source was re-read against this page rather than trusted from
its README. The checks confirmed the matrix and narrowed four claims. Recorded
corrections: ATS `destroy_rows` has no caller, so stored rows are not freed before
process exit; Valen asserts four checkouts/returns only for the threshold-10 run;
Hylo's second threshold path asserts returns but not checkouts; Pony's accounting
callback is a closure containing a method call, not trait/behaviour dispatch. Austral
exposes `Insertion[T: Type]` and `LinearInsertion[T: Linear]` separately because a
unified generic carrier is a recorded compiler failure; Mojo's stored `Row` is
`Copyable`, so "owned row" means an owned payload allocation, not an affine row.

Shared regressions also exposed a delimiter-first Rust parser bug and Go/OCaml
SIGPIPE-policy mismatches. Those were corrected port adapters, not findings about
the languages themselves.

Source-level nuances the matrix compresses:

- **Success disposal is a library capability, not a CLI behavior.** OCaml
  (`pipeline.ml:89`), Go (`process.go:146`), Zig (`processing.zig:123`) and Koka
  (`drivers.kk:38`) pass no-op success disposers on the production route; the focused
  controls wire the real ones. The shared CLI's success is a resource-free `Report`,
  so no 45-case path exercises held-resource destruction on completion failure.
- **Lease rejection is assertion or abort, not a typed error.** Zig uses
  `std.debug.assert` (`source.zig:36`, compiled out of ReleaseFast), Odin asserts,
  Roc aborts with `crash`, Go panics, and Gleam/Elixir raise `MatchError`. All can be
  bypassed by a retained raw slice; none is a static guarantee.
- **Refusal identity is by value.** Odin returns `Refusal(T){item}` and `lease_get`
  copies the value or slice header, so identity is observable only because the driver
  passes a pointer resource. Haskell's refused value is another alias of the same
  `IORef` lease, released by the surrounding `bracket`.
- **Progress is preserved at the writer, not always at the application error.** Go,
  C++, Swift and Mojo retain accepted bytes in the writer result but wrap terminal
  pipeline errors without the count (`process.go:95`, `processing.hpp:92`,
  `Processing.swift:45`). None of those errors resumes, so no case loses data; a
  retry-after-write-error design would need the count in the application error.
- **Hylo's refusal carrier is checked, not executed.** The generic `Refused<T>` is
  accepted by the typed-AST route and fails native lowering, as its README states; it
  is not evidence that the kernel returns a refused owner at runtime.

## Consequences

1. **Retained-item retry needs independent qualification.** The corpus contains a
   static conflict (stable Rust rejects; Polonius accepts), but does not establish
   Vero's declared interface guarantee. This motivates an abstract retained-item
   witness, not a restriction on its accepted outcome. The [roadmap](../docs/roadmap.md)
   owns migration dependencies and sequencing.
2. **Borrowed-resource publication needs Vero evidence.** External cleanup and generic
   hook instantiation do not qualify transferred-loan publication in Vero.
   [Conformance](../docs/conformance.md#coverage-and-evidence-navigation) owns actual
   source/routes and gaps; the [roadmap](../docs/roadmap.md) owns remaining dependencies.
   Do not derive either support or a new restriction from the comparison matrix.
3. **Determinism is a stated goal, not a workload outcome.** If lexical order and hook
   sequencing are load-bearing, one observable-ordering workload (a device or file
   handle whose close effects are visible) would support it; the current corpus cannot.
4. **Additional ports need a specific evidence gap.** The corpus already covers the
   linearity axis with executed Granule and Linear Haskell kernels; Clean remains a
   source-only note. More CLI ports alone would not qualify Vero's internal witnesses
   or checker. A focused kernel or whole-model comparison is useful when it addresses
   an identified contract, cost, or authoring question, not merely to grow the list.
