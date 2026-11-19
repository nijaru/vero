# Everyday report application

**Design-only source, not runnable or compiler-qualified.** This application uses
the current [language contract](../../../core-design.md); [current support](../../../language.md#accepted-core-work-not-yet-implemented)
separately records implementation gaps.

[main.vro](main.vro) constructs a policy, loads [records.txt](records.txt) once,
computes and writes its report, then explicitly flushes the continuing output.
Success prints exactly `count: 2\nsum: 42\n`. Runtime paths use the process working
directory; this fixture assumes that directory is this one. No current compiler
invocation is claimed.

## Loading, computation and output are separate operations

- [load.vro](load.vro): load_document returns the actual Document. InputError
  distinguishes bounded filesystem failure from rejected records, whose error
  owns the actual input bytes. The 1 MiB limit uses Core's
  [filesystem contract](../../../core-design.md#bounded-filesystem-input), not
  an assumed runtime implementation. load_summary remains a small threshold-only
  convenience; it drops the document on success and returns it on summary failure.
- [summary.vro](summary.vro): summarize borrows the document, parses in encounter
  order, invokes its policy and commits count/sum only after both arithmetic checks
  succeed. Its ordinary default selects keep_all; a supplied policy selects its own
  type without constructing a default. Failure keeps the partial Summary and row;
  earlier policy effects are not rolled back.
- [output.vro](output.vro): write_summary borrows the already-computed Summary;
  its caller keeps the owner on either result. OutputFailure carries Count/Sum
  stage and the writer's actual error. It requires only Write, not Output, and neither
  reloads input, invokes policy nor flushes.
  report is the threshold-only load/write wrapper, not an operation for reporting
  some previously computed policy result.
- report_document borrows Document, policy and writer, leaving all three with
  its caller. It returns the newly computed Summary on success, or retains that
  owner in ReportFailure.Output if writing fails. Summary failure preserves the
  partial result and reaches no output operation. No document transport wrapper
  is needed merely to inspect caller-owned data.
- main names configuration, input, reporting and flush failures. When main exits
  on a reporting failure, its application error explicitly owns Document; on flush
  failure it owns Document and Summary. Retrying completion must use the actual
  continuing output, not rerun parsing, filtering or formatting. The smaller
  recoverable_output caller demonstrates the threshold-only convenience.

These are explicit survivor policies, not transaction or replay promises. Count/Sum
identify where formatting refused; they are not whole-report byte offsets. An
accepted prefix may already exist. Returning Summary does not make resubmitting
the whole report safe, and flush is not a durability certificate.

[workflow.vro](workflow.vro) joins these boundaries using an adapter from the
existing memory Writer to standard io.Write/io.Output. The adapter preserves each
write/flush error rather than pretending that the two writer interfaces are identical.
The controls return Ok(true) under their specified fixtures and produce no process
stdout. write_only_output also forwards through a separately generic helper to a
sink that implements Write but deliberately has no Output/flush implementation.
The same print uses to:mut output, preserving that sink's exact WriteOnlyError rather
than imposing stdout or IoError:

| Control | Required observations |
|---|---|
| write_only_output | The caller retains Summary `(1,25)` while a Write-only sink receives exactly `count: 1\nsum: 25\n` (17 bytes), through forward_summary and write_summary. No invented flush implementation, allocation or extra error channel is needed |
| configured_output | Input 10,25; Budget1 then Minimum20 spends its only visit on 10, so output is exactly `count: 0\nsum: 0\n`, not the count 1/sum 25 from a fresh threshold-only computation. Document still answers b=25. First flush refuses; second succeeds, with two flush calls and unchanged accepted bytes. The same plan rejects a later 30 |
| failed_summary_retains_work | Input u64-max,1 under Budget2 fails Sum at row 2, retaining count 1/sum u64-max and the actual document. Both policy visits occurred; later 30 is rejected. No bytes or flush calls occur |
| failed_output_retains_work | Minimum20 then Budget1 computes count 1/sum 25. Output accepts exactly `count: 1\n`, then refuses at Sum with accepted 0 for that write attempt. The caller still owns Document; the error owns Summary. No flush occurs. The continuing exhausted plan rejects a later 30 |

The fixture-copy helper is itself fallible; construction failures propagate rather
than becoming unwrap traps. These source controls do not force allocator refusal
or establish runtime allocation behavior.

## Stored policy composition

[policy/lib.vro](policy/lib.vro) separates Copy configuration Rule values from
private mutable Step state. The application owns the vocabulary: Minimum, Budget,
EveryNth. Runtime length, order and repetition do not require arbitrary environment
erasure. Adding a provider changes application assembly; a nominal provider can
keep its fields private even when an application enum stores it.

Plan.from_config first validates every stride, returning InvalidStride with the
zero-based occurrence before allocation. It then reserves the complete entry count.
Allocation refusal returns a typed error with the borrowed configuration unchanged;
no partial plan is published. The successful full count/layout/metadata reservation
covers every subsequent insertion, justifying the covered push unwraps; it does not
cover separate payload allocations. This is a non-resumable construction policy, not a progressed-prefix
retry protocol. reconfigure builds a replacement before assigning it to the
continuing plan: refusal preserves its existing state; success installs fresh state.

Invocation visits entries left-to-right and stops at the first false. Budget spends
one visit before accepting; EveryNth advances only when reached, accepts the
stride-th visit and resets. Earlier state changes survive later rejection. Positive
stride and cursor < stride make cursor increment representable even at u64-max.
Each occurrence gets independent state; borrowing the plan across calls keeps it,
while passing the plain affine owner transfers it.

For batches [10,25], [30,40], [50], each with a fresh Summary, the controls in
[policy_calls.vro](policy_calls.vro) require:

| Plan | First | Second | Last |
|---|---|---|---|
| Minimum20, Budget2 | (1,25) | (1,30) | (0,0) |
| Budget2, Minimum20 | (1,25) | (0,0) | (0,0) |
| Two Budget2 occurrences | (2,35) | (0,0) | not invoked |
| Empty | (2,35) | not invoked | not invoked |
| Minimum20, EveryNth2, Budget2 | (0,0) | (1,30) | (1,50) |
| Two EveryNth2 occurrences | (0,0) | (1,40) | (0,0) |

stored_policy_batches returns Ok(true), including rejection of zero stride at
occurrence 1 through reconfigure and continued use of the exhausted old plan.
Successful reconfiguration then installs Budget1 and selects the final 50. policy_snapshot
returns Ok(true): its explicit [minimum] capture retains 20 after the outer variable
becomes 30, selecting 25. Omitting that capture would borrow the variable and reject
the intervening assignment, not silently change the snapshot.

The [comparison](../../../../comparisons/contracts.md#stored-runtime-policy-composition)
retains common-state and owned-target alternatives, including executed Rust/Go
kernels. Those alternatives do not establish that this application needs a standard
erased callable owner. Such an API remains an
[open boundary](../../../roadmap.md#5-reconsider-excluded-extensions-only-at-their-boundaries),
including fresh borrowed row inputs, admission failure and resource cleanup.

## Additional abstraction controls

These files are not called by ordinary report main. The affine label/cache controls
explicitly unwrap allocating Text construction as fatal fixture caller policy, not
an allocation invariant or application recovery. Their fixed bool predicates and
void installation/Drop policies do not acquire a hidden AllocationError channel;
labels are prepared before invocation. By-value opaque predicates stay inline and
need no heap merely for opacity.

These additional controls cover:

- [paths.vro](paths.vro): one effectful PathSource projection; embedded NUL gives
  InvalidPath before host I/O, and the error survives local path/backing destruction.
- [calls.vro](calls.vro): ordinary helper extraction, explicit policy forwarding,
  borrowed Text presentation, Option propagation, typed packs and canonical defaults.
  messages propagates actual allocation refusal from Text copies/interpolation as
  MessageError.Allocation and output errors as MessageError.Output. `print_count`
  renders the same count line directly into stdout without building an owned Text;
  its returned error is only the sink error, which can follow a partial write.
  [api.vro](api.vro) re-exports canonical identities.
- [interfaces.vro](interfaces.vro): full-arity universal counter contracts at scalar
  and affine record inputs. An empty traversal still destroys its acquired threshold.
  A supplied predicate constructs no unused minimum; its two visits leave
  minimum_drops at two. Each array row drops once after its actual owner ends.
- [results.vro](results.vro): fixed-T forward/save/pick/replace helpers carry ordinary
  F parameters; storage requires no producer-result query or universal producer.
  Duplication requires F:Copy, not producer Copy. Two producers used interchangeably
  must return the same F, not merely the same callable signature.
  The separate named Maker interface in [interfaces.vro](interfaces.vro) exercises
  a genuinely stronger relationship: one unknown producer works across every
  admitted T:Ranked+Sized, exposing Selection[T] with guarded Copy. Its family
  declaration is not an owning position; Sized is an explicit public domain bound.
  SelectorMaker is a zero-state provider delegating to the ordinary Fn producer
  make_selector. SnapshotMaker implements the same interface using its existing
  public opaque call-output query. Neither creates a second selection identity.
  Queries remain available for concrete aliases/fields/bounds, not a prerequisite
  for every callback container. Public structural signature witnesses are removed.
- SnapshotMaker snapshots only its scalar adjustment. Its predicate evaluates
  value.rank(), then minimum.rank(), once each at invocation time, accepting when
  their mathematical difference meets the adjustment. A threshold above u64-max
  accepts nothing; it neither traps nor silently saturates. Boundary controls cover
  minimum u64-max with adjustment 0/1 and the exact u64-max-1 plus 1 threshold.
  Affine thresholds retain their actual counter loans and drop once; they are not
  ranked or destroyed early to simplify construction.
- [cache.vro](cache.vro): PolicyCache stores Option[F], producer C and policy P in
  that cleanup order. Its non-failing factory contract is C:fn(T)->F; install first
  constructs F, then install_with runs policy before replacing/destroying the old F.
  A fallible producer can instead construct the candidate before calling install_with;
  failure then performs neither installation policy nor replacement. The
  fallible_cache_install control refuses an unrepresentable configured threshold,
  preserves the 20-threshold selection, then installs 50 successfully: two policy
  calls total. This construction-error policy is distinct from SnapshotMaker's
  mathematical comparison policy above.
  Supplying an F constructs no unused minimum. The separate universal drive_maker
  uses Maker's public family/Copy guarantees without requiring producer Copy.
  Its scalar fixed-T closure borrows the actual maker; after that cache ends, its
  affine fixed-T closure owns the same maker. No duplicate maker or environment
  replacement is introduced. These explicit adapters are extra authoring work
  compared with structural callable conformance; the benefit is one named indexed
  relationship model, not a claim of cheaper checking or execution.
- [defaults.vro](defaults.vro) exercises exact-item transport, concrete nominal
  invocation, typed-default inference and effectful/failing default prologues.
- [lending.vro](lending.vro) uses the public lending protocol through for.

## Canonical defaults and full-arity projections

The additional default_transport, default_type_inference and default_prologue
controls require true; default_factory_effects requires Ok(true). They are not
invoked by report main and produce no stdout. Exact item storage retains
one canonical declaration, not a runtime-target-dependent initializer table.

| Caller | Required observations |
|---|---|
| default_transport | Stored/identity-returned default_echo yields (7u8,2) and explicitly applied (9u64,2); the full-arity helper yields (8u64,9), pointer (5u8,6). Concrete counter() and counter.call() yield 1 and 3; full-arity borrowed forwarding yields 7; opaque full-arity counter yields 3 |
| default_type_inference | Omission selects u8 for generic identity, including before a T=u64 fallback; direct Array matching selects u8/length 2 before u64/3 fallbacks. Supplied u64/length 4 remains independent; an affine supplied guard logs construction/drop 15. Shared-binder defaults agree without joining. Full-arity helper and pointer accept explicitly supplied u64 |
| default_factory_effects | A refusing factory records 125. Successful construction and two visits record 123445 on both body success and sum failure; the actual partial summary remains in that failure. Supplied closure with refuse=true records only body/two visits 344, never constructing the default, and leaves visits=2 |
| default_prologue, refusal | Written owner construction logs 1, first omitted default logs 2 and refuses, supplied later owner cleanup logs 5: 125. No later default or body runs |
| default_prologue, success | Written owner 1; declaration-order defaults 2,3; body 4; owner cleanup 5: 12345. Result 16 |
| default_prologue, supplied | Written owner/after/checked effects follow source order 1,6,7, not parameter order. No default runs even with refuse=true; body and cleanup add 4,5: 16745. Result 24 still has Result's fixed return carrier |

Negative edits: omit scale inside echo_full, step inside counter_full, a pointer
argument, or hidden's step; each rejects under its complete abstract contract.
Specializing those helpers with the concrete declaration does not recover omission.
A runtime choice between distinct declarations cannot unify their defaults merely
because full signatures agree. Public lookup and receiver access still apply.
Default-only equalities never enter the full generic body or an unused pointer
projection. Explicitly applying default_identity[u64] while omitting its u8 value
rejects at that slot. Change `default_pair`'s first default to `3i64`: omitting both
must diagnose the two conflicting defaults, while supplying `first: 5u8` leaves
only the second default active and still yields `(5u8, 4u8)`. The generic and
pointer full-arity controls still add no default constraints. Unknown T copying
still needs declaration evidence, and a default borrowing dead invocation backing
cannot escape. The guarded factory's own result type establishes P; a
provided closure neither has that type nor inherits its refusal path.

The counter default only reads receiver state before body entry; it leaves no child
loan that would prevent the promised exclusive invocation. The log is checked
interior storage behind shared inputs, not a retained exclusive input reservation.

These are source expectations, not checked/executed Vero or allocator evidence.
Interleaved invocation-local backing and invalid earlier-owned-input borrowing
retain distinct controls at the [global witness owner](../../../design-witnesses.md#default-preparation-callable-shapes-and-everyday-output).

## Factory and cache observations

If `cache_shapes()` is invoked successfully, its expected stdout is:

```text
drop: old threshold
installed producer
drop: new threshold
drop: actual row
drop: old threshold
installed opaque
drop: new threshold
drop: actual row
```

`factory_cache_shapes(SnapshotMaker { adjustment: 0 })` has the same output.
The first route uses SelectorMaker's zero-state wrapper; the second uses the actual
SnapshotMaker argument. Ordinary direct make_selector remains an Fn producer and
fixed-T PolicyCache callers need no Maker implementation.
Its scalar/snapshot controls print nothing. The diagnostic lifecycle paths deliberately use print_or_exit; they do not turn
ordinary print into a fatal or fallible-destructor operation. Each policy runs four times: two
scalar installations and two affine installations. Producing a replacement alone
does not invoke the installation policy. The supplied route constructs no unused minimum.
The old 20-threshold predicate ends inside install_with; the 40-threshold replacement
remains installed through the checkpoint, then ends before the producer environment
(and its actual C), then the policy, followed by the actual row. Thresholds are
constructed at their installation steps, not eagerly as caller arguments. Counter descriptors move into the entries rather
than borrowing callee-owned parameter storage; borrowed callable forwarding retains
the actual original frame and descriptor leases. Returning the old callback for
destruction by the caller would change the specified trace. This is an explicit construction/installation API, not parameter-default reflection.

The module is this directory, not each file. Imports are file-local. The existing
[document module](../../text-records/document/lib.vro) and
[decimal module](../decimal/lib.vro) remain the sole parser implementations; this
application does not copy them. The original [numeric controls](../README.md)
retain their distinct overflow, recovery, partial-write and cleanup obligations.

The DiscardedCachedInput[T] alias explicitly applies the invocation type binder
using rigid outer T. Omitting that application rejects even for a void output;
[family/query controls](../../../design-witnesses.md#named-first-order-family-controls)
separately cover origin/type/const domains and fully applied public queries.

These sources specify expected behavior and refactors. They do not establish the
guarded checker, pack expansion, standard-output shutdown, allocation cost or native
execution of the new APIs. Qualification belongs to conformance, not this README.
