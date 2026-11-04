# Verification

This document owns commands, current test-evidence navigation, and exact platform
checkpoints for the [implemented subset](language.md). The accepted
[value/reference redesign](core-design.md) is **not qualified in full by subset runs**.
[Design witnesses](design-witnesses.md) define required future relationships, not
execution evidence. Documentation adoption does not advance a platform checkpoint,
prove soundness, or establish a stability milestone.

## Required commands

[Test organization](../tests/README.md) explains suites, fixtures and focused filtering.

Use the latest stable Rust selected by rust-toolchain.toml. Update before qualification;
older-Rust compatibility is not maintained.

```sh
rustup update stable
cargo fmt --all -- --check
rustfmt --edition=2024 --check src/runtime.rs
cargo test --locked --workspace
cargo test --locked --workspace --release
cargo clippy --locked --workspace --all-targets -- -D warnings
clippy-driver --edition=2024 --test --emit=metadata src/runtime.rs -o /tmp/vero-runtime.rmeta -D warnings
```

Native tests need Rust and LLVM 23 via LLVM_BIN_DIR or PATH. Generated programs/runtime
use optimization level 2 in both test profiles. src/runtime.rs is embedded standalone
source; workspace formatting/Clippy do not replace its separate checks. tests/runtime.rs
compiles and executes its allocator/I/O tests.

Exercise the actual records CLI:

```sh
cargo run --locked -- check examples/records/main.vro
cargo run --locked -- run examples/records/main.vro -- examples/records/input.txt
cargo run --locked -- run examples/records/query.vro -- examples/records/input.txt mode
```

The supplied input exits zero and prints 3, name, mode, limit on separate lines.
The query exits zero and prints cpu plus LF. [The example guide](../examples/README.md)
owns malformed input, limits, lookup, and statuses. Use independent expected results,
not current compiler output as the oracle.

Documentation-only changes require relative-link/anchor checks and review against
maintained owners. Changed runnable examples require source/CLI checks. Accepted-design
snippets that the compiler cannot yet parse must be explicitly labeled, not reported
as passing or silently substituted into runnable examples. Changes to claimed delivered
behavior require the affected semantic/native gates. Missing tools are unrun checks,
not passes; no capability status changes merely to match a documentation patch.

## Development-cost measurements

