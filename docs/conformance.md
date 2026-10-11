# Verification

Verification covers the implemented [subset](language.md). Passing checks is not
proof of compiler soundness or qualification of other platforms.

## Required commands

Use the latest stable Rust selected by `rust-toolchain.toml`. Update it before
qualification; older-Rust compatibility is not maintained.

```sh
rustup update stable
cargo fmt --all -- --check
rustfmt --edition=2024 --check src/runtime.rs
cargo test --locked --workspace
cargo test --locked --workspace --release
cargo clippy --locked --workspace --all-targets -- -D warnings
clippy-driver --edition=2024 --test --emit=metadata src/runtime.rs -o /tmp/vero-runtime.rmeta -D warnings
```

Native tests need Rust and LLVM 23. Set `LLVM_BIN_DIR` to the LLVM tool directory,
or put it on `PATH`. Generated programs and the runtime use optimization level 2
in both debug and release test profiles. `tests/runtime.rs` compiles and runs the
standalone runtime's own tests.

Earlier evidence below includes older Rust versions; those are historical
results, not current compatibility requirements.

Exercise the actual parser CLI as well:

```sh
cargo run --locked -- run examples/records/main.vro -- examples/records/input.txt
```

## Coverage

`tests/format.rs` exercises the actual `fmt` CLI in print, check, and staged-write
modes, including missing imports, malformed input preservation, conflicting
flags, Unix symlinks, and permission bits. Idempotence cases cover comments,
UTF-8/escaped literals, origins, nested reference tokens, and mixed operators.
An AST-level case distinguishes a bare return, a newline-preserved tail, an
explicit discard, and parenthesized bitwise operands. A native before/after case
observes operand effects, selected-format literals, borrowing, matching,
exchange, targeted loops, and reverse-lexical custom Drop order. These checks ran
on macOS arm64; source formatting has not been freshly qualified on other hosts.

`tests/branching.rs` checks `else if`, final wildcard coverage, impossible-arm
isolation, mutable/read access, and consuming whole-value discard. Its native
case observes prefix/postfix precedence and normal/early-error cleanup order,
including custom Drop on an ignored whole enum. Header cases cover multiline
alias/implementation types without swallowing declaration separators; builtin
cases ensure reservation and call resolution share the same public names.
`tests/checking.rs` and `tests/integers.rs` also reject unsigned literal
negation, including zero; the former accepted `U8 = -0` case contradicted the
numeric contract and is now a rejection case. The audit changes passed the full
required debug/release, strict Clippy, formatting, standalone runtime, and records
CLI gates on macOS arm64 (Rust 1.99/LLVM 23.1.3) and Debian 13 Linux arm64
(Rust 1.99/LLVM 23.1.2), without skips. Native Linux x86-64 was not refreshed
for these changes; its prior checkpoint remains below.

