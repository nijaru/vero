# Decimal input, checked totals, and resumable output

**Design-only source, not runnable or compiler-qualified.** The complete caller in
[main.vro](main.vro) combines the existing
[document loader](../text-records/document.vro), [decimal library](decimal.vro),
[aggregation](totals.vro), [generic fold alternative](fold.vro), and
[owned report](output.vro). Numeric meaning belongs to
[core §9](../../core-design.md#9-numbers-and-bit-operations); the source does not add
numeric traits, casts, formatting syntax, transaction effects or standard fold APIs.

## Input and aggregation

Load an owned UTF-8 document using the previous specimen's exact grammar. Resolve
both `left` and `right`, in that order, before parsing either number. Then parse and
aggregate left before right. Missing-right can therefore precede malformed-left;
this is the caller's chosen sequencing, not a language-wide precedence rule.

Decimal input is nonempty ASCII digits only: leading zeros are valid, signs/spaces
are not. Validate each byte before checked multiply-by-ten and add. Fail at the
first encountered bad digit or overflow; a later nondigit does not outrank an earlier
overflow. Offsets are bytes in that value view, not document offsets or scalar counts.
Errors retain no input. Source literal grammar is separate from this parser grammar.

Totals deliberately remains affine by default. add computes count first, sum second,
then replaces the scalar record only after both succeed. Failure preserves both
fields; if both overflow, Count is first. This property follows the algorithm and
absence of intervening fallible/user cleanup, not `?` or a general rollback rule.

The concrete loop is the normal read path. read_via_fold is a full behavior-preserving
abstraction comparison, not a reason to standardize another helper. Neither requires
Copy on its state, iterator or error. The general fold returns the actual remaining
iterator, current state and callback error. Its failed item has already been acquired:
it is not in the remainder, and survives only if retained by the callback/error.
The callback may have changed state before error. Its environment is consumed and
cleaned up on exit, not returned for continuation. Preserving that environment would
require borrowing it or returning it explicitly. The read wrapper deliberately
throws away the recovered iterator/state; its pure error keeps only static field
names and numeric information. Other clients retain actual borrowing owners.

## Output and resident sizes

Digits owns an initialized twenty-byte array filled backward, including one iteration
for zero. Its view borrows that owner. U64 remainder/division uses fixed-width data;
only the bounded array cursor is Usize. U8.from(remainder) narrows a known 0–9 value,
without retyping the source. Report copies digits and fixed ASCII labels into an
inline 52-byte array: two twenty-digit values plus twelve label/newline bytes.
Report construction needs no heap/String formatting or final text validation; the
selected writer retains its own allocation/completion policy. These are bounded
source operations, not measured Vero allocation/layout claims.

Report owns both bytes and cursor. After a write error it advances by the accepted
count of **this submitted suffix**, retains the rest, and returns that same historical
error. It can move and resume without retaining Document or Totals, rerunning parsing,
or formatting again. Accepted buffering differs from physical output. Flush is a
separate operation; a flush retry must not resubmit already accepted report bytes.
Neither acceptance nor flush establishes durability.

The independent take helper converts wire U64 to Usize only at a real slicing boundary,
then checks bounds. Conversion failure precedes bounds checking. On a 32-bit target,
U64 maximum is Representation(OutOfRange); on a 64-bit target it fits Usize but exceeds
a three-byte input and is Bounds. The portable driver uses 3/4; no simulated narrow
conversion qualifies a 32-bit target. Destination types do not select conversion
source widths: `U8.try_from(300)` checks a default I64, not an invalid U8 literal.

## Expected combined outcomes

These are predetermined design obligations, not Vero observations. Driver fixture
allocation/load failure returns false; main returns 0 only if all cases succeed.

| Case | Expected | Distinct risk |
|---|---|---|
| `parse_encounter_order` | U64 maximum and long leading zeros succeed; MAX followed by `x` is BadDigit(20); MAX+1 followed by `x` is Overflow(19); a further decimal zero overflows at 20; `12é` fails at byte 2; empty/sign cases reject | Checked arithmetic, byte-first guards, leading zeros and explicit error precedence |
| `checked_numeric_rules` | Multiply-by-ten overflows where shift/add loses bits and succeeds; conversion's source defaults I64 independently; explicitly typed U64 shift differs; count overflow precedes sum and changes neither | Count checks are not checked multiplication; source inference is not destination-driven; staged update atomicity |
| `concrete_and_generic` | Both full readers return count 2/sum 42, usable after Document disposal | Frozen callback/helper abstraction and no retained input |
| `fold_recovers_borrowing_state` | Sum overflow returns actual affine watched state with count 7/sum MAX and remainder 2; state is not destroyed until explicit disposal; counter then 1 | Actual borrowed state recovery, no unnecessary Copy/static bound, preflight update preservation |
| `fold_returns_mutated_state` | Returned state is 1, failed owned item 1 is in the error, next owned item is 2; both live counters read through their carriers, parent counters only after all owners die | Generic fold is not rollback; failed item ownership and real retainer cleanup |
| `wire_sizes` | take(3) gives `abc`; take(4) is Bounds; U8.try_from(300) is OutOfRange | U64/Usize boundary and independent source inference |
| `format_limits` | Zero is `0`; maximum is exactly twenty ASCII digits; maximum count/sum report is 52 bytes | Zero loop, endpoint/capacity reasoning, no whole-value narrowing to Usize |
| `buffered_resume` | First error accepts 2 report bytes while sink emitted 1 and buffer retains 1; move report and retry suffix; downstream flush fails with pending 0; retry completion; exact `count=2\nsum=42\n` once, 15 bytes, two flush calls | Nested progress domains, actual retained bytes, pure historical error, independent owner and flush retry |

See [mutations](mutations.md) for contrasted policies and refactorings, and
[comparison findings](../../../comparisons/README.md) for bounded external evidence.
Native OOM, 32-bit execution, Vero execution, performance and soundness remain
unqualified. Existing external CLI cases and their ASCII protocol are unchanged.