Use this protocol when qualifying a compiler-cost change; it does not add a timing
gate to every semantic edit. The [roadmap](roadmap.md#development-feedback-throughout-migration)
owns the planned implementation work. No new measurements are recorded here.

Record exact compiler/source revisions, host/target, Rust/LLVM versions, optimization
and debug settings, cache state, and repeated-run conditions. Measure separately:

- Source checking and diagnostic latency, without native tool invocation.
- Clean native builds, warm unchanged builds, small body edits, and public-interface
  edits. Name which artifacts were reused and which work was repeated.
- Runtime compilation, MLIR lowering, LLVM optimization, and native linking.
- Peak memory, retained artifact/cache bytes, and generated code size; distinguish
  the Rust compiler workspace's build artifacts from artifacts of Vero programs.

Use the real records entry points plus bounded type-DAG and generic-instance scaling
cases. Vary source/type sharing and instance count rather than only input byte count.
Compare the same observable behavior across proposed development/optimized settings;
faster builds do not justify omitted checks, changed cleanup, or weaker arithmetic.
Cache qualification also covers invalidation, incomplete entries, concurrent builds,
and existing-output preservation on failure. Report latency and storage improvements
together with runtime or debugging regressions; do not infer a general language-speed
ranking from one workload.

## Redesign qualification boundary

Existing tests protect implemented behavior and current restrictions as well as
enduring invariants. Migrate expectations against the new contract, not by blanket
deletion, weakening assertions, or preserving obsolete rejection solely because it
is tested.
A negative witness must reject for the intended lifetime/ownership reason, not because
its syntax or feature is wholly unsupported. Reuse distinct coverage rather than impose
case-count or coverage-percentage targets.

Qualification must combine generic owning inputs/destruction, conditional
initialization, actual reference dependencies, call reservation/activation/cancellation,
and held results through cleanup. Ordinary iteration, a filtering lender,
closure/opaque factories, and fallible resource recovery likewise need combined
source/native evidence, not syntax recognition alone. The [roadmap](roadmap.md)
owns delivery order. A finite model can expose counterexamples; it neither executes
the production backend nor proves the whole language sound. Native and
structured-diagnostic evidence are separate obligations.

The coverage catalog identifies source and tests for the implemented subset; it is
not a platform checkpoint. Platform claims remain tied to the committed source and
route named under [platform evidence](#platform-evidence). Documentation revisions
do not advance those checkpoints or establish execution, performance, or authoring
claims for the complete design.

### Bounded ownership model

`tests/core_model.rs` runs a test-only transition model in
`tests/core_model/state.rs`, with borrow/capability rules in
`tests/core_model/borrowing.rs`, the loan graph in `tests/core_model/loans.rs`, and
slot scenarios in `tests/core_model/slots.rs`. It parses no source and changes no
production compiler behavior. Run it independently with `cargo test --locked --test core_model`.

Fixtures supply resolved storage identities, owned-record paths, Copy facts, declared
capability envelopes, and the calls/regions crossed by a checked control edge.
Separate continuing states retain initialization/loan correlations. The model covers
exact subtree repair, partial cleanup, shared descriptor copies, parent/child lineage,
retained dependencies versus usable caller authority, frozen reservations, all-or-nothing
activation, selective cancellation before cleanup, retained prepared owners, held
results against conservative generic/custom Drop, one readiness predicate across
modeled owned acquisition entry points, and bounded borrowed-resource publication
from a custom Drop hook. The publication case transfers a ready descriptor
from a lease field through an exclusive pool reference into an empty destination slot,
preserves the backing loan, rejects an occupied/shared destination and non-Drop
carriers, and leaves the loan live after the carrier is destroyed. Its empty slot
and moved source are abstract states, not a proof of typed Option replacement or
post-hook field initialization. Slot scenarios
distinguish a lent child's retained storage dependency, a copied shared descriptor's
existing data dependencies, and initialized exchange returning the displaced descriptor.
They also exercise nested lending/copying, shared-access clamps, disjoint data borrows
through one frozen slot, and prospective nested-capability checks before call activation.
Modeled owned acquisition rejects both missing storage and suspended capabilities
before transfer. Initialized exchange checks incoming and displaced readiness through
the real slot route; it cannot transport a suspended parent. Direct overwrite remains
distinct because plain descriptor cleanup does not dereference its referent. This
remains bounded evidence, not application of that predicate to every source acquisition
form or a replacement for compiler checking.

The model enumerates the bounded orderings of a shared read and activation, not
arbitrary programs or a general loop fixed point. This evidence excludes
source/type/origin/liveness inference, uniform ready acquisition across all source
forms, complete shared data readability, refinement invalidation by arbitrary mutable
bodies, collections/variants, and the operational raw-memory/ABI model. Cleanup
models the declared capability boundary and
ordering, not execution of arbitrary hooks. Fixtures cannot establish a new source
capability, qualify a design witness's native route, or prove language soundness.
The production compiler is partially migrated; base consuming/reference matching
is implemented, including root Bool/integer literal and inclusive-range arms,
writable leaves, whole-binding catchalls after literal or constructor arms,
irrefutable fixed-integer range declarations/record leaves, and conjunctive
Bool/integer tests through root records and recursively nested single-payload
constructors, including irrefutable constructor declarations and joint-irrefutable
recursive alternatives with persistent selected declaration cleanup order, and
borrowed-binding guards with checked retry histories, early-exit declarations, and
contextual enum case patterns and constructor expressions.
Modular call permissions and later
combined lending qualification remain unfinished.
Historical platform checkpoints below are unchanged.

## Coverage and evidence navigation

| Contract or risk | Current evidence owner | Distinct protection |
|---|---|---|
| Syntax/formatting | src/lexer.rs, src/parser.rs; tests/semantics/checking.rs, tests/semantics/format.rs, tests/semantics/branching.rs, tests/semantics/compact_references.rs | Fail-closed positive Copy/must-use attributes in checking/formatting, per-ampersand compact reference spans versus logical-and precedence, unchanged temporary/access restrictions, multiline headers, tails/semicolons, else-if, patterns, record-initializer shorthand/spans, comments, idempotence, CLI replacement |
| Accepted-core transition model | tests/core_model.rs; tests/core_model/ | Bounded ownership/loan/slot/call/cleanup relationships and custom-Drop borrowed-resource publication only; no production source or native qualification |
| Diagnostic context | src/source.rs; tests/semantics/diagnostics.rs; tests/semantics/checking.rs; tests/semantics/entry.rs | Bounded/tab-aware Unicode excerpts, byte-based labels, causal move/loan origins across branches, generic Copy-proof versus known-affine pattern explanations, implicit pattern-completion Drop conflicts, one warning per source expression/pattern through loop and alternative replay, public-type irrefutable declaration-else coverage rather than known values or generic specialization, unchanged native cleanup with exact warning forwarding (tests/semantics/early_declarations.rs), strict runtime stderr; twenty nested ordinary/alternative matches reject T010 on ordinary Rust test-thread stacks after a historical 2 MiB embedding-thread abort; no structured/JSON output or fix-its |
| Parameterized inherent impls | tests/semantics/generic_impls.rs; src/check/methods.rs; src/check/headers.rs | Type/origin binders on impls, inherited method params, closed generic owner instantiations; parameterized impl bounds remain unsupported |
| Generic Drop | tests/semantics/generic_drop_headers.rs; tests/semantics/generic_drop.rs; src/check/drop.rs | Nominal-only resolved alias requirements, complete kind-correct binder coverage, structural/mixed bounds, per-instantiation hook mapping and permutations; Drop-bearing Exclusive member envelopes, Element/coarse hidden effects, and ungrounded publication remain restricted |
| Native instance/layout closure | src/ir/instances/; src/backend/mlir/layout.rs; tests/semantics/generic_drop.rs | Entry-only roots, shared cleanup/layout closure, finite cleanup cycles/permutations/resets, selected growth versus implementation budgets, nominal substitution preflight and deep declaration-order-independent layouts |
| Types/access/inference | tests/semantics/checking.rs, tests/semantics/inference.rs, tests/native.rs | Privacy, one binding type, component/numeric constraints, conflicts/holes, initialization, shadowing, escape, structural flow, must-use independent of affinity; current checking implements the accepted shallow rule and the general unused-value warning |
| Function/intrinsic preparation | tests/semantics/reservations.rs; tests/semantics/checking.rs; tests/semantics/records.rs | Direct/adjusted exclusive addresses versus actual descriptors, scalar reads before activation, parent rebinding, slot guards, nested-call conflicts, selective loop/return cancellation, acquired-prefix cleanup, builtin mutable receivers, same-List Copy reads; initialized exchange uses the same lifecycle |
| Acquisition/assignment | tests/semantics/acquisition.rs, tests/semantics/readiness.rs, tests/semantics/owned_headers.rs, tests/semantics/assignment.rs, tests/semantics/exclusive_drop.rs | Owning headers, independent local writability, owned descriptor slots, acquisition with explicit ordinary references and dot-only adjustment, descriptor transfer/reborrow, readonly clamps, uniform ready acquisition and reference formation, completed-value joint usability before immediate projection, rejected suspended local/constructor/pattern/result/discard/exchange transport, RHS-first evaluation and post-destination installation readiness, held operands, skipped targets, cleanup; native long detachment, implicit plain-parent cleanup and abandoned-call cancellation; native generic record shorthand preserves Copy/transfer, borrowing, field order and custom Drop; non-generic Drop field publication preserves the backing loan |
| Methods/origins/applications | tests/semantics/methods.rs, tests/semantics/origin_methods.rs, tests/semantics/checking.rs; src/check/inference.rs | Module ownership, member collisions/privacy, separate binders, current invariance, phantom bounds, all actual suppliers/original slots; deferred-demand checks freeze supplied validity before later source metadata changes, retain every real subsequent supply, and reject missing declared bounds; static/absent alternatives preserve stronger actual validity, while entirely absent payloads, real nonstatic suppliers and unknown private-producer payloads cannot acquire static validity by vacuity |
| Origin elision | tests/semantics/origin_elision.rs; src/check/headers/{elision.rs,tests.rs} | Native imported origin-only aliases/records, implicit versus explicit call slots, receiver/free/generic forwarding, Result-wrapped references/views, receiver-bound carried defaults, independent shared data and writable reborrows; static labels and publicly static-equivalent inputs do not compete with nonstatic candidates; frozen header checks cover declared/transitive/input-WF static proofs, changed static-reference defaults, static-only fallback and preserved named binders; output proof recognizes static as an intermediate outlives node; ambiguous competing sources, absent/erased candidates, output-bound laundering, invariant nesting and local value/descriptor-slot escapes reject before emission |
| Infallible extraction | tests/semantics/infallible_extraction.rs; tests/semantics/checking.rs; tests/native.rs | Native plain T/Unit extraction using a public empty error with private uninhabited fields, actual affine generic payload transfer and exactly-once Drop, U8 success context, and temporary-owner cleanup after the surrounding consuming call; public generic emptiness, later local error constraints and separate success/error inference, including nonforcing contexts on impossible operands/branches, qualify without whole-Result conversion; possibly inhabited/unknown generic errors, private known-Ok producers, invented empty errors, implicit conversion, mismatched propagation errors, shared affine extraction and local-loan escapes reject |
| Lexical Result recovery | tests/semantics/result_recovery.rs; tests/fixtures/result_recovery/{ownership,control}.vro | Native actual generic affine success/error forwarding, record/constructor error patterns, selected-only outer-owner acquisition, ignored-error and head cleanup before continuation, retained success ownership, guard release, prepared outer owners/reservations, operand return/propagation, handler propagation and enclosing loop exits; left-associated/grouped recovery and formatter round trips. Checker coverage includes public emptiness, ordinary success inference, impossible-handler checking, unknown-component/selective-pattern/custom-Drop/shared-affine/view-retention negatives, and incremental T010 rejection of long catch chains. Current syntax only: prefix try, pipes, reference-binding leaves and complete design specimens are not qualified by these fixtures. |
| Generic argument mapping | tests/semantics/generic_arguments.rs; src/parser.rs tests | Native imported mixed-origin/type records, aliases and enums; interleaved binders, independent owner/member vectors, nested type origins, full/abbreviated equivalence, required-type versus origin inference, retained bounds/escapes, generic owning cleanup; defaults, const arguments and function values are not qualified by this route |
| Generic aliases/data | tests/semantics/generic_aliases.rs, tests/semantics/generic_data.rs | Mixed binders, positive conditional Copy/phantoms, impossible marker and bound rejection, Copy/outlives, erased obligations, inference, properties, layouts, recursion rejection, expansion preflight/DAG scaling |
| Generic functions/instances | tests/semantics/generic_functions.rs; src/check/headers, src/check/body/effects, src/ir/instances | Unused bodies, frozen acquisition/receiver adjustment, bounds, known-actual owning envelopes through generic calls, shared exposure versus suspended aggregates, Shared frontiers within moved operands and during later operands, nested guards and alternative coexistence through fresh opaque results, ready local transport, same-T routes/slots, finite supported instances |
| Joint current observations | src/check/body/capabilities/current/; tests/semantics/exchange.rs | Cross-arena joint equality, initialization/DATA correlation and independent borrow-free ownership factoring, compound-row transport against explicit worlds, retirement and conditional current-role invalidation, stale Loaded-name rejection, incremental marginals versus full projection, reduced supplier aggregation, three-slot replacement and surviving exchanged children; no general complexity or soundness claim |
| Finite whole-family contracts | tests/semantics/family_contracts.rs; src/check/families.rs; src/check/authority.rs | Changing-supplier branches and generic relay peers, fresh parent/slot suspension, header-equivalent retention and escaping guards, distinct T/U with equal closed types, readonly Copy paths, qualified nested lending and shared ownership proofs; no full hidden descriptor-write qualification |
| Opaque whole-value cleanup | tests/semantics/generic_cleanup.rs; src/check/body/effects/families_tests.rs; src/check/body/effects/finite.rs; src/check/body/cleanup/uses.rs | Native unbounded-T discard/chooser/overwrite, ordered record/sum/List disposal, absent/empty carriers, wildcard disposal and abandoned prepared owners; finite all-consumed generic calls preserve independent borrowed-buffer lease graphs through two arguments, whole-value swaps and two opaque fields of one known pair; both complete two-operand disposal orders use actual acquired-owner cleanup; native recheckout/backing reuse, partial forwarded-pair disposal while another pool publishes, retained-publication and suspended-input negatives; hook-free handles compose through generic pair construction, nested/let-bound disposal, borrowed whole-value replacement and generic List disposal, with current-slot reuse and ending only one backing owner while its peer remains live; independent transitive owned hooks still publish and retain loans, with native current/historical reads; full/matching/grounded family evidence, concrete sibling cleanup versus held results, surviving publication loans and historical copies, scope/temporary/storage negatives; general hidden element-slot reconstruction remains unqualified |
| Finite whole-value choice | tests/semantics/borrowed_lease_choices.rs; src/check/body/effects/finite.rs; src/check/body/cleanup/uses/hooks.rs; src/check/families/{inventory.rs,tests.rs} | Native imported two-input T -> T choices preserve coupled borrowed-lease graphs through wrappers, payload swaps, repeated helper calls and whole-local replacement; both runtime choices permit later checkout of all original pools. T may be a complete List of leases, with one whole collection disposed and the other returned. Validated-prefix negatives reject both possible receiver accesses while the result remains held, and both backing mutations after result cleanup while pools still retain them, at exact B002 access spans. Additional reference/owning inputs retain general effects; partial opaque-list survival remains unqualified. |
| Optional whole-value survival | tests/semantics/borrowed_lease_optional.rs; tests/semantics/borrowed_lease_optional_choices.rs; tests/semantics/borrowed_lease_wrapped_optional.rs; src/check/body/effects/finite.rs; src/check/families/{inventory.rs,tests.rs} | Native imported one- or two-T inputs retain one original whole T or completely dispose all originals. Repeated swapped leases, mirrored Result payloads, both explicit disposal orders, ordered wrapper hooks, nominal result hooks, optional whole collections and borrowed absent-payload reuse of all original pools are covered. Copy originals, external Shared copies, empty and nested-inactive T remain distinct from absent T; retained receiver/backing conflicts and either suspended observing input reject at exact B002 spans even with a literal false control. One owned T can also return under nested hook-free record shells with Copy/borrow-free siblings: helper/inline/root-optional/mandatory controls, native imported one- and three-shell mirrored field/payload positions, exactly-once hooked whole-List cleanup, empty/inactive/Copy payloads and retained-wrapper/backing B002 spans are covered. Shell hooks, alternates with borrowing or cleanup and wider owner/reference interfaces remain outside that route. No partial opaque-list survival qualification. |
| Optional owned-sum choice | tests/semantics/borrowed_lease_optional_inputs.rs; src/check/body/effects/finite.rs; src/check/families/{inventory.rs,tests.rs} | Exactly two owned inputs of the same two-variant optional-T result type; native imported/repeated helpers retain either whole original sum, including initially absent entries, or dispose both in either order. Wrapper hooks, mirrored Result payloads, nominal input/result hooks and whole-List payload swaps preserve ordered cleanup and borrowed absent-arm reuse of all original pools. Empty/inactive/Copy payloads remain distinct from outer absence. Receiver/backing, suspended observing-input and outside Shared-copy negatives reject at exact B002 spans. Wider owner/reference interfaces and partial opaque-list survival remain unqualified. |
| Owned sum/product recovery | tests/semantics/borrowed_lease_recovery.rs; tests/fixtures/borrowed_lease_recovery/; src/check/body/effects/finite/owned.rs | Native imported two-pool `T,T -> Result[T,Rejected[T]] -> T` success/refusal recovery, nested record envelopes, both-owner result versus complete disposal, and pool recheckout/backing reuse. Distinct rigid T/U retain the correct pool when closed resource types coincide. Empty Lists, inactive inner values, Copy outside holders, concrete reference-bearing entries, borrowed Copy sums and plain reference-bearing call-produced sums cover population and provenance boundaries. Incompatible source/result case pairs still exhaust the shared alternative-work budget. Both possible receiver accesses while outcome/result remains held, backing mutation after lease cleanup, and getter-view argument acquisition reject at exact B002 spans even with literal controls. Hook-free structural shells and at most two coexistent owners only; no partial opaque-List survival or broader resource-envelope qualification. |
| Shared closed-data controls | tests/semantics/borrowed_lease_controls.rs; src/check/families/tests.rs; src/check/body/effects/finite/owned.rs | Native imported two-pool recovery with shared Bool, affine scalar-record and anonymous record controls, both runtime choices, and complete disposal in both orders. Control mutation while the outcome remains live qualifies retirement of acquired argument descriptors without attaching their loans to T. Exact B002 negatives retain outside Shared holders, both possible pool receivers, backing republished by lease cleanup, and acquisition conflicts for a control view into an owned argument. Classification keeps exclusive controls, opaque/reference-bearing referents and observer outputs outside this bounded Owned extension; no Copy promise on the referent or broader observer/resource-envelope qualification. |
| Optional continuing whole-value slot | tests/semantics/borrowed_lease_slots.rs; src/check/body/effects/finite.rs; src/check/body/cleanup/uses.rs; src/check/body/cleanup/uses/hooks.rs; src/check/families/{inventory.rs,tests.rs} | One exclusive two-variant optional-T slot, Unit result and Copy/borrow-free controls; native imported helpers preserve swapped lease pairs through repeated calls and mirrored payloads. Reference movement/disposal leaves original storage intact. Nominal Drop markers precede whole lease-collection cleanup, including empty-tag hook execution and borrowed empty-arm pool reuse. Absent entries, empty and nested-inactive T, Copy originals and external Shared copies remain distinct. Validated-prefix negatives reject receiver/backing conflicts, suspended observing payload acquisition and external Shared-copy mutation at exact B002 spans. Extra owner/reference ports, multiple optional slots and other escaping results remain unqualified. |
| Cleanup-free affine alternates | tests/semantics/borrowed_lease_affine_alternates.rs; tests/semantics/borrowed_lease_wrapped_optional.rs; src/check/families/{inventory.rs,tests.rs}; src/check/body/capabilities.rs; src/check/body/capabilities/identity.rs | Borrow-free alternates with no cleanup need not be Copy. Real imported Pool.new preserves exactly-once hooked whole-List cleanup and both original pools' reuse. Native root two-T choice, two optional inputs and a continuing optional slot compose with an affine scalar-record error, retaining present/absent tags and borrowed absent-arm reuse. Retained constructor results and published backing conflicts reject at exact B002 spans even with literal-false controls. Concrete collection forwarding/disposal covers all four present/empty backing-pool combinations, with retained-receiver B002 negatives. Current-closure tests distinguish verified absence from missing DATA without granting ordinary alias or diagonal Q. Classification keeps borrowed, builtin-cleanup and custom-Drop alternates outside this bound. |
| Finite variant families/resources | tests/semantics/family_variants.rs; src/check/body/capabilities/invocation.rs | Native Result/custom-enum transport, conditional absence and error propagation, reachable empty-slot publication versus absent addresses, correlated whole-T slot permutations, distinct parameter colors, aliasing family/ordinary/ancestor writes retaining every backing loan; Result-based Pool/Lease checkout/getters/detach/Drop with affine borrowed resources, known-pair ordered cleanup with conditional family-slot images, exact destruction, retained backing and getter-storage negatives; loop collection retains canonical absent schema behind a live pointer after its lexical owner moves, without laundering static validity; this finite route does not qualify concrete Ex multiplicity or execute the Option design specimen |
| Vacant finite family outputs | tests/semantics/family_vacancies.rs; src/ir/borrowing.rs | Native supplier-less empty/error outputs through generic identity/relay, nested nominal variants, borrowed instantiations, `?`, and cleanup; no private tag inference; both vacancy/supplied join orders and later slot population preserve backing loans; distinct rigid parameters with equal closed types; named/static absent-reference validity and borrow-free stores through helper-returned pointers; flat all-vacant collection cleanup, later real insertion and bounded recursive owned wrapping/destruction; source-less cycles and bottom-result factories remain rejected |
| Whole-family collection transport | tests/semantics/family_collections.rs; src/check/body/effects.rs; src/check/body/effects/families_tests.rs | Native List[T] forwarding through Result and `?`, affine Bytes and Shared-borrow Drop owners, empty-factory relay then population, rigid T/U distinction, Ex-bearing actuals through opaque wrapping/destruction, and retained Drop publication/historical copies; native mutable forwarding/loop replay, insertion, whole-list exchange and displaced cleanup, multiple ambiguous destinations, distinct writable T/U with equal closed types; every eligible supplier and old member remains borrowed, including after unselected destination owners end; temporary/block-local publication rejects; concrete Ex class survives readonly views; native plain concrete Ex records/references, default-origin concrete helpers, mutation loops, whole-list exchange, nested whole-T sources and backing reuse; producer-checked joint-frontier minima use rigid last-receiver identity/bounds, not caller equality; native two-field Drop-bearing members survive helper/loop exchange, independent spare replacement and actual backing reuse, while published outside children still block acquisition; readonly writes, real child loans and supplier release reject; general post-hook recovery and Element/coarse hidden writes remain staged |
| Concrete factory composition | tests/semantics/concrete_factories.rs; src/check/body/capabilities/footprint.rs | Grounded concrete List/Result empty/error relays, later insertion into owned and incoming backing, repeated forwarding, actual terminal Drop and backing reuse; generic initialized exchange preserves new vacancy, permits refill with a displaced result held, and destroys actual old/new payloads once; private tags remain hidden, actual inserted/conditional supplied loans survive, local escapes and ungrounded recursion reject; model unions/joins preserve opaque provenance without addresses, unconditional DATA, Ex diagonal or parent/child peer permission |
| Mandatory opaque inventories | tests/semantics/referent_populations.rs, tests/semantics/hidden_descriptors.rs; src/check/families/{inventory.rs,tests.rs} | Native imported packet helpers contain generic whole-value forwarding and compose in caller loops; returned custom-Drop owners retain their pointers/counters until actual cleanup. Imported generic pair construction, mandatory enum wrapping/unwrapping, repeated pair permutations, optional-holder extraction and a mandatory-item/extra-list result preserve both owners; a known wrapper hook still executes, followed by exactly-once owner publication/counter updates, backing reuse and historical-copy reads. Classification counts old and continuing direct mutable slots alongside owned inputs/results, separating rigid families, Copy bounds, variant minima/maxima, populations and nested reference limits; extra discarded values and clearable slots do not gain conservation. Known writable shapes still invalidate when opaque values are preserved; native initialized exchange retains current pointees of owners with real incrementing hooks, which run only at cleanup. A discarded second family still publishes and retains real loans. This is normal-return preservation within the current whole-operation closure, not purity or general hidden-effect precision. |
| Hidden family shape effects | src/check/body/effects/shapes.rs; src/check/body/effects/families_tests.rs; tests/semantics/family_effects.rs | Operational tag invalidation through mutable exposure and nested hidden Ex pointers, Shared clamp and unchanged hidden tags after hook-free opaque operations, distinct from directly writable shapes, native generic owning/exclusive/readonly routes; shape evidence alone does not reconstruct descriptor contents |
| Finite hidden descriptor reconstruction | src/check/body/effects/reachable.rs; src/check/body/effects/families_tests.rs; tests/semantics/hidden_descriptors.rs; tests/semantics/generic_cleanup.rs | Frozen compatible suppliers through owning/exclusive actual families, current-slot versus historical-copy targets, typed-absence versus retained-site history and missing DATA, conditional validity without absence, loaded-ancestor requirements, Shared no-write control, owning/borrowed late-supplier negatives; no-op native entry routes plus actual generic Drop publication/historical-copy retention; not arbitrary hidden-writer qualification |
| Patterns/branching | tests/semantics/patterns.rs, tests/semantics/pattern_writability.rs, tests/semantics/integer_patterns.rs, tests/semantics/branching.rs, tests/semantics/matching.rs, tests/semantics/family_variants.rs | Native default-consuming and explicit shared/exclusive matching, descriptor transfer and reborrow, shared Copy-field binding, nested stored-descriptor layers, mixed whole-binding catchalls preserving owners/reference layers, single scrutinee evaluation and exactly-once cleanup, Bool literal tests through value/shared/exclusive/nested-reference heads and generic selection, complete/duplicate Bool coverage and dead-arm checking, per-leaf and declaration-default writability, shared/exclusive descriptor-slot rebinding versus referent access, generic replacement and loop cleanup, exhaustive native I8/U8 interval selection and all eight fixed-width boundary probes, overlapping/reversed intervals, late inferred versus default numeric widths, contextual whole/catchall results, withheld break values, and dependent/cyclic head selection, head evaluation once and generic affine chooser cleanup, owner-reuse and borrow-conflict negatives, consuming custom-Drop rejection; nested patterns, duplicates/privacy, immediate wildcard/remainder disposal, named-result and later-Drop conflicts, temporary-view boundaries, catchalls, impossible arms, exit order; bounds/gaps, unchanged numeric defaulting, generic/noninteger heads, source-checking of dead arms, and malformed range negatives; recursive match and declaration alternatives are qualified separately below; guards are qualified separately below |
| Irrefutable integer patterns | tests/semantics/range_bindings.rs | Native full-domain declarations for all eight fixed widths through value/Shared/Exclusive/nested-reference heads; later-use and dependent catchall width contexts; computed reference record heads and stored descriptors; one head evaluation, descriptor transfer versus reborrow, borrowed Drop-bearing nodes and ordered sibling cleanup; invalid bounds/default-width/refutable/generic cases and suspended access reject; declaration ranges remain irrefutable, while refutable variant-payload record tests are qualified separately below |
| Scalar payload patterns | tests/semantics/payload_patterns.rs | Native two-stage tag/scalar selection, all eight fixed-width extrema and U8 overlap sweep, Bool coverage, empty/dead predicates, shared-clamped and transferred exclusive reference payloads, whole-payload fallback preserving descriptor layers, whole-head fallback and head evaluated once; generic affine chooser and exactly-once cleanup after failed candidates; independent width defaults, dependent controllers, escaping loop results, early unfiltered constructor context, and root catchalls after sealed variants; gaps/invalid bounds/type domains reject |
| Record payload predicates | tests/semantics/record_payload_patterns.rs; src/check/typing/matching/products.rs unit tests | Native conjunctive selection through nested record/reference projections before transfer or disposal; exhaustive U8×U8 first-match comparison, all eight integer-width extrema paired with Bool tests, tag-failure control, one head evaluation, generic affine extraction, ignored-field cleanup and borrowed custom-Drop records; default, later-use and mid-walk multi-axis width inference, definitely remaining Bool/signed/split-domain fallbacks without width guessing; diagonal coverage holes, reordered duplicate Bool conjunctions, invalid/dead bounds, rigid generic types, owning custom Drop, shared mutation and borrowed-slot escape negatives; disjoint rectangle subtraction checked against a finite point-set oracle and a distinct implementation-budget diagnostic; recursive constructor qualification is separate below |
| Root record match arms | tests/semantics/record_match.rs; tests/semantics/patterns.rs | Checker product coverage, alias/explicit-generic patterns, empty and publicly uninhabited records, default/later-use/mid-walk width inference and inferred factory heads; native scalar selection before transfers/residual cleanup, one head evaluation, failed-candidate whole-owner fallback, generic affine extraction, stored-descriptor acquisition versus borrowed-slot lending, shared clamping, original multi-reference catchall layers, writable leaves and empty-record lowering without tag reads; root/nested privacy and gap/duplicate/bounds/source-checking/Drop/move/escape negatives; empty-head nominal-layout mismatches reject in root arms, payloads and declarations; formatter idempotence, attached comments and negative-bound prefixes |
| Recursive constructor patterns | tests/semantics/constructor_patterns.rs; src/check/typing/matching/products.rs unit tests | Checker conditional tag/product coverage, empty nested cases without erased siblings, deferred public inhabitation and ordinary later-use inference, and irrefutable single-payload declarations with head annotations and without invented Never; native parent-tag-before-payload selection, failed-candidate whole-owner fallback, once-only heads, generic affine extraction, ordered residual cleanup, borrowed custom-Drop sums and acquired-versus-stored descriptor leases; gaps, refutable declarations, mismatched empty nominal shapes, owned Drop, invalid dead bounds, source errors, affine reuse, Shared mutation and slot escape reject; helper checks conditional padding and refreshed known worlds alongside the existing point-set oracle; scalar-only refresh work also reaches the distinct budget diagnostic |
| Recursive match alternatives | tests/semantics/alternative_patterns.rs; src/check/typing/matching/candidates.rs and src/ir/loans.rs unit tests | Joint scalar/tag/product coverage and same-name/type/writability/acquisition contracts, including invariant nominal/nested-reference origin rejection with ordinary standalone shortening retained and one warning per source site; ordered complete candidates without failed-attempt transfers, generic once-typed bodies, candidate-specific residual and named cleanup, native affine returns, typed-error exits, break/continue and replay, borrowed custom-Drop sums and detached stored descriptors; nested candidate order and inactive-choice cardinality checked independently, loan issuance separated across sibling paths and stable on replay; distinct static/body and nested operational work limits; declaration alternatives and guards have separate qualification below |
| Declaration alternatives | tests/semantics/declaration_alternatives.rs | Joint scalar/tag/product coverage after ordinary inference, unchanged numeric defaulting, conditional empty payloads and same-name/type/origin/permission/acquisition contracts; selected written order persists through later statements to original-scope cleanup; native earlier/selected/later and shadowed owner order, residue and temporary receiver cleanup before continuation, one head evaluation, generic affine return and disposal, ordinary non-Unit block/if/match/call results, protected returns and typed-error exits, loop break/continue with alternating candidates and loops within continuations, borrowed custom-Drop sums and acquired descriptor detachment; invariant/nested-origin, coverage, bounds, reuse, Shared mutation and slot-escape negatives; diverging initializers still check owned Drop ancestors, including leafless nested decomposition, and nonlocal initializer exits clean earlier owners; sequential continuation expansion reaches T010 and source warnings occur once; early-exit declarations and wider tuple/multi-payload shapes remain unqualified |
| Early-exit declarations | tests/semantics/early_declarations.rs | Structural noncontinuing else, earlier-name shadow resolution, unknown-T whole-head disposal before else, selected binding/residue/auxiliary cleanup, actual borrowed payloads, stored-loan/temporary-owner negatives, impossible success termination, impossible and width-dependent else loop-result isolation, Drop publication, generic calls only in else, return/propagation/labeled break/continue, and native/fmt paths. This does not execute the combined error-composition specimen. |
| Match guards | tests/semantics/match_guards.rs; src/check/typing/matching/products.rs | Shared provisional places with prospective body types, Copy/Shared receiver access, restored body writability, prospective aliases surviving completed calls and loop boundaries, rejected affine extraction/mutation and provisional-slot escape; direct and indirect referent lending, independent shared data and real stored-exclusive slot leases; retry-aware outer moves and disjoint histories, frozen Bool before cleanup, actual Drop publication surviving false guards, generic affine ownership and opaque Bytes inspection; native ordered overlapping retries before acquisition, selected written cleanup, whole-head cleanup on return/error/break/continue, graph-node-specific loan targets, and calls instantiated only from guard expressions; guarded-only coverage and source errors reject; owning-reference shared reads and guard-local borrows retain actual current-holder access, while actual descriptor-slot expiration rejects escapes; selected cleanup cannot invalidate implicit guarded or unguarded arm-result views; predicate partitioning checked against a finite point-set oracle, retry growth reaches T010, source warnings occur once, and tested reference routes cannot be retargeted during guards; local CPU qualification, not a proof or cost/platform claim |
| Bool cleanup regions | tests/semantics/bool_regions.rs | Native if/else and per-operand &&/|| cleanup order, skipped/nested operands, existing while-condition cleanup, frozen direct-load Bool values despite hook mutation, backing reuse and shared-reference publication; outer prepared owners/reservations and owning branch results survive; abandoned condition preparation and RHS return/error exits clean once. Ordinary argument auxiliaries retain invocation lifetime, and published loans still reject conflicting mutation. |
| Match-head regions | tests/semantics/match_temporaries.rs | Native pre-arm auxiliary cleanup, false-guard retry order, named-owner and independent copied-reference survival, earlier outer owners/reservations, nested heads and outgoing owners; return/error cleanup during head preparation and return/error/continue during guards; frozen selection despite hook mutation. Retained temporary-dependent views reject with head-cleanup context. This does not qualify every other control-head region. |
| Contextual enum patterns | tests/semantics/contextual_patterns.rs | Independently determined applied Enum/Result/builtin identity through references, products, aliases, later uses and sibling guard/body contracts; pending identity cannot establish coverage, binding acquisition or control results. Negative unknown/non-enum identities, case shape, fixed argument mismatch, origin invariance and access rules; native guarded retries, selected binding order and failed-head cleanup. Constructor expressions are qualified separately below; function values and declared generic defaults remain unqualified. |
| Contextual enum expressions | tests/semantics/contextual_constructors.rs | Applied Enum/Result/builtin construction through annotations, symbolic parameters/origins, nested cases, generic calls, later uses and propagation; unknown identity, fixed application/shape, alias bounds, ownership and actual origin/access negatives. Pending payloads cannot establish enclosing expression returnability or poison a diverging result. Native generic affine payload transfer, early return, error propagation, shared payload views and exactly-once cleanup; fmt write/check of the executed fixture. Constructor function values, named/multiple payloads and declared generic defaults remain unqualified. |
| Copy patterns under custom Drop | tests/semantics/drop_patterns.rs | Native I64 counter witness, Copy acquisition before hook mutation, all-Copy and empty decompositions, nested residual order and post-hook fields/tags in a loop, enum false-guard/alternative retries, borrowed referent preservation, generic Copy-bound scalar/view acquisition and declaration alternatives; empty/discard borrowed-field declarations and equivalent matches, alternative and early-else ownership handoff with exactly-once hook mutation and backing reuse; non-Copy extraction, later Copy specialization without a bound, consumed-source reuse and copied-view loan erasure reject. This qualifies the delivered I64 source, not the design witness's still-unsupported Usize/Self spelling. |
| Reference record patterns | tests/semantics/reference_patterns.rs; src/ir/inhabitation.rs unit tests | Native checked dereference paths through declarations and variant payloads; acquired versus borrowed holders and descriptor-slot leases; Shared clamping and leaf descriptor layers; empty and Drop-bearing borrowed nodes; ordered residual cleanup; explicit/alias/generic-identity contexts and native loop/if/match List-factory inference; checker-only possible/impossible result and reference-factory contexts; pending numeric-loop reference heads; moved, readonly, temporary, and overlong escapes reject |
| Borrowing/authority | src/check/authority, src/check/body, src/check/validity.rs, src/ir/borrowing.rs, src/ir/capabilities.rs, src/ir/incoming.rs, src/ir/presence.rs; tests/semantics/modular_calls.rs, tests/semantics/checking.rs, tests/native.rs | Current targets, typed-route extent and frozen validity versus issuance history: a unit case adds an unrelated enclosing target at the same static site without changing captured addresses, availability or retained scopes; restoring the historical availability reader rejects that case. Retention versus actual data/permission, producer-checked all-instance exclusive DATA/lineage and rooted Shared DATA minima, native mutual-recursive relays and Shared slot forwarding, weak repeated-source rejection, rejection of input-free exclusive cycles, IR-level member-relative variant exclusion through opaque graphs and referent observations, origin/access separation, joins and repeated-call/loop independence |
| Finite exclusive payloads/slots | tests/semantics/storage_validity.rs, tests/semantics/exclusive_payloads.rs, tests/semantics/referenced_payloads.rs, tests/semantics/exclusive_drop.rs | Slot-limited children and protected borrowed storage, shared copies preserving inherited guards, whole displaced descriptors, conditional presence, ancestor validity, readonly paths, finite choices, post-hook mutation; native header-equivalent descriptor rebinders acquire returned owners through a closed caller context without narrowing their possible suppliers, preserve actual cleanup ownership for either selected destination, allow current-slot use alongside eligible long owned results, and retain aliases and actual/possible result backings even after original owners end; source-call activation is qualified separately |
| Typed result envelopes | tests/semantics/result_envelopes.rs, tests/semantics/readiness.rs, tests/semantics/family_collections.rs; src/check/body/capabilities/{referents,identity,populations}.rs | Definition-level suspended-ancestor reacquisition, shared exposure, post-call mutation and fresh guards, helper/loop forwarding, sibling-store preservation, old-result snapshot fidelity, public projection versus slot authority, shared type-DAG validation and generic preparation; native duplicate readonly aliases through concrete/generic helpers and finite choices, later owner reuse and Drop, and rejection of later-child reads through returned observations without granting readonly writes |
| Returned pointee populations | tests/semantics/referent_populations.rs; src/check/body/capabilities/{referents,invocation}.rs | Native imported packet forwarding through a whole-value generic call and repeated concrete helper calls in a loop, followed by actual backing reuse; readonly writes, outside backing mutation and live-view carrier consumption reject. Unit checks cover clearing stale pointee observations on overwritten invocation owners while preserving untouched owners; separate projected population readiness from canonical MAY targets, Exclusive diagonals and fresh children; and distinguish result-only holding permission from inverse authority, joint readiness, lineage and unqualified alias merges |
| Finite modular result boundary | tests/semantics/modular_calls.rs; src/check/body/capabilities.rs | Header-equivalent Unit helpers, definition-level ready-result obligations, result peers versus suspended parents, independent guards, mutually exclusive payloads and cross-slot branch outcomes, fresh guard/identity retirement, preserved whole-transport peers, directed current-parent-to-child permission without reverse or fabricated peer authority, and duplicate-source rejection, native imported split-parts helpers without returned-context threading, owning/fresh/optional/swap displacement negatives, native result-slot replacement and cleanup |
| Initialized exchange | tests/semantics/exchange.rs; tests/semantics/readiness.rs | Explicit owning reference inputs, independent outer/invariant embedded origins, nonoverlap, retained data, full incoming/displaced readiness rather than suspended-descriptor transport, captured addresses, late reads, cancellation before cleanup; native jointly usable returned targets with two-sided and asymmetric marginal address choices, without admitting actual overlap; native repeated helper calls on empty borrowed variants, owned scalar siblings, loop convergence and backing reuse; imported no-op/exchange helpers preserve independent fixed-data descriptor slots and whole reference-list populations under one rigid or declaration-equivalent storage origin; imported concrete nested descriptor-list helpers compose repeatedly and through a helper returning an empty list, followed by original slot/backing reuse; readonly getter writes and consuming a borrowed carrier reject, while unit checks keep conditional or one-way relations out of retained-slot closure and repeated lending limits out of finite metadata qualification; outside held/returned children still block access, cross-receiver children cannot escape their storage origin, and inverse data bounds or unrelated storage origins remain conservative |
| Drop/cleanup | tests/semantics/owned_headers.rs, tests/semantics/drop.rs, tests/semantics/borrowed_drop.rs, tests/semantics/exclusive_drop.rs, tests/semantics/referenced_payloads.rs, tests/semantics/branching.rs | Universal independent receiver origins, immutable-owner descriptor calls, native exclusive scalar siblings beside Shared-element lists and exclusive references to Shared-element lists, both routes' retained dependencies, plain descriptor-population cleanup, hook-before-fields, post-hook tags/contents, conditional initialization and retained cleanup loans across if/match/loop exits, conditional replacement and checked opaque-family consumption, lexical/parameter/element order, owned expression-statement acquisition and immediate cleanup, temporaries, early jumps/errors, no trap unwind |
| Recursive data | tests/semantics/recursive.rs; layout/inhabitation unit tests | Finite List-indirected trees/mutual data, transfer/destruction, infinite inline and unsupported borrowed-schema rejection |
| Collections/allocation | tests/semantics/collections.rs, tests/semantics/allocation.rs, tests/runtime.rs | Current U8/U64 boundaries, aligned growth, zero-sized counts, empty no-allocation, Bytes reserve payload/metadata refusal and insertion promise; native bulk append preserving old prefix, order, contents, and an independently reused source; destination-backed source overlap rejects during checking; native try_push success/contents and public-field PushError construction, with refusal inheriting reserve coverage rather than fault injection |
| Scalar byte literals | src/lexer.rs; tests/semantics/byte_literals.rs; tests/fixtures/byte_literals/decimal.vro | Printable ASCII and every two-digit hex byte, exact escapes, malformed/suffixed/UTF-8-boundary rejection; fixed U8 through generic inference and shared-reference/mixed-range patterns; selected-width/rigid-parameter/widening and temporary-static negatives; native decimal-byte parsing, all-byte classification, generic affine choice with actual owner cleanup, explicit widening, wrapping and checked overflow. This current-spelling caller does not execute the larger numeric/document specimens or qualify named constants/defaults. |
| Bytes/text | tests/semantics/static_views.rs, tests/semantics/text_validation.rs, tests/semantics/slicing.rs, tests/semantics/text.rs | Strict UTF-8, offsets/precedence, source loans, private Text, same-storage conversion, invalid-owner recovery, explicit copies/nonaliasing append |
| Numerics | tests/semantics/integers.rs, tests/semantics/floats.rs, tests/semantics/float_conversions.rs, tests/semantics/checking.rs | Widths, literal selection, unsigned negation, arithmetic policies, shifts, exact/truncating conversion, rounding/NaN/subnormals/fusion |
| Runnable basics | tests/semantics/entry.rs; examples/basics | Builds the published hello, function/loop, list borrowing/transfer, borrowed-record, generic borrowed-record and handled-error files; compares stdout, stderr and exit status |
| Runnable resource protocol | tests/semantics/resources_example.rs; examples/resources | Actual published generic pool/lease, request-policy refusal owning the same lease, retry without checkout, Drop returning the borrowed buffer, repeated checkout, detached descriptor beyond pool metadata and original backing reuse; imported forwarding/repeated execution; moved/readonly/live-getter, refused-carrier and retained-pool negatives. Also builds the published owned-Bytes lease collection through concrete forwarding and imported repeated calls, rechecks both original pools, and checks effectful borrow-free payload hooks run once at pool cleanup after generic forwarding; held getters and borrowed-pool reuse reject. The published Shared-view lease collection also runs directly and through imported repeated calls: actual views return to both pools, a copied view survives the collection and pools, and backing growth follows its last use. Generic forwarding of observing Shared-view payloads delays their hooks until pool cleanup. Pool-held and escaped-copy backing conflicts, cleanup-only observing retention, new Shared loans published by Drop surviving member cleanup, readonly mutation, and Shared data aliasing another member's receiver metadata reject at the intended uses. Exclusive borrowed-buffer lease collection evidence is listed separately below; native OOM remains unqualified. |
| Collection resource cleanup | tests/semantics/member_cleanup.rs; examples/resources/{line,batch}.vro; member partition/identity unit tests | Published concrete writer batch and imported repeated execution; actual idempotent delimiter Drop and backing reuse; nested lists, finite nominal instances, variant members, closed generic payloads and opaque whole owners; independent copied views and intended readonly/live-getter/retainer negatives; post-hook child cleanup and repeated temporary-backed disposal; outer counting guards compose with actual Line hooks without duplicate delimiters, and three hook layers destroy variant children swapped through ordinary replacement in their current field order; held views/backing still reject and unknown owned payloads remain gated. Exclusive borrowed-buffer lease recovery is qualified separately below; general opaque referent publication, lending and OOM remain unqualified. |
| Exclusive borrowed-lease collections | tests/semantics/borrowed_lease_collections.rs; examples/resources/borrowed_leases.vro; src/ir/incoming.rs and capability unit tests | Native published two-pool borrowed-Bytes collection with closed generic List[T] -> Unit disposal, post-cleanup checkout and backing reuse only after pools end; imported generic consuming helpers also dispose conditionally moved wrapped leases across payload swaps, empty input and repeated caller rounds; native whole-local replacement destroys any remaining old scalar before installing a lease from an independent third pool; empty-member worlds preserve unmoved scalar loans and reject early checkout at the intended B002 spans; imported concrete/generic repeated forwarding, public getter payload swaps, reordered members, whole-list disposal inside a helper, and scalar-argument disposal before empty results; detached long children survive replacement with a ready spare, while reinstalling their suspended parent rejects. Backing publication, held getter and MAY outside-parent controls reject at the intended B002 spans. Rigid long-result eligibility and population-only closure remain separate from ordinary Exclusive identity and fresh-child authority. This is a bounded cleanup route, not partial opaque-list survival, general nested publication or OOM qualification. |
| Returning lender and nested resource cleanup | tests/semantics/borrowed_lease_lending.rs | Native outer checkout/result cleanup over a whole List of inner leases; imported generic Source filtering through an extracted owning filter helper, rejected-frame return, retry, exhaustion, subsequent checkout and backing reuse. A hooked whole-List payload prints its marker exactly once at final owner cleanup; empty whole payloads survive recheckout. Nested generic Carrier/Observe hooks preserve outer captures and survivor images. A checked valid prefix accompanies B002 negatives for held-frame receiver reuse, both backing pools and both still-live backing mutations. This is the bounded coupled route in the language reference, not arbitrary opaque publication or a compiler-cost/platform claim. |
| Records composition | tests/semantics/records.rs; examples/records | Independent grammar/query reference, offsets, empty/duplicate/missing values, generics/views, temporary key, recovery/reparse, staging friction, errors |
| I/O/entry/traps/install | tests/semantics/io.rs, tests/semantics/entry.rs, tests/semantics/traps.rs, tests/native.rs | Unix bytes, U64 limits/indexes, bounded reads, broken output, entry reporting, library-root checking without main, native entry requirements, source traps without source files, failed tools, atomic output/source protection |

Numeric expectations use fixed-width reference arithmetic or independent mathematical
bounds. Floating conversion tables require the expected Result variant as well as
its value/error; an error cannot satisfy an expected-success case. Runtime operands
prevent reliance solely on constant folding. Floating checks
distinguish selected-format rounding from an unintended wider intermediate; NaN payload
portability is not promised.

Presence evidence distinguishes mutually exclusive variants from coexisting elements,
and known emptiness from unknown contents. Inactive roles create no descriptor/address/
permission. DATA/DERIVED publication, local authority checks, and producer-validated
result minima and conditional joint-frontier compatibility are distinct from
mere retention; private Q is not published.
This catalog is not a specification of the new checker; implementation rationale remains
in [compiler architecture](compiler-semantics.md).

### Material gaps

The coverage catalog above owns qualified routes. These remaining boundaries do not
inherit qualification merely because a nearby finite case passes:

- Generic interfaces remain within the [implemented bounds](language.md#generic-functions).
  The Option design specimen, wider opaque interfaces, partial opaque-list survival,
  and the complete modular core §3 boundary are not qualified.
- General interface-only DATA, source-less Shared factories, full hidden descriptor
  effects, Element/coarse hidden writes, resource-bearing/recursive envelopes and
  repeated guards remain open. Source-less recursive proof cycles cannot bootstrap
  their own premises.
- Arbitrary destruction prefixes and general whole-value/canonical incidence already
  merged by a prior call remain unqualified. Finite source images and destination masks
  do not establish original-payload cohort identity, public Element identity, inverse
  access or readiness of every canonical MAY target. Cross-statement owner correlation
  and repeated-site precision remain restricted.
- Unknown owned payloads mixed with known Ex or stored in Ex referents, Shared member
  shells exposing Ex, general nested canonical publication and loan-relative recovery
  remain staged. Ambiguous/repeated receivers, general post-hook recovery and external
  state/factory behavior need their own evidence. Native non-retargeting fixtures use
  whole displaced descriptors, not longer-lived children exported from continuing slots.
- Physically enormous collections and arbitrary-stack safety are unqualified. The
  source-depth and alternative-work budgets cover the cataloged cases, not every
  compiler graph or arbitrary input.
- Native fault-injected OutOfMemory conversion is unqualified; allocator refusal injection
  remains a standalone Rust route. The accepted
  [hosted-storage optimization policy](core-design.md#optimization-effects-and-hosted-storage)
  adds no native qualification of allocation elision/coallocation or deferred
  materialization, including reservation coverage and stack-exhaustion behavior under
  those transformations. Fallible List/Text growth, generic List/Slice bulk append
  and explicit resource completion are not
  delivered. OS termination is not recoverable refusal.
- Printing errors may follow partial output or failed flush after complete output,
  without a retry offset. Progress-bearing writer contracts are not delivered.
- Earlier Miri runs covered aligned growth, nested owner transfer, Copy slots,
  zero-sized callbacks, views and argument copies. They were not rerun for current
  checkpoints and do not execute generated MLIR/reference code. Sanitizers and sustained
  fuzzing remain unqualified.

## Platform evidence

These are frozen committed-source checkpoints, not the latest working tree or redesigned
language. All required debug/release, formatting, strict workspace/standalone Clippy,
and applicable CLI gates passed without skips at the named native checkpoints, including
supported generic templates/instances. Expanded query/composition cases at 6ce0209 passed
on macOS/Linux arm64. Native x86-64 stayed at its earlier checkpoint because the desktop
SSH connection timed out during that qualification; the expanded workload was not rerun.

| Route | Source checkpoint | Rust / LLVM | Evidence |
|---|---|---|---|
| macOS arm64 | 6ce0209 | Stable 1.99 / 23.1.3 | Required gates, parser/query CLIs, composed records |
| Linux arm64 | 6ce0209 | Stable 1.99 / 23.1.2 | Required gates and parser/query CLIs in Debian 13 on OrbStack ARM VM |
| Native Linux x86-64 | 5b706fb | Stable 1.99 / 23.1.2 | Required gates and records CLI in Debian 13/Podman on Fedora 44 x86-64 |
| Translated Linux x86-64 | Historical backend subset | 1.91 and baseline toolchain | Partial execution; workspace fails missing-runtime-compiler assertion |

Native Linux used the signed llvm-toolchain-trixie-23 repository at
[apt.llvm.org](https://apt.llvm.org/), clang-23, llvm-23, mlir-23-tools, and
LLVM_BIN_DIR=/usr/lib/llvm-23/bin. Build artifacts were separate from the host Cargo
target. Container evidence does not qualify bare-metal Linux, other distributions/libcs.
Windows/32-bit runtimes are unsupported; other platforms remain unqualified.

During Copy-requirement qualification, native x86-64 LLVM segfaulted in SROA while
building a release float-to-integer case. Three focused runs and one full unchanged-
source gate run then passed. The cause was not isolated; no fallback or weakened
assertion was introduced. Preserve that uncertainty rather than labeling it fixed.

The translated runner reports a missing executable as child exit 127 with empty output,
not a NotFound spawn error. A standalone Rust spawn probe reproduced this outside Vero;
native arm64 returned NotFound and native x86-64 passed the original assertion unchanged.
Translation passed formatting, Clippy, checking/layout, eight native tests, runtime tests,
and records CLI, but failed workspace gates. Historical minimum-Rust tests do not impose
a current compatibility requirement. Do not weaken the assertion to qualify translation.
These checkpoints do not establish readiness for untrusted production workloads.

## Parser performance measurement

Historical MLIR-transition measurements used macOS arm64, Rust 1.99, LLVM 23.1.2,
30 interleaved process runs per input, output to /dev/null. The older Rust-emitted
Vero backend baseline was 928afef; this is not a general Vero-versus-Rust benchmark.

| Input | Rust-emitted Vero median | MLIR/LLVM Vero median |
|---|---:|---:|
| One 1 MiB k=xxx... LF record | 2.58 ms | 2.97 ms |
| 25,000 key=value LF records | 33.6 ms | 34.3 ms |

Runs include startup, reads, parsing, and output syscalls. The MLIR route was about
15% slower in scan-heavy and 2% slower in output-heavy cases. These are historical
workload-specific observations, not current redesigned throughput or zero-cost claims.
New performance conclusions need representative measurements with stated conditions.