Tests use source checking, native execution, and independent expected results.
Per-suite platform notes below record each feature's delivery checks. The latest
whole-workspace qualification is listed under [platform evidence](#platform-evidence).

`tests/acquisition.rs` checks signature-directed ownership transfer and argument
borrowing/reborrowing, including nested descriptors, slot rebinding, child
suspension, readonly routes, borrowed-storage extraction, and use-after-transfer.
Native implicit/explicit cases require identical once-only destruction and
referent updates. No clone, lifetime extension, or early destruction repairs
rejected programs.

| Area | Protection |
|---|---|
| Lexer and parser | UTF-8 byte spans, precedence, reference/operator boundaries, declarations, origin headers, separators, and rejected syntax |
| Type and access checking | Declaration/field privacy, public-interface type visibility, transparent alias expansion/cycles, resolution, source Never/inhabitation, reachable-alternative read/move/mutable matching, compositional record patterns/remainders, sequential shadowing, affine transfer, initialization, last use, pattern/scope escape, labeled break/continue joins, authority, and child suspension |
| Origins and stored borrowing | Declaration-scoped templates, implied bounds, inactive/phantom arguments, lifetime-only projections, invariant applications, all-supplier checks, and deferred outlives demands |
| Aliases and calls | Canonical strong/weak contents, data versus slot origins, nested references, temporaries, projected returns, current-slot replacement, invocation-scoped permissions, conservative stores, and self-retention rejection |
| Native semantics | Evaluation order, short-circuiting, ownership transfer, normal/error cleanup, overwritten values, nonreturning operands, references, and stored components |
| Primitive operators | Eight integer widths/signs, whole-function literal constraints and range selection, checked/wrapping/saturating/fallible arithmetic, cross-width conversions, bit patterns, signed/unsigned shifts and comparisons, independent count types, Bool equality, and operator precedence |
| Layout and runtime | Padding, aligned variant payloads, shared schema DAGs, layout overflow, contiguous growth, nested destruction callbacks, zero-sized elements, and byte views |
| CLI and I/O | Module loading, U64 argument indexes/file limits, bounded reads, full-range signed/unsigned decimal output, Unix argument bytes, typed failures, trap/exit status, failed-tool diagnostics, source protection, and atomic installation |

`tests/io.rs` checks U64 argument/limit signatures, signed-input rejection,
explicit checked conversion, and distinct signed/unsigned printing contracts.
Native cases pass dynamic high-bit/max U64 indexes and limits through the scalar
ABI, reject unaddressable detection bytes before opening, print the full U64
range exactly, preserve once-only operand effects, and return Write on a broken
pipe. Dynamic negative inputs report NumericError.OutOfRange at the explicit
conversion rather than reaching I/O. Standalone runtime cases preserve Unix
argument bytes, null error outputs, exact/zero/oversize file caps, and closed or
broken stdout errors for both numeric printers. The records CLI retains its
valid/malformed/bounded-file protections while printing U64 lengths and offsets.
These cases ran on macOS arm64; other hosts have not been retested for this API
alignment.

`tests/static_views.rs` checks distinct text/byte literal types, explicit borrowed
byte conversion, rejected malformed/invalid UTF-8 escapes, and byte-preserving
native output. Scalar counts include multibyte code points, combining marks,
NUL, and empty text; lengths remain byte counts. Calls and nominal fields retain
text origins without admitting implicit raw-byte conversion to text.

`tests/text_validation.rs` checks same-origin validation, alias prefix origins
(including bounded phantoms), Result/record/list retention, error-only loan
release, temporary-owner escape, mutation conflicts, exclusive-parent suspension,
and header-only raw-byte lending. Native cases exercise valid UTF-8 boundaries,
empty/NUL/combining text, invalid starts/continuations, overlongs, surrogates,
out-of-range scalars, truncated sequences, and first-sequence offsets relative
to sliced input. Owned source storage survives through returned text uses;
explicit U64 error payloads, aliases, matching, early `?` cleanup, and hosted
error reporting use the same checked/native route. These cases ran on macOS
arm64; they do not qualify owning Text, generic slices, text slicing, or other
hosts.

`tests/slicing.rs` checks same-kind/origin results, U64 endpoint typing,
Result/record/list retention, returned-owner loans, temporary/scope escape,
exclusive-parent suspension, and error-only loan release. Native cases cover
empty/full/multibyte/NUL/combining slices, interior continuation endpoints,
start-before-end boundary precedence, bounds-before-boundary precedence, reversed
and high-U64 bounds, and offsets relative to a subview. Once-only operand effects,
traps without cleanup, typed errors with cleanup, and both SliceError variants
execute through the CLI. Standalone runtime status tables replace the obsolete
runtime-only slice-trap probes; actual source-level trap checks remain here and
in `tests/collections.rs`. These cases ran on macOS arm64, not other hosts;
owning Text and generic slice representations are outside those cases.

`tests/text.rs` checks the embedded text library through both in-memory checking
and actual CLI builds. Cases cover private fields, affine transfer, returned and
stored views, owner/scope/temporary escape, append conflicts, and explicit copy
independence. Native cases observe accepted-byte conversion, rejected-owner
recovery, consuming conversion back to Bytes, multibyte/NUL/combining appends,
shared slicing, and early-error cleanup/reporting. A nested-file case requires
one standard Text identity across import aliases; a user file named
`std/text.vro` must fail to resolve the trusted primitive. Standalone runtime
checks exercise independent explicit copies and nonaliasing append, including
empty input. These cases ran on macOS arm64; no other-host or fallible-allocation
qualification is implied.

`tests/assignment.rs` checks RHS-first access with moved-descriptor and parent
repair, contextual Results and phantom methods, whole-function numeric
constraints, and retained RHS DATA during late target evaluation. Native cases
observe once-only target/RHS effects, caller-slot replacement, displaced Drop,
skipped targets after return, and prepared-owner cleanup after a target exits.
Focused compiler cases also check late-target liveness and canonical hypothetical
locals removed by nested joins. These checks ran on macOS arm64; they do not
qualify borrowed custom Drop, full presence checking, or refreshed other hosts.

`tests/methods.rs` checks inherent member registration, collision/privacy rules,
receiver types and access, explicit origin applications, temporary escape, and
implicit parameter-slot escape. Receiver cases distinguish shared adjustment,
exclusive reborrowing, read-only routes, descriptor-slot mutation, and explicit
owning transfer. The two-module native case exercises associated functions through
aliases, record and enum methods, returned field references, original-slot
rebinding, evaluation-time Copy snapshots, typed Result propagation, and owned
record cleanup. A checker-only regression accepts a nonstatic function argument
through a statically bounded phantom alias prefix; reusing the call's inference
site for that prefix wrongly rejects it. No type-generic/trait method or custom Drop
qualification is implied. Current method checks ran on macOS arm64;
other-platform method checks have not been refreshed.

`tests/origin_methods.rs` checks origin-parameterized implementation scopes,
inherited bounds, full receiver-vector matching, alias targets, explicit method
vectors, and unused bodies checked against rigid origins. Associated prefixes
constrain implementations even for scalar-returning functions. A checker-only
omission of that constraint accepted an unproven static requirement through a
rigid prefix; restoring it rejects the program. The two-module native case
exercises owning borrowed records, method lending, original descriptor-slot
rebinding, separate method origins, enum methods, and typed-error cleanup.
Privacy and defining-module checks precede argument evaluation. These checks ran
on macOS arm64; they do not qualify type parameters, traits, or custom Drop.

`tests/entry.rs` checks Unit/I64 success and closed application error contracts,
including phantom origins, static embedded descriptors, canonical aliases, and
explicit error conversion. A checker-only omission of the closed-origin check
wrongly accepts a phantom function-origin error; the restored check rejects it.
Actual CLI builds cover numeric/scalar/container errors, outer-only nested enum
reports, empty error enums, and exit-status traps. A nested two-import module
case observes lexical cleanup before transferred error cleanup, hook-before-payload
order, and argument access from the returned error's destructor. A broken stderr
still exits 1 and destroys the error; a trapping destructor reports the error
before its trap on the same stream. These checks ran on macOS arm64 only and do
not qualify borrowed custom Drop or refreshed other-platform behavior.

`tests/drop.rs` qualifies custom Drop on borrow-free records and enums. Header
checks cover exact origin coverage/bounds, signature modes, affinity propagation,
explicit-call and consuming-destructure rejection, and the borrowing boundary.
A checker-only omission of final ownership classification wrongly allowed a
custom-Drop owner to copy; restoring classification rejects the transfer.
Native cases observe interleaved preparation cleanup, locals and taken parameters,
anonymous owners, return transfer, replacement versus relocation, hook-before-field
order, enum payloads, ascending list callbacks, zero-sized owners, `?`, targeted
jumps, and traps without unwind. Replacement cases also cover borrowed caller
slots, descendant List hooks, permuted phantom origins, and whole-local
reinitialization without dropping a moved value. A two-module list callback reads
the hosted argument context inside its destructor. Standalone allocator tests also verify
that callback context survives aligned growth and nested owners. These checks
ran on macOS arm64 only; they do not qualify the borrowed destructor slice below,
type-generic Drop, Miri, or refreshed Linux behavior.

`tests/borrowed_drop.rs` exercises custom Drop on records and enums with finite
shared dependencies, including payload and collection schemas. Checker cases
retain referents after their last explicit read,
including empty hook bodies and pending scalar-result receivers; mutation,
transfer, temporary/scope escape, and consuming destructuring diagnose. Shared
payload/List wrappers retain actual evidence without inventing paths for inactive
payloads or empty containers. Reverting that retention fix reproduces a checker
panic in the sparse-wrapper case. Nested shared references retain their referents'
borrowed data, while direct/hidden Element-exclusive schemas remain guarded.
An initially empty enum updated through a mutable call retains its new borrowed
payload. Consuming custom-Drop enum matching and mutation through shared referents
still diagnose. Native cases observe hook-before-field order, owned transfers,
returned descriptor independence, replacement, shared references, `?`, loop jumps,
inactive payloads, and ascending collection callbacks. A shared enum hook appends
to its selected List payload; generated cleanup observes the new length and drops
each actual element once, including an initially empty list. Empty enum hooks run
without invoking inactive payload hooks. Shared record hooks with List payloads
run before the element callbacks. These cases rely on conservative retention,
not presence or element-count proofs. These checks ran on macOS arm64; they do
not qualify the exclusive slice below, full
active-presence checking, recursive borrowed schemas, type-generic Drop, or other hosts.

`ir::presence` unit cases inspect checked value facts for empty construction,
move, displaced/installed exchange values, nested Result joins, and loss of tag
knowledge after opaque mutable and exclusive-reference calls. A nested-reference
branch-write case checks the untouched incoming alternative; a coarsened getter
from a three-variant owner cannot lend its tag to a two-variant subobject. A write
through that getter invalidates the enclosing owner's shape instead of replacing
it with the smaller referent's tag. A same-type recursive descendant also retains
unknown shape. A derived Bytes view through coarsened field lending rejects
replacement of its enclosing buffer owner; restoring the old footprint suffix
logic accepts that invalid replacement. That regression is checker-only, not an
unsafe native execution. A payloadless value
can carry shape without carrying DATA. The existing Drop, borrowed Drop, exchange,
and error-exit native suites exercise tag-dispatched cleanup, hook-updated payloads,
field/element order, transfers, and frozen exits. Checking joins finite payload
cleanup alternatives instead of applying mutually exclusive hooks sequentially.

Collection-shape metadata cases distinguish verified empty storage from unknown
contents across constructor/move/field/destructuring, branch and Result joins,
loops, descriptor-free nested insertion, opaque returns/mutation, untouched
referenced storage, and finite address choices. Empty shape creates no physical
DATA; nested inactive Result roles remain lifetime-only. The new empty-flow case
fails against the previous checker. Existing borrowed-Drop native cases exercise
initially empty collections populated by parent hooks before child traversal.
Debug/release/MSRV gates and the records CLI passed on macOS arm64. This is an
empty-state foundation; distinct exclusive instances, recursive borrowed schemas,
Miri, and other hosts remain unqualified.

Shared Element DATA cases inspect all-member when-present certificates for empty
forwarding, mixed coexistent enum payloads, nested calls, whole-list mutable
parameters, and explicit-reference original caller slots. Universal Element DATA,
exclusive derivation, and peer authority remain absent. Recursive, zero-outcome,
and mixed missing eligible suppliers stay unproved; a real member cannot repair a
hypothetical recursive one. The obsolete finite-only rejection of shared list
forwarding is replaced by positive all-member assertions.

Anchored-ghost load cases check that retained canonical addresses cannot discharge
unproved reference DATA, including field loads and copied empty values. Independent
canonical reads remain proved. Matching through an unproved reference cannot refine
that independent owner's tags to create vacuous DATA. Both load and tag-refinement
regressions fail when their respective fixes are removed; these hypothetical
programs are checker-only. A readonly route to an exclusive field diagnoses `B002`
without ancestor DATA. Valid native CLI probes produce `7/0/9` for a forwarded
mixed-payload list and `10/10/10` for a qualified mutable field holder plus ordinary
shared recursion. Debug/release/MSRV, formatter, Clippy, standalone runtime gates,
and the records CLI passed on macOS arm64; this does not qualify exclusive Element
instances, recursive borrowed schemas, Miri, or other platforms.

Checker DATA cases distinguish possible retention from universal supply through
joins, relocation, reborrowing, and ambiguous call writes. Metadata checks cover
root/field guarantees, known versus optional payloads, frozen results and original
caller slots, early returns and `?`, missing nested suppliers, static fallback,
and recursive nonpublication. The former mixed real/recursive lifetime-only Ex
acceptance now diagnoses `B002`: structural checking does not prove the recursive
alternative nonreturning or let its peer supply DATA. Shared summary reads remain
unchanged. Finite when-present DATA cases additionally cover optional shared
forwarding, empty forwarding without manufactured provenance, current storage and
branch-result joins, selected roots, original slots, opaque invalidation, and absent
reference ancestors. Missing frozen roles remain unproved. A three-arm lifetime /
unverified / real join regression protects the unverified Derived obligation;
the test fails before the running-supplier fix. Qualified authority checks now
retain opposite-branch absence through joins and relocation, reject one co-present
overlapping alternative, and preserve directional parent/child suspension. Complete
exit schemas include inactive ports rather than dropping them. Owner/route cases
separate one sum occurrence from distinct fields, owners, and element summaries.
A real/active-lifetime-only root now publishes no DERIVED promise. Existing original
slot, early-error, recursive, repeated-invocation, and loop tests still pass. This is
certificate-foundation evidence, not qualification for admitted Ex payloads or
collection multiplicity.

The aggregate-call cases in `tests/checking.rs` distinguish shared children from
exclusive suspension. Reading an exclusive parent alongside its shared child is
accepted in either field order; taking or mutably passing that aggregate still
rejects while the child remains live. An exclusive child still blocks the parent's
shared aggregate read. A real CLI native probe returns the independently expected
sum, 14. These cases and the workspace debug/release/Rust 1.91 gates ran on macOS
arm64; no broader platform or soundness qualification is implied.

`tests/exclusive_drop.rs` checks field-based borrowed cleanup through both direct
and transitive reference paths. Cases require supplied DATA and unsuspended parent
access at implicit destruction, even when a child's only remaining use is another
hook. Destructor-written caller slots retain their new dependencies; expired or
taken owners cannot escape into them. Shared outer references cannot grant mutation,
and Element-dependent exclusive schemas still diagnose. Fresh owned operands and field
projections identify their current temporary holders without releasing pending
cleanup or later-argument reservations. The old temporary identity handling
rejected those valid reads and taking calls. A separate post-store regression
rejects child loans retained in new bindings or assigned slots when full-expression
cleanup would exercise their exclusive parent; restoring initializer liveness
wrongly accepts those programs. Unused children still permit cleanup. Native cases observe referent writes,
child-before-parent cleanup, taken parameters, replacement, loop exits, `?`, and
prepared-owner destruction when a later operand prevents invocation. Returned
ByteView bits retain their pre-cleanup snapshot while the caller slot changes.
These field cases ran on macOS arm64; they do not qualify the finite owned payload
slice below, element multiplicity, recursive borrowed schemas, type-generic Drop,
other hosts, or Miri.

`tests/exclusive_payloads.rs` qualifies finite owned enum/Result Ex payloads with
empty and nonempty forwarding, mutually exclusive Result peers, exact optional-slot
installation and child suspension, displaced-child preservation, borrowed-pattern
loans, and readonly access. Missing cyclic DATA and an unused bad optional supplier
still fail even beside a supplied parent. Early-error and original scalar-pointer
slot cases preserve all-outcome obligations. Sparse Result propagation retains
whole-sum evidence. Native cases print selected values, exercise direct enum hooks,
destroy displaced Left/Right payloads exactly once, clean up on `?`, and observe an
enclosing hook clearing its field before payload traversal. Certificate inspection
also confirms that a valid initialized-root promise from empty inputs creates no
physical DATA. Invalid cases are checker-only. Debug, release, and Rust 1.91 gates
ran on macOS arm64; they do not qualify the referenced-payload cases below,
collection multiplicity, recursive borrowing, Miri, or other hosts.

`tests/referenced_payloads.rs` checks finite Ex payloads behind references: empty
forwarding, exact installation, original slots after pointer rebinding, displaced
children, readonly access, and DATA through multiple ancestors. Missing recursive
suppliers and suspended cleanup dependencies reject. Native cases mutate selected
payloads through enum and Result references, preserve untouched original slots,
exercise custom Drop through references, and observe an enclosing hook clearing a
referenced sum. Mutable arguments with pending cleanup use current caller slots
rather than readonly snapshots. Multi-owner mutable matching preserves each owner's
independent descriptors; restoring merged-read writeback rejects that valid case.
Finite holder choices permit self-exercise but still reject parent/child conflicts
and overlapping reservations. Ambiguous sum cleanup is checked as alternatives
without selecting all candidate owners' tags. Direct finite-choice assignment now
checks cleanup and installation as one transaction. Native cases clear or replace
one of two owners, preserve the other, observe hook order and exact cleanup counts,
and exercise hooks with several mutable descriptor fields. This closes the earlier
ambiguous clearing/caller rejection; the regression fails on the prior checker
before native emission. Same-site loops and still-current descriptor holders check,
while ghost suppliers, live aliases, and suspended children reject. A frame test
checks holder revocation on equal-metadata source writes, opaque effects, joins,
and transaction completion; identity does not become peer Q or repair DATA.
The same finite choice now spans an entire invocation with one implicit mutable
argument. Native helper calls clear or extract an owner through a projected field,
cover both choices and different payloads, and preserve untouched incoming owners.
Another helper exchanges two exclusive descriptor fields; subsequent writes prove
continuing peer authority for both the selected and unselected aggregates.
The prior checker rejects the helper regression before native emission. Same-site
calls retaining an older extracted owner check; retaining an older child instead
rejects conflicting parent reuse. Checker-only cases also reject ghost DATA,
live aliases, conflicting second arguments, and later operand effects against the
original reservations. Ending a nested selection with the same source span does
not revoke its enclosing holder. A loan regression grows the original roots after
selection and checks that canonical loads and retained field projections keep the
captured address, without narrowing parent retention. A native reference-valued
mutable argument keeps its original slot across later cursor rebinding, separately
from its prepared referent descriptors. Explicit root-reference cases take a
finite choice or pass its descriptor slot mutably: both original referent effects
and descriptor rebinding remain in one invocation. Native cases clear the chosen
owner, rebind the pointer, extract another owner, and return a child while keeping
independent original storage usable. Checker-only cases reject ghost suppliers,
live aliases, and reuse of an original parent suspended by that child.
General across-statement selection correlation and already-ambiguous loan roots
remain conservative. These cases and full stable Rust 1.99 debug/release gates ran
on macOS arm64; collection
multiplicity, recursive borrowing, repeated-site loop precision, Miri, and refreshed
other-platform behavior remain unqualified.

`tests/exchange.rs` checks initialized exclusive places, invariant origins, explicit
type arguments, nonoverlap, retention of prepared DATA, and descriptor relocation
without new peer access. Early and hypothetical operands cannot publish an exchange.
The native two-module case extracts an owning optional field without a hole,
exchanges Bytes and enum owners, transports original exclusive slots through calls,
keeps addresses fixed across later pointer rebinding, preserves narrow integer and
signed-zero values, and leaves borrowed Bytes unchanged after typed error propagation.
Weak referent replacement retains every header-compatible old component candidate,
not a private callee's chosen source. A checker-only omission of prepared DATA
retention accepted a move/reinitialization of a still-borrowed owner during later
preparation; the implemented guard rejects it. These checks run on macOS arm64 and
do not qualify user Drop, allocator tracing, or refreshed other-platform behavior.

`tests/checking.rs` checks accepted source and invalid counterparts. Metadata
unit tests also verify that incoming routes preserve each descriptor's origin,
that different variant layouts cannot prove field disjointness, and that a new
invocation's peer facts do not authorize access to an older result. A source
regression checks complete authority-frame convergence before a loop exit.
Loop cases cover structural reachability, Unit iteration bodies, typed exits,
condition jumps, outer continue backedges, scope escape, and exclusion of
hypothetical jumps and outgoing authority. Must-use cases cover marked Copy
nominals, nested Result wrappers, aliases, inactive variants, reference boundaries,
explicit anonymous bindings, and declaration-only attribute syntax. A two-module
CLI case executes marked Copy transport, matching, and Result propagation;
private-field wrappers still reject unhandled values.
`tests/native.rs` compiles and executes the checked programs, including alias
updates, sibling preservation, mixed owning cleanup, unchanged children after
descriptor rebinding, and pattern payload acquisition with temporary/error cleanup.
Targeted loop execution covers nested labels, condition breaks/continues,
exclusive descriptor transport, affine Bytes/List results, abandoned owning
arguments, and preservation of an outer call's prepared borrow.
Alias cases check canonical ownership and origin rules, unchanged nominal
identity, recursive expansion rejection, public/private boundaries, and bounded
expansion growth. A cyclic two-module CLI case executes aliased owning record
and enum layouts, destructuring, and static-view output elision. Origin-parameterized
aliases cover nested and unused-parameter bounds at headers, local uses, callers,
and record fields; unused arguments do not supply input-origin elision. A second
cyclic-module CLI case executes borrowed/owned alias layouts, inferred construction
and patterns, Shared/Ex reference transport, and bound rejection.
`tests/generic_aliases.rs` adds rigid mixed-kind binders, nested typed substitution,
direct type-outlives bounds, erased argument admissibility/privacy, and preflighted
expansion limits. Its imported native case preserves exclusive reference transport
and insertion-order custom destruction through Result/List aliases with inferred
local arguments. Further cases check repeated-parameter consistency, ambiguous
erased holes, constructor/pattern context, inferred type-outlives rejection, and
size preflight before inferred duplication. Copy requirements cover written and
inferred arguments, nested/erased terms, fields and implementation targets,
late Drop classification, unchanged MustUse, and formatter round trips.
The native imported case also copies an inferred Copy-bounded shared reference.
Header arguments remain explicit; these alias cases do not qualify generic
executable bodies, traits, or symbolic loan/cleanup families.

`tests/generic_data.rs` qualifies nonrecursive parameterized records and enums:
explicit/inferred arguments, structural Copy versus ownership, custom Drop and
MustUse propagation, actual Never payload inhabitation, borrowing/readonly
permissions, and exclusive transport. Phantom arguments retain shape/size/bound
obligations; forward declarations preserve propagated Copy constraints. Regression
cases reject recursion hidden in an argument and preserve a 24-declaration shared
DAG during classification/admissibility checking. A native case exercises distinct
U8/U64 field layouts and insertion-order owned cleanup through List/enum/record
shells. Full debug/release, formatting/strict Clippy and standalone runtime gates,
and the records CLI passed on macOS arm64 and native Debian 13 Linux arm64/x86-64
without skips. Recursively parameterized data and parameterized implementations
remain explicit unsupported diagnostics; this is not generic-body or symbolic
loan/cleanup qualification. Full stable
Rust debug/release and standalone runtime gates, the records CLI, and an alias
formatter/check/run probe passed on macOS arm64. Full gates and records CLI also
passed on native Debian 13 Linux arm64/x86-64 without skips. Explicit
function origin calls cover named forwarding, static and inferred arguments,
named-binder arity with inferred elided inputs, unsatisfied bounds, phantom outputs, and unknown names even
on terminal operands. A two-module CLI case executes Shared returns, Ex pointer
transport, writable descriptor-slot replacement, and owned cleanup; private
calls and attempted static promotion fail checking. Explicit constructor cases
cover nominal/alias literals, payloadless and payload variants, qualified Result
aliases, complete record bindings, phantom arguments, and constraints introduced
by patterns. A two-module native case combines those forms with owned Bytes
cleanup and field-only Ex transport; imported field privacy and invalid static
promotion still diagnose. Type-parameter specialization remains unqualified.
`tests/origin_methods.rs` checks separate type/member applications, inferred
implementation and elided origins, nominal/implementation parameter permutations,
and qualified inherent receiver calls. Invalid arity, argument kinds, unknown
origins, unsatisfied static suppliers, and escaping local receiver borrows
diagnose. Its two-module native CLI case combines simultaneous alias/member
applications with explicit-receiver lending, exclusive slot redirection, owning
cleanup, and typed-error returns. These checks qualify origin specialization on
macOS arm64, not user type generics or traits.
Stored-record exclusive cases cover readonly access, transported disjoint peers,
referenced-slot replacement and returned children, outer-pointer rebinding, and
mixed owning cleanup on an early-exiting replacement RHS. They do not qualify
exclusive components beneath variant or collection-element paths.

`tests/patterns.rs` qualifies sequential same-block shadowing and compositional
record bindings/variant payloads. Checker cases cover initializer lookup, fresh
binding identities, duplicate names across nested pattern groups, complete field
coverage, nested custom-Drop consuming restrictions, incoming-origin escape, and
retained anonymous destructor dependencies. Imported nested and remainder
patterns cannot bypass private omitted fields. Native CLI builds execute mixed
Copy/shared leaves, exclusive leaf mutation, alias patterns, whole-owner
consumption, and formatter roundtrips. Drop output distinguishes remainder
position/declaration ordering, transferred leaves, normal and typed-error cleanup,
and shadowed owners retained until lexical exit. These targeted checks ran on
macOS arm64; they do not refresh Linux qualification or establish type-generic
pattern specialization.

`tests/recursive.rs` covers borrow-free owned recursion through List, mutual
record/enum layouts, phantom origin permutations, readonly lending, and
conflicting moves or growth. Infinite inline layouts and recursive borrowed
schemas diagnose. Its native binary tree case checks recursive calls, element
access, owner transfers, and parent-before-field/ascending-element Drop order
on normal and typed-error exits. Recursive borrowed schemas, type-generic
recursion, deep-stack limits, and allocator tracing are not qualified.

`tests/collections.rs` checks U64 collection lengths and offsets, U8 byte
elements, whole-function scalar inference, explicit conversions, and rejection
of mismatched types or out-of-range byte literals. Native cases exercise all
256 byte values through reads, writes, List[U8], and float conversion, plus
high-bit byte calls, aggregate/result transport, empty endpoint slices,
scalar last-use lending, once-only operand effects, unsigned high-bit bounds,
and cleanup versus non-unwinding traps. Standalone runtime tests exercise
zero-sized logical counts across 2^63 without a large allocation or push loop;
they do not qualify physically enormous collections.

All-member shape cases cover same-site repeated insertion, coexistent A/B tags,
alternative joins, nested empty members, opaque mutation, weak selected-member
replacement retaining old members, and bounded recursive owned-loop state. The
metadata regression checks that a copied member from an all-B population publishes
B's universal DATA while repeated ports still publish neither universal DATA nor
D/Q. It fails on the prior shape-invalidating implementation. Checker-only ghost
producers verify that qualified loads cannot launder member absence and leave
independent canonical reads intact. A terminating native probe copies a B member
and cleans up shared-borrowed enum members in insertion order. Debug/release/Rust
1.91 workspace and standalone runtime gates passed on macOS arm64; other hosts,
Miri, exclusive member identity, and repeated exclusive cleanup remain unqualified.

The standalone runtime's thread-local allocator counter checks zero allocation
for empty Bytes/List construction, empty byte copy/append, views, and destruction.
Restoring allocating empty Bytes construction fails that cost assertion under
optimization. Existing aligned-growth, nested-owner, ZST, and callback cases use
the writable-slot insertion ABI. The native empty-owner case in
`tests/collections.rs` checks a successful empty argument, first insertion through
record fields/mutable parameters/references, replacement, and transfer into an
outer list. NULL success is distinguished by status and initialized ownership,
not mistaken for a missing owner. Debug/release/Rust 1.91 gates and the records CLI
passed on macOS arm64. Fallible Bytes reservation has separate evidence below;
fallible List growth and Miri remain unqualified.

`tests/allocation.rs` qualifies ordinary mutable receiver access, U64 counts,
Result obligations, allocation-error identity across imports, and private
intrinsic isolation. Native cases preserve existing bytes after capacity failure,
reserve then insert, propagate a structured error, and run early-error cleanup.
The runtime allocator tests independently refuse the empty buffer's payload and
metadata allocations and an existing owner's reallocation. They check unchanged
owners, capacity, and contents, release of unpublished payload storage, and no
allocations during the promised additional insertions. Zero reservation and
impossible capacity requests allocate nothing. Full debug/release gates and the
records CLI passed on macOS arm64 and native Debian 13 Linux arm64/x86-64.
Allocator refusal is injected in standalone Rust tests, not through the native
library error-conversion branch. Miri and OS-termination recovery are unqualified.

Trap cases now require exact source locations as well as reason, status 70, operand
effects, and absence of unwind. Numeric, conversion, bounds, slicing, Drop, and
hosted-exit cases identify their checked operation; hosted status uses the main
body. `tests/traps.rs` distinguishes a nested operand's imported callee from its
caller operation, then executes after deleting both source files. The regression
fails on the prior code/message-only reporter. The standalone ZST maximum-length
probe exercises the actual insertion ABI with a static location, preserving it
through growth failure. Debug/release/Rust 1.91 and standalone runtime gates passed
on macOS arm64; other hosts and Miri were not refreshed.

The two-module record parser exercises retained input, record indexing, borrowed
keys, and early typed-error exits. Native cases cover valid and empty input,
malformed/truncated records, invalid bytes, exact and oversized bounded reads,
missing files and arguments, non-UTF-8 arguments, write failures, and CLI status
forwarding. Numeric and bounds cases require defined trap status under
optimization; minimum-integer remainder by a runtime `-1` returns zero while
minimum-integer division by `-1` and zero divisors trap. Bit cases verify
complement, high-bit truncation, sign extension, and eager operand evaluation.
Both shift directions execute with runtime counts at 0 and 63, and trap after
operand effects for negative, 64, and larger counts. Logical operators skip
invalid shifts on unevaluated operands; Bool equality lowers with its own scalar
type rather than integer comparison storage. Literal cases preserve mathematical
digits through parsing, reject I64 range overflow during checking, and execute
radix/separator literals and parenthesized minimum literals. Negating a bound
minimum value still traps; literal negation does not become an unchecked
runtime conversion. I64 wrapping/saturating methods execute representative signed
boundary cases against Rust's fixed-width arithmetic reference. Runtime-supplied
divisors exercise MIN / -1, normal division, and zero traps after both operand
effects. Copied receivers preserve their evaluation-time values across later
argument mutations; checker cases reject reads through live exclusive loans
and suspended parent descriptors. Fallible arithmetic compares success values
and error identities with checked fixed-width references, including successful
MIN % -1. Runtime divisors and shift counts return errors without traps or
skipped operand effects. Numeric-error propagation crosses owned parameters and
locals into a Result with a different success layout; both builtin error enums
retain exhaustive matching and transparent alias identity. Wrapping shifts and
rotations compare fixed-width bit patterns and counts through I64::MAX against Rust's
fixed-width reference. Runtime counts cover modulo-width boundaries, and negative
counts trap only after both operand effects. Ordinary shift traps and fallible
shift error identities remain independently covered. Explicit I64 conversions
execute signed boundary values and runtime arguments without changing their
values; typed success, single operand effects, imported aliases, private-prefix
rejection, and enum variants named `from` have distinct coverage.

`tests/inference.rs` qualifies later-use List/Result component inference through
insertions, assignments, nested collections, deferred field/reference access,
and declared contracts. Checker cases reject unresolved/conflicting/infinite
components, moved owners, temporary/escaped views, and mutation under retained
views. Delayed matching, break results, and numeric operands preserve later Never
constraints rather than treating nonreturning edges as type suppliers. Native
annotated/inferred counterparts have the same independently specified output,
including once-only replacement/consuming cleanup and borrowed-view contents.
The positive checker test fails against the preceding compiler's mandatory
collection/Result context restriction. These checks ran on macOS arm64; other
platforms were not requalified for this change.

`tests/integers.rs` qualifies all eight integer types. Checker cases constrain
literal bindings through later calls, assignments, references, loops, nominal
fields, and lists; selected-range failures, inconsistent uses, and unsigned unary
negation diagnose. Hypothetical operand suffixes retain lexical constraints while
restoring runtime facts. A checker-only regression probe accepted conflicting
U8/I64 uses when the whole inference snapshot was restored; the implemented
origin-only restoration rejects them. No invalid historical native program was run.
Native policy cases compare fixed-width results against Rust, including unsigned
underflow/negation, signed MIN / -1 and MIN % -1, typed Result payloads, narrow
function calls and writable parameter slots, record/list layout, and U64 counts.
Conversion cases exercise signed and unsigned minima/maxima across every integer
destination, comparing trapping success, wrapping, saturation, and typed range
errors with independent mathematical bounds. Runtime-derived operands prevent
qualification from relying solely on folded constants. Optimized trap cases
cover narrow overflow, unsigned underflow/zero division, mixed-width invalid
counts, minimum negation, and out-of-range conversion after operand effects.
These integer cases do not qualify floating conversions.

`tests/floats.rs` checks F32/F64 literal inference, conflicting concrete types,
integer-only operator/method rejection, malformed floating spellings, and range
validation in hypothetical source. Native cases exercise both scalar layouts,
references and writable parameters, Result payloads, List/record Copy transport,
module aliases/privacy, and evaluation-time receiver snapshots. Decimal cases
include a binary32 double-rounding counterexample and even halfway rounding;
binary/hexadecimal cases retain mathematical values beyond U64. A checker-only
probe one below the mathematical binary32 overflow midpoint accepts direct
rounding but rejects an experimentally introduced binary64 intermediate. Radix
rounding also compares significand/guard/sticky results with direct Rust integer
to floating conversion, including rounding carry and overflow.
Optimized native cases cover default F64 precision, arithmetic, NaN comparison,
infinity, negative zero and underflow sign, subnormals, and fused versus unfused
multiply-add. Runtime-derived operands keep these checks from relying solely on
folded arithmetic. This does not qualify floating conversions or NaN payload
portability; other-platform floating behavior has not been refreshed.

`tests/float_conversions.rs` separately exercises all eight integer destinations
from both float formats and every integer source to both float destinations.
Expected ranges use independent integer bounds and floor/ceil of represented
source values; rounding comparisons use Rust's direct numeric conversions.
Native cases cover signed/unsigned extremes, rounding beyond an original integer
range, original versus truncated fractional boundaries, nonfinite values,
OutOfRange/Inexact precedence, and exact success payloads. All four format pairs
cover NaN, same-signed infinity, signed zero, precision loss, finite overflow,
and subnormal/halfway underflow. Runtime-derived operands avoid solely folded
arithmetic. Alias/privacy checks, Result propagation through owned cleanup,
once-only operand effects, and trapping after effects exercise actual CLI builds.
These checks have not been refreshed on other platforms and do not qualify NaN
payload portability or user-defined Drop behavior.

Earlier Miri runs covered runtime aligned growth, nested owner transfer, Copy
slots, zero-sized callbacks, byte views, and argument copies. Miri does not run
the generated MLIR programs and has not qualified generated reference code.
User-defined finalization APIs are not implemented.

## Platform evidence

LLVM 23.1.2 was used for these checks:

| Route | Rust versions | Evidence |
|---|---|---|
| macOS arm64 | Stable 1.99 | Current subset: full debug/release gates, strict Clippy, and parser CLI |
| Linux arm64 | Stable 1.99 | Subset including branching/parser audit: full debug/release gates, strict Clippy, standalone runtime checks, and parser CLI in Debian 13 on OrbStack's ARM Linux VM |
| Native Linux x86-64 | Stable 1.99 | Subset at `b301cf8`: full debug/release gates, strict Clippy, standalone runtime checks, and parser CLI in Debian 13 under Podman on Fedora 44 x86-64 |
| Translated Linux x86-64 | 1.91 and baseline toolchain | Partial execution only; workspace gates fail at the missing-runtime-compiler assertion |

Both native Linux routes used tools from the signed `llvm-toolchain-trixie-23` repository at
[apt.llvm.org](https://apt.llvm.org/), using `clang-23`, `llvm-23`, and
`mlir-23-tools` with `LLVM_BIN_DIR=/usr/lib/llvm-23/bin`. Source was mounted
read-only, with build artifacts separate from the host's Cargo target.
The native Linux refreshes include the ownership, origin, stored-borrowing,
alias, numeric, formatting, local-inference, and declaration-scoped application
changes since the backend baseline, plus the shared incoming and destruction
schemas, consolidated descriptor occurrences, checked-library fallible Bytes
reservation, rigid generic alias substitution, local alias argument inference,
parameterized nominal data with actual layouts and value properties,
and Copy requirements. Both routes passed those complete debug/release suites
without skips. Linux arm64 additionally passed the branching/parser audit above;
native x86-64 retains its `b301cf8` checkpoint for that refresh. Native x86-64 passed the existing missing-runtime-compiler assertion unchanged; it does
not resolve or qualify the translated runner below. Miri was not rerun.
Container evidence does not qualify bare-metal Linux, other distributions,
or other libcs.

During Copy-requirement qualification, native x86-64's LLVM optimizer segfaulted
in SROA while building the release float-to-integer conversion case. That case
then passed three focused runs, followed by a complete unchanged-source gate run.
The crash cause was not isolated; no execution fallback or weakened assertion
was introduced.

The translated x86-64 runner reports a missing executable as child exit 127
with empty output rather than a `NotFound` spawn error. A standalone Rust
`Command::output` probe reproduced this outside Vero; native Linux arm64 returned
`NotFound`. The Vero assertion remains unchanged. That runner passed formatting,
Clippy, checking/layout suites, eight native tests, the standalone runtime suite,
and the parser CLI, but failed debug, release, and minimum-Rust workspace gates.

Windows and 32-bit runtimes are unsupported. Additional platforms, sanitizers,
and sustained fuzzing are unqualified. These checks do not establish readiness
for untrusted production workloads.

## Parser performance measurement

At the MLIR backend transition, optimized parser binaries were compared on macOS
arm64 with Rust 1.99 and LLVM 23.1.2. Each case used 30 interleaved process runs,
with output sent to `/dev/null`. The Rust-emitted baseline was commit `928afef`.

| Input | Rust-emitted median | MLIR/LLVM median |
|---|---:|---:|
| One 1 MiB `k=xxx…\n` record | 2.58 ms | 2.97 ms |
| 25,000 `key=value\n` records | 33.6 ms | 34.3 ms |

These measurements include startup, reads, parsing, and output syscalls. The
MLIR route was about 15% slower in the scan-heavy case and 2% slower in the
output-heavy case. They are historical, workload-specific measurements, not
current general-throughput claims. Further performance claims need new
representative comparisons.
