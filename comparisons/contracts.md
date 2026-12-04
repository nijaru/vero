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
  requires giving up direct-call reservations. Vero uses
  [bounded, signature-directed borrowing](../docs/spec/02-ownership-and-borrowing.md#borrowing-at-call-sites-and-implicit-exclusive-reborrowing):
  a known exclusive input reborrows an existing exclusive descriptor place, but
  borrowing an owner exclusively still requires `mut` outside a method receiver.
  The [iterator source](../docs/specimens/stdlib/iteration/lib.vro) forwards the
  same target through direct, pointer, generic and pipe calls. Ordinary owning
  bindings, captures and unfixed generic arguments still copy or move the descriptor.
  This is a source comparison, not measured authoring or execution evidence.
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
  [Vero contract](../docs/spec/01-syntax-and-modules.md) uses the named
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
- **UTF-8 edits and resumable delivery.** Rust 1.87's
  [String::extend_from_within](https://doc.rust-lang.org/1.87.0/src/alloc/string.rs.html#1115-1148)
  checks old-range bounds, then start/end scalar boundaries before byte-vector growth;
  invalid ranges panic and this is not a typed allocation-refusal API. Swift 6.0's
  [Substring append](https://github.com/swiftlang/swift/blob/swift-6.0-RELEASE/stdlib/public/core/StringRangeReplaceableCollection.swift)
  delegates to a retained guts slice under its value/COW model, not Vero's affine
  owner loan. C++ N4950 [self append](https://timsong-cpp.github.io/cppwp/n4950/string.append)
  and [failure requirements](https://timsong-cpp.github.io/cppwp/n4950/string.require)
  support alias-aware string operations and unchanged receiver on exception, but
  neither UTF-8 validation nor static view lifetime checking.
  [Go 1.25's strings.Builder](https://github.com/golang/go/blob/go1.25.0/src/strings/builder.go)
  can expose an immutable string alias without scanning/copying; its writes accept
  arbitrary bytes, retained backing relies on GC, and allocation is not typed refusal.
  These different models do not justify silently keeping Vero prefix views across
  exclusive mutation.

  The original Vero renderer can still reuse its independent document view. The
  [generated-output change](../docs/specimens/text-records/README.md#generated-output-reuse)
  cannot: its effectful formatter transforms the source directly into output once,
  then needs the transformed range again. Replaying formatting changes effects;
  a scratch builder requires another owner and two payload copies. The selected
  [TextBuilder.append_within](../docs/spec/07-numerics-and-text.md#bytes-and-validated-utf-8-text)
  uses checked offsets plus full reservation, preserving UTF-8 and typed refusal
  without weakening overlap exclusion or selecting COW. This is a 2026-11-16
  source/contract comparison, not Vero execution or a measured speedup. The local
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
  default arbitration, the boundary between fallback and case identity, or reference-operand staging.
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
  [capture and invocation contracts](../docs/spec/06-callables-and-erasure.md#closures-and-captures)
  are separate: omitted lists infer access demand; explicit value entries/remainders
  still choose snapshots/transfers. Compare source reuse, escaped state and cleanup
  when evaluating a different capture policy, not just the closure body.
- **Output convenience does not determine an I/O failure contract.** Rust println
  [panics on stdout write failure](https://doc.rust-lang.org/std/macro.println.html).
  Swift's [print implementation](https://github.com/swiftlang/swift/blob/main/stdlib/public/core/Print.swift)
  supplies a nonthrowing, newline-default convenience, but that file alone does not
  establish the underlying stdout failure policy. Neither source chooses Vero's
  policy or proves allocation-free generic formatting. Compare message authoring,
  exact bytes, error handling and external completion separately.

### Core composition corrections

**Design review, 2026-11-16; source/contract analysis, not Vero execution or a
performance study.** The generic algorithms, row cursor, lexical handlers and
stored-callback programs expose interactions that four scalar examples cannot.
The corrected [Core](../docs/core-design.md) and [witnesses](../docs/design-witnesses.md)
own the adopted outcomes; these comparisons explain the choices.

- **Targets versus descriptors:** Rust's reference values and Swift/Mojo/Hylo's
  target-oriented access solve different parts of the authoring problem. Vero keeps
  both roles explicitly: `mut value: T` names a target, `value: mut T` transports a
  reference. Removing the latter would complicate the cursor's owned optional
  remainder and generic identity; removing the former would restore routine deref
  plumbing. Canonical authoring guidance now chooses the binder by the operation,
  including self, rather than mixing them as synonyms. This is one normalized
  reference-input model, not hidden read/mut/take parameter conventions.
- **Bounded sequence views:** Rust's [coercion sites and unsized coercions](https://doc.rust-lang.org/reference/type-coercions.html)
  are a bounded-conversion countermodel, not support for arbitrary implicit
  conversion. Vero now admits standard Array/List views only at independently known
  slice inputs. An explicit direct mut request retains reservation-before-activation;
  an exclusive sequence descriptor, named or computed, can instead be consumed
  into the projected view. Retaining that descriptor requires an explicit child.
  Element types and real storage leases do not convert away. Unfixed owning generic identity still
  acquires its exact value. The affine watched-record sort/search is the combined
  witness, not merely a shorter scalar call. Pipes prepare that same input plan
  before RHS effects instead of imposing a contradictory exact-type restriction.
- **Guard effects:** the older complete-candidate retry policy could evaluate one
  written guard exponentially many times through overlapping nested alternatives.
  Core now selects the first structural candidate and evaluates its guard once per
  arm. False advances the arm; the two-arm first_nonempty program makes intended
  retry explicit. This gives up implicit alternative-binding search, not ownership
  expressiveness. False guards retain real effects, moved outer owners and loans;
  there is no rollback or purely syntactic assertion of harmlessness.
- **Successful recovery:** the old both-path catch-head cleanup rejected forwarding
  an otherwise valid temporary-backed success that ? could consume. The revised
  checkpoint rule keeps success auxiliaries in their original expression region
  and cleans failed-operand auxiliaries before the handler. It preserves resource
  availability on recovery without extending a success beyond its initializer or
  skipping nested cleanup. Conditional temporary liveness is a real semantic cost;
  an error-only positive needs publicly empty success, not a private always-error body.
- **Ordinary container operations:** Rust's [slice.swap](https://github.com/rust-lang/rust/blob/master/library/core/src/slice/mod.rs)
  and [Vec.pop](https://github.com/rust-lang/rust/blob/master/library/alloc/src/vec/mod.rs)
  provide concrete API countermodels. Vero's indexed slice swap and list pop compose
  existing split/exchange/extraction; neither needs element Copy, a raw-pointer escape
  or a new disjointness rule. Invalid equal swap indexes still trap. The watched-row
  caller checks actual owner identity, borrowed keys and exactly-once cleanup.
- **Visible release:** Rust's [dropping_copy_types lint](https://doc.rust-lang.org/rustc/lints/listing/warn-by-default.html#dropping-copy-types)
  motivates warning when drop acquires a named Copy place by duplication. A
  consuming function name does not silently change ordinary acquisition. Managed
  handles instead transfer by default; only explicit sharing creates a new claim.

The review also simplifies output-origin elision to one rule for reference and
carried occurrences; wrapping a result no longer changes its default relationship.
It requires bounded proof work across subsystem boundaries, including strictly growing
trait goals that exact-cycle detection cannot catch. These rules improve modular
reasoning; they do not prove borrow checking sound or establish a latency bound for
the current compiler. Definition-time checking still admits unknown affine T,
public result families, opaque captures and actual-state errors.

Swift typed failures and Koka effects remain strong countermodels for one generic
algorithm accepting pure or fallible callbacks. Their shorter composition does not
by itself supply arbitrary affine recovery payloads or safe suspended-loan cleanup;
the [effects assessment](#effects-failure-control-and-suspension) retains those open
contracts. Likewise Hylo's scoped projections do not replace retained reference
storage, and Swift persistent/COW values do not reproduce an affine buffer's reserve
and unique-recovery guarantees. The review does not rank whole languages, claim
zero-cost abstraction, or select concurrency/device contracts from CPU examples.

### Experienced-project composition review

**Design review, November 2026; source analysis only.** The following changes address
project growth rather than unfamiliar punctuation. The maintained contracts are in
[Core](../docs/core-design.md), not this comparative summary.

| Friction/refactor | Selected correction | Cost or boundary retained |
|---|---|---|
| Extract a helper in a local callback without accidentally transferring the whole resource | Demand-inferred borrowed/owned captures, stable declaration/path order; deliberate value snapshots remain explicit | Borrowing a broader helper input can restrict more mutation; escaping a local borrow still rejects |
| Match or iterate a temporary-backed view without naming unrelated plumbing first | Expression/iteration/iterator-specific support regions | Longer resource retention is observable; arm-owned locals cannot escape and failed conditional support cleans before else |
| Add recoverable failure to a comparator/step and compose generic phases | Plain and try_ entry points over shared Result-based engines | Adding callback failure changes the entry-point name; actual error domains remain explicit, without completion-family bounds or constructor effects |
| Add logging to affine generic code or reuse the same presentation helper in a service | Shared mapped packs, recoverable stdout print and explicit-sink print_to, explicitly fatal print_or_exit | Actual borrow conflicts still reject; logging is not pure or atomic and partial-output recovery needs an encoder |
| Share a cache or graph node without cloning arbitrary resource payloads | Checked BorrowCell protocol plus explicit Shared identity | Runtime Busy/exhaustion, guard leases, reentrant destruction order, no concurrent-sharing or cycle-collection promise |
| Review a library refactor or reproduce a build | Stable public API artifacts and declared complete build inputs | Shape equality is not behavior/ABI equality; no current command implementation or reproducibility qualification |

Rust remains the close ownership/retained-loan countermodel; Swift/Hylo provide
access-oriented alternatives, and Swift/Koka motivate comparing pure/fallible
composition. A runtime-checked cell is not evidence that Rust's or Vero's entire
aliasing model is solved. Dynamic dispatch, structured concurrency, C/foreign memory,
public operational restrictions and accelerator execution still need complete project
contracts. CPU scalar algorithms cannot qualify those boundaries or establish
performance portability. No benchmark or whole-language soundness result is claimed.

### Generic algorithm sequencing

The [complete sort/search and iterator callers](../docs/specimens/stdlib/README.md)
compare three Result-based library policies on the same refactor: compose sort then
lower-bound with one stateful comparator, preserve failure after earlier exchanges,
and instrument the whole call without skipping the after-record on Err.

| Policy | Ordinary call | Generic composition cost |
|---|---|---|
| Indexed completion protocol | One name accepts plain or Result callback | A public Returned family need not itself be branchable; sequencing requires stronger bounds or explicit normalization and final reconstruction. Custom completion constructors may have effects. |
| Always Result | One fixed Result-based engine | Plain callers supply success adapters and extract an explicitly empty error, even for common direct calls. |
| Selected paired entry points | Plain callback uses the base name; Result callback uses try_ | Plain facades contain explicit Result/never adapters. Adding callback failure changes a name, but generic fallible phases sequence through ordinary Result without completion-family machinery. |

The previous indexed Outcome choice was coherent, but its reduced call-site
punctuation hid that public composition boundary. It is withdrawn as the standard
algorithm protocol, not declared unsound or impossible to implement. General
associated types, positive emptiness proofs and coherent implementation selection
remain useful independently. No custom carrier law is silently inferred.

The separately authored audit.call illustrates a different requirement: it returns
the actual arbitrary R unchanged after recording completion. It needs no carrier
interpretation under any of the three policies. Using ? before the after-record
would change observable behavior. Fallible instrumentation would need its own error
and survivor policy; neither Result nor effects eliminates that choice.

The selected source keeps the short introductory sort/search separate from these
instrumented controls. Success requires 11 comparisons; failure on comparison 10
is in search after sorting has finished. Affine records also exercise failure on
comparison 2, actual partial permutation, retry, query cleanup and original-owner
destruction. These are design obligations, not executed Vero tests, measured
authoring cost or evidence that adapter branches always disappear. Callback try_
entry points do not restore fatal allocation APIs: allocation refusal stays explicit
even where callbacks are plain.

### Whole-buffer and incremental image decoding

The [P5 boundary probe](probes/pgm/README.md) runs the same fixture with the
current Vero CLI and the pinned
[Wuffs Netpbm decoder](https://github.com/google/wuffs/blob/7f70dda95c77b10c087c0908790837b5e9c15713/std/netpbm/decode_netpbm.wuffs).
Wuffs suspends on a short open input, resumes after refill, and turns the
same shortage into terminal truncation when closed. Its reader cursor
identifies unread bytes. The [runnable Vero scanner](../examples/pgm-inspect/README.md#read-p5-in-chunks)
makes the same boundary explicit with a need-input result and an independent
EOF signal. It owns a histogram, not the incoming chunk; the strict CLI
checks for unread or subsequent bytes before reporting.
The two routes accept different P5 subsets and return different results:
Wuffs writes pixels, the Vero inspector returns statistics. The probe
compares the shared max-255 fixture and the boundary, not throughput.

In the [Vero design specimen](../docs/specimens/incremental-pgm/README.md),
incremental numeric and comment state are small and explicit. A mutable
scanner avoids passing the histogram back as part of every incomplete
result. A chunk is borrowed only for one call; then it can be refilled.
Distinguish three observations: need more bytes, complete image with an unread
suffix, and terminal failure. Completion can occur exactly at a read boundary
without proving EOF. A strict wrapper must wait for EOF, whereas a first-image
caller need not. The [stdin adapter](../examples/pgm-inspect/README.md#compare-consecutive-captures)
now implements both policies without changing the scanner. Like Rust
1.96.0's [`BufRead::fill_buf` and `consume`](https://doc.rust-lang.org/1.96.0/std/io/trait.BufRead.html#tymethod.fill_buf),
it keeps a buffer window and consumes only the prefix used. Here the window
is private: callers want an owned summary and need neither a lending step
nor a borrow of the unread bytes.

The adapter keeps read/decode failure outside `Option`: a successful `None`
means clean EOF, not a skipped image or a prior failure. A matched
[`Iterator[Item = Result[Frame, Error]]` variant](probes/pgm/README.md#compare-consecutive-captures)
also handles the workload. Use ordinary `while let` for the concrete input
operation; this does not select a general reader or fallible-iterator trait.

A coroutine could make the header read more linear, but the caller still needs
the same byte boundary, terminal semantics, and rule against retaining a
chunk across refill. Here a small explicit scanner retains no data loan, so
the program does not justify adding suspension syntax or changing ordinary
error propagation. That choice could differ for a larger parser whose extracted
helpers need to suspend without manually carrying their control state.

### Cross-target reuse without a second language

**Primary documentation/source review, November 2026 (checked 2026-11-16).** The
following rolling sources describe different abstraction boundaries, not interchangeable
whole-language guarantees. No backend, source port or benchmark was run in this pass.

| Model | Useful approach | Boundary/cost Vero must not hide |
|---|---|---|
| [Futhark](https://futhark.readthedocs.io/en/latest/performance.html) | Explicit parallel map/reduce composition; backend chooses how to realize nested work | Ordinary loops are not automatically parallel. Documented GPU irregular nesting may sequentialize or reject; work, span, storage and specialization are different costs |
| [Halide algorithms/schedules](https://halide-lang.org/docs/tutorial/lesson_08_scheduling_2.html) | Keep computation separate from placement, intermediate storage and optional tuning | A 4x4 tutorial consumer compares 64 producer evaluations/no intermediate with 25 evaluations/25 stored floats. These are algorithm counts, not measured speed. [Tail scheduling](https://halide-lang.org/docs/tutorial/lesson_05_scheduling_1.html) relies on pure computation when repeating coordinates |
| [JAX compilation](https://docs.jax.dev/en/latest/jit-compilation.html) | Compile a composable high-level numeric subset | Python effects can occur at tracing rather than execution; value-dependent Python control needs structured operations or static specialization. Static arguments can trigger recompilation; Vero cannot silently adopt those ordinary-source semantics |
| [JAX asynchronous dispatch](https://docs.jax.dev/en/latest/async_dispatch.html) | Let pending array results compose without an immediate host wait | Host observation can wait; dispatch timing is not execution timing. Vero must preserve an advertised materialization/failure/publication boundary |
| [Chapel data parallelism](https://chapel-lang.org/docs/language/spec/data-parallelism.html) (served docs identify 2.10) | Parallel intent without one task per element; iteration completion precedes continuation | Task-dependent capture/init/Drop and overlapping array promotion have observable consequences. Repeated indexes do not prove disjointness; promoted defaults may execute per element |
| [Slang capabilities](https://shader-slang.org/slang/user-guide/capabilities) | Track operation/target requirements through interfaces, with validation and useful aliases | Target requirements add a real public contract. Capability grammar and private inference do not themselves prove Vero's cleanup legality, host restrictions or concurrent safety |
| [StableHLO](https://openxla.org/stablehlo) | A shared high-level operation set between ML frameworks and compilers | IR interoperability is not arbitrary source-language portability, accelerator legality of resource payloads or equivalent performance |

#### The host-result image caller

The same [tone-adjustment caller](../docs/specimens/parallel-compute/README.md#tone-adjustment-on-a-cpu-or-gpu)
needs a host result after applying black-level correction, gain and clipping.
The useful comparison is where each API moves data and reports completion.
The tone-formula review was source-only; the palette variant below has separate
value checks. Neither comparison measures performance or injects device failure.

| Reference | What the caller sees |
|---|---|
| Mojo 1.2.0 / MAX [`DeviceContext`](https://github.com/modular/modular/blob/527d069ee11a41ac5320af1f9402db0a66b2b868/max/mojo/max/gpu/host/device_context.mojo) | The accelerator host API uses separate host/device buffers and explicit allocation, copies, kernel enqueue and synchronization. Synchronization can raise. This is a reference for resident/device control, not a guarantee about what storage can be reused after a failed wait. |
| Futhark 0.25.34 [C API](https://futhark.readthedocs.io/en/v0.25.34/c-api.html#entry-points) | Generated array entry points can compose without retrieving intermediates as host arrays. The caller manages array handles and requests host extraction. On GPU, successful entry-point submission can precede execution failure; the caller must also check synchronization. |
| [Bend 2.0.37](probes/bend/README.md#native-cpu-and-metal-reduction) | The separate square/reduce probe exercised CPU and forced Metal on the same numeric program. It did not exercise a borrowed host raster, owner recovery or failed asynchronous completion. |

The [palette refactor](probes/palette/README.md) adds a case with a reused
runtime value instead of a formula: a 256-entry table snapshot. A named
palette makes the data dependency visible without repeating CPU and GPU
callers. The independent controls exercise the indexed values and the edited
source table; they do not use Vero's placement or borrow rules.

The [calibration reduction](probes/reduction/README.md) compares a serial
fold, Mojo's split-half SIMD prefix, and an adjacent-pair tree. For the same
batch the rounding order changes the pass/fail decision. The intended Vero
caller selects the tree explicitly rather than inheriting it from the backend.
The Swift/Metal probe also flushed subnormals in `.safe` mode on the tested
M3 Max. Matching a tree on normal values does not establish strict arithmetic
admission.

Vero's [host-result pointwise map](../docs/spec/08-concurrency-and-compute.md#mapping-to-a-host-result)
uses a single explicit placement argument and may stage data. Neither a successful
submission nor a failed observation permits publishing unready pixels. Turning the
task into histogram-based remapping distinguishes this convenience from a resident
pipeline: the second stage needs a global intermediate, not just another pure
helper in the same per-element callback.

The selected [portable-execution constraints](../docs/spec/08-concurrency-and-compute.md)
retain ordinary semantics and permit documented automatic placement/transfer within
admitted library operations. They do not promise arbitrary automatic loop offload,
select a universal runtime, or make every host value device-compatible. A concrete
schedule can trade storage against recomputation; it cannot repeat an arbitrary
affine callback, omit source effects at trace time, defer ordinary failure past
publication, or silently reassociate strict arithmetic. Dynamic shapes/strides may
remain convenient; static layout is a useful option, not a binder tax on every helper.

Halide's [GPU tutorial source](https://github.com/halide/Halide/blob/main/tutorial/lesson_12_using_the_gpu.cpp)
also separates CPU/GPU schedules and host observation. This supports progressive
control, not a performance-portability claim. Chapel's
[task intents](https://chapel-lang.org/docs/language/spec/task-parallelism-and-synchronization.html#task-intents)
are useful comparison pressure, not a reason to introduce a second Vero capture
model or infer thread safety from Copy. The selected architectural direction is a
bounded portable bulk operation with ordinary helpers and optional execution policy,
not arbitrary loop offload. The [four separate admission proofs](../docs/spec/08-concurrency-and-compute.md)
keep ownership, concurrent access, representation/address accessibility and supported
operations distinct. These source contracts do not qualify a compiler or backend,
choose a resident bulk composition API, or complete the concurrent memory model.

Closed opt-in operational ceilings are one candidate for restricting operations
without a general effect-row/handler system. This still costs transitive, generic,
destruction-aware checking and public bounds. An empty scan can print solely by
destroying its unused callback; invocation-only purity cannot admit it under a
no-host-I/O promise. Quiescence protection must also outlive callback captures,
not just the outer submission helper. These observations establish proof obligations and
rule out shortcuts that miss cleanup effects; they do not constitute a complete ceiling calculus,
race-freedom proof, backend run or performance result.

The [selected call-preparation contract](../docs/spec/02-ownership-and-borrowing.md#call-preparation-and-exclusive-reservations)
distinguishes reborrowing at known exclusive inputs from ordinary descriptor
acquisition in owning positions. Placement cannot change that argument plan.
The [checked-add capability](../docs/spec/07-numerics-and-text.md#defined-numerics)
lets the existing totals body vary width, support non-Copy numeric owners and carry
implementation-specific errors without a numeric hierarchy or new failure channel.
Compound assignment retains place-first preparation: the existing resource/update
program supplies a semantic reason for its distinction from RHS-first replacement,
not merely a backend convenience.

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

**Primary-source review, 2026-11-16.** The [release index](https://mojolang.org/releases/)
identifies stable **1.2.0, released 2026-10-22**, and a separate 1.3 development
nightly. The current manual identifies itself as 1.2.0. Exact library declarations
below use the `mojo/v1.2.0` source tag: generated API pages can omit raises clauses
or constraints. This is documentation/source review, not new execution, allocation
or performance evidence. The [local 1.1.0 results](mojo/README.md), including the
optimization-sensitive owned-capture failure, remain version-specific; this review
does not establish whether that failure persists in 1.2.0.

**The Python-superset goal weakened; Python interoperability did not disappear.**
Source compatibility means existing Python programs acquire compatible meaning as
Mojo source. Interoperability instead runs Python through CPython or exposes compiled
Mojo through declared bindings. Familiar syntax establishes neither contract.

| Date / evidence | What it establishes, and what it does not |
|---|---|
| [May 2023 rationale, archived at launch](https://web.archive.org/web/20230502174939/https://docs.modular.com/mojo/why-mojo.html) | A Python superset was an explicit **long-term goal**, alongside immediate CPython ecosystem access. The same rationale said native compatibility was then limited, including missing classes. It was not a delivered superset. |
| [December 2023 let-removal proposal](https://github.com/modular/modular/blob/main/Mojo/proposals/remove-let-decls.md) | Accepted removal of immutable local bindings, while retaining immutable references. Its author argued that separate local immutability added confusion and compiler complexity; these are design judgments, not a general empirical proof against immutable bindings. |
| [May 2024 reference proposal](https://github.com/modular/modular/blob/main/Mojo/proposals/ref-convention.md) and [October resyntaxing](https://github.com/modular/modular/blob/main/Mojo/proposals/resyntaxing-arg-conventions-and-refs.md) | Implemented argument/result ref conventions and later naming revisions separated target-oriented references from explicitly dereferenced Pointer values. October's implemented status excludes future directions: local patterns and first-class ref types were not thereby delivered. Its tentative take spelling is not today's owning var convention. |
| [October 22–23, 2024 repository change](https://github.com/modular/modular/commit/cb307d0f57bb07b37528e8f6e2c859a1e07db941) | Replaced the stated superset vision with “the best way to extend Python” or “adopt the syntax of Python.” This is direct evidence of changed wording, not an exact date when every deployed documentation surface changed. |
| [June 2025 mutable-def rationale](https://github.com/modular/modular/blob/main/Mojo/proposals/mutable-def-arguments.md), [binding design](https://github.com/modular/modular/blob/main/Mojo/proposals/variable-bindings.md), and [25.4 release](https://mojolang.org/releases/v0.25.4/) | Removed body-triggered implicit copies for mutable def arguments and delivered local ref patterns. The rationale explicitly deferred the superset focus, allowed justified Python differences and assigned argument rewriting to a future translator. A future migrator was not an already delivered source-compatibility guarantee. |
| [26.1](https://mojolang.org/releases/v0.26.1/) and [26.2](https://mojolang.org/releases/v0.26.2/), January/March 2026 | Typed errors and explicit destruction, Copyable refining Movable, unified copy/move initializers, comptime control and def/fn unification made the native model more explicit. The [February proposal](https://github.com/modular/modular/blob/main/Mojo/proposals/fn-to-def-migration.md) and March release are distinct: the release made def nonraising by default and deprecated fn; a proposal's schedule is not proof of its removal date. |
| [1.0](https://mojolang.org/releases/v1.0.0/), [1.1](https://mojolang.org/releases/v1.1.0/) and [1.2](https://mojolang.org/releases/v1.2.0/), August–October 2026 | Released lambdas, unified Pointer/UnsafePointer operations, broader container resource support, further runtime-closure migrations, pattern matching and immutable StringSpan. Stability is [per contract/API](https://mojolang.org/docs/api-docs/stability/), not a claim that every library or ABI is frozen. |

Today's [vision](https://mojolang.org/docs/vision/) prioritizes portable compute over
quick surface-level Python compatibility. The [roadmap](https://mojolang.org/docs/roadmap/)
places dynamic classes/untyped variables in a later phase and explicitly says Mojo
“may or may not evolve into a full superset of Python.” Conversely, the current
[interop manual](https://mojolang.org/docs/manual/python/) still describes both
calling Python through unmodified CPython and calling declared Mojo bindings from
Python. The [25.3](https://mojolang.org/releases/v0.25.3/) and
[25.4](https://mojolang.org/releases/v0.25.4/) PythonObject changes made formerly
implicit conversions explicit because Python operations can raise; the 1.0 release
also improved CPython operator integration. This is a more explicit boundary, not
removal of ecosystem integration. The exact historical date at which all live
roadmap/FAQ pages stopped promising a superset is not established here.

The current model matters beyond kernels:

- **Values and ordinary syntax:** the [Python migration guide](https://mojolang.org/docs/manual/python-to-mojo/)
  distinguishes fixed-type native storage, homogeneous collections, machine-width
  Int and structs from Python objects. A default bracket literal now constructs
  Array, not List. PythonObject instead wraps a CPython value with dynamic operations
  and interpreter/runtime dependencies. Converting it to a native value is not merely
  adding a type annotation to Python semantics.
- **Ownership and references:** default arguments are immutable access; mut permits
  mutation, var receives an owner, ref forwards origin-parametric access, and out/deinit
  express initialization transitions. A local ref binding names a target; an ordinary
  variable initialized from a returned reference copies its target only when implicit
  copying is permitted. Pointer is the compositional address value for stored/nested
  references and explicit dereferencing. Do not treat the 2024 future first-class-ref
  discussion as a current alternative spelling of Pointer.
- **Copy costs and a documentation conflict:** the current
  [ownership page](https://mojolang.org/docs/manual/values/ownership/) still includes
  the removed body-triggered mutable-def example and says an unmarked var input can
  copy any Copyable value. The tagged [ImplicitlyCopyable contract](https://github.com/modular/modular/blob/mojo/v1.2.0/Mojo/stdlib/std/traits/copyable.mojo)
  instead restricts implicit copying when borrowed values are passed or assigned to
  owned positions; the [copy emitter](https://github.com/modular/modular/blob/mojo/v1.2.0/Mojo/lib/MojoParser/IREmitter.cpp#L1044-L1097)
  checks that marker and suggests transfer or explicit copy. List is not implicitly
  copyable. These claims were checked in source, not by running a new compiler.
- **Generics and callbacks:** [traits](https://mojolang.org/docs/manual/traits/) and
  [constraints](https://mojolang.org/docs/manual/metaprogramming/constraints/) support
  declared-interface checking alongside specialized code generation; that does not
  mean specialization and compile-time evaluation perform no further checking.
  [Closures](https://mojolang.org/docs/reference/closure-declarations/) separate
  borrowed, copied and transferred captures. A capturing nested def requires written
  capture conventions; [lambda](https://mojolang.org/docs/reference/lambda-expressions/) defaults omitted
  captures to imm, requires typed arguments, and defaults an omitted result to None
  rather than inferring it. Runtime closure arguments and thin function pointers
  remain distinct; some APIs, including [iter.map](https://mojolang.org/docs/std/iter/map/),
  still take a thin function as a compile-time parameter.
- **Failure and lifecycle:** [typed raises](https://mojolang.org/docs/manual/errors/)
  supports an error type, including Never for nonraising composition, while ordinary
  try/except/finally handles recovery. Automatic destruction is
  [ASAP, even within an expression](https://mojolang.org/docs/manual/lifecycle/death/),
  unlike Vero's specified owner cleanup regions. An otherwise unused lock guard may
  need an explicit final use. [Explicit destruction](https://mojolang.org/docs/manual/lifecycle/explicit-destroy/)
  can require a named completion operation; a raising deinitializer consumes the
  binding on failure as well as success. Neither ownership nor a nonraising signature
  alone promises recoverable completion or preservation of the original owner.

Representative **1.2.0 source declarations** expose everyday composition costs:

| API / tagged source | Contract consequence |
|---|---|
| [Dict.get](https://github.com/modular/modular/blob/mojo/v1.2.0/Mojo/stdlib/std/collections/dict.mojo): `get(self, key: Self.K) -> Optional[Self.V] where conforms_to(Self.V, Copyable)` | Missing is optional; success copies the stored value rather than lending it. Direct subscripting instead raises a typed missing-key error. Identical lookup intent does not imply identical ownership/cost. |
| [String constructor](https://github.com/modular/modular/blob/mojo/v1.2.0/Mojo/stdlib/std/collections/string/string.mojo): `__init__(out self, *, from_utf8: Span[Byte, _]) raises` | Validates and copies bytes into owned text; invalid UTF-8 raises. Lossy/unsafe constructors have separate contracts. Native text APIs distinguish bytes, codepoints and graphemes. |
| [FileHandle.read](https://github.com/modular/modular/blob/mojo/v1.2.0/Mojo/stdlib/std/io/file.mojo): `read(self, size: Int = -1) raises -> String` | Advances file position, collects bytes and validates/copies into text. I/O failure and invalid UTF-8 are possible; this is not zero-copy byte input. Explicit close raises but marks the handle closed even on failure; automatic destruction suppresses close errors. |
| [FileHandle.write_all / write_bytes](https://github.com/modular/modular/blob/mojo/v1.2.0/Mojo/stdlib/std/io/file.mojo) | write_all propagates failure and loops over short writes; Writer's nonraising write_bytes instead aborts on failure. Trait conformance can therefore change the available failure policy even for the same file. Neither is a whole-message retry receipt. |
| [time_function](https://github.com/modular/modular/blob/mojo/v1.2.0/Mojo/stdlib/std/time/time.mojo): `time_function[FuncType: def() raises -> None](func: FuncType) raises -> Int` | A runtime fallible callback is invoked once; failure produces no elapsed-time result. A separate nonraising overload exists; this overload does not itself quantify an arbitrary error E. |
| [List.deinit_with](https://github.com/modular/modular/blob/mojo/v1.2.0/Mojo/stdlib/std/collections/list.mojo): `deinit_with(deinit self, deinit_func: Some[def(var Self.T)], /)` | Supports explicitly destroyed elements by consuming each with a nonraising callback, then freeing storage. It is not a fallible-cleanup callback interface. |

For low-level work, the current [pointer model](https://mojolang.org/docs/manual/pointers/)
marks unsafe operations on a unified Pointer API; allocation and explicit destruction
remain available. Origins track dependencies, but the current roadmap still lists
finalizing container-interior origins and mutable aliasing as unfinished memory-safety
work. Neither the manual nor local port proves Vero-equivalent static exclusion.
Accelerator host APIs have moved into MAX; shared std.math/SIMD helpers do not make
file I/O, CPython objects or arbitrary cleanup device-portable. The 1.2 math changes
are a concrete source-reuse example, but their documented last-ulp and subnormal
limits show why shared source is not a bitwise numerical-equality guarantee.

For Vero, the strongest lesson is to remove body-dependent ownership surprises and
check ordinary library boundaries, not to copy Mojo's current keyword set. Its native
model deliberately traded Python semantics for clearer ownership and costs in several
places. Its own remaining distinctions—ref versus Pointer, thin versus captured,
ASAP versus explicit destruction, recoverable writing versus aborting Writer—must be
compared on complete programs rather than described as a uniformly simpler model.

Further histories should answer concrete questions, not supply another feature list:

| Priority / history | Comparison to carry through a complete program |
|---|---|
| First: [Swift ownership](https://github.com/swiftlang/swift-evolution/blob/main/proposals/0377-parameter-ownership-modifiers.md) through [Swift 6](https://www.swift.org/blog/announcing-swift-6/) | What happened when noncopyable resources, typed errors and concurrency were added to a value/COW/ARC language? Extract a borrowed-buffer callback, retain its result, then add failed completion and task transfer. Identify when explicit ownership/isolation helps and when defaults or wrappers move friction to callers. |
| Next: [Rust editions](https://doc.rust-lang.org/edition-guide/editions/index.html) through [Rust 2024](https://blog.rust-lang.org/2025/02/20/Rust-1.85.0/) | Which borrowing, capture and temporary-lifetime changes improved helper extraction, and which moved observable destruction? Follow a lending iterator and runtime-depth callback decoration through generic and erased interfaces; include diagnostics and compilation costs, not just accepted source. |
| Complement: [Julia performance guidance](https://docs.julialang.org/en/v1/manual/performance-tips/) and release history | When does generic scientific/library composition stop being predictably specialized? Follow a parser/report pipeline into runtime-selected callbacks and user numeric types; separate execution speed, allocations, compilation latency and invalidation. Do not mistake a function barrier for an ownership guarantee. |
| Complement: [Zig 0.15.1 I/O redesign](https://ziglang.org/download/0.15.1/release-notes.html) and subsequent releases | Did explicit allocators, errors and the Reader/Writer redesign improve composability across files, buffers and erased interfaces, or relocate state/lifetime obligations? Preserve partial writes, actual refused owners and failed finalization; do not credit manual lifetime discipline as static borrowing. |

These are recommended investigations, not completed historical reviews or adopted
Vero changes.

#### Access evolution and capture countermodels

**Primary-source review, 2026-11-16; no new execution or cost measurements.**
Swift's evolution shows why access conventions and first-class reference values are
complementary, not rival endpoints. [SE-0035](https://github.com/swiftlang/swift-evolution/blob/edf3d1b52952bf2fbe4b5531fa9d27e157fc88b7/proposals/0035-limit-inout-capture.md)
removed escaping inout shadow-copy capture: later writes could misleadingly stop
updating the original. [SE-0176](https://github.com/swiftlang/swift-evolution/blob/edf3d1b52952bf2fbe4b5531fa9d27e157fc88b7/proposals/0176-enforce-exclusive-access-to-memory.md)
adopted exclusivity with static and dynamic enforcement. Ownership conventions and
noncopyable values followed in Swift 5.9, noncopyable generics in 6.0, and
[non-escapable types](https://github.com/swiftlang/swift-evolution/blob/edf3d1b52952bf2fbe4b5531fa9d27e157fc88b7/proposals/0446-non-escapable.md)
in 6.2. Copyability and escapability are separate constraints; a resource-capable
generic interface must account for both.

[Swift 6.4](https://www.swift.org/blog/swift-6.4-released/) ships safe Ref/MutableRef
types and borrowing accessors. The reviewed
[6.4.2 MutableRef source](https://github.com/swiftlang/swift/blob/83eb12448e4323abbf81b0153dced2faff02d22f/stdlib/public/core/MutableRef.swift)
is noncopyable/non-escapable and exposes a mutating accessor: a let descriptor cannot
mutate its target. [SE-0519](https://github.com/swiftlang/swift-evolution/blob/edf3d1b52952bf2fbe4b5531fa9d27e157fc88b7/proposals/0519-ref-mutableref-types.md)
explicitly leaves immutable-exclusive access or reborrowing as future remedies.
Its proposed target-binding sugar is also future work; the shipped types remain
useful for replacement, generic storage and transport. Do not cite Swift as having
only call-scoped inout access or treat those future directions as delivered.

Swift's consuming generic and concrete inputs both transfer MutableRef; an annotation
does not silently introduce reborrowing. Nonescaping inout-capturing callbacks instead
support repeated scoped mutation. Ordinary escaping captures may retain shared boxed
state and dynamic exclusivity; that is not Vero's exclusive environment contract.
Together with Mojo's removal of body-selected mutable-def entry copies above,
this history supports stable ownership/access boundaries: later annotations or body
edits should not silently replace descriptor transport with a different operation.
It is not evidence that local type inference or demand-inferred borrowing is bad.
Keep access, descriptor transport, owning snapshots and escape separate, rather
than importing Swift's conventions or hidden storage wholesale.

Rust's [unique-immutable capture](https://doc.rust-lang.org/reference/types/closure.html#unique-immutable-borrows-in-captures)
is a direct countermodel to requiring a writable descriptor slot for a borrowed
closure to mutate its target. It uniquely borrows read-only descriptor storage,
without granting replacement or arbitrary shared aliases. The reference makes this
a capture-only capability, not a writable public reference type. That extra access
case buys helper extraction; it still requires real uniqueness and lifetime checking.

[Hylo's pinned tour](https://github.com/hylo-lang/hylo-lang.github.io/blob/ce926111ddcda6d88edda7011bbc0d019349f4b6/src/content/docs/docs/user/language-tour/functions-and-methods.mdx)
instead uses let/inout/sink/set conventions and scoped projections. A read-only
projection is not Vero's immutable descriptor carrying exclusive target authority.
The tour specifies captures, but the reviewed
[native capture lowering](https://github.com/hylo-lang/hylo-new/blob/140dadc9b14a4a8b95aaca663b5c2a38f3d677f5/Sources/FrontEnd/IR/IREmitter.swift#L1837-L1839)
is incomplete; the [local projection probe](probes/hylo/README.md) does not qualify
stored captured callbacks. C++23's
[shallow const handle](https://timsong-cpp.github.io/cppwp/n4950/unique.ptr.single.observers)
permits mutable target access without descriptor replacement, but does not enforce
static uniqueness or prevent dangling captures. Its
[capture contract](https://timsong-cpp.github.io/cppwp/n4950/expr.prim.lambda.capture)
also leaves capture-member initialization order unspecified. Neither model is evidence
to discard Vero's checked dependencies or specified construction/cleanup order.

These are contrasting source contracts, not a vote for one language. Recheck the
pinned release/source boundaries before extending these observations to later APIs.

#### Vero's selected boundary

The [ownership chapter](../docs/spec/02-ownership-and-borrowing.md) is the
semantic owner. The earlier evaluation used separate target-binding spellings
and required explicit exclusive children even at known call inputs. That
variant is superseded. Vero now binds first-class descriptor values. Fields,
indexing and borrowed receivers project through them; bare scalar operations
use an explicit `deref`. The [numeric operators](../docs/specimens/numeric-report/operators/lib.vro)
exercise a real `Add` implementation on shared references, distinct from an
owning `Add` that can return the refused number.

Vero and Rust both reborrow at selected call sites; their scope and preparation
rules are not identical. For Rust, the [two-phase guide](https://github.com/rust-lang/rustc-dev-guide/blob/bc3f08932e050f20114773c68ee5e616f796051d/src/borrow-check/two-phase-borrows.md)
(primary revision bc3f089, checked 2026-11-16) identifies implicit mutable
receivers, mutable argument reborrows and overloaded compound assignment as
two-phase candidates, not explicit `&mut`. In Vero, a known exclusive input
also accepts an explicit borrow of owned storage as a direct reservation.
A computed reference does not reserve, and an opaque by-value input cannot
insert a reborrow based on a later specialization. See the
[closure controls](../docs/specimens/closures/README.md) for observable
differences among lending, acquisition and capture.

The [borrowed scalar review](../docs/specimens/stdlib/README.md#borrowed-scalars-and-descriptor-edits)
compares an indexed histogram, an actual borrowed map counter and a pool that
holds an exclusive reference as its item. Snapshot and alias are not
interchangeable. An integer snapshot can finish its loan; a copied shared
descriptor retains the actual backing. Neither a type annotation nor a
failed operator/access check selects a different layer.

One-layer scalar operator projection would shorten some updates without changing
descriptor transport. It would still distinguish `p += 1` (referent) from
`p = q` (descriptor), and make a concrete scalar behave differently after
extraction to a rigid type parameter or nominal replacement. Unrestricted
projection also interferes with existing operators on reference types. The
selected source keeps explicit target selection; broader projection remains
unchosen. This is not an empirical comparison of the languages' authoring cost.

Any selected shorthand must preserve actual shared clamping, parent suspension,
descriptor-storage leases and cleanup publication. Neither a marker nor its omission
proves a host/device transfer, a deep copy, a retain-free path or target eligibility.
Device address spaces, remote loads and asynchronous retention make those boundaries
more important, not a reason to require CPU-style pointer plumbing everywhere.

### Printing, defaults and callable contracts

**Primary source/contract review, 2026-11-17.** A default stdout destination is
established practice, but superficially similar printing APIs make different
ownership and error choices:

| Reference | Destination and failure contract |
|---|---|
| Python 3.15.1 [print](https://docs.python.org/3.15/library/functions.html#print), [implementation](https://github.com/python/cpython/blob/v3.15.1/Python/bltinmodule.c) | One function accepts file=writer; its None sentinel looks up current stdout at call time. Dynamic conversion/writer exceptions are not a fixed destination-specific error type. Ordinary Python default expressions instead run once at definition. |
| Swift 6.4.2 [print source](https://github.com/swiftlang/swift/blob/swift-6.4.2-RELEASE/stdlib/public/core/Print.swift) | One user-facing name, two overloads: stdout and an explicit inout TextOutputStream. Any variadics; nonthrowing output, not a generic destination default or typed recoverable writer failure. |
| Mojo 1.2.0 [print source](https://github.com/modular/modular/blob/mojo/v1.2.0/Mojo/stdlib/std/io/io.mojo) | Borrowed heterogeneous values and file=stdout coexist. The destination is a RawFileDescriptor value, not arbitrary borrowed W; CPU full-write assertions are not recoverable W.Error. |
| Zig 0.17.1 [debug printing](https://codeberg.org/ziglang/zig/src/tag/0.17.1/lib/std/debug.zig), [Writer](https://codeberg.org/ziglang/zig/src/tag/0.17.1/lib/std/Io/Writer.zig) | Debug convenience targets stderr and ignores errors; ordinary writer.print returns WriteFailed, with detailed failure held by the concrete writer. Destination and flush are explicit. |

Swift [SE-0347](https://github.com/swiftlang/swift-evolution/blob/d0e50d90a107e70ffc9a2a57ce182d82244bd642/proposals/0347-type-inference-from-default-exprs.md),
implemented in **5.7**, addresses the actual generic-default problem: a default's
independent concrete type can constrain a generic parameter when its argument is
omitted. Previously requiring validity for every replacement encouraged overload
matrices, constrained-extension tricks or existential workarounds. This feature
is separate from Swift's standard print overloads and its inout rules. Neither
mechanism is required to offer a stdout convenience.

Vero instead restricts parameter defaults to checked constants that add no
inference constraints. C++23's
[draft N4950 deduction rule](https://timsong-cpp.github.io/cppwp/n4950/temp.deduct.type)
also excludes a parameter using a default from template deduction; its runtime
default expressions are not the selected Vero model.

Separate `print` and `print_to` names preserve the actual writer and error without
overloads, omission-specific inference or any implicit flush. The
[Write-only forwarding control](../docs/specimens/numeric-report/application/workflow.vro)
still requires 17 rendered bytes and a retained Summary through two helper layers.
Likewise, `summarize` supplies the policy to `summarize_with`. These pairs require a
second name and give up storing one item with both shapes. A named wrapper handles
fallible or effectful preparation with ordinary acquisition and cleanup; supporting
arbitrary mixed omissions with that behavior is not part of the default contract.
None of these comparisons executes Vero or establishes its error, backing or
optimization contracts. Swift's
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
Vero now preserves declaration-owned defaults when the checked item type or nominal
call lookup still identifies that declaration, including local/generic storage and
identity transport. A pointer, opaque interface or abstract callable bound exposes
only full arity; no eventual specialization or runtime target recovers defaults.
The [complete callers](../docs/specimens/numeric-report/application/README.md#canonical-defaults-and-full-arity-projections)
compare both boundaries and a refusing effectful prologue. This chooses more
identity-sensitive typing over the original syntactic declaration-call whitelist,
not optional-slot reflection or initializer forwarding.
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

#### Padded hex and deferred formatting

The [bad-page diagnostic](../docs/specimens/fixed-page/README.md#rendering-a-bad-tag)
needs two padded bytes in a sentence and must still report the original bad
byte after its buffer is repaired. It should render to a fallible sink or into
owned text without having two definitions for the sentence.

| Route | What the program spells and what it gets |
|---|---|
| [Runnable Vero](../examples/fixed-page/diagnostic.vro) | `hex(value, min_digits: 2)` and one `Display` work with `TextBuilder` and an explicit stdout sink. The runnable example prints a hexadecimal page offset; the design variant and the controls below print a decimal offset. The Vero [refusal control](../tests/fixtures/traits/display_refusal.vro) stops after a partial offer and keeps the error's actual backing without retaining the request. This route does not implement a format string or a generic adapter over `Write`. |
| [Rust 1.100.1](rust/controls/page_diagnostic.rs) | `{:02x}` is shorter at each field. A `Display` impl works in both `writeln!` and `format!`. The streamed case retains exactly the accepted prefix and the sink's actual error, and does not try another write or flush after refusal. The owning case assembles the diagnostic before output. |
| [Zig 0.17.1](zig/controls/page_diagnostic.zig) | `{x:0>2}` separates radix and zero fill in a compile-time format string. `bufPrint` produces the same line in caller storage and doesn't truncate `100` to two digits. This check does not exercise a failing writer. |
| [Mojo 1.2.0](mojo/controls/format_capture.mojo) | `hex(value)` returns an owned `String` and permits a custom prefix. Its tagged [`String.format` helpers](https://github.com/modular/modular/blob/mojo/v1.2.0/Mojo/stdlib/std/collections/string/format.mojo) don't offer width/precision specifiers. A deferred `t` string is a different object: it reads the captured scalar after that scalar changes, while the earlier owned hex string retains the original value. |

The three focused controls ran on macOS arm64 (Mojo build `2016d0cd`). Mojo's
[reference-capture change](https://github.com/modular/modular/commit/e6aeb52d7f)
explains why the same template used to retain some small captured values by
copy. It changed the observed value in order to make capture behavior
consistent. This result does not establish Mojo's writer-error or allocation
behavior. Rust and Zig's DSL keeps a single sentence easy to scan; explicit
Vero adapters are wordier, especially when widening bytes to `u64`.

For padded unsigned hex, keep the presentation as a typed value. The Vero
formatter can be composed without a format parser, and the actual error byte
is captured by the diagnostic rather than left to a deferred template. This
is not a decision against richer format strings: alignment of a prefixed
number, precision, or columns containing user-defined text may justify a
composable width/fill mechanism. `f` remains owned interpolation; direct
`print_to` does not construct that string or perform a retry. The
[aligned-field control](probes/fields/README.md) goes beyond digit padding:
adding an annotation changes the width of the complete label. It compares
bounded one-pass staging with the outer width syntax on custom formatters.
The [text-to-byte control](probes/text-write/README.md) distinguishes direct
streaming from assembly when a writer refuses inside a UTF-8 scalar.

```sh
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
rustc --edition=2024 comparisons/rust/controls/page_diagnostic.rs -o "$work/page"
"$work/page"
zig test comparisons/zig/controls/page_diagnostic.zig --cache-dir "$work/zig"
mojo run comparisons/mojo/controls/format_capture.mojo
```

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
avoids those runtime-expression questions for fully applied queries. Every invocation
type/const binder must be applied, even for an independent output. A rigid outer T
is an application, not an unresolved binder. Fresh origins may remain only when the
public result is structurally independent of them; absence of a receiver loan alone
cannot prove equality of origin-indexed opaque identities.
The [cache](../docs/specimens/numeric-report/application/cache.vro) exposes the
limit of result projection: an unchanged void installer with a type-selecting
inline default has no result carrying that default's type. Vero chooses a named
producer and ordinary applied result family instead of parameter/default metadata.
A type-selecting inline default is not a Vero parameter default. The named
producer is a real API restructure, not a reflection facility.

PolicyCache stores an ordinary F, its producer C and policy P, with C:fn(T)->F.
It needs neither an output query nor Ranked merely to store/invoke that F. install constructs
a selection before calling full-arity install_with; the supplied path accepts that
same F directly and has no unused minimum owner. Replacement destroys the
old selection before the checkpoint, and field cleanup ends the installed selection
before its producer and policy. Removing the unused minimum deliberately changes
construction/destruction and policy-call counts; the [application expectations](../docs/specimens/numeric-report/application/README.md)
record those changes rather than claiming equivalence with the old installer.

Fixed-T storage/forwarding carries F directly. A fallible construction helper can
return Result[F,E] before installation; the checked-threshold control refuses overflow
without running installation policy or replacing the prior selection. Naming anonymous
results is an alternative to threading F, not a requirement imposed by this cache.
The generic drive_maker separately requires a public family across scalar and affine
T through the named Maker.Selection[T] relationship. A scalar result's Copy promise
belongs to that family's guarded bound, not to C itself; the affine result need not
be Copy. Its explicit domain T:Ranked+Sized admits storage of T; merely declaring a
family binder does not imply Sized. An opaque producer must
publish this conditional guarantee rather than leak a private property. A fresh
receiver origin is excluded from SnapshotMaker's result identity, while actual
captured data dependencies remain checked. SnapshotMaker's implementation equation
names its existing public opaque call output. A zero-state SelectorMaker wrapper
adapts the ordinary free generic make_selector, which remains directly Fn-callable.
The scalar fixed-T cache closure borrows the actual C; the affine closure owns that
same C. Selection cleanup precedes that producer environment and C, then policy,
without replacing a stateful maker with a fabricated duplicate.

### Factory identity and conditional properties

The integrated [factory/cache source](../docs/specimens/numeric-report/application/cache.vro)
compares a zero-state free-function provider and the actual configured opaque
producer through the same driver. A callback must survive its local maker while retaining a borrowed affine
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
ordinary type/family bounds rather than an opaque-specific flag. GHC's
[quantified constraints](https://ghc.gitlab.haskell.org/ghc/doc/users_guide/exts/quantified_constraints.html)
illustrate public conditional evidence and its overlap/termination costs; they are
not evidence of Vero Copy or destruction semantics. The selected finite positive
guards introduce no new binders or negative reasoning. They still add proof and
diagnostic work that must be qualified, not declared free.

For unknown indexed results, Rust's [associated-family rules](https://doc.rust-lang.org/reference/items/associated-items.html#associated-types)
and GHC's type families provide named relationship countermodels; their full feature
sets and restrictions are not Vero's contract. Vero selects named first-order
origin/type/const associated families rather than a second public structural
signature-witness mechanism. A parameterized InstallAt[T] trait with an ordinary
associated Keep is another coherent organization, but the chosen Maker names one
relationship across its admitted T domain directly.

This does not automatically form a Maker implementation for an unchanged generic
function or anonymous literal. Explicit provider implementations and fixed-T
closure adapters are real authoring costs compared with structural conformance.
The benefit is one named indexed relationship model shared with lending, not a
claim that compilers are automatically cheap or source always shorter. The
implementation equation may query an existing fully applied public output; it
cannot inspect specialized bodies, secretly narrow a family domain or leak private
Copy. Public formation requirements include symbolic layouts, so an array family
cannot promise Array[T,N] for negative or oversized N. Rigid fully applied heads,
declaration-checked equations and finite shared normalization budgets exclude
constructor parameters, arbitrary type functions, reverse input inference and
unbounded proof search. Generated opaque result families remain; universal
known-output contracts such as for[T] fn(T)->T do not need a named output family.

Naming a producer changes the old void installer and gives up retroactive naming
of an arbitrary inline default. The split makes the ownership boundary clear:
preparation can consume the affine minimum without leaving an unavailable slot in
an installer's signature. It makes construction a reusable
operation with its own declared ownership and result identity. Neither that result
family nor a named associated type provides a general executable omission-forwarding
decorator. Value defaults remain owned by canonical declarations; exact-item
transport can retain that identity, but complete abstract callable interfaces and
ordinary wrappers do not inherit omission.

These are source/contract comparisons, not measurements of authoring speed,
normalization cost, performance or whole-language soundness.

### Stored runtime policy composition

The [worked application](../docs/specimens/numeric-report/application/README.md#stored-policy-composition)
keeps one ordered plan across report batches. Configuration chooses length, order
and repetition; only reached stages advance, and earlier effects survive later
rejection. Loading, policy invocation and writing an already-computed Summary are
separate operations. A threshold-only path/report convenience cannot stand in for
output of an arbitrary configured result: reloading and recomputing changes both
the selected data and stateful effects.

A flat typed List[Step] supports this runtime configuration over an application-owned
grammar. It needs neither recursive boxing nor target storage per entry. Separate
configuration from mutable state, validate before allocation, reserve the complete
entry count, and publish only a complete plan. This permits a typed non-resumable
construction error without pretending to return progressed factory state. The guide
owns its exact state, failure and completion observations.

**Private representation is not an erasure requirement.** An application enum can
contain a provider's public nominal type while its fields remain private. Assembly
knowledge may change without exposing those fields or changing a generic executor.
A common two-word state record plus an evaluator pointer also covers the scalar
Minimum/Budget/EveryNth rules, though its word meanings are a provider convention.
An owning enum can cover resource-bearing providers too; its configuration need
not be Copy merely because the scalar configuration was. These alternatives have
different costs, but runtime order or private fields alone does not select erasure.

[Rust and Go kernels](probes/policies/README.md) exercise closed data and a stronger
open-provider model at the already-parsed reporting stage. They do not implement
the loader, full application, recoverable allocator protocol or Vero semantics.

| Model | Ordinary helper and stored chain | State, failure and cleanup consequences |
|---|---|---|
| Rust | Generic F: FnMut reporting; &mut F forwarding; Vec of Box[dynamic FnMut] targets with an explicit environment lifetime | Fresh constructors create independent state. Moving an owner preserves its target; references retain actual loan restrictions. Private owned state and borrowed cleanup counters fit. Box construction plus vector insertion does not supply typed refusal returning the actual F |
| Go | Function-value helper, Reports receiver and slice of predicates | Function copies share environments, unlike fresh stateful constructors. Private slice data fits. managedPlan plus defer/Close supplies explicit normal/skipped resource cleanup; aliases remain possible and invocation after close is checked dynamically |
| C++23 | Generic lvalue-reference helper, vector of std::move_only_function<bool(uint64_t) &> | Move-only targets fit; the qualifier controls invocation category, not exclusive alias safety or reference lifetime. Construction may throw, including bad_alloc. Catch/expected alone does not return the unchanged actual F |
| OCaml | Function-valued helper, list of predicates and List.for_all short-circuiting; fresh ref cells in each constructor | Function copies share captured cells. Owned-resource scope/close must be explicit; affine environments and deterministic destruction do not follow from the function type. This is a contract comparison, not a newly executed full-u64 port |

Those models establish that an open owned chain is possible, not that this report
needs one. Requiring arbitrary new target types behind an unchanged runtime slot
would select a stronger extensibility boundary. Before choosing its Vero interface,
exercise fresh borrowed row-key inputs across documents as well as scalar inputs,
owned state, admission/refusal, removal/replacement and cleanup. A fixed value A/R
wrapper does not express every such invocation relationship. Separately managed
backing with borrowed erasure is another alternative, not a self-contained owned
chain. The [roadmap](../docs/roadmap.md#5-reconsider-excluded-extensions-only-at-their-boundaries)
keeps that question open; no standard erased owner is selected from this scalar case.

Snapshot comparisons must preserve semantics, not just spelling. Explicit Vero
value capture fixes the threshold; Go can snapshot a constructor's value parameter,
whereas capturing an outer mutable variable shares it. A Copy callable acquired by
value may copy its private state in Vero or Rust; borrowing the stored callable avoids
that fork. Go/OCaml function copies share captured cells instead. Changing bool
policies to Result requires changing contracts/providers or explicit adapters in
each model; none gets implicit lifting. Partial data alongside an error is ordinary
Go too, not evidence that only a nested Result can preserve work.

The [intended Vero report](../docs/specimens/numeric-report/application/README.md#pass-a-predicate-or-lend-a-continuing-policy)
uses one generic value input for the caller's choice of a fresh environment, a
shared view, or an exclusive loan. Rust's tested `F: FnMut` route is close:
pass the value or a reference with the needed callable capability. In the
[tested Mojo 1.2 control](probes/policies/README.md#interleaved-batches-after-sum-refusal),
the same unmarked argument syntax works for both callbacks; the capture list
makes it clear whether the closure owns a copy or refers to the caller's state.
Gleam instead returns the continued immutable plan in both outcomes.

An exclusive-only report input makes an ordinary threshold appear to need
writable caller storage. Separate shared and mutable entry points would avoid
that but offer no new operation for this workload. Inferring a borrow into a
generic value input would also shorten calls, but extraction could then change
whether a callback transfers or remains available. The single input preserves
the ordinary value rule; its cost is spelling a retained callback's borrow and
explicitly reborrowing a child when forwarding an existing exclusive descriptor.
The [sort-and-search caller](../docs/specimens/stdlib/ordered/lib.vro) already uses
the same shape to invoke one retained comparator in both phases. This is a
source design decision, not new Vero compiler support.

Primary contracts reviewed 2026-11-17: Rust 1.85.0
[FnMut and mutable-reference forwarding](https://doc.rust-lang.org/1.85.0/std/ops/trait.FnMut.html),
[trait objects](https://doc.rust-lang.org/1.85.0/reference/types/trait-object.html),
[default object lifetimes](https://doc.rust-lang.org/1.85.0/reference/lifetime-elision.html#default-trait-object-lifetimes),
and [Box construction](https://doc.rust-lang.org/1.85.0/std/boxed/struct.Box.html#method.try_new);
Go 1.27's [closure-variable contract](https://go.dev/ref/spec#Function_literals);
C++23 [N4950 move_only_function](https://timsong-cpp.github.io/cppwp/n4950/func.wrap.move);
OCaml 5.4 [List.for_all](https://ocaml.org/manual/5.4/api/List.html#VALfor_all).
The pinned experimental Box.try_new returns AllocError, not (F,error); ordinary
Box.new does not expose recoverable refusal. C++ may move/relocate targets, so logical
release is not a count of every physical destructor. Rust's
[Vec guarantees](https://doc.rust-lang.org/1.85.0/std/vec/struct.Vec.html#guarantees)
leave element destruction order unspecified, unlike
[array/owned-slice destruction](https://doc.rust-lang.org/1.85.0/reference/destructors.html).
The latter is first-to-last; moved closure captures have unspecified order.
Native versions and scope belong to the kernel guide. No allocator, dispatch-cost,
authoring-speed or whole-language soundness ranking follows from those runs.

The [interleaved batch control](probes/policies/README.md#interleaved-batches-after-sum-refusal)
forces the policy-state question without text parsing. In Gleam and Elixir,
returning the prior plan on overflow would quietly refund a budget slot. Their
immutable variants return the updated plan even on failure; the caller can still
reuse stale state intentionally or accidentally. Rust and Vero can lend the
continuing state instead. Go's closure version updates it in place but copies
of the closure still share that state.

The [Vero batch helper](../docs/specimens/numeric-report/application/batches.vro)
spells the continuing interface `keep: mut P` instead of taking an owning
`P` that might itself be a reference. A caller borrows the selected plan once;
another generic helper forwards that child without another written `mut`.
Neither the success nor the error needs to carry policy state. Keep the owning
callable route for APIs which intentionally consume or snapshot the environment.
This is an API choice within the existing reference rules. It does not justify
automatic referent binding inside `match mut` or a special failure syntax.

### Synchronous event composition

The [native callback reference](probes/callbacks/README.md) strengthens the scalar
policy comparison: independently authored providers have private state and cleanup,
each dispatch borrows fresh payload bytes, an actual affine error stops the walk,
capacity refusal returns the actual provider, removal returns its owner, and shutdown
cleans remaining registrations in order. Both an application enum and explicit owned
erasure satisfy the same trace through one unchanged generic host.

This falsifies a too-strong premise: an unchanged host library, resource-bearing
providers, runtime order and fresh borrowed payloads do not by themselves require
erasure. The application enum and error adapters change when a provider is added;
the generic host does not. The enum carries largest-variant storage and assembly
maintenance; an owned erased interface removes that central sum at the cost of
environment representation, dispatch, capture validity and admission/deallocation
contracts. The native Box route constructs targets before admission and supplies no
typed allocator refusal. Neither representation has a measured performance advantage.

A stronger open-world requirement is different: admit independently introduced target
types without extending the concrete registration vocabulary. Scoped borrowed erasure
also differs from owning registration: removing a borrowed descriptor does not
destroy caller-owned state or automatically shorten the registry's origin obligations.
Immediate destruction needs an ownership/scope protocol. Reentrant removal would need
a further explicit policy for active calls, deferred cleanup and failure; this kernel
does not select one.

Use the enum for the bounded statically assembled task; use the selected
[erased interface](../docs/spec/06-callables-and-erasure.md#dyn-compatibility-object-safety)
when independent providers must fit behind a fixed registration contract.
Neither choice is a universal winner.

The [refill control](probes/callbacks/README.md#refill-a-callers-scratch-buffer)
distinguishes independent owned errors from errors that can return the input
view. Rust can erase a method returning the concrete `Refusal<'input>` family;
its dyn-compatible method cannot use a generic associated type for that family.
Vero's intended erased handler uses a public equation for all invocation origins.
That contract is separate from the implementation status of vtables and families.
While a raw failure survives host removal, it still prevents its input's reuse.
Copying only slot, marker and length at the refill boundary retains precisely
the needed diagnostic. Go's stock scanner illustrates the alternative: the old
slice can observe overwritten bytes, while the explicit snapshot stays stable.
No new callable or capture syntax is needed for this edit.

### Import spelling, scope and file splitting

The word import is common to Python, Go, Swift, Kotlin, Java, JavaScript/TypeScript,
Haskell and Gleam. Rust uses use, C# using, OCaml/F# open, and Zig @import. Spelling
alone predicts neither loading effects nor privacy. Vero's choice and grammar belong
to [Core](../docs/spec/01-syntax-and-modules.md#modules-imports-and-visibility).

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

The 2026-11-17 selection adds a dependency-root export boundary without another
module syntax. Cooperating modules can use each other's pub interfaces; external
clients see deliberate root exports, not every helper reachable by a filesystem
path. [Rust privacy and re-exports](https://doc.rust-lang.org/reference/visibility-and-privacy.html)
demonstrate that a public type can be exported through a facade while its original
module path stays inaccessible. Vero does not import Rust's full visibility lattice
or implicit descendant access. Keeping all pub helper paths externally importable
was simpler, but defeated that refactor boundary and made a root API artifact an
incomplete account of nameable exports. Explicit root membership/export graphs cost
build metadata and facade maintenance. They do not require package distribution,
stable ABI, or permission to access private fields through an alias.

#### Source participation is separate from module identity

[Go's build and test commands](https://pkg.go.dev/cmd/go#hdr-Test_packages)
select a different set of files for tests: `_test.go` can extend the package
under test or exercise only its exported API from a separate test package.
[Build constraints](https://pkg.go.dev/cmd/go#hdr-Build_constraints) also select
sources by target, via filename conventions or `//go:build` conditions. Ordinary
file splitting stays cheap; to understand a nondefault build, a reader must know
both the selection rules and the active configuration.

[Rust's module declarations](https://doc.rust-lang.org/reference/items/modules.html)
make inclusion explicit, with `cfg` for conditional modules. [Cargo build
scripts](https://doc.rust-lang.org/cargo/reference/build-scripts.html) put generated
outputs in `OUT_DIR`, which can persist across builds. Rust separates generated
outputs from hand-edited files, but the build logic must account for their inputs,
selection and staleness. [TypeScript file modules](https://www.typescriptlang.org/docs/handbook/2/modules.html)
make per-file dependencies visible; they do not give two files one private
namespace by default.

Disposable parser probes on macOS arm64 (Go 1.27.4, Rust/Cargo 1.100.0)
checked these distinctions. Go discovered a split private helper without a
manifest edit; `go list` separated ordinary, private-test and external-test
files and selected different implementations under `GOOS=darwin` and `linux`.
Both tests ran on macOS only. Removing a required generated declaration failed
compilation; replacing it with a stale but well-typed value built successfully
and failed the behavioral tests. Rust ran a private unit test and an integration
test using an explicitly selected platform module; an undeclared scratch file
containing `compile_error!` did not participate. In a separate Cargo probe, a
fresh build without generator input failed because the included output was
absent. A build with the input passed; removing it again still passed because
that build script left its previous `OUT_DIR` output in place. This is a bug in
the probe generator, not a claim that Cargo always serves stale source. It
shows why a separate output directory alone is insufficient.

The [selected Vero contract](../docs/spec/01-syntax-and-modules.md#modules-imports-and-visibility)
keeps automatic discovery for ordinary files and treats build-selected inputs
separately. An all-explicit source list avoids accidental inclusion but taxes
routine file splitting. Treating every on-disk source as active avoids that edit
but cannot distinguish tests, mutually exclusive implementations, and stale
build artifacts. Inspectable membership preserves the useful parts of each.
These probes do not qualify Vero loading or select its tooling syntax.

#### Project selection without a root flag on every command

A local Cargo 1.100.0 probe found the enclosing `Cargo.toml` from a source
subdirectory, found no manifest from an unrelated directory, and selected the
same project from there when given `--manifest-path`. A Go 1.27.4 probe with
`GOWORK=off` selected different `go.mod` files when run at an outer module and
at a nested module. See [Cargo's project lookup](https://doc.rust-lang.org/cargo/commands/cargo-locate-project.html)
and [Go module roots](https://go.dev/ref/mod#modules-overview). Both approaches
make a declared project cheap to select locally and allow an explicit selection
when a tool is invoked from elsewhere. Neither requires guessing the project from
version control or from the files its imports happen to reach.

Vero also has source-path commands. If project discovery always starts at the
working directory, `check /path/to/project/parser` can pick an unrelated
project. If discovery starts at the named target, both a terminal and an editor
can check the same source from any working directory. A project command with no
source path can still start from the working directory. Explicit project selection
is needed for alternate build configurations; it must diagnose a target outside
that project's declared source roots rather than changing ownership. This choice
concerns tool invocation, not the identity of modules or the spelling of a manifest.

## Effects, failure control and suspension

**Assessment: 2026-11-15; Result-first direction adopted.** Use ordinary recoverable
outcomes, concise explicit propagation and lexical returned-value recovery as the
whole-language baseline. Do not add a second normal throwing-function model or general public
effect rows from this assessment. Choosing Result does not automatically select
every Try/FromResidual conversion rule. The propagation protocol, temporary regions
and supported carriers must obey the same value, interface and cleanup contracts.
This is comparative rationale, not compiler qualification or a semantic owner;
[Core](../docs/spec/04-control-and-errors.md#result-first-error-handling) owns the accepted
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
propagation convenient, while retaining defined traps for bugs and explicit caller
policies for fatal allocation or output failure. Ordinary allocating APIs now use
[typed refusal by default](../docs/spec/03-data-and-containers.md#allocation-policy-hosted-convenience-over-recoverable-primitives), not a fatal
hosted convenience paired with a try_X alias. It replaces the draft's typed
channel, not the existing ownership or cleanup obligations. A new Result-producing
block is not adopted with this choice. General resumable control remains a separate
question with stronger obligations, not an assumed destination. The
existing corpus and primary-source review support this recommendation; no new
execution or performance comparison is claimed.

### Upstream choice and state examples

[Koka 3.2.9's parser sample](https://github.com/koka-lang/koka/blob/facb7932ce6871fdb063f762a304bd8238f35fba/samples/handlers/parser.kk)
uses the same grammar with a handler that returns either all solutions or the
first. Running that file unchanged with `koka -e parser.kk` on macOS arm64
printed `[(7,""),(3,"*3"),(1,"+2*3")]` and then `[(7,"")]`. The sample is
linked rather than vendored. The branch effect can resume more than once;
ordinary Vero failure propagation does not replay a suffix of the parser.

[Effekt's regions example](https://effekt-lang.org/tour/regions) provides a
separate source-only control: a variable outside the choice handler retains
the first branch's mutation on the second resumption, while one defined inside
backtracks. Compare that placement-sensitive behavior to the report's explicit
requirement that spending a policy slot survives sum failure. Do not infer a
Vero borrowing contract, transactional resource rollback, or host/GPU result
from either example.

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
function through Try, while catch handles a returned value. The revised accepted
design retains successful operand auxiliaries in the surrounding expression region
and ends failed-operand auxiliaries before the handler; the current compiler's older
both-path head cleanup is separate implementation evidence. Replacing either with a throwing scope changes control and temporary
lifetimes. Specify outgoing payload protection, abandoned call/construction reservations, partial
initialization, handler selection during cleanup, and a failure raised by cleanup.
Drop cannot silently acquire a new recoverable-abort path that skips remaining
normal destruction. Typed abortive edges could use explicit return/cleanup blocks;
they need not use host unwinding or change the no-unwind trap contract.

The [retained completion program](../docs/specimens/streaming-pipeline/retained/lib.vro)
is already a control-inversion alternative with a precise live state: Pending owns
the actual successful U and failed output. Its [caller guide](../docs/specimens/streaming-pipeline/README.md)
owns exact retry and abandonment observations. A handler can encode this policy too,
but resuming or retrying the whole body is not equivalent. An Err that accepted a prefix
must advance that attempt's cursor before retrying only its suffix on the same live
output. Abandonment discards pending bytes; neither cancellation nor Drop certifies
flush, release or external completion.

The [combined loader growth case](../docs/specimens/error-composition/README.md#diagnostics-recovery-and-retained-completion)
now separates diagnostic refusal, body failure and completion refusal in one caller.
It retains the actual load error together with a logging failure, repairs that input,
and retains the successful document through completion-only retry or abandonment.
Body(E) retains only E's declared owners; preserving a document there requires
packaging it explicitly. This reaffirms Result plus ordinary typed survivor policies
for the selected baseline, not a universal completion framework. Typed abortive or
contextual forwarding remains a serious authoring countermodel, especially for
independent leaf failures, but still needs those local owner transfers and cleanup
boundaries. This source integration adds no compiler/native qualification.

### Public effects must account for destruction

This complete illustrative baseline program never invokes its callback, yet prints
`unused callback` on normal completion. This is a source-level expectation, not a
compiler-qualified specimen:

```vero
struct Trace { label: TextView[origin static] }
impl Drop for Trace {
    fn drop(self: mut Self) { print_or_exit(self.label) }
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

The [hosted report delivery probe](probes/policies/README.md#exact-delivery-and-flush-retry)
adds an exact 17-byte message and a real file behind a Go buffer. It separates
an injected refusal before flush (retry is possible) from a partial error
during a stock buffer's drain (the error is sticky). On full acceptance with
an error, neither route permits replaying the accepted bytes. The selected
[Vero interface](../docs/spec/07-numerics-and-text.md#exact-write-progress)
returns a count and status separately so the progress loop accounts for the
offer once, before inspecting its status. A result with a count in both arms
can represent the same outcomes, but would split that accounting across
success and error. The convenience `Write` surface stays separate; a stage
label or arbitrary sink error is not an exact report cursor.

For the ordinary report, Go's [standard streams](https://pkg.go.dev/os@go1.27.4#pkg-variables)
are file handles; its optional buffer has an explicit Flush. Rust's
[stdout](https://doc.rust-lang.org/std/io/fn.stdout.html) documents a shared
buffer and line buffering at a terminal. That convenience makes implicit
stream work possible. Vero chooses the
[plain Write boundary](../docs/spec/07-numerics-and-text.md#io-and-formatting)
for its standard handles: nothing pending in a Vero buffer to complete at
process return. It can still use an explicitly buffered writer, whose
completion can report failure in the caller. This is a control/error policy,
not a measurement of the cost of per-fragment output.

## Storage, staging, and optimization review

This review combines source/documentation analysis with the native reload/cache
controls identified below, checked on 2026-11-03. It adds no allocation measurements
or performance ranking. It asks different questions from the borrowed-buffer corpus
rather than requiring every alternative to reproduce Vero's selected lifetime contract.

### Short queries and stored log keys

The [single-file log summary](../examples/README.md#summarize-a-log-by-level)
can borrow level names from the input. Keeping that map across files would
keep backing buffers alive, even for a few short keys. In a checker control,
`totals.try_get_or_insert(file.view(), 0)` on `ByteMap[origin static, int]`
rejected with B003 even when `INFO` was already present: the contract permits
retaining that key on a miss. `get_mut(file.view())` accepted in the same
program. The caller replaced `file` before incrementing the returned entry.
This agrees with the [stored-key contract](../docs/spec/03-data-and-containers.md#stored-keys-and-lookup-queries).

The [batch refactor](../examples/README.md#combine-several-log-files) keeps the
borrowed hash table local to each file and merges its counts into bounded
owned storage. It copies a level only on a miss across the whole batch.
Keeping all input owners would avoid key copies but retain the logs; building
an owned key before every probe would copy even on hits. The runnable refactor
uses a linear merge over at most 256 distinct levels, not a general hash map.
At `84d374c` the merge committed one level at a time. Adding only a catch and
continue to that version left an increment from a refused file and filled spare
slots with that file's keys, so a later valid file could not add its level.
The current [recovery mode](../examples/README.md#skip-a-rejected-log-file)
requires the file, not the level, to be the unit of admission. It stages scalar
counts and only the new owned keys under the same exclusive call. A successful
`try_reserve` then lets commit move the new owners without another allocation.
Cloning the whole table would also isolate the update but would copy all
existing keys. A staged update costs bounded scratch and temporary allocations
on new keys; discarding it after refusal does not undo those allocation attempts.
The plan stays private so its indexes cannot be applied to a changed table.

Rust's [hashbrown 0.16.1 `EntryRef`](https://docs.rs/hashbrown/0.16.1/hashbrown/hash_map/enum.EntryRef.html)
separates the map and query lifetimes: only the vacant case carries the query
borrow. [`insert_with_key`](https://docs.rs/hashbrown/0.16.1/hashbrown/hash_map/struct.VacantEntryRef.html#method.insert_with_key)
lets the caller materialize a key without a `From` bound; it requires the
owned key to be equivalent to the query. This is a source comparison, not a
Rust allocation or throughput measurement. A Vero hashed version would need
an equivalent explicit construction and refusal policy, not a rule to acquire
ownership after a rejected loan. Neither the hash API nor its entry-token
shape is selected by this workload.

### Lazy selection and retained rows

The [records preview](../docs/specimens/text-records/README.md#preview-matches-without-retaining-the-query-in-each-row)
asks for two matches from a lazy iterator, then edits the query and eventually
recovers the document's bytes. The edit matters: an adapter may borrow its
query without imposing that borrow on every row it yields. A snapshot of the
query trades a copy at construction for editing while the adapter is still live.

- **Rust 1.100.1, edition 2024:** [the caller](rust/controls/lazy_preview.rs) uses
  `impl Iterator<Item = Entry<'doc>> + use<'doc, 'query>` for the borrowed
  adapter and `use<'doc>` for the copied query. Both ran on macOS arm64. Early
  query mutation (E0502) and early document recovery (E0505) rejected. Tying the
  two lifetimes also rejected the safe post-adapter edit. Removing `query` from
  the borrowed adapter's capture list rejected (E0700); returning query text as
  a document-backed field required an additional lifetime bound. [Rust 2024](https://doc.rust-lang.org/edition-guide/rust-2024/rpit-lifetime-capture.html)
  captures both input lifetimes by default. In the copying version, omitting the
  precise list makes the query edit reject even though its text was copied.
- **Go 1.27.4:** [`iter.Seq` and `iter.Pull`](https://pkg.go.dev/iter@go1.27.4)
  separate a push sequence from the way the preview requests two values. The
  [test](go/comparison_test.go) stops the pull, edits the key, and keeps the same
  rows. It also shows that editing a slice-backed key *before* stopping changes
  the next match, and recovering and editing old input changes a retained view.
  Both changes are legal and sequential. `bytes.Clone` snapshots the query;
  `stop` ends traversal but does not invalidate aliases. Ran on macOS arm64.
- **Mojo 1.2.0:** the tagged [`std.iter.map`](https://github.com/modular/modular/blob/mojo/v1.2.0/Mojo/stdlib/std/iter/__init__.mojo#L683)
  stores the inner iterator and takes a thin compile-time callable. It does not
  demonstrate the case of a returned adapter with a captured runtime query.
  Source review only; no claim about what a custom Mojo adapter can express.

Vero's explicit dependency list makes both factory contracts visible. Using one
origin for the entire iterate-and-yield path would lose real composition; allowing
implicit capture would shorten the borrowed factory but could over-retain a query
in the copying one. Keep the explicit list separate from the published `Item`
relationship. With owned, reusable scratch, an ordinary iterator cannot promise
such an independent item: use a lending step or return owned data instead. No
new Vero syntax or support is inferred from the reference runs.

```sh
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
rustc --edition=2024 comparisons/rust/controls/lazy_preview.rs -o "$work/preview"
"$work/preview"
(cd comparisons/go && go test -run '^TestLazyRecordsPreview$')
```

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
| Explicit shared immutable backing and owned ranges | Each range retains backing independently of the current document; replacement does not invalidate old ranges. | Explicit handle duplication, RC and full-backing retention; mutable recovery needs uniqueness, copying or typed refusal. Core selects owning Text ranges; this comparison does not qualify their implementation. |
| Opt-in reusable managed values | A selected shared-value type retains on ordinary owning acquisition; unrelated owners can remain affine. | Requires a public duplicability/cleanup contract beyond today's structural Copy, including a coherent recovery policy; does not require changing every generic domain. |
| Reusable managed data by default, affine resources separately | Ordinary data acquisition retains snapshots without per-use sharing operations. | Changes default type/acquisition policy; whether unconstrained generic T also excludes affine resources is a separate choice. Native-resource release still needs a distinct policy. |
| Region/version owner | Keep old and new version owners, querying ranges inside each owner's validity. | Coarse retention; independently escaping results must retain/transfer an owner or copy data. |

The foreign corpus does not establish which acquisition default is best. Compare the same reload,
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
[Text.from_view](../docs/spec/07-numerics-and-text.md#bytes-and-validated-utf-8-text) already specifies
an independent compact copy with typed refusal; TextBuilder.new is allocation-free,
while append and freeze likewise return typed refusal. The borrowed Document.find result is an API choice.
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

Vero selects affine Shared, Weak and owned Text with explicit sharing, while
TextView remains Copy. The [managed backing contract](../docs/spec/03-data-and-containers.md#single-threaded-shared-ownership-and-interior-mutability)
defines claims, leases, conditional cleanup and overflow. The registry writes
`events.share()` at the genuine second-owner boundary; passing a named handle
to a recovery helper transfers it. Refusal requires another actual strong claim,
not an implicit retain introduced by extraction into a helper.

The retained text report likewise transfers its Text without a retain. Borrowed
formatting changes in neither model. Compared with retaining Copy, generic code
that actually forks an owner must request that operation explicitly; the
current specimens do not need a new generic sharing trait. Count representation
is a separate choice: reentrant cleanup must observe a closed root even with
execution-confined, non-atomic counts. Since a strong cycle may never destroy
its payload, shared roots require static payload dependencies. Affine Box still
admits the constructor witness's borrowed ticket; the restriction is not a
requirement for all heap allocation.

Immutable persistent data beside affine mutable storage preserves the latter's
explicit reserve/recovery guarantees. No implicit COW allocation is inserted into
an already covered push. A copied handle or owning range can retain a large backing;
independent compaction remains an explicit copy. The same cache/callback refactors
therefore remain useful qualification controls, without assuming every read needs a
clone or that the selected model is faster. They establish neither a Vero runtime
implementation nor performance or soundness of its managed cleanup.

#### Shared identity and reentrant cleanup

The [complete registry](../docs/specimens/stdlib/README.md#shared-registry-and-actual-owner-recovery)
adds a growth case to primitive cell operations: a generic helper detaches the actual
affine resource, and its Drop callback reenters the registry. Destroying it while the
writer is held observes Busy; returning it after writer cleanup permits access.
Final-root destruction instead closes weak upgrade before running payload cleanup.
Those are different observable policies, not a reason to run cleanup asynchronously.

For this same workflow, COW values represent separate versions unless another
reference/cell supplies shared identity. Persistent or GC-managed values can simplify
graph retention, but still need explicit resource scopes to preserve this cleanup
boundary, and compaction to avoid retaining an unwanted large backing. A static-token
alternative is [GhostCell (ICFP 2021, §§1.2–3)](https://plv.mpi-sws.org/rustbelt/ghostcell/paper.pdf):
one branded permission governs many aliased nodes rather than checking each node's
runtime state. It suits graph-wide authority, but callbacks/helpers must receive that
permission; ordinary Drop has no caller-supplied token. An explicit disposal protocol
or retained permission changes that workflow rather than erasing the access boundary.
This does not show that branded permissions are inherently unsafe or always verbose.

The selected affine/managed split therefore remains appropriate for these programs;
it is not a performance ranking or a mandate for every graph to use BorrowCell.
Managed-root/claim/lease checks, weak-upgrade ordering, allocation refusal, deep
destruction and cycle retention remain unqualified Vero routes.

### Map lookup and miss-only initialization

Compare a counter (`red`, `red`, `blue`) with a cache that constructs an
owned buffer from each missing key. In Rust 1.100.0, a native control used
`*counts.entry(key).or_insert(0) += 1` and `cache.entry(key).or_insert_with_key(...)`;
`red` counted twice, and the cache factory ran twice for three lookups. The
[documented Entry contract](https://doc.rust-lang.org/1.96.0/std/collections/hash_map/enum.Entry.html)
separates eager insertion, lazy/key-derived initialization, and explicit
occupied/vacant handling. This control did not test typed allocation refusal.

The [Vero CSV counter](../examples/csv-report/app/main.vro) keeps the eager
operation for the cheap `0`. The [owned-buffer cache](../examples/byte-map/map.test.vro)
uses an explicit entry instead: prepare a value only in the vacant arm, then
insert with the already-computed hash. This avoids replaying key equality and
lets ordinary caller control flow handle initialization errors. In exchange,
the entry holds an exclusive map loan across initialization, and the call site
is longer. Vacant insertion is fallible and returns the uninserted owner; the
caller may already have paid to construct it.

A direct lazy method could reserve before invoking the factory and offer a
shorter happy path. A checker probe with `fnptr() -> V` failed with `T010` at
local acquisition of the arbitrary owned result: it is not a supported
whole-value relay. Do not repair that by assuming values cannot carry loans.
The working entry is an example-library API, not a decision about the future
standard map or what its lazy convenience should be called.

### Default allocation refusal

The same [configured report](../docs/specimens/numeric-report/application/README.md)
validates every stride, reserves the full plan and only then publishes state.
Reconfiguration refusal preserves the old plan. Report computation/output keep the
actual Document, partial Summary and exhausted policy state; completion retry does
not replay the body. Making construction fallible must preserve these outcomes,
not hide an unwrap inside an allegedly recoverable application. A fixed bool
predicate or Display/Drop interface does not implicitly acquire an allocation error:
prepare before invocation, handle locally, deliberately terminate or change its
interface. By-value opaque inline predicates do not need heap storage for opacity.

Vero's [selected policy](../docs/spec/03-data-and-containers.md#allocation-policy-hosted-convenience-over-recoverable-primitives) returns typed
refusal from ordinary allocating APIs with a hosted default allocator. Constructor
refusal returns the actual uninserted affine owner, including borrowed cleanup
state, through helpers and recovery. The [source controls](../docs/specimens/error-composition/README.md)
name both outcomes but do not force native refusal. Infallible empty/inline
construction stays plain. No ambient mode changes a return type.

Primary contracts/source checked 2026-11-17 at the pinned versions below, not a
claim about every allocation path or the latest toolchain:

| Model | Allocation failure contract | Consequence for the same report/refactor |
|---|---|---|
| Rust 1.85.0 | [handle_alloc_error](https://doc.rust-lang.org/1.85.0/std/alloc/fn.handle_alloc_error.html) diverges; hosted std defaults to abort. Vec offers explicit fallible reserve; experimental Box.try_new does not return the actual input T | Ordinary setup need not propagate allocation errors, but application recovery requires choosing fallible APIs throughout; a Result wrapper alone cannot recover an already consumed target |
| Go 1.23.0 | [runtime allocation paths](https://github.com/golang/go/blob/go1.23.0/src/runtime/malloc.go) use fatal throw on storage exhaustion, not ordinary returned error | Concise function/slice construction does not establish typed allocator recovery or deterministic affine cleanup |
| Swift 6.0 | [swift_slowAlloc](https://github.com/swiftlang/swift/blob/swift-6.0-RELEASE/stdlib/public/runtime/Heap.cpp) crashes when allocation returns null | Ordinary Array/closure authoring commonly has fatal allocation beneath it; COW snapshots do not provide the actual refused affine input |
| Zig 0.15.1 | [ArrayList.append](https://github.com/ziglang/zig/blob/0.15.1/lib/std/array_list.zig) takes allocator context explicitly and returns Allocator.Error | Recoverable storage policy is explicit and compositional, at allocator-context and error-handling cost; this is not Vero's hosted-default signature |
| C++23 N4950 | [operator new](https://timsong-cpp.github.io/cppwp/n4950/new.delete.single) normally throws bad_alloc; nothrow storage allocation returns null | Exceptions can propagate without Result-bearing signatures; nothrow allocation alone neither handles constructor exceptions nor returns an unchanged moved target |

Default Result refusal makes transitive recovery visible at signature, branch and
owner-carrying error-payload ABI cost. Those costs are unmeasured; it is not a
universal improvement over fatal defaults, explicit allocator context or exceptions.
Errors themselves require no new allocation or Copy/static/clone workaround. Full
reserve covers count/layout/ZST/metadata and promised insertions, not independent
later payload copies. OS overcommit termination, stack exhaustion, traps and RC
count overflow remain outside allocator-refusal recovery. These are source-contract
comparisons, not Vero checking/execution, native OOM injection or performance proof.

### Reusable static computation

[Rust's const-function contract](https://doc.rust-lang.org/reference/const_eval.html#const-functions)
separates explicit eligibility from ordinary runtime calls. Julia's
[value-specialization discussion](https://docs.julialang.org/en/v1/manual/performance-tips/#man-performance-value-type)
shows both the utility and code/compilation costs of specializing on values. Neither
establishes that Vero needs unrestricted staging or source generation.

The 2026-11-17 selection is [restricted scalar const fn](../docs/spec/05-generics-and-traits.md#fixed-operator-traits-and-scalar-const-fn),
not unrestricted staging. The decimal/report program now reuses digit_count at
runtime and to derive its storage bound from u64.max. A named 20 was simpler for a
fixed formatter, but did not let a consumer reuse the calculation through that
refactor. Explicit eligibility is a public promise, checked over the entire body;
a private function does not become eligible merely because today's arguments skip
an effectful branch. Closed calls retain runtime's typed arithmetic and selected
execution path. Symbolic f(N), resource evaluation, floating function bodies and
arbitrary type construction remain excluded.

This costs a bounded scalar evaluator, checked-body compilation artifacts and
transitive invalidation, not just a new keyword. Signature-only API JSON cannot
supply the executable checked body. Recursive evaluation and constant-value cycles
are distinct, and cache state cannot reset a request's logical work limit. Rust's
current constant-expression subset is broader, including aggregate and constrained
reference operations; its reference documents surprising interactions between
promotion and temporary lifetime extension. Vero does not need those interactions
for this calculation. Go's exact untyped constants offer a different useful model;
Vero instead keeps target-typed arithmetic in static and runtime contexts. These
are costed scope choices, not evidence that a smaller evaluator is always better.

### Optimization and allocation observability

[MLIR's effects/speculation rationale](https://mlir.llvm.org/docs/Rationale/SideEffectsAndSpeculation/)
separates memory effects from undefined behavior and nontermination. Vero's defined
traps must also remain explicit: absence of writes does not authorize speculation
or checked-arithmetic reassociation. Its callback and destruction protocols constrain
fusion and parallel execution even when storage can disappear.

[Rust's GlobalAlloc contract](https://doc.rust-lang.org/std/alloc/trait.GlobalAlloc.html#the-global_allocator-attribute)
explicitly permits allocation elision and warns against relying on allocation counts
or failures. Vero's adopted [hosted-storage policy](../docs/spec/09-representation-and-tooling.md#operational-aliasing-and-optimization-boundaries)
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

## Compiler feedback and validation reference points

Primary-source review, 2026-11-18; no new external executions.

- Check-only commands are established: [Cargo check](https://doc.rust-lang.org/cargo/commands/cargo-check.html),
  [Clang syntax and semantic checking](https://clang.llvm.org/docs/CommandGuide/clang.html),
  and [TypeScript noEmit](https://www.typescriptlang.org/tsconfig/noEmit.html) stop before
  producing native or emitted program output. This is separate from checking generic
  bodies against declared requirements, as in [Rust](https://doc.rust-lang.org/error_codes/E0277.html)
  and [Go](https://go.dev/blog/intro-generics). The
  [Mojo SPLASH keynote](https://www.youtube.com/watch?v=9-97SB5XJh4) gives a rationale
  for checking before specialization, not a cost measurement or a reason to move
  Vero's observable cleanup to the last use of a loan.
- The [Rust performance survey](https://blog.rust-lang.org/2025/09/10/rust-compiler-performance-survey-2025-results/)
  identifies small-edit rebuilds as a pain point. The
  [VS Code TypeScript 7 comparison](https://code.visualstudio.com/blogs/2026/06/26/iterating-faster-with-ts-7)
  reports checking, watch startup, and editor readiness separately. Use the same
  separation in [Vero measurements](../docs/conformance.md#development-cost-measurements);
  do not transfer the reported speedups or assume a checker bottleneck.
- The [Polonius Alpha tracker](https://github.com/rust-lang/rust/issues/160456)
  describes nightly activation; [field-limited views](https://goals.rust-lang.org/2026/roadmap-borrow-checker-within.html)
  are a distinct experiment. Improve conditional and retained-loan precision without
  granting authority from private bodies. Compare narrow helper inputs and named
  split views before introducing receiver access-set syntax.
- [The ownership learning study](https://cs.brown.edu/people/sk/Publications/Papers/Published/cgk-grounded-model-rust-ownership/)
  supports explaining which operation changed a permission, not selecting Vero
  syntax for fluent authors. Use helper extraction, capture changes and callable
  projection to test whether reviewers can predict ownership and defaults.
  [Hazelnut](https://www.cs.cmu.edu/~comar/hazelnut-popl17/) is an incomplete-code
  research model, not a requirement for a structural editor.
- [Finding Typing Compiler Bugs](https://doi.org/10.1145/3519939.3523427) suggests
  generating related inputs with a known acceptance relationship. For Vero, pair
  inline and extracted helpers only when their public authority and cleanup are
  equivalent, and pair them with deliberate invalid moves or escapes.
  [RustBelt](https://plv.mpi-sws.org/rustbelt/popl18/paper.pdf) proves safety for a
  modeled subset; [Alive2](https://web.ist.utl.pt/nuno.lopes/pubs/alive2-pldi21.pdf)
  validates bounded LLVM transformations. Neither substitutes for Vero source
  acceptance tests or an oracle for native cleanup behavior.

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
