# Decimal input, checked totals, and resumable output

**Design-only source, not runnable or compiler-qualified.** The
[everyday application](application/README.md) gives the ordinary readable route;
the controls below retain distinct arithmetic, ownership and resumable-output risks.
 The complete caller in
[main.vro](main.vro) combines the existing
[document loader](../text-records/document/lib.vro), [decimal library](decimal/lib.vro),
[aggregation](totals/lib.vro), [generic fold alternative](fold/lib.vro), and
[owned report](output/lib.vro), with [ordinary operator implementations](operators/lib.vro),
[compound updates](updates/lib.vro), [diagnostic formatting](debug/lib.vro) and
[call-sequencing helpers](calls/lib.vro).
Numeric meaning belongs to [core §9](../../spec/07-numerics-and-text.md#defined-numerics);
the [fixed interfaces](../../spec/05-generics-and-traits.md#fixed-operator-traits-and-scalar-const-fn)
belong to std.ops; [diagnostic formatting](../../spec/07-numerics-and-text.md#io-and-formatting)
belongs to std.fmt. The source adds no application numeric traits, casts, format-string
language, transaction effects or standard fold APIs.

## Contextual error cases and visible inference

The existing qualified constructors still work. In totals.add, the public return
Result selects AddError for `.Count`/`.Sum`; required's Result selects ReadError for
`.Missing(name)` through ok_or and try. The annotated parsing callback uses
`.Parse { field, error }`, and the tail map_err can take `.Add` as an ordinary fixed
constructor function value. No case spelling chooses a nominal type, invents an
error union or changes which actual error owns state. These examples exercise
[contextual cases](../../spec/04-control-and-errors.md#matching-patterns-and-early-exits) through real generic
adapters rather than a separate annotation on every expression.

The [chosen inspector](../../spec/09-representation-and-tooling.md#checked-interface-inspection-vero-inspect) is not an
available compiler command yet. Its required declaration view for required is:

```text
private required
explicit declaration arguments: none
implicit invocation origins: origin p0 from doc
parameters: doc: ref[p0] document.Document; name: TextView[origin static]
result: Result[(TextView[origin static], TextView[origin p0]), ReadError]
```

This is a contract view, not a replacement header adding an explicit origin argument.
A node view at `.Missing` must identify ReadError.Missing; `.Count` identifies
AddError.Count, even without their qualifiers in source. Changing helper bounds or
elision can change this view; a body-only optimization cannot grant a different
caller's permission. Generic-definition views retain rigid T/domain variables,
and opaque interfaces do not reveal hidden environment fields. The same projection
feeds human text and JSON; no solver/loan-ID recipe is a caller obligation.

## Input and aggregation

Load an owned UTF-8 document using the previous specimen's exact grammar. Resolve
both `left` and `right`, in that order, before parsing either number. Then parse and
aggregate left before right. Missing-right can therefore precede malformed-left;
this is the caller's chosen sequencing, not a language-wide precedence rule.
The required-field helper spells each external key once. Its static diagnostic name
does not compete with the document when inferring the returned value view under
the [accepted defaults](../../spec/02-ownership-and-borrowing.md#origins-elision-and-variance).
Ordinary ok_or explicitly converts absence to Missing(name), then postfix `?` propagates that
Result. Constructing this small static-label error eagerly is intentional; no
fallible formatting, allocation or affine input capture is hidden in it.

Decimal input is nonempty ASCII digits only: leading zeros are valid, signs/spaces
are not. Validate each byte before checked multiply-by-ten and add. Fail at the
first encountered bad digit or overflow; a later nondigit does not outrank an earlier
overflow. Offsets are bytes in that value view, not document offsets or scalar counts.
Errors retain no input. Source literal grammar is separate from this parser grammar.

Totals[T=u64] deliberately remains affine. Its ordinary CheckedAdd bound borrows
operands and returns an owned sum with the implementation's associated Error;
AddError[E=NumericError] distinguishes Count from Sum(E). Standard integer instances
compute count first, sum second, then replace the record only after both succeed.
Either typed failure preserves both fields; if both overflow, Count is first. This
property follows the algorithm and primitive semantics, not ? or general rollback.

The add parameter still owns its value: scalar self-aliases snapshot during receiver
reservation as before, while an affine numeric owner transfers and cleans on either
outcome, even if count checking fails. Reference-valued instantiations use normal
known-input preparation; ownership is of that prepared argument. No Copy bound is
imposed on T. Success destroys the old
sum during replacement and the owned input at parameter cleanup. Custom CheckedAdd
operations may allocate, perform effects or return richer errors; neither their
interior state nor external effects are rolled back by this helper.

The generic_checked_totals caller uses the same body for u16/u64, distinguishes their
sum limits, preserves a scalar receiver/RHS snapshot, and uses a non-Copy AffineCount
with a custom error. It also projects the shared-input integer trait method to a
function pointer; concrete primitive try_add retains its inherent value-input API.
The counted_totals_case controls also use a Drop-bearing numeric owner with a shared
checked-cell log. Success records old-sum 10 then input 20, with the new sum 30 only
on later state disposal. Count failure records input 20 without invoking addition;
sum failure invokes addition once and records input 20. Both failures retain the
stored sum 10 until state disposal. Reading the log uses a guard completed before
later cleanup writes it. These are expected design outcomes, not executed tests.

The concrete loop is the normal read path. read_via_fold is a full behavior-preserving
abstraction comparison, not a reason to standardize another helper. Neither requires
Copy on its state, iterator or error. With a Result-returning step, fold returns the
actual remaining iterator, current state and callback error. Its failed item has
already been acquired and is not in the remainder. It may survive in returned state,
the error or continuing external storage; the callback's transfers determine that.
The callback may have changed state before error. fold.try_run
returns that post-step state, iterator and error in FoldError, not a pre-step
snapshot. fold.run accepts a void-returning step and returns S directly; its
explicit Result/never normalizer shares the same engine, with an empty FoldError
residual. It retains the actual iterator so the owned step still cleans up first.
Neither path introduces a failure-packaging callback or rollback. The existing
fold_returns_mutated_state driver requires returned state 1. The helper acquires F
by value and cleans up that value on exit; mutable invocation does not destroy captures after
each step. Owned callback state is not returned for continuation. Keeping it requires
borrowing the callback or returning it explicitly. The read wrapper deliberately
throws away the recovered iterator/state; its pure error keeps only static field
names and numeric information. Other clients retain actual borrowing owners.
The elided mut state origin in the callback bound is fresh per call; naming a
for[origin s] binder there would add no relationship. The watched-state callback explicitly
names its counter origin in Watched[origin counter,T]. Forming its function value can fix
that origin from S while preserving the independent fresh state borrow; keep_failed
likewise fixes the item's/error's counter origin instead of pretending that it is
fresh for every use of an invariant owned state. The
[row-store collection case](../row-store/README.md#fallible-collection-and-continuation)
reuses this same fold for affine list insertion, refusal and continuation; it adds
neither a standard collect protocol nor another fold implementation.

The checked-numeric case also materializes u8.try_from as a pointer with a u64
input and explicitly applies its source-type binder. Both use the same checked
primitive interface; the desired u8 result does not choose the source width.
Generic code needs an operation bound or such a function value, not a body rechecked
after substituting a convenient numeric primitive.

## Encoded bytes, not character arithmetic

The [decimal library](decimal/lib.vro) writes `b'0'`/`b'9'` for ASCII digit bytes.
Radix 10, the twenty-byte `decimal.CAPACITY` and resident cursors remain numbers. The spellings
have fixed u8 type, so subtracting `b'0'` produces a u8 digit; advance explicitly
widens only that digit to u64 before checked accumulation. Formatting narrows the
known 0–9 remainder, then adds `b'0'` in u8. No Unicode digit acceptance, UTF-8
validation or arithmetic-width change follows from these source edits.

The byte_literals driver sends `b'9'` through a generic function with T = int
fallback: inference still selects u8, then integer byte/range patterns match it.
It compares escaped scalar byte values with an independently spelled byte string,
checks u8 overflow at FF and explicitly widens before producing 256. The diagnostic
fixture also uses `[b'A', b'\xff']` while expecting `[65, 255]`: a byte literal is a
u8 value, not a character or a special Debug type. These use the accepted
[scalar byte contract](../../spec/07-numerics-and-text.md#defined-numerics). The compiler now
supports byte expressions and integer patterns under its
[current numeric rules](../../language.md#numbers-and-conversions); that does not
execute this driver or deliver its const, fallback-default, array and Debug dependencies.

## Fixed operator interfaces

Number is an affine cleanup witness, not a standard numeric type or hardware API:
it owns an actual exclusive borrowed drop counter. Its borrowed addition combines
two independently borrowed Numbers into Result[u64,NumericError], without acquiring
or changing the owners. Its owning addition instead accepts a u64 offset and returns
Result[Number,Refused]. Overflow returns the actual unchanged Number in Refused;
success installs the checked value and returns that owner. A writable self binding
permits the field installation; it is not a different public acquisition mode.
The implementation headers inherit omitted types/results from the selected operator
trait, not from these bodies. Drop's mut self place-binds its required reference;
Add's var self keeps an owned writable slot. Partial ref annotations retain the
trait's separate input origins. Neither path copies the resource or allocates an
error. Recovering the owner uses a consuming match, not an owning map_err capture
that would acquire self on success too.

The same generic combine passes unknown L/R exactly once under Add[R,Output=O],
without Copy or an assumption that Output is Self. Borrowed calls return a pure
numeric result; owned calls preserve their distinct resource-bearing failure.
Operator syntax does not find a borrowed implementation to save an affine operand,
choose another implementation from the desired result, or lift/propagate Result.
The caller writes references, matches the selected result, and explicitly supplies
a typed u64 offset. Default Rhs=Self supports homogeneous bounds; it does not change
which already-typed right operand an operator has, including a u64 shift count for u8.
The qualified Add call infers Rhs from its typed argument before fallback; an
explicit `_` would request the same policy, not opt into a separate mode.
Multiple receiver-matching trait instances need qualification, not dot overload
selection from a later argument.

Number equality compares payloads, not counter identity. Its heterogeneous ordering
against u64 publishes Equal[u64] as a requirement, so observe can call both methods
through one PartialOrder bound with independent input origins. Reverse heterogeneous
implementations are not implied. The qualified Add call and Band equality function
value can use explicit reference arguments or the selected shared-input adjustment;
function-value Self comes from the receiver parameter, not an expected bool result
or private body.

Affine Band supplies a genuinely partial relation: identical closed intervals are
Equal, disjoint intervals are ordered, and distinct overlapping intervals are
unordered. All four ordered comparisons are false for overlap, not just `<`.
Each invokes partial_compare once; <= is not `< or ==`, and > does not call a reverse
implementation. The method may itself call other operations. Equality availability
and agreement are different: the supertrait grants a method, not verified laws or
permission for compiler rewrites. A key-only ranking inconsistent with an owner's
equality belongs in an explicit comparator, as in the existing metadata index.

The successful borrowed sum feeds Totals/Report. Both Numbers are disposed before
sending the independently owned report through the same send_report helper used by
the parser route. Its accepted-prefix and completion behavior is unchanged. On the
error path, a borrowed temporary Number dies at the expression boundary while the
pure numeric error survives; owning failure instead retains the original resource
until explicit recovery/disposal. Neither cleanup is a completion guarantee.

## Compound updates

[updates/lib.vro](updates/lib.vro) uses all ten compound-assignment forms for primitive
updates and the separate AddAssign capability for affine Numbers. The generic
accumulate needs no Copy or owning Add bound; Counter implements only AddAssign.
A Number RHS is acquired once and destroyed after use, while the target retains
its actual counter and dies only on later disposal. Live observations use the
held Number; parent counters are read only after possible retainers are disposed.
A mutating generic interface can retain compatible RHS borrowing even when this
particular implementation only reads its value. Number's existing owning +
returns Result[Number,Refused]; += instead invokes an in-place void-returning
operation. The fallible try_add_assign method explicitly reports Overflow and
preserves its target through preflight checking. Totals.add keeps its original
count/sum preflight rather than becoming two trapping or partially completed updates.

The computed index runs once before the RHS read, producing trace 1,2 and value 6.
Rebinding an independent owned descriptor during RHS preparation does not retarget
an already selected destination. This place-first order matches mutating calls,
not plain replacement's RHS-first order. Temporary shared reads may finish before
activation; writes, moves and retained conflicting loans may not. When RHS try exits,
the pending operation is canceled before crossed cleanup: an owned token dies once,
the observing guard increments the still-live target from 42 to 43, and no compound
implementation is invoked. These remain design-only outcomes, not parser, indexing,
operator lowering or native qualification.

## Diagnostic formatting is not the report encoder

[debug/lib.vro](debug/lib.vro) compares a handwritten field formatter with the generated
`@derive(Debug)` implementation for Envelope[T], using the same actual affine Refused
value and fixed memory sinks. Both must produce the same diagnostic bytes and keep
its Number live until explicit disposal. Conditional T:Debug belongs to the generated
impl, not to construction of every Envelope[T]. No Copy bound or error allocation
is added. Number's manual formatter deliberately omits its private counter; deriving
Refused then follows that public formatter. Redaction changes presentation, not the
whole shared-access permission required to call it. Number names its method
writer binder Out to extract Write.write_all into a local fnptr with fresh call/data
origins, while inheriting the remaining header contract. This is one type instantiation,
not one fixed invocation origin or body specialization.

The minimal std.io.Write contract has an associated Error and write_all, not a
flush/completion obligation or universal error type. Sink is an ordinary local
adapter from the existing memory-writer protocol. Its local bytes binding does not
rename Write's public input label: the named `sink.write_all(input: b"|")` still
selects that slot. The one-shot Refusing sink returns an actual owned Number as its
error: destroying the sink does not dispose that returned owner. The example observes it through its own accessor and disposes it before reading
parent counters. Generic formatting forwards that exact Error under normal cleanup.

With a two-byte allowance, the explicit manual baseline leaves En and reports two
bytes accepted by its first write_all fragment. Generated emission chunk boundaries
are not fixed by the presentation contract. A whole-value retry appends Envelope
again, producing EnEnvelope, not a resumed encoding. Diagnostic Debug has no resumable cursor or
completion/flush guarantee; Report.send keeps its explicit cursor and wire policy.
Success rendering is UTF-8, while a write failure may leave a partial scalar prefix.
No implicit truncation or recursion budget hides a cost; explicit bounded sinks can
refuse output. Arbitrary manual formatters remain ordinary effectful code.

Bytes and ByteView are transparent aliases, so their normal Debug is numeric elements,
just like List[u8]/ref Slice[u8]. The explicit fmt.bytes adapter changes `[65, 255]` to
`b"A\xff"` without copying or treating invalid UTF-8 as text. It preserves actual
view borrowing. Do not derive wire formats, change alias identity, display addresses
for otherwise unsupported fields, or silently skip private fields. A marker opts into
all-field disclosure; manual formatting supplies a different policy.

These are complete design-only paths: no current fmt/trait/derive/native qualification
is claimed, and the application report still emits count/sum with its original policy.

## Named arguments and pipes

Function-value labels belong to that interface's ordered parameter positions, not
the target's local names. pick publishes left/right while keep_second declares
first/second. Written right then left prepares 2 then 1, but delivers left to position
zero and right to position one. The actual second owner is returned; no clone or
resource reconstruction occurs. Named arguments cannot overwrite positions already
occupied by a positional prefix. A pipe marker fills its written positional or named
argument; it does not create another first argument.

Each pipe stage has one explicit `_` argument slot. Pipes deliberately change
preparation order: input first, then ordinary callable/receiver and argument evaluation.
The report case records 3/4/5 for those phases. `state |> trace.mark(tag: 6, value: _)`
keeps Trace as receiver and puts state in the named value parameter, not tag. The
callable Relay field and qualified Report.new similarly receive the input at their
marked arguments. All routes preserve the same owned report and existing retry policy;
the slot is not a topic variable, hidden bound receiver, or extra temporary-owner region.
Trace is a fixture-local inline sixteen-byte log; its bounds checks still trap if
overfilled. These cases use at most six entries, not unbounded logging or I/O.

`pipe_argument_slots` passes an amount to a returned callable's second parameter,
then uses ordinary map_err on its result. The nonpiped spelling produces the same
sum 42. A temporary Trace receiver, named non-first slot, eager nested argument,
and independent nested stage all use their explicitly selected calls. The last
case records 1/2/3/4 for input, outer callable, outer earlier argument, and inner
later argument. Splitting it into separate stages would change that order.

A direct mut place input may reserve before the RHS callable exists. Its selected
place is protected while factory/argument code makes temporary shared scalar reads;
activation waits for both the callable and every argument. The second reserved-input
call has no remaining arguments, but its opaque predicate factory still reads the
old sum before activation. Its explicit owned scalar capture is independent of the
factory's stack. An explicit mut deref descriptor input may prepare a child
reservation, just like a direct call; a plain descriptor instead transfers. A block
result or previous call's returned reference instead forwards an already active
value, not a transported reservation. Move forces transfer; pipe syntax adds no
borrowing rule beyond its ordinary receiving input.

Abandoning preparation with try protects the actual numeric error, cancels abandoned
reservations, then performs ordinary cleanup. A local OnDrop guard can consequently
increment the previously reserved target's count; its sum remains unchanged because
commit never ran. A prepared Number still dies once. Abandoning a consuming callable
also destroys its already-acquired environment and prepared first argument; it does
not invoke the body or erase those owners with the reservation.

Successful invocation instead cleans remaining parameters in reverse position order,
then the remaining consumed environment. This differs from reverse written argument
completion on abandonment. The source counters establish exactly-once destruction,
not a temporal ordering between independent counters. An instrumented ordering
witness must observe second/first/environment after invocation and first/environment
on abandonment; this is a required observation, not a claim of Vero execution.
Borrowed environments remain owned by their callers; borrowed temporary callable
owners last through their caller-side region. Transferred environments are not also
destroyed there.

## Output and resident sizes

Digits owns an initialized twenty-byte array filled backward, including one iteration
for zero. Its view borrows that owner. u64 remainder/division uses fixed-width data;
only the bounded array cursor is int. u8.from(remainder) narrows a known 0–9 value,
without retyping the source. Report copies digits and fixed ASCII labels into an
inline 52-byte array: its public output.CAPACITY is `2 * decimal.CAPACITY + 12`, two
twenty-digit values plus twelve label/newline bytes. The digit formatter and report
builder share decimal.CAPACITY, derived by the same public const fn digit_count
that runtime callers use. The closed call digit_count(u64.max) yields 20; ordinary
constant arithmetic derives the report bound. The static_and_runtime_widths control
also checks 0/9/10 at runtime through an ordinary function pointer and uses the
computed maximum in Array storage. Indirect calls do not become constant-eligible.
Const functions, named constants and these array lengths remain design-only until
their compiler migration.
Report construction needs no heap/String formatting or final text validation; the
selected writer retains its own allocation/completion policy. These are bounded
source operations, not measured Vero allocation/layout claims.

Report owns both bytes and cursor. After a write error it advances by the accepted
count of **this submitted suffix**, retains the rest, and returns that same historical
error. It can move and resume without retaining Document or Totals, rerunning parsing,
or formatting again. Accepted buffering differs from physical output. Flush is a
separate operation; a flush retry must not resubmit already accepted report bytes.
Neither acceptance nor flush establishes durability. Resumption requires the same
continuing logical output, including retained buffered bytes; a fresh writer would
receive only a suffix. The [text report refactor](../text-records/README.md#resumable-text-delivery)
adds an interior-UTF-8 cursor: valid Text still needs byte slicing at that boundary.

The independent take helper converts wire u64 to int only at a real slicing boundary,
then checks bounds. Conversion failure precedes bounds checking. The u64 maximum
is Representation(OutOfRange) on both native32 and native64. Wire value 2_147_483_648
is a representation refusal on native32 but Bounds against three bytes on native64.
The driver selects that expectation from int.max; source review or a simulated
narrow conversion does not qualify native32 execution. Destination types do not
select conversion source widths: `u8.try_from(300)` checks a default int, not an
invalid u8 literal.

## Expected combined outcomes

These are predetermined design obligations, not Vero observations. Driver fixture
allocation/load failure returns false; main returns 0 only if all cases succeed.

| Case | Expected | Distinct risk |
|---|---|---|
| `parse_encounter_order` | u64 maximum and long leading zeros succeed; MAX followed by `x` is BadDigit(20); MAX+1 followed by `x` is Overflow(19); a further decimal zero overflows at 20; `12é` fails at byte 2; empty/sign cases reject | Checked arithmetic, byte-first guards, leading zeros and explicit error precedence |
| `static_and_runtime_widths` | Reuse decimal.digit_count for constant layout and ordinary runtime calls; zero/9 have width 1, 10 has width 2, u64-max has width 20; computed Array bound equals decimal.CAPACITY |
| `byte_literals` | Generic T = int fallback preserves u8 for `b'9'`; mixed range bounds and borrowed local inference work; 00..FF range is exhaustive; escaped array matches `09` plus backslash, apostrophe, quote, NUL and FF; FF checked-add returns Overflow, explicit u16 widening gives 256 | Fixed byte type through consts/inference/reference matching, closed escapes, ordinary arithmetic and no character-type/Debug exception |
| `checked_numeric_rules` | Multiply-by-ten overflows where shift/add loses bits and succeeds; an explicitly i64 source shift converts to OutOfRange independently of native width; explicitly typed u64 shift differs; count overflow precedes sum and changes neither | Count checks are not checked multiplication; source inference is not destination-driven; staged update atomicity |
| `concrete_and_generic` | Both full readers return count 2/sum 42, usable after Document disposal | Frozen callback/helper abstraction and no retained input |
| `fold_recovers_borrowing_state` | Sum overflow returns actual affine watched state with count 7/sum MAX and remainder 2; state is not destroyed until explicit disposal; counter then 1 | Actual borrowed state recovery, no unnecessary Copy/static bound, preflight update preservation |
| `fold_returns_mutated_state` | Returned state is 1, failed owned item 1 is in the error, next owned item is 2; both live counters read through their carriers, parent counters only after all owners die | Generic fold is not rollback; failed item ownership and real retainer cleanup |
| `fold_recovers_item_in_state` | Generic callback stores actual owned item 1 in Option state then returns integer error 7; item 2 remains next, both live drop counts stay zero, both parent counters become one after disposal | Failed-item recovery through progressed state, independent of the error payload; no reconstruction or Copy bound |
| `wire_sizes` | take(3) gives `abc`; take(4) is Bounds; u64.max is representation refusal; 2^31 selects the native-width boundary; u8.try_from(300) is OutOfRange | u64/int boundary and independent source inference |
| `format_limits` | Zero is `0`; maximum is exactly twenty ASCII digits; maximum count/sum report is 52 bytes | Zero loop, endpoint/capacity reasoning, no whole-value narrowing to int |
| `buffered_resume` | First error accepts 2 report bytes while sink emitted 1 and buffer retains 1; move report and retry suffix; downstream flush fails with pending 0; retry completion; exact `count=2\nsum=42\n` once, 15 bytes, two flush calls | Nested progress domains, actual retained bytes, pure historical error, independent owner and flush retry |
| `operator_borrowed_report` | Generic and qualified borrowed addition of 19/23 give 42; equality/heterogeneous order preserve both Numbers; their counters reach 1 before the same owned report/retry route runs | Associated Output is Result, independent origins, public supertrait requirement, no owner Copy or retained input |
| `operator_owned_recovery` | Borrowed MAX plus temporary 1 returns pure Overflow after temporary cleanup; owning MAX+1 returns actual unchanged Number, retry zero succeeds; owned 19+23 returns 42; both surviving resources die once | Ordinary operand temporaries, distinct error ownership, initialized update and whole Drop-bearing transfer |
| `debug.check` | Manual/generated output agrees; actual resource survives formatting; partial retry duplicates En; byte aliases retain numeric presentation; returned sink error retains its own Number | Closed shared derivation, exact typed errors, no hidden ownership/allocation/alias repair, diagnostic output distinct from resumable wire output |
| `updates.check` | All primitive forms and typed shift counts; one indexed selection before RHS trace; affine generic target/RHS cleanup; explicit checked refusal; abandoned update permits observing guard cleanup | Independent in-place capability, no implicit Copy/reconstruction, place-first reservation and cancellation, no implicit recoverable overflow |
| `partial_operator_results` | Non-Copy overlapping bands yield false for all four order tests; identical bands compare equal through syntax and a method value; disjoint temporary bands order correctly; u8 shifted by u64 gives 128 | Single method selection, shared comparison preparation, unordered is not equality, defaults do not force homogeneous operands |
| `named_pipe_report` | Public left/right map to target first/second; trace 2,1 then pipe input/callable/argument 3,4,5 and value-slot mark with tag 6; callable field and qualified constructor preserve count 2/sum 42 through the same report retry | Written evaluation versus positional delivery, explicit receiver versus field, no hidden lifetime/ownership change |
| `pipe_argument_slots` | Computed callable receives amount in position one; piped/nonpiped sums 42; temporary receiver returns 42; nested stage returns 40, nested argument 2; eager nested trace 1,2,3,4 returns 7 | Explicit target/parameter, ordinary error mapping, no API reordering or forced stage split |
| `owned_named_arguments` | Written second/first prepares 2,1; actual second Number 23 survives the call; both counters 1 after disposal | Generic affine argument ownership and protected return, not a swapped delivery or cloned owner |
| `pipe_reserved_input` | Frozen dynamic selection precedes factory and scalar argument reads; sum 42 becomes 84; input-only second call's factory still precedes activation; trace 1,2,3,4,5 | Reservation before callable evaluation, activation after callable completion, closed owning predicate factory |
| `abandoned_preparation` | Numeric error escapes; no commit; guard increments count to 1, sum stays 42, Number/guard each die once; abandoned consuming callable's environment/first Number also die once, both traces 1,2 | Cancel reservations before observing cleanup; preserve actual prepared owners and outgoing error; do not invoke abandoned calls |
| `consumed_environment` | Written second then first, result 49, held/first/second counters each 1 | Consuming environment cleanup follows remaining positional parameters rather than preparation order |

See [mutations](mutations.md) for contrasted policies and refactorings, and
[comparison findings](../../../comparisons/README.md) for bounded external evidence.
Native OOM, 32-bit execution, Vero execution, performance and soundness remain
unqualified. Existing external CLI cases and their ASCII protocol are unchanged.
