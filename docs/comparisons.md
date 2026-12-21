# Cross-language design comparisons

Two parsers can print the same records yet disagree about when the caller
may reuse the input. Two writers can report the same error yet require
opposite retry decisions. These differences shaped Vero's public contracts.
The [specification](spec/README.md) defines the rules; the
[standard library](stdlib.md) defines individual operations and their costs.

## Find a decision

Read the result for the edit in question. The workload sections retain
their original toolchains and revisions; they do not describe a single
version of Vero. Check [current coverage](qualification.md#implementation-and-qualification)
before repeating an experiment.

| Decision | What distinguishes the alternatives |
| --- | --- |
| Reserve or grow while decoding | [Count JSON items before validation](#should-an-importer-count-before-decoding). |
| Keep a view or make a copy | [Advance after a match](#can-the-next-search-reuse-the-buffer) and [measure retained input](#how-much-input-does-a-saved-name-keep-alive). |
| Expose a dependency or hide a representation | [Change a predicate](#what-does-a-hidden-predicate-hide) or [retain a diagnostic](#can-an-importer-predict-when-a-diagnostic-releases-the-reader). |
| Recover a value or retry an operation | [Fail after an entry write](#does-an-entry-error-undo-a-write) or [after partial output](#can-cleanup-write-after-an-error). |
| Lend work or transfer it | [Add child tasks](#can-a-worker-add-children-without-escaping) and [stop waiting for a buffer](#does-waiting-return-the-buffer). |
| Specialize or change storage | [Extract a loop](#does-extracting-the-loop-force-an-indirect-call) and [separate allocator from layout](#is-the-allocator-or-the-layout-doing-the-work). |
| Move work to a device | [Recycle a buffer](#when-can-a-device-buffer-be-recycled) and [account for synchronization](#does-a-tile-earn-its-barrier). |

## Select reference models

Choose languages for what they might teach us, not from a fixed shortlist.
For a whole application, include a model that challenges our everyday
defaults as well as one that exposes low-level costs. For a narrower
question, prefer the comparison most likely to change the answer.

| Design question | Useful comparison |
| --- | --- |
| Who may change a value while part of it is on loan? | [Rust borrowing](https://doc.rust-lang.org/book/ch04-02-references-and-borrowing.html), [Hylo subscripts](https://hylo-lang.org/docs/user/language-tour/subscripts/), [Mojo origins](https://mojolang.org/docs/manual/values/lifetimes/) and [Swift spans](https://www.swift.org/blog/swift-6.2-released/). |
| Where does a generic operation get checked? | [Rust trait bounds](https://doc.rust-lang.org/reference/trait-bounds.html) and [Zig compile-time specialization](https://ziglang.org/documentation/0.16.0/). |
| What does a failure leave behind? | [Swift typed throws](https://github.com/swiftlang/swift-evolution/blob/main/proposals/0413-typed-throws.md), [Go defer](https://go.dev/ref/spec#Defer_statements), C++ resource owners and Zig error unions. |
| When has another agent finished with storage? | [Go channels](https://go.dev/ref/spec#Channel_types) and the [CUDA programming guide](https://docs.nvidia.com/cuda/cuda-programming-guide/index.html). |

## Alternative semantics

Start with a rule we might remove. Use the same caller and change the
underlying model, rather than translating Vero syntax into another language.
The table poses design questions. Only the experiments described below
claim execution.

| Vero assumption to challenge | Comparison and deciding edit |
| --- | --- |
| A borrowed lookup needs a returned view. | Compare Hylo projections and Mojo origins on the [fallback lookup](design/callback-edits.md#is-rejecting-f-worth-it). Can a caller retain the label, discard the key and still change the rest of the table? Contrast Vale's generational checks: when would stale access fail? |
| Every reusable buffer needs its own capacity policy. | Compare [Goose data stacks](https://aardappel.github.io/goose/docs/goose_spec.html) on the warning filter below. |
| Callers must thread errors through generic callbacks. | Compare Koka's effect rows, [Effekt's handlers](https://effekt-lang.org/) and [Flix's effect system](https://flix.dev/). Introduce a failing audit inside an imported traversal. Does the caller still distinguish failure before and after admission? Use Gleam's explicit results as the simpler control. |
| A library can invoke I/O directly. | Move the audit sink out of the library. Compare Unison abilities with Roc's platform boundary. Which module must change to run a deterministic simulation? |
| A moved batch plus an exhaustive match is enough. | Compare Austral's linear resources, Pony's reference capabilities and [Bend 2 laws](https://github.com/bendlang/bend) on the spooler below. Use Lean as a separate check on what the proposed law actually states. |

### Two growing buffers without a heap allocator

The [warning filter](design/candidate.md#a-command-that-reports-the-longest-warning)
swaps two owners rather than copying a whole line. Goose's draft places
resizable values at the tops of compiler-assigned data stacks, at most one
live resizable per stack. Stable addresses during growth do not establish
that two growing values can exchange owners cheaply.

With [Goose b5b45a5](https://github.com/aardappel/goose/tree/b5b45a59e3d06d27eb496a5c4cc8bcf710f7aac6)
on macOS arm64, a bit selected which destination to refill. Flip it only
on an improvement. The same loop worked with two fixed 65,536-byte arrays
and with two resizable arrays. Both checked the first excess byte before
appending it. Fixed arrays provide 128 KiB of payload capacity even for
small inputs. That is not a measurement of resident memory.

Replacing the bit with standard `swap` worked for fixed arrays but failed
to compile for resizable ones: the generic implementation needs an implicit
copy. Fixed-array acceptance does not establish constant cost. For Vero,
keep the simple caller but put the cost guarantee on `Text` itself.

All three compiled variants passed 46 byte cases, early rejection on a
held-open pipe, a literal U+FFFD and 32 consecutive maximum-length lines.
Each reported three data stacks plus a global region with a 256 KiB reserve
per stack. The resizable version still enforced the same input limit.
No peak memory or throughput comparison follows: these controls requested
one byte at a time because the bounded stdin helper tries to fill its count.

Two process checks **failed the Vero contract** in all three versions.
Reading a directory looked like clean EOF. Writing a winner to a closed
pipe terminated by `SIGPIPE` without an output diagnostic. No winner meant
no write, as required. These are observations about the selected stream
APIs and host, not consequences of data-stack storage.

### Can the client prove it never replays a job?

[Bend 2](https://github.com/bendlang/bend) pairs executable definitions with
laws and proofs. Apply that idea to the [spooler](design/spool.md), not to
its syntax. A programmer can exhaustively match an outcome and still send a
second copy reconstructed from disk. Exclusive ownership of one buffer says
nothing about how many times a logical job was submitted.

For one attempt, record the job ID, primary admission and local write start.
Check the client rule **local write starts only after `Full` for that attempt**.
Separately require the primary to guarantee **`Full` excludes admission**.
Together these rule out both destinations taking that attempt. Change the
client to spill on `Unconfirmed`: a lost acknowledgement after admission is
a counterexample. Change the primary to report `Full` after enqueueing: the
client rule still holds but the primary guarantee fails.

Neither law prevents a fresh attempt for the same ID after a crash. That
needs a recovery protocol. A finite model checked all eight combinations of
`Full`, admission and local write start, caught both deliberate violations
and reproduced replay across two individually valid attempts. It checks the
implication, not the implementation.

### Which mistakes did Bend 2 catch?

A separate [Bend 2.0.41](https://github.com/bendlang/bend/tree/21512514255f32d311ed2cb4e9d3dcc03c8d3910)
model split the primary's report from the client's decision to start a local
write. Five possible histories produce four public outcomes: lost contact
before and after admission must look identical to the client. Eight laws
passed `--verdict`, including rechecking with the BendTT kernel built with
Lean 4.34.0. The safety proof splits on the five histories. The remaining
laws check the reports and the client's obligations.

| Deliberate policy edit | Which check distinguishes it? |
| --- | --- |
| Drop all refused jobs | No duplicates still holds. Fallback on refusal fails. |
| Retry on uncertainty, or report a lost acknowledgement as full | Either change fails the no-duplicate law. |
| Spill a stopped job | The client violates the stop rule. |
| Report a stop as full | The client still handles `Stopped` correctly. The primary violates the stop-report law. |
| Report a lost acknowledgement as success | No duplicate is needed to violate the uncertainty law. |

The two weaker sets of laws really did pass with broken policies. The full
set rejected all six edits. For Vero, keep the report and the client's
response separately testable. Changing either one can invalidate a promise
without changing an ownership signature. These proofs cover a pure decision
model, not Vero code, the translation to BendTT, transport behavior or
crash recovery. They do not establish a need for proof syntax in Vero.

## Compare by workload

### Retain a row or refill a buffer

A parser over stable input can lend a row. A streaming parser may overwrite
that row on its next read. The difference becomes visible when extracting a
search loop into a helper: a match should stop the loop, but a miss should
release the loan and read again.

In a Rust lending-source experiment, the inline loop compiled on stable
Rust. A generic filter that returned the accepted loan ran into a possible
second mutable borrow on the retry path. An experimental Polonius build
accepted that filter and still rejected a second read with a live frame.
That result concerns the tested interface, not all Rust iterators.

Vero separates the two storage promises. The [fixed-page parser](specimens/fixed-page/README.md)
can return a view backed by caller storage. For a refillable source,
`Pull.find` lends the match until the next refill. `find_map` can return an
independent projection. Saving a short `Str` can keep an entire document
borrowed; copying just the selected text can free the caller to replace it.
Try retaining a line in the [streaming processor](specimens/streaming-processor/README.md).

### Can a repeatable function consume a job?

A Swift 6.4.4 provider and importing client on macOS arm64 ran at
`-Onone` and `-O`. A successful read produced a noncopyable job. A generic
transform consumed the result and passed the job to a nonthrowing function.
The function captured no job. A failed read bypassed it. The client
closed the channel before consuming the stored submission outcome.

Each build checked 12 histories: read failure, full queue, outage before
reservation, partial send, lost acknowledgement and receipt 73, each with
successful and failing close. Assertions covered event order, notices,
identity of the job returned for local fallback or draft storage, one
channel release and exactly one destruction per issued job. The trace
used scripted events, not actual printing or durable storage.

Four edits failed at both optimization settings. A moved job could not be
used again. Adding a stopped case broke the importing switch. Changing
submission to throw the same error as the reader invalidated the function
argument. Finally, Swift's standard `Result.map` required a copyable success
on this toolchain. The generic control instead switched on the consumed
result and passed its payload by value. That distinction matters for the
[proposed transform](design/dispatch.md#a-smaller-interface-than-a-new-callback-kind):
the test exercises a library contract, not a Swift language limitation or
Vero implementation.

### Can a close error erase a receipt?

Swift 6.4.4 on macOS arm64 compiled a transport module separately from
three clients at `-Onone` and `-O`. A noncopyable job delivered two
simulated bytes and receipt 73, failed after the first byte, or delivered
both bytes but lost the acknowledgement. For each case checked close
could succeed or fail. Both operations used the identical error value.

A result-returning client and a client with two separate `do`/`catch`
regions each preserved both statuses in all six histories. Each invoked
checked close once after submission. A third client caught around the
whole sequence. It skipped close on all four unconfirmed paths. After
acknowledgement followed by close failure it returned only the error.
All three clients released both owners once, even on paths missing the
checked close. Both builds rejected a second consumption of the same job
and unconditional consumption after a conditional move.

This is a deterministic trace of calls, bytes and releases, not a live
printer or a failing OS close. Swift handlers stand in for the [proposed
capture boundary](design/completion.md); the experiment does not establish
Vero code generation or the runtime cost of either convention.

### Which provider edits reach the caller?

A Java counter (OpenJDK 25.0.5.1) used direct calls with checked exceptions.
Six histories checked empty and repeated records, malformed input, a full
counter, a late read error and partial output. Every run checked logical
reads, one source close, output bytes and a stored outcome. Two catches
preserved read versus write even though both exceptions had the same
class. Rejecting a formerly valid name with an existing exception compiled
and broke the behavioral test. Adding a new checked exception to the parser
failed compilation in the importing counter. Ordinary Java iteration
doesn't declare these checked read errors; this control used a cursor.

A separate Swift 6.4.4 module changed `size()` from a read to a mutating
operation. The immutable client stopped compiling. The unchanged mutable
client rebuilt and observed one visit rather than zero. Adding `throws`
required a client edit even for the mutable binding. Swift checks the
throwing call with `try`, unlike Java.

At both Swift optimization settings (`-Onone`, `-O`), direct `do`/`catch`
saved success and failure from a function consuming a noncopyable job.
The same call inside a throwing `Result` initializer failed: the captured
job was consumed without reinitialization. This is evidence against using
a repeatable closure as the *only* bridge to stored results, not against
direct calls generally. The [competing model](design/direct.md) tries a
lexical block for that edit. These controls do not establish Vero's
lowering, error costs or a preference for either syntax.

### What survives the next refresh?

The [dashboard edit](design/lines.md#keep-the-first-report-during-the-next-refresh)
reused the existing Rust reader and tally in separate crates. The
vendor overwrites its line buffer. The tally owns each distinct name
in an ordered vector with linear lookup, **not** the proposed map.
A wrapper returned the first report, built the next one, then read
both after disposing of the workspace. Rust 1.100.1 at opt 0 and 3
rejected resetting through the same workspace before a later read of a
borrowed result (E0499). Reset after the last read worked.

All three owning paths preserved first appearance and duplicate counts,
including across read failure, scripted count refusal, an incomplete
preview, an empty refresh and another successful build. A malformed line
left the following read fault unvisited. Copy and row move also forced
a destination reservation error with an impossible capacity, not actual
memory exhaustion. Both cleared the table and kept the offset when the
failed publication was a preview. Name allocation failure wasn't tested.

Start with a workspace reserved for 512 entries, build two reports with
disjoint eight-byte names and hold both. **Live** includes the workspace;
**held** is after releasing it, before releasing either report. Peak
and live sizes are requested heap bytes above baseline, not RSS.

| Rows | Publish | Allocation calls | Peak | Live | Held | Median µs |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| 4 then 4 | Copy | 21 | 16,752 | 16,704 | 320 | 0.50 |
| | Transfer vector | 12 | 16,592 | 16,576 | 16,576 | 0.29 |
| | Move rows | 13 | 16,720 | 16,704 | 320 | 0.33 |
| 4 then 512 | Copy | 1,037 | 41,136 | 37,024 | 20,640 | 261 |
| | Transfer vector | 527 | 43,064 | 36,896 | 36,896 | 255 |
| | Move rows | 521 | 37,040 | 37,024 | 20,640 | 253 |
| 512 then 512 | Copy | 2,053 | 61,456 | 57,344 | 40,960 | 534 |
| | Transfer vector | 1,035 | 47,128 | 40,960 | 40,960 | 516 |
| | Move rows | 1,029 | 57,360 | 57,344 | 40,960 | 506 |

The reservation changes the answer. Starting empty, two four-row
reports held **320 bytes in all three cases**. With the reservation,
moving rows shifted the spare space back to the workspace; it didn't
reduce total live memory while that workspace remained. For two full
reports, moving rows kept a third table allocation for future work.

Separate optimized timing runs on an M3 Max, macOS arm64: median of 15
pairs after two warmups, including workspace construction, scans and
publication. Inputs were generated beforehand. Verification and final
destruction were outside the timer. Linear search dominates large scans;
don't use these small timing differences to rank map implementations.
The allocation build checked return to baseline. These are reference
controls, not Vero execution.

### Does extraction change the report?

Rust 1.100.1 on macOS arm64 compiled the line contract, vendor reader,
report, dashboard and test client as separate crates at opt 0 and 3.
At each setting, 625 four-record streams crossed three storage conditions:
no refusal, refusal on the first new name or refusal on the second.
Records ranged over two service names, a skipped line, a malformed
warning and a read fault. The refusal points are test injections.

All 1,875 histories per build agreed on the original and extracted
scans' result, unread suffix and partial counts. A separate expectation
checked the command's output string and the dashboard's state. A format
error kept its byte offset after the vendor scratch was destroyed.
Only that case showed a partial report. A read or count error left the
previous display unchanged. The command printed nothing on a failed scan.

The [application](design/lines.md) uses synchronous rendering. The
control substitutes a display snapshot and an in-memory output string,
not fallible terminal I/O. It uses a small parser, linear rows and a
shared Rust error enum, not Vero's stage conversions or allocator.

### Which caller gets the prefix?

Two C++23 clients linked against the same separately compiled counter at
`-O0` and `-O3`. Each ran a complete input, malformed first and second
records, a read failure and a table refusal. The strict client updated
its display only on success. The preview client additionally displayed
zero or one accepted row on malformed input, always marked incomplete.
Both returned read and capacity errors without updating the display.
Checks covered cursor position, no table moves and one destruction per
table. The test capacity forces refusal, not a required caller setting.

This checks the [policy change](design/direct.md#change-one-caller) with
ordinary values. It doesn't measure the relative speed of exceptions
and results or establish Vero's borrow checking.

### What does returning a local do?

Two C++23 translation units (Apple Clang 21, macOS arm64) built a warning
counter with a move-only table backed by a unique pointer. At opt 0 and
3, `return counts;` constructed a successful `std::expected` with one
owner move and the same table address. Forwarding a named result added
no table move in these builds. Both paths checked empty input, repeated
names, a malformed warning, a simulated read failure and a full table.
Failures destroyed the private table before returning. A successful table
survived clearing the input. Each table was destroyed exactly once.

A caller-owned table retained its prefix on malformed input. Four
combinations of scan and simulated output success or failure preserved
both statuses, including a write stopping after the first service name.
These are in-memory operations, not file or network fault tests.

Returning a borrowed table, a field of a borrowed cache or a conditional
expression selecting between local tables failed to compile. More
surprisingly, the same `return pending;` that propagated a read failure
also compiled with a nested result destination. That caller saw **outer
success containing an inner failure**. The [return experiment](design/returning.md)
requires explicit wrapping in that case. This is a counterexample to
general implicit conversion, not a Vero implementation or a performance
claim for arbitrary inline values.

### When should propagation add a tag?

An earlier [Logscope](../examples/logscope/src/main/main.vro) declared six
`@from` variants on `CliError`. Removing them required 22 explicit mappings in the
command module. With `catch c => fail .Storage(c)` and similar handlers,
including `take` for owned errors, the file grew by 601 characters.
Two argument reads needed parentheses before `??`. Both native builds
matched on stdout, stderr and exit status for summary, filter, JSON,
a missing file and missing arguments. Marking a second `IoError` variant
for flush instead rejected at its declaration and pointed to the first.

A tag preserves a cause, not its context. [Inventory](../tests/fixtures/inventory/src/manifest/lib.vro)
needed seven explicit mappings to spell out the same propagation. Both
builds agreed on a valid diff, overflow, a duplicate field, malformed JSON,
a missing field and a missing file. Both printed `Number(Overflow)` without
a location. Changing the error declaration to require an offset rejected
the old `int.parse(raw)?` at the call. The explicit handler now reports the
byte position too. Directory, file and output failures likewise need
different tags even though all three carry `IoError`.

An edit that added a log format override exposed the same risk without
changing a provider. Logscope's `get_var("LOGSCOPE_MODE")?` compiled but
sent invalid UTF-8 to `Output`, the declared `IoError` tag. Mapping the
lookup with `catch e => fail .Config(take e)` identified the variable
instead. Only an unset variable selected the default.

Logscope now uses `out.flush().map_err(CliError.Output)?` without a
default `IoError` tag. Repeating the override edit rejects the untagged
lookup at the call. In a native run with read-only stdout, the buffered
flush reported `output: Write`. Use declared wrapping for a cause with
one meaning and [constructor values](spec/06-callables-and-erasure.md#callables-and-function-values)
for stages. Keep explicit handlers for extra context.

### What can inferred errors preserve?

Zig 0.17.1 compiled a producer module and an importing test in Debug and
ReleaseFast. Each ran success, read failure, malformed input, full counter
and output failure through two interfaces. The inferred error set exposed
one `Io` code for both transport failures. The caller saw zero output on
one and a simulated byte on the other. Explicit `Input` and `Output`
labels preserved the distinction. Adding `Expired` inside the inferred
provider broke the importing exhaustive switch even though the written
signature didn't change. Zig error codes do not model borrowed payloads.

Rust 1.100.1 on macOS arm64 carried a line number and borrowed name through
an explicit error enum. Both opt 0 and 3 preserved the original address
and rejected returning a reference to a local line (E0515) or clearing
the caller's line before inspecting the stored error (E0502). On this
build an eight-byte success and 24-byte detail produced a 32-byte inline
result versus 16 bytes for a result with a boxed error. The latter
measurement excludes the separate payload. Adding an alternative with
4,096 inline bytes grew the result to 4,104 bytes. Boxing only that new
detail kept the result at 32 bytes. This is stored layout, not a timing,
stack use or allocation benchmark.

The [private result proposal](design/propagation.md) would have to keep
both the payload and its dependencies without publishing a changing
inferred error set. Neither control implements that combination.

### Earlier callback predictions (before Design 10)

Before the Design 8 receiver change, two fresh coding agents saw the programs, pocket reference and [reader
questions](design/reader.md) without the answers. Both matched eight of
nine expected decisions. Both accepted returning an existing captured view
through a generic callback, but rejected creating a new view of a capture.
The [revised rule](design/candidate.md#pocket-reference) distinguishes what
the callback may return from what a generic wrapper can forward.

A fresh agent given the revision matched all eleven decisions, including
two new transfer cases. Its decoder edit still lacked a consuming call
marker for a method whose signature was absent. The sheet now supplies
that signature. The [proposed repairs](design/callback-edits.md#repairs-for-the-three-programs)
parse under the review grammar. No human usability or semantic validation
follows from these results. The working rule still rejects a captured view even when an implementation
could prove the backing survives.

### Can a tool repair a loan from the public interface?

It can locate the conflict. It can't decide which version the user
wanted to read. The [report edit](design/edit.md) separates those questions.

In a temporary copy of [Ledger](../examples/ledger/README.md), current
Vero at `6a13362` exposed `Ledger.entries` as borrowing its receiver in
both `inspect --public` and `inspect --api`. The API named parameter zero;
`inspect --at` on the call reported a read from `book`. The public
`post_batch` receiver requires exclusive access.

Extract the span before posting and use it in the print loop afterward.
Both human and JSON diagnostics reported V1004 on the conflicting post,
with matching locations for the earlier loan and the later use keeping
it live. Moving the binding below the post passed checking. Inspecting
the operation in the **invalid** version returned V1004 instead of a
new operation record. That distinction matters for tools caching answers.

Now request the entry count **before** posting, displayed only after
success. Save `book.entries().len()` either before or after posting.
Both edits passed checking. Running the two programs on `deposit:1250`
and `lunch:-475` printed `before: 0` and `before: 2` respectively with
the same entries and final balance of 775 cents. Only the first satisfies
the request. These runs used Linux amd64 and LLVM 23, not the paper syntax.

A separate Rust 1.100.1 test on macOS arm64 compiled a provider before
its importer at opt 0 and 3. Two closures mutating the same log failed
at the second capture (E0499), even with a serial provider. One mutable
report receiver accepted the same log. With scripted events it recorded
a match, input problem, another attempted row and late close problem in
order, whether the second write succeeded or failed. Passing one counter
by exclusive access to each callback in turn also worked: rows got 1
and 3, diagnostics 2 and 4. Both repairs change the provider interface.
This checks the ownership distinction, not the parallel scheduler. The [Go control](#can-searches-overlap-without-reordering-the-report)
checks ordering and drain separately. None measures how often an agent
or person would choose the right repair.

### Can searches overlap without reordering the report?

Yes, but [searching ahead](design/ordered-report.md) changes which
inputs may fail. Go 1.27.5 on macOS arm64 used the same streaming gzip
decoder and serial output callback for a sequential search and a
four-slot search. Each slot accepted its next path only after the caller
processed its previous result. No worker wrote the report.

- Hold the first of six inputs and keep the fourth using the filter.
  In a gated control with real file handles and scripted searches, all
  four files opened simultaneously. Two later searches closed and
  finished before the first was released. No fifth admission while
  blocked. Fail the first write: only four searches ran, the fourth's
  injected close error reached the caller and no second write ran.
  On success all six ran in order of admission, not necessarily start.
  Both paths joined before the caller mutated the captured prefix.
- With real gzip searches, omit path 1 and truncate path 4 of eight
  zero-based paths. Check all 49 byte cutoffs of the 48-byte report in
  each mode. Both wrote identical prefixes. At cutoff zero the parallel
  search also diagnosed the missing file. After one full row it could
  also diagnose path 4. The sequential search didn't encounter that
  error until three rows fit. A separate empty match still emitted a
  row. The race detector passed 32 repetitions; that isn't a proof.
- Separate Rust 1.100.1 crates at opt 0 and 3 forwarded a filter borrowing
  a local string to two scoped workers. A wrapper lacking `Sync` and a
  client capturing a `Cell` failed separately (E0277). Clearing the
  prefix after the joined call worked unless the closure was used again
  (E0502). This isolates the lifetime and sharing checks, not Go's scheduler.

For time, each file had one compressible nonmatch of the indicated
uncompressed length, then a short warning. Include open, decode, close,
worker setup and join, and formatting into memory. Verify the whole
report outside the timer. Alternate order, two warmups then 15 samples
per mode on an M3 Max with warm files. Median microseconds:

| Files × nonmatch bytes | Sequential | Up to four slots |
| --- | ---: | ---: |
| 1 × 64 | 17 | 21 |
| 4 × 64 | 58 | 41 |
| 32 × 1,048,576 | 14,798 | 7,535 |

These are reference timings, not a threshold for choosing concurrency.
They exclude terminal output, cold storage and contention with other
clients. A slot limits the number of outstanding results, not the bytes
inside one result.

### What survives a broken multi-file report?

[The report](design/archive-report.md) has two different recovery rules:
skip a bad input, but stop on broken output. Go 1.27.5 and Python 3.15.3
on macOS arm64 each matched **322 histories** against a separate table
of expected events, not just each other. Both used real files, one
UTF-8 line per gzip member, and stopped decoding on the first warning.
Go used a buffered byte reader and the [same member decoder](#does-break-stop-the-decoder);
Python drove zlib a byte at a time. This isn't a throughput comparison.

- In order: a warning followed by bad CRC, a missing file, bad CRC
  before a warning, a miss, then two good inputs. Cross all 40 report
  byte cutoffs with independent close faults on the corrupt input, the
  next matching input and the output. Also run a clean pair with and
  without output close failure.
- Check exact output bytes, input opens, release order, ordered diagnostics
  and status. A failed input close suppressed even a successful match.
  A failed write prevented the next open. At an exact row boundary the
  writer learned of failure only on a later nonempty write.
- File opens, reads and CRC errors were real. The harness wrote the
  permitted prefix and injected a write error on overflow. It injected
  close errors after actual release. This doesn't simulate delayed disk
  failures, stderr failure or durability.

Go's `errors.Join` kept non-nil errors in operation, close order.
Python's context manager ran cleanup even on return. When cleanup raised
during another failure, the new exception became primary. The reporter
walked the application failures in `__context__` oldest first; printing
only the final exception would lose the earlier diagnostic. Neither
mechanism alone decided whether to publish a value after failed close.
The proposed typed helper makes that choice explicit; it wasn't executed.

### Should an importer count before decoding?

**Keep incremental growth as the default for the inventory JSON importer.**
The [binary format](../tests/fixtures/inventory/src/wire/lib.vro) supplies
a count. The [JSON importer](../tests/fixtures/inventory/src/manifest/lib.vro)
already has a parsed document, but node count includes fields and nested
values. A second item cursor can count immediate children by skipping
subtrees. It need not parse the bytes again.

In a disposable module edit at `e3c0449`, count up to 256, reserve that
many rows, then validate in order and check the limit in the original loop.
Compare with checking the limit during counting instead:

| Input after successful JSON parsing | Grow or count only for capacity | Reject while counting |
| --- | --- | --- |
| 257 valid records | Too many rows | Too many rows |
| Empty object first, then 256 valid records | Missing field at byte 1 | Too many rows |
| 255 valid records, then an empty object | Missing field in the last record | Same |

Moving rejection changes the diagnostic. Even a count used only for
capacity can move allocation refusal before the first bad field. Neither
the count nor a successful reservation validates an item.

On macOS arm64 at `--opt 3`, a separate capacity trace showed no slots
for empty input, 4 then 8 slots for five rows and seven capacities from
4 through 256 for a full import. Counting gave 5 and 256 directly.
These are slot counts, not peak memory or total allocations.

For a timing check, read one file once per process, repeatedly parse,
decode and sort, then print the sum of row counts. Names were decimal
indices and sizes zero. Eight alternating process runs per variant after
warmup gave these wall times in ms (median and range):

| Rows × iterations | Grow | Count for capacity |
| --- | --- | --- |
| 0 × 1,000,010 | 45.3 (44.1–46.6) | 44.6 (43.1–46.4) |
| 5 × 22,910 | 22.3 (21.7–23.6) | 21.5 (21.2–22.8) |
| 256 × 412 | 19.0 (18.7–19.7) | 18.8 (18.6–20.9) |

The ranges overlap. Fewer growth steps alone don't justify another
traversal in this caller. Revisit if peak storage matters or a producer
already knows the count. A one-pass source must not need replay to use
the same insertion API.

### Does break stop the decoder?

Only with cooperation. The [archive search](design/archive.md) used
separate Go 1.27.5 packages on macOS arm64, with normal builds and
again with optimization and inlining disabled. Each gzip member held
one UTF-8 line. The driver used a byte reader over an in-memory fixture,
disabled gzip multistream mode, checked each member through EOF and
reused one output buffer. Tests asserted compressed bytes consumed,
members started, deliveries, predicate calls, saved text, errors and
close count. Byte boundaries here don't predict OS read-ahead.

A direct Boolean callback and a Go range-over-function loop with
`break` passed the same 28 cases in total: seven inputs or faults,
two search forms, with and without injected close failure. Empty input,
a miss, a second-line hit, bad CRC before or after a hit, failed save
and truncation all closed once. Saving and outer close failures were
scripted, not allocator or device failures. The probe exposed the
saved text and both error slots for inspection; the proposed command
would suppress output on close failure.

Change just the forwarding helper to discard the stop decision:

| Control | Observation after the first warning |
| --- | --- |
| Direct callback, second warning | The second warning replaced the first. |
| Range loop, second warning | Go panicked on the second yield, after the driver decoded that member. |
| Range loop with a guard around yield | Only one predicate call, but two members decoded. |
| Either form, corrupt second member | Checksum error before another yield. No second callback for the loop to reject. |
| `iter.Pull`, corrupt second member | `next` paused at the first boundary. `stop` resumed the driver, which consumed the corrupt member. Forwarding the stop instead left it unread. |
| Private panic sentinel caught at the search boundary | Unwinding bypassed the discarded return and preserved a failed close. Recovering inside the adapter instead allowed another decode. |

A full scan of the same warning plus corrupt suffix failed as expected.
The panic experiment tests an exit path, not a proposed exception API.
None of these controls prove a general guarantee for foreign callbacks.

### Can two producers share one loop body?

A Rust client used one counting operation with two separate-crate sources.
One exposed `next(&mut self)` with a reusable buffer. The other invoked a
callback over a temporary vector and returned a control-flow value carrying
either a request to continue or the caller's early outcome. Both read
uncompressed bytes. The temporary allocation models lifetime, not the cost
of a particular decoder.

Rust 1.100.1 on macOS arm64 at opt 0 and 3 passed eight histories per
source: empty input, repeated names with an unterminated final record,
full table after a hit, two malformed names, late UTF-8 failure, successful
early exit and zero capacity. The client checked every partial table,
logical read count, outcome and exactly one source release. Both builds
rejected storing the visited line (E0521) and carrying it out as the
early outcome (lifetime error).

A deliberately incorrect producer ignored the stop request. It compiled
but turned a full-table error into a later UTF-8 failure. The callback
type constrains loans, not obedience to control flow. A [result-valued
loop](design/iteration.md) needs a stronger guarantee. This experiment
does not test Vero lowering or throughput.

A second Rust control fed the **same cursor** from plain bytes and a
single gzip member through flate2 1.1.5. Debug and release each passed
39 histories across 1-, 7- and 8,192-byte output buffers. Inputs included
an empty stream, empty lines, a 65,537-byte record, invalid UTF-8 and
an early format error. With a damaged CRC, stopping on a malformed
newline-terminated record preserved the format error. Dropping the cursor
made no further decoder read. Continuing over valid records exposed the
CRC failure. The last record reached the body if newline-terminated but
not if it needed EOF to complete.

Checks covered delivered line lengths, logical requests, outcome and one
source release. Both builds rejected refilling (E0499) or dropping (E0505)
the cursor before a later use of the line. This tests a pull-capable
decoder, not arbitrary callback sources, physical input offsets or the
error timing of every gzip implementation.

### Can the next search reuse the buffer?

Rust 1.100.1 on macOS arm64 compiled the cursor, search and caller
separately at opt 0 and 3. At 1-, 8- and 4,096-byte buffer widths, a
projection copied just the first matching line. A second search read
the immediately following warning. A third observed invalid UTF-8.
Other checks covered a failed projection carrying an owned scalar,
an unterminated final record, EOF, logical requests and one release per
cursor. The saved string survived disposal.

Both builds rejected returning a callback line directly or inside an
error, saving it through a capture (E0521), re-entering the search's
cursor and using an earlier loan across refill (E0499). A one-read
forwarder compiled, but a generic loop returning the selected borrow
directly failed E0499 on the next iteration. A concrete provider instead
finished the predicate call and reborrowed its retained slot, validating
the selected UTF-8 again. It compiled, resumed correctly and rejected a
refill before the last use of that match.

The extra validation is a cost of this implementation. Neither that cost
nor the generic loop rejection is a proposed Vero requirement. The
[search contract](design/iteration.md#search-twice-without-losing-the-next-record)
distinguishes borrowing a cursor from exporting a visit's temporary.

Vero replaced `EachStream` and `LineSource` with `Pull[Item, E = never]`.
One `next` supports loops, borrowed search and resumption. `Each` keeps
its visitor for items that cannot survive a step. Two soundness checks
matter: `Pull.map` requires `from value item` because the item slot dies
before `next` returns, and fallible defaults retain the producer error's
dependency on `self` even when success is independent. A fresh adapter's
match traces directly to the underlying cursor, so callback captures end
with the call instead of staying pinned until the match's last use.

Vero's [`std.query.find`](stdlib/io.md#stdquery) returns the selected loan
directly from a generic `Pull[Str, IoError]` loop. The [two-search
test](../tests/stdlib_modules.rs) checks adjacent matches, a refill
between them, a malformed suffix and resumption. Removing the first
copy fails at the second search. Saving the predicate argument or
keeping a loan from a temporary cursor also fails.

### What does sharing a scan cost?

Rust 1.100.1 on macOS arm64 compiled a report crate, an external reader
crate and a client separately. The report counted warning prefixes until
EOF, a malformed record or a reader error. The external reader advanced
over pre-existing strings. A second reader reused a string in the client.
The scan didn't build a table or decompress bytes.

At opt 0 and 3, four histories on seven reader/implementation pairs
checked results and unread suffixes. None of the 28 scans per build
called the counting allocator during traversal. Input setup and scratch
reservation were outside the measurement. On the external reader at opt
3 the concrete, generic function-argument and static trait versions
contained no calls. The separately compiled borrowed trait-object version
contained indirect calls (`blr`). These are code-generation observations,
not timings or guarantees about Vero.

Both builds rejected a refill while an older line remained live (E0499)
and a callback returning a short unrelated capture for a reader backed
by static data. Rust also **accepted** a captured string whose lifetime
was tied to the reader's data lifetime. Lifetime compatibility needn't
prove origin. The [report sketch](design/iteration.md#share-the-report-not-the-reader)
deliberately restricts dependencies to those visible in the signature.

### Can extraction change which function runs?

Swift 6.4.4 on macOS arm64, separate library and importing client,
at `-Onone` and `-O`. A generic `emit<T: PrintableLine>(_: T)` returned
a marker. `String` conformed. Both `emit("WARN")` and a generic
`forward<T: PrintableLine>` calling `emit` returned “general”. Add
`emit(_: String)` and recompile both modules. The direct call now
returned “string”; the forwarded call still returned “general”.
The generic body resolves against its bound. This is legitimate
specialization of the API, but a poor fit when extraction should
preserve the [output contract](design/reader.md#forward-plain-and-formatted-output).

Separately, `lines(limit: Int = 32)` returned 32 for omission and 0 for
explicit zero. Assigning `lines` to `() -> Int` failed: its function
type still takes an integer. These markers test declaration selection
and default arguments, not rendering, input limits or performance.

A separate Swift 6.4.4 module exposed `Cursor(limit: UInt? = nil)`.
Omission stored no limit; explicit zero stored zero. A wrapper could
forward a `UInt?` unchanged. But passing an absent `UInt?` variable to
a `UInt??` parameter produced `.some(.none)`, while passing literal
`nil` produced `.none`. The [proposed argument rule](design/reader.md#which-declaration-runs)
keeps the direct calls and requires explicit nesting in that last edit.

### What can a line source lend?

Rust 1.100.1 on macOS arm64 compiled five crates: the cursor contract,
report, query, external provider and client. At opt 0 and 3 the same
scratch reader supported a warning count and an owned maximum via an
explicit operation or a static bound. Five inputs checked empty and
unmatched streams, first-on-tie, successive improvements and late failure.
A concrete buffer-swap implementation agreed. Additional explicit
operation cases distinguished an empty winner from absence and counted
524,800 bytes passed to the winner's string append across 1,024 improving
records. This counts payload, not allocator traffic, elapsed time or
copies into the reader's own scratch. Rust allocation failure wasn't
modeled as a read error.

At both settings the provider's changed return type failed there (E0053).
Removing its conformance broke bounded callers (E0277), while both
explicit-operation algorithms still worked. Returning a line borrowed
from the consumed source failed in the query crate (E0515). These controls
inform the [static constraint experiment](design/lines.md), not a Vero
implementation or a claim that all generic queries must copy.

### Can a worker add children without escaping?

Rust 1.100.1 on macOS arm64 compiled a queue and client separately at
opt 0 and 3. At each setting 16 repetitions visited all 31 nodes of a
binary tree with a single caller and again with an extra worker. Each
job ran and dropped once. The shared callback borrowed configuration.
A barrier forced 16 refusal histories with a running child and one queued
sibling. The first refusal returned the identical boxed token. The active
child observed closure, recovered its own refused item and finished before
return. The queued sibling never ran. All five owners were released once,
including the one returned in the selected error.

Both builds rejected reuse of a moved job, queuing a reference to a
visitor local, saving the admission reference, returning an error borrowing
a consumed item, and sharing an unsynchronized mutable capture. This tests
a [dynamic work group](design/tasks.md), not directory I/O. The harness
uses an in-memory tree, a preloaded root and scripted capacity. It doesn't
model allocator failure, thread creation failure, panics or arbitrary
borrowed closures in a task registrar.

### Does waiting return the buffer?

Not with Rust 1.100.1 scoped threads. A separate library exposed a
joined operation and a helper borrowing two buffers for the caller's
thread scope. On macOS arm64 at opt 0 and 3, each build ran 16 joined
calls and 48 registered calls. A gate kept normalization pending until
after helper return. The caller waited for the count, dropped the handle,
or received a scripted second refusal. Reversal ran only on admission.
After drain, both buffers had the expected bytes and were reusable.

The caller couldn't write the first buffer after dropping **or joining**
the handle (E0506). A helper-local second buffer failed (E0597), as did
omitting the group lifetime on the first input (E0621) and returning a
task past its scope. In 16 additional cases a borrowed prefix survived
drain; clearing its source before last use failed (E0502). These are
[registration](design/registration.md) controls, not printer I/O,
real thread exhaustion or a performance comparison.

For the [caller setting](design/registration.md#keep-a-caller-setting-until-the-worker-reads-it),
each build ran 12 more cases: direct prefix, transferred rule with a
borrowed prefix or transferred rule with a snapshot; matching or
nonmatching prefix; second task admitted or refused. The first worker
waited behind a gate. The driver discarded the outcome and changed
unrelated paper state before opening the gate. Even on refusal the
first worker used the original setting. Clearing the source before
opening the gate worked for the snapshot and failed for both borrowed
forms (E0502). Omitting the group lifetime on the borrowed rule's
backing failed in a forwarding helper (E0621). The Rust worker used
a moved closure internally. Its type system, not Vero's grammar,
checked the captures.

### When can the parent reuse a ledger?

Rust 1.100.1 on macOS arm64 compiled a scoped worker library and a
separate ledger client at opt 0 and 3. At each setting 32 repetitions
covered both jobs admitted, first refusal, and second refusal with
either a cooperative stop or a charge after observing cancellation.
Admission was scripted, not an OS thread creation failure. On success
a barrier required both workers to arrive. On second refusal a rendezvous
established that the first task had started. The library dropped the
handles and relied on the thread scope to drain.

All 128 histories per build checked the surviving fields, selected event
order and reuse. On second refusal cancellation preceded admission-local
cleanup. Worker cleanup preceded completion, and both completion and
local cleanup preceded return to outer cleanup. No order between the two
cleanups was assumed. An exclusive cell also worked as a worker argument.

Nine edits failed at each setting: a whole-ledger read, a policy conflict,
parent mutation after handle disposal, whole-owner transfer, a short-lived
local, overlapping cleanup, sharing a non-thread-safe cell, handing off
a thread-affine lock guard, and forwarding a callback with too short a
lifetime. These controls motivate a [joined pair](design/compute.md#when-refusal-matters-charge-and-record-an-attempt),
not arbitrary task registration, measured speedup or Vero scheduling.

### Does an entry error undo a write?

Rust 1.100.1 on macOS arm64 compiled an access library and client
separately at opt 0 and 3. Ten histories per build crossed audit success
and failure with a map hit or miss, an enabled or disabled slot and an
unconditional slot. On a hit, a body guard observed 7, then the provider
recorded release, then the caller recorded its attempt. The owned error
still reported 7. A miss recorded only the attempt. The map accepted
another insertion before result inspection and retained the original
boxed histogram address.

The client couldn't insert through the borrowed map, mutate an overlapping
slot, save the entry or return a borrowed error. Changing unconditional
access to return a presence flag broke the forwarding caller. A provider
calling a repeatable callback twice compiled but produced 8 instead of 7.
The same histories passed with a consuming callable. That version rejected
the second call (E0382), but skipping the call and returning success still
compiled and left 6.

The trace uses Rust drop guards and a scripted audit, not a Vero accessor
implementation. It checks the [scoped edit](design/names.md#when-a-write-survives-failure)
and illustrates the difference between at most once and exactly once.

### Can two well-typed key operations disagree?

Apple Clang 21 on macOS arm64 compiled a C++20 policy separately from a
tenant counter at `-O0` and `-O3`. Twelve combinations per build crossed
three seeds, ordinary or single-bucket lookup, and a projected key or
separate hash and equality operations. Both correct designs retained
tenant separation, first spelling and order through scratch overwrite and
rehash. Each handled 10,000 long-name hits after setup without intercepted
scalar allocations. Rebuilding exact rows under the suffix rule merged
only the intended counts. The test used small counts and didn't inject
overflow or failure during rebuild.

A broken provider hashed raw names while comparing shortened names. Both
signatures still matched. At all three seeds ordinary lookup admitted
duplicates. A single bucket concealed the disagreement by comparing every
candidate. A separate bucket calculation showed that consulting mutable
configuration can invalidate a previously correct insertion even with
one projection. The [tenant report](design/names.md#an-external-naming-rule-for-tenant-reports)
instead owns its settings. This is a controlled bucket model, not a map
benchmark or proof of a production hash's distribution.

### Can the filter wait?

The [prefix edit](design/lines.md#keep-a-prefix-for-later) changes a
setting between constructing a query and running it. Rust 1.100.1 on
macOS arm64, opt 0 and 3, separate reader, query and client crates.
Five histories covered empty input, a tie, an improving match, no match
and a fault after a winner. The immediate query, a named plan owning
its prefix and delayed closures borrowing or owning the setting agreed
on results and read counts when given the same prefix. The owned plans
still chose warnings after the client replaced or cleared its setting.
Dropping an unused plan made zero reads. An owned first-match query
stopped after two reads, before a third faulting record.

Clearing a borrowed prefix before the delayed call failed (E0502).
Returning a closure borrowing the helper's local prefix failed (E0373).
These closures store the reduction, not a general lending iterator.

The client then defined two [rule values](design/lines.md#what-if-the-caller-supplies-the-test)
for one generic filter. An owned prefix passed through a forwarding
helper and survived clearing the original in all five histories.
A borrowed prefix with a seven-byte maximum selected `WARN ab` instead
of the longer `WARN abc`. Clearing the setting before reduction failed
(E0502); clearing it before reading the owned winner worked. The rule's
`Cell` counter was legal locally but failed a `Sync` bound (E0277).
This tests concurrent sharing by reference, not whether the whole rule
can be moved to another thread.

The distinction matters. The named plan and generic filter could run
a reduction returning an owned string. Implementing the generic lending
cursor instead failed
(E0499): returning a matching line borrowed the source for the result
lifetime, conflicting with another iteration on a miss. This is a
rejection of that loop by the tested checker, not evidence that a
matching line must be copied or that Vero already accepts the loop.

Isolate the caller from that rejection. A separate generic
[single-read wrapper](design/lines.md#forward-one-read-through-another-module)
forwarded a raw vendor stream's loan. A second wrapper returned a
nonwarning line inside an error. At both optimization levels the
caller inspected the rejection, read a warning, copied it, hit a fault
and read a later warning. The saved copy still held the first warning.
This stream consumed the injected fault and allowed another read.
Moving a refill ahead of the last use of either the borrowed rejection
or the successful match failed (E0499). These failures are desirable,
unlike the rejection of the loop's miss path.

### What does a hidden predicate hide?

In the [search library edit](design/lines.md#can-the-library-hide-the-rule),
the client must be able to resume a search but not reach the raw reader
through it. A Rust 1.100.1 library returned an `impl Fn(&str) -> bool`
owning its setting. Putting that predicate in a public filter still
let the client read `INFO` directly from the source before asking for
the longest warning. A named reader with private fields rejected that
access (E0616).

The named reader and a returned `impl Iterator` using the closure both
made zero reads on construction. After the caller cleared its setting,
prefix mode stopped at record two (`WARNING`), exact mode at record
three (`WARN`). Both exposed a fault at four and resumed at five.
These opt 0 and 3 checks used stable records for the two iterators,
not a solution to Rust's lending loop above. Resuming after a fault
is specific to this source.

Today's Vero also ran a two-module version with a private generic
reader, **reusing one scratch field**. The provider stored an owned
pattern and a `Storable` source. Through a generic read helper, prefix
mode returned `keeper`, then `keep`; exact mode returned just `keep`.
Both reached error 9 after the caller replaced its setting. Reading
the source field failed with V1010. Moving the first assertion past
the next read failed at that read with V1004. This version put the
loop in the wrapper. It didn't use the paper grammar or test arbitrary
borrowed sources.

### Can today's Vero checker lend the match?

**Yes for this loop.** At `bdbbc15` on macOS arm64, a two-module
package used the current compiler's trait, optional and fallible
return syntax. The reader replaced its own `Text` on each successful
read and lent a `Str`. The library returned a match through a second
generic function. This is the operation that matters, not a translation
of the proposed surface:

```text
pub fn select[S: Pull](mut source: S, accepts: (Str) -> bool) -> Str? ! int from source {
    while let Some(item) = source.pull()? {
        if accepts(item) { return Some(item) }
    }
    None
}
```

`Pull.pull(mut self)` returned `Str? ! int from self`. The current CLI
ran four clients natively and checked the negative edits without
executing them:

| Edit | Observation |
| --- | --- |
| Skip the first line, return the second, then read again | The client saw “keep”, then error 9, then EOF. It could inspect 9 after the final read. Advancing before using the match failed with V1004. |
| Return the rejected line as a `Str` error through `?` | Reading the diagnostic before advancing worked. Advancing first failed with V1004. Refilling from a deferred action in the forwarding function also failed with V1004. |
| Write the line to a caller's `Str` slot, then fail with 7 | After catching 7 the caller still read “keep” from the slot. Refilling before that read failed with V1004. Removing the wrapper's writeback source failed at its inner call with V1005. |
| Replace the slot with independent text before refilling | Accepted. The replacement remained readable after the refill. Changing the storage interface to `List[Str]` instead failed at the type with V1006. |

A follow-up at `0c00eef` removed the successful line from the wrapper's
result. Propagating only the borrowed error still blocked refill before
reading it (V1004). Converting that failure to integer 9 let the caller
refill first. Today's [source default](spec/02-ownership-and-borrowing.md)
also accepted omitting `from source` with a single eligible input and
protected it. The [paper contract](design/lines.md#what-the-libraries-promise)
requires an explicit source for that borrowed error.

For the stale match, human and JSON diagnostics identified the same
second call, first loan and later use. The probe used a scripted reader,
not file I/O, and a single slot, not a working list of views. It didn't
measure checker speed or establish the safety of all loops.

**Why reuse the checker?** The [checked headers](../src/checked/mod.rs)
carry result sources and writable parameter sources separately.
[Call and loop events](../src/checked/ownership/expr.rs) apply declared
writes before propagation splits control, protect outgoing payloads
during cleanup and connect the continuing body to the loop head.
[Variant refinement](../src/checked/ownership/loans.rs) filters payload
dependencies. The [solver](../src/checked/ownership/analysis.rs)
computes backward liveness and merges forward states at successors,
retaining backing reachable through live aliases. A returned match
never flows back to the next iteration. A write through an argument
can survive either exit. No new loop analysis is indicated by this case.

**Where reuse stops.** [Container checking](../src/checked/check/container.rs)
requires storable elements. This is an intentional boundary, not a
lost loan at a join. Removing the check wouldn't establish how element
dependencies pass through growth, removal, replacement and destruction.
The current language also has explicit view types and its own
[source elision rules](../src/checked/check/header.rs). These runs don't
establish Design 10's [derived private summaries](design/candidate.md#what-crosses-a-private-boundary)
or its source rules for arbitrary transfers. See the [storage decision](design/retention.md#what-an-importer-can-rely-on).

### Can an importer predict when a diagnostic releases the reader?

At `ba13d7c` on macOS arm64, a dependency defined a private excerpt
inside a public `Fault`. Its `reject(line: Str) -> ! Fault` failed with
that excerpt. The package facade re-exported the type and a message
getter. Its generic `validate[S: Pull](mut input: S) -> ! Fault` called
`reject(input.pull())?`. The application caught the failure, replaced
the reader's buffer and then displayed the old diagnostic.

| Change in the dependency | Result at `ba13d7c` |
| --- | --- |
| Ordinary `struct Fault`, private `Text` copied from the line | The client ran and read the original message. |
| Change only the field and initializer to borrow a `Str`, adjusting the getter | V1006 in the dependency: an owning struct cannot store the view. |
| Declare `view struct Fault` but keep the owned `Text` | The same client still ran. |
| Keep that declaration and store the borrowed `Str` | V1004 at replacement, with the call and later message use identified. Reading the message first worked. |
| Keep the `Str` but initialize it with a static literal | Still V1004. The checker didn't specialize the contract to the initializer. |

At that revision the last three versions produced identical
`inspect --api` artifacts for both modules. All three published
`from line` and `from input` by [source elision](spec/02-ownership-and-borrowing.md).
A conservative reader could reject all three but couldn't explain
the accepted one.

Today the [dependency edit](../tests/incremental_cache.rs) stops at
`reject` (V1005). Publishing `from line` there moves the error to the
forwarding facade. Only after both operations publish the loan does the
caller have to delay replacement (V1004). Fresh and cached checks agree.
The [editor](../tests/incremental_lsp/project.rs) follows the same edit
from provider to caller. [Inspection](spec/09-representation-and-tooling.md#checked-interface-inspection-vero-inspect)
also distinguishes `Fault [loans: none]` from `Fault [loans: direct]`
without publishing private names or paths.

Requiring sources on every generic return also rejected `keep[T](take x: T) -> T`.
The [adopted rule](spec/02-ownership-and-borrowing.md#return-dependencies)
allows same-type forwarding. A transformation from `T` to `R` must say
if the result can retain the input, even if a particular caller chooses
the same type for both.

In a Logscope trial, a status parser returned the invalid token first as
`Text`, then as `Str`. The second version needed `from value code`.
The record parser mapped either error to `InvalidStatus`, so no loan
crossed the next refill. Both versions passed 17 application tests and
produced identical optimized summary, JSON and malformed-input results.
On macOS arm64 the two builds took 978 and 959 ms, unchanged rebuilds
36 and 34 ms. Median checks after five comment edits took 311 and 313 ms
(315 and 314 ms without cache). These timings don't establish a speedup.

### Can a removed value outlive its slot?

Yes for fixed storage in current Vero. At `f92bc37` on macOS arm64,
the CLI ran an importing client against two generic functions:

```text
pub fn pop[T](mut rows: Array[T?, 1]) -> T? from value rows {
    replace(mut rows[0], None)
}
pub fn extract[T](mut rows: Array[T?, 1]) -> T? from value rows {
    pop(mut rows)
}
```

This consumes the old value, not just a copyable projection. With
`T = Str`, the caller took Lima, checked the empty slot, stored Porto
and still read Lima. Replacing Lima's backing text before that read
failed with V1004. With `T = Text`, the same generic code transferred
the owner and allowed slot reuse. The checker did not need a `Copy`
bound.

Changing only the wrapper's source to `from rows` blocked the empty-slot
check (V1004). Through `MutSpan[T?]` both functions instead used
`from value rows[*]`. The borrowed client ran again. Widening just
the wrapper to `from value rows` blocked slot access (V1004): the
span itself already carries a loan of the array. Inheriting the whole
descriptor's dependencies is different from inheriting its elements'.

A fourth run used actual `List[Text]` with a generic `T: Storable`
wrapper around `rows.pop()`. The client pushed Porto before reading
the removed Lima. Adding `from value rows[*]` to the wrapper failed
with V1010: element selectors currently require arrays or spans.
The [separate V1006 check](#can-todays-vero-checker-lend-the-match)
rejects `List[Str]` itself. None of these runs placed borrowed text
in a growable list. See the [prototype boundary](design/collections.md#what-can-the-current-checker-reuse).

### What does a local adapter store?

The same Rust reader control rebuilt the vendor without conformance.
A downstream wrapper restored both the count and the owned query without
changing either library. A direct foreign implementation failed in the
client (E0117). Rust's coherence rules aren't identical to the [proposed
owner rule](design/candidate.md#one-declaration-and-lookup-rule).

At opt 0 and 3 the vendor reader and its wrapper each occupied 40 bytes
on macOS arm64. A second generic library stored a naming policy alongside
a vector of rows. The vector and the table with a stateless exact policy
each occupied 24 bytes. A gateway policy owning a string added 24 bytes,
the size of the string descriptor. These are inline sizes only, excluding
the backing storage. The table used linear lookup to isolate ownership
from hashing. Both policies preserved tenant separation. An edit returning
the policy's suffix instead of a slice of the supplied name failed the
lifetime check in the provider.

### Can a borrowed query preserve first spelling?

A C++20 counter kept owned strings in an unordered map and first-seen
order in a separate vector of entry pointers. Transparent lookup accepted
a string view. The hash and equality objects each received the same
immutable byte rule. A linear oracle used a separate alphabet lookup.
Apple Clang 21 on macOS arm64 compiled the provider and client in separate
translation units at opt 0 and 3.

Each build checked all 4,096 four-name inputs over eight tokens in exact
and ASCII-insensitive tables, with normal hashing and again with every
hash forced to zero. The 16,384 histories included case pairs, non-ASCII
letters and embedded zero bytes. After every call, the client overwrote
the query and checked the outcome, spelling, order and counts. Two slots
and a count ceiling of two forced refusal and overflow.

Across the four configurations, 40,000 hits on 128-byte names made no
calls to the intercepted scalar allocation operator. An eager owned copy
failed on the next allocation. Failing the first and then the second
allocation of a missing long key left earlier entries intact; retry
succeeded. At capacity, refusing another name and updating a known name
also needed no such allocation.

A separate growth check inserted 4,097 names, with and without an initial
reservation, under both policies. A growing table accepted them all. A
limit of 4,096 rejected the last name even with capacity reserved for
8,192. Both still found and updated every earlier entry. A zero limit
refused the first name. The Rust line reader separately checked 36
combinations of initial capacity, byte limit and record length. A 65,537-byte
line passed without a limit and failed with a 65,536-byte limit even in a
larger buffer. Omitting the limit did not disable UTF-8 validation.

A Rust cursor control read `API`, `db`, then `api` from three warnings at
the same buffer address. An ordered vector copied only new names. After
dropping the cursor, the rows were still `API 2` and `db 1`. The separate
stale-line edit failed with E0499. This tests the lifetime of a query,
not the C++ table or automatic memory bounds.

The [counter design](design/names.md) proposes a public update, not this
table layout. The control reserves order storage before committing a new key and updates
through an iterator on hits. It does not measure the draft's second
search, exhaust all allocation sites or test a production hash.

### Does extracting the loop force an indirect call?

Rust 1.100.1 on macOS arm64 compiled a scan library and a booking client
as separate crates. We compared a direct loop, a generic `FnMut` accepting
a closure over group size, and a library function accepting `&mut dyn FnMut`.
For lengths zero through four, each seat count zero through three and
group sizes −1 through five, all three agreed with an independent index
search on the receipt and every final seat count (2,387 inputs per path
at opt 0 and 3). This control reduces invalid requests and no fit to the
same absent receipt; [the counter](design/trips.md#when-the-counter-needs-an-answer)
keeps their messages distinct.

A second generic call moved an owned string from the first pending job,
stopped after two visits and preserved the label after queue destruction.
A callback returning only absence still changed every visited item. Both
builds rejected an escaping element borrow, an overlapping capture (E0502)
and an unconstrained field read in generic code (E0609).

At opt 3 with one codegen unit per crate and LTO off, the generic booking
function had 54 arm64 instructions and the direct one 55, neither with
a call instruction. The dynamic client called the library, where the
loop used an indirect `blr`. These are static instruction counts for this
build, not speed measurements, a code size survey or Vero lowering.
The [proposal](design/first-success.md) keeps the callable's type out of
the caller's way without requiring type erasure at runtime.

In Vero, a Logscope trial counted API requests until the first 503.
Four scans used an explicit `next()?`, a `for line?` binding, a named
helper and a scoped callback returning `bool ! StopError`. All skipped
nonmatching services, stopped **after** counting the 503 and left the
malformed next line unread. A malformed second line instead reported
`Invalid(2, MissingField)`; invalid UTF-8 produced `Read(InvalidUtf8)`.
A callback can't `break` its caller's loop;
it returns the stop decision. A consuming list trial dropped the skipped
and stopping items, then the unvisited suffix in reverse order, on both
stop and failure. Unlike the cursor, there was nothing to resume.

At opt 3 on macOS arm64 the two inline scans produced byte-identical
executables. Neither extracted scan added an indirect call or an
allocator call in the generated main routine. This doesn't count
allocations inside the reader. With 320,000 alternating web/API records
on stdin, each reported 160,000. Median process times were 26, 28, 25
and 25 ms respectively (12 rotated runs per version after four warmups;
22–70 ms overall). The spread doesn't support ranking them.

### What changes when the callback returns a result?

Moving the stop policy into a closure used to require repeating the
fallible header just to keep `catch e => fail .Invalid(n, take e)`.
The [closure rule](spec/06-callables-and-erasure.md) now lets the
expected result supply the error type. Inferring **success wrapping**
from that same type would change `|| Err(7)` from failure to success
when the payload is itself a result. The [nested control](../tests/closures.rs)
requires `Ok(Err(7))` or a written fallible header for that choice.

A second Logscope trial returned the line number at the first API 503.
An inline closure, the same closure with a written fallible header and
a named helper produced identical opt-3 executables on macOS arm64.
Storing a captured limit in a boxed policy added allocation and release
calls in main. All four stopped on line two, left the next line available,
and distinguished malformed records from invalid UTF-8 across modules.

### Which call can fail?

The [scoring rule](design/next.md#retain-the-scoring-rule) can reject a
table during preparation or a position during lookup. We tried three
invocation results inside the factory signature: `int ! Lookup`,
`Result[int, Lookup]` and an alias for the latter. Inspection expanded
all three to the same type. Only the factory's `! Setup` changed how its
body returns a success. We removed `!` as a type operator. This makes
some callback types longer, but copying a type into a declaration can
no longer silently turn on success wrapping.

The [editor test](../tests/incremental_lsp/project.rs) changes one error
at a time. The diagnostic moves between `prepare(limit)?` and `rule(3)?`.
The [worker test](../tests/scope_gate3.rs) counts table releases: a bad
replacement releases its own table, a refused transfer returns the live
rule, and retry or abandonment releases it once. Calling the rule is
pure even though dropping it increments a counter.

In a two-module [readings](../examples/readings.vro) trial we capped
each field at 15, rejected negative readings and kept parse failures.
All versions printed 37 for `10,12,20` and rejected both a malformed
field and a negative one. On macOS arm64 the three closure spellings,
a struct with a method and a code pointer produced identical opt-3
executables. The pointer needed the limit passed separately. The boxed
closure added allocation and release calls in main, though the optimizer
removed indirect dispatch in this single-target case. It could not
replace the worker rule: the erased signature did not promise `Send`.

### Does a second argument need another owner?

The [interpreter](../examples/interpreter/README.md#calling-with-several-arguments)
can evaluate `f(2,3)` in one call or `f(2)(3)` via a returned closure.
The first borrows the argument slots already on the stack. The second
retains the first argument between calls. Both preserve left-to-right
evaluation. A returned closure must retain its captures before the caller
truncates the stack.

A Rust 1.100.1 control for the call step borrowed a slice of a
`Vec<Value>`, matched an `Rc` payload by reference and truncated the
stack after evaluating the body. At `cbd454c`, Vero could use that
storage plan only by passing the matched `Shared[Closure]` to a helper
before calling `inspect()`. The checker now follows the binding's loan
directly. The interpreter can also read capture depth without a helper.
A Ledger trial matched shared entries during traversal, read each label
and cleared the list afterward. [Clearing it inside the accessor](../tests/accessors.rs)
rejects even after the last use of the projected value.

On macOS arm64, opt 3, each command defined `x * 10 + y` once, then
parsed and ran 120,000 calls from stdin. Every call printed 23. Median
process times over 12 rotated runs after three warmups were 130 ms
for nested calls and 118 ms for direct calls (ranges 116–150 and
109–153 ms). The ranges overlap. Separate instrumented builds counted
seven versus three Vero allocation requests per line (656 versus 256
bytes), subtracting definition-only totals over 100 calls. These counts
include parsing, not allocations internal to host libraries. The original
unary interpreter took 128 ms and seven requests per nested call.
After parser comment edits, median check/rebuild times over five runs
were 259/473 ms before and 261/466 ms after.

### When should a projected binding end?

A plain `let` could flatten the [interpreter's nested reads](../examples/interpreter/src/lib.vro).
In that call both reads last until return. A [map entry](specimens/log-aggregator/tally/lib.vro)
is different: a second lookup after the last use of the count rejected
inside the projection (V1004) and worked immediately outside it.

We modeled two possible `let` rules by placing the closing brace of
`with` at the last use or at block exit. An accessor logged its release.
After the final write the caller registered a defer and printed `next`.
An earlier defer logged `exit` on both paths.

| Release rule | Normal path | Failure just after the write, before the defer |
| --- | --- | --- |
| Last use | release, next, defer, exit | release, exit |
| Block exit | next, defer, release, exit | release, exit |

Block exit forces an extra block to reuse the map. Last use lets adding
a read move observable cleanup past an unrelated operation. Keep the
explicit region: the brace tells the caller when the accessor resumes.
Ending a [mutex projection](stdlib/sync.md#mutexes) does not release
its guard. The [contention test](../tests/fixtures/mutex_channel.vro)
checks both suspension during a read and release on a failing return.

Removing the conditional spelling for guaranteed sync accessors left
the optimized interpreter and log aggregator binaries byte-identical
to their respective controls on macOS arm64. Ten runs after two warmups
gave medians of 111 ms for 120,000 two-argument calls and 7.8 ms for
300,000 log lines. This checks the selected form, not the cost of a
hypothetical last-use implementation.

### When does the writer see the first failure?

With an eight-byte buffer and a single append, a scripted sink accepted
one byte, failed, then would accept any subsequent writes. Rust 1.100.1
reported the error on a separate write after the short write. Go 1.27.5
returned the count and error together. Both ran on macOS arm64.

| Payload | Rust `BufWriter` first exposed it | Go `bufio.Writer` first exposed it |
| --- | --- | --- |
| 7 bytes | Final flush | Final flush |
| 8 bytes | Append | Final flush |
| 9 or 17 bytes | Append | Append |

In Rust, a callback that caught the append error and wrote `retry` left
`aretry` at the sink and a successful flush. This happened even with
drop-time flushing disabled. Remembering the first error and refusing
further writes left only `a` and preserved failure at opt 0 and 3.

A Go wrapper checked 270 histories: every two-part split including empty
ends, healthy or failing sink, and three callback policies (propagate,
catch and retry, or retry and return another error). The failing sink
also failed close. Every fault left exactly one byte, one sink write and
one close. The original failure came first, followed by any distinct
callback error and the close failure. No healthy case lost bytes.

The [writer proposal](design/owners.md#can-the-callback-recover-by-writing-a-fallback)
guarantees the enclosing result remains a failure, not that an error
arrives at a particular append. These are reference tests, not a portable
rule about buffer thresholds.

### Can cleanup write after an error?

We put `abc` into an eight-byte buffer over a scripted sink. No write was
needed to accept the bytes. The sink recorded bytes, calls and release.
The Rust sink accepted `a`, failed the next write, then accepted further
writes. The Go sink returned a count of one and an error together.

| Policy under that fault | Reported | Final bytes |
| --- | --- | --- |
| Rust: let `BufWriter` drop | Success | `a` |
| Rust: return the explicit flush result, then drop | Write error | `abc` |
| Rust: flush, then disarm with `into_parts` on either result | Write error | `a` |
| Go: defer flush and close, ignore results | Success | `a` |
| Go: check flush and join the close result | Write error | `a` |

The second Rust control performed a third write from drop. It continued
the suffix, not a second copy of the prefix. In a separate body failure
before flushing, both default Rust drop and unconditional Go deferred
flush sent all three bytes. The checked alternatives discarded them.
Rust also exposed a failing underlying flush after all bytes arrived.
Go preserved both errors when close failed after a body or write failure.

Rust 1.100.1 at opt 0 and 3, Go 1.27.5, macOS arm64. These are injected
writer histories, not claims about specific operating system failures.
The [proposed output boundary](design/owners.md#what-if-the-last-write-fails)
separates local completion from resource release. The probes test different
parts of that contract, not a Vero implementation.

### Does reclaiming memory close the socket?

A Rust client opened a file containing `_ab`, skipped the header and sent
the rest over a Unix socket pair. A separate crate owned the transfer.
The peer checked bytes and EOF **before** arena reset. An injected error
after the first byte left exactly `a`, not a replayed `aab`. The success
path delivered `ab`. One job destructor ran in either case, still one
after reset and arena destruction.

We compared a local job, a 64 KiB scratch reservation with local fallback,
and a job moved into a scoped handle over a bump-allocated slot. Refusing
the slot returned the same open descriptors at file offset one. Putting
an admitted handle into an error kept the peer open with no data until
the error was dropped. A separate raw allocation held only a counting
probe: reset and arena destruction together ran its destructor **zero**
times. No real descriptor was entrusted to that path.

Rust 1.100.1, bumpalo 3.19.0, macOS arm64, opt 0 and 3. Both builds rejected
reset while handle cleanup was pending or retained by an error (E0502)
and reuse of the moved job (E0382). The scratch test uses a one-byte slice
to force an observable prefix, not to measure throughput. The fault was
injected, not an OS write failure. Peer EOF shows local closure here, not
durable delivery. The [proposed upload](design/owners.md) needs no arena
destructor registry.

### Does reusing slots make the display faster?

Not clearly on this workload. Rust 1.100.1 on an M3 Max (macOS arm64)
processed [five ticks](design/live-frame.md#the-five-ticks-that-decide-the-policy)
from prepared 16-byte particle records. Each successful projection
multiplied velocity by 1.5 and the consumer summed all output bit patterns.
The harness checked publication masks and checksums. A reader can still
use the old picture during production. Timing includes admission, filling,
consuming each new picture once and release, not simulation, redrawing a
held picture, display hardware or thread scheduling.

| Strategy | Published | Peak pixel bytes | Peak extra heap bytes requested, including pixels | Allocation calls, first sequence | µs per sequence, p10 / median / p90 |
| --- | --- | ---: | ---: | ---: | ---: |
| Independent | ABCDE | 524,288 | 524,288 | 5 | 63.7 / 66.7 / 78.2 |
| Independent with live-length cap | ABCE | 393,216 | 393,216 | 4 | 49.5 / 52.0 / 60.2 |
| Two reusable slots | ABCE | 393,216 | 393,344 | 4 | 49.2 / 51.6 / 60.2 |

Only the last two did the same work. Timings used opt 3 without counting,
six warmup rounds then 60 rotating rounds, eight sequences per sample.
Pool setup was outside timing. In separate counting builds at opt 0 and 3,
setup through release included two pixel allocations and the same two
extra calls (128 bytes) seen with zero-length slots. A warmed pool requested
no further heap storage. These are global allocator requests above the
prepared baseline, not RSS, stack usage or allocator overhead.

At each optimization level 32 additional histories put a frame on another
thread behind a barrier. Its values survived source mutation, a refused
large request and a successful small one. After release the producer reused
the original address with fresh values. Tests also separated oversize from
busy, checked a short result's visible length and forced fragmentation.
Early reset (E0502), dropping the frame before a pixel read (E0505) and
returning it from a local pool (E0515) failed to compile.

Swift 6.4.4 at `-O` supplied a different control: two 65,536-float arrays
initially shared an address. Mutating one while reading the other produced
distinct simultaneous buffers and preserved the old value. That's at least
524,288 bytes of live float payload. Value semantics preserved the picture
but didn't enforce the 393,216-byte limit. No Swift latency comparison.

### Is the allocator or the layout doing the work?

The [frame exercise](design/storage.md) scales one float per particle.
Rust 1.100.1 on an M3 Max read either an existing contiguous column or one
field in a 32-byte record. A third option packed that field into reusable
storage first. All outputs were checked against integer-derived values.

| 1,048,579 particles | Median µs [p10, p90] |
| --- | ---: |
| Existing column → new vector | 77 [76, 80] |
| Existing column → reused destination | 75 [75, 77] |
| Existing column → reset bump arena | 75 [75, 82] |
| Records → reused destination | 380 [373, 402] |
| Pack then scale once | 448 [429, 471] |
| Scan records four times | 1,511 [1,477, 1,599] |
| Pack once then scale four times | 704 [685, 763] |

One warm-up and 35 measured runs in rotating order at opt 3. The four
passes used four gains and separate outputs. Packing time is included,
not allocation of reusable buffers. The owned path includes allocation
but not destruction. The arena path includes reset, not setup. Input
construction, poisoning reusable buffers and checking outputs were outside
the timings. These are warm single-thread measurements, not a universal
threshold. In a second run a single fused row loop produced all four
outputs in 994 µs [880, 1,139] without a scratch column. In that same run
packing once took 834 µs [677, 869] and four row scans took 1,725 µs
[1,479, 1,845]. Fusion saves temporary storage when consumers can run
together. It did not give the lowest median here.

The strongest reason for a bounded arena here is predictable refusal.
Requesting 256 bytes from bumpalo 3.19.0 provided 448 usable bytes on this
host. A separate payload budget admitted 64 floats but refused 65 without
calling the transform. Three columns of 22 failed before display; after
reset, three columns of 21 succeeded twice. Both short and long destination
mismatches left sentinel values intact.

Separate Rust crates at opt 0 and 3 rejected reset before a later read,
overlapping source and destination loans (E0502), and returning a view of
a local arena (E0515). Reusing the source while a packed snapshot remained
live worked. These tests cover scalar storage, not arbitrary destructors,
thread safety or Vero code generation.

### When can a device buffer be recycled?

Apple Clang 21, Apple M3 Max, legacy Metal command buffers at `-O0`
and `-O3`. A host-side admission check refused a requested width above
the device limit before commit. The same 256-byte buffer object came
back with its original bytes. For admitted work, a Metal shared event
gated a fill and a dependent copy independently. Each command registered
a pool claim before commit and released it in a completion handler.
The test checked pool availability, not just Metal object lifetime.

Each build ran eight repetitions of five histories: success, a host stop
request, abandonment, an immediate observer timeout after the fill,
and refusal to enqueue the copy. The held copy prevented slot reuse
after the fill even with no ticket. The slot became available exactly
once after both commands and the ticket released it. When the copy was
refused only the fill ran. Readback after reacquisition checked every
byte of both buffers, including the untouched destination on refusal.

The stop request changed observer state, not hardware execution. All
committed commands completed successfully. This tests [retirement](design/compute.md#who-can-recycle-the-buffer)
under controlled overlap, not a GPU fault, device loss, Metal 4 allocator
reset or a Vero runtime.

### Can a helper hide a barrier?

A WGSL shader passed a lane index and a float through a wrapper to a
tile exchange containing `workgroupBarrier()`. We compiled ten variants
using Node 26.15.0 and Dawn (`webgpu` 0.6.2, Metal backend on macOS arm64).
No shader was dispatched.

| Accepted | Rejected for nonuniform control flow |
| --- | --- |
| Vary data at one exchange site | Guard the exchange by input validity |
| Guard the scalar calculation and rejoin | Guard the wrapper instead |
| Return early for an entire group | Return early for individual lanes |
| Guard a purely scalar helper | Call the wrapper at separate sites in the two arms |
| Pass a flag derived from the group ID to a conditional helper | Pass lane validity to that same helper |

The last pair separates a uniform **decision** from a uniform **value being
exchanged**. Only the decision must agree. The validator could follow all
helpers within one shader module. This does not demonstrate separate
compilation, cross-module diagnostics or safe memory accesses.

[Vero's proposed extraction](design/transpose.md#extract-the-exchange)
publishes the participation requirement and conservatively treats ordinary
parameters as potentially varying. This gives up the conditional-helper
case with a known uniform argument until there is a way to state that
requirement in the helper's public interface.

### Does a tile earn its barrier?

The [transpose exercise](design/transpose.md) squares a rectangular matrix
and writes a dense transpose. A direct Metal kernel reads and writes one
element per active lane. The tiled version stages 16 × 16 floats, executes
one group barrier and reads the tile with exchanged coordinates. A padded
variant uses a physical row stride of 17. All three square during the copy.
A fourth path squares the input in place first, then transposes it with an
unpadded tile in a second encoder. Only that path consumes the original
contents, so it is an alternative only for disposable input.

| Input columns × rows | Direct | Tile | Padded tile | Two passes |
| --- | ---: | ---: | ---: | ---: |
| 1024 × 1024 | 200 | 209 | 204 | 251 |
| 2048 × 1024 | 255 | 271 | 266 | 317 |
| 2049 × 1023 | 295 | 277 | 276 | 331 |
| 4096 × 2048 | 805 | 909 | 902 | 1114 |

Median microseconds on an Apple M3 Max, macOS 26.7.3, Apple Clang 21.
One warm-up and 32 rotating-order trials per shape and path. Timing
includes encoding, submission and waiting for completion on preallocated
shared Metal buffers. It excludes pipeline setup, initialization and
validation. This is not the private-buffer round trip measured for
[velocity scaling](#what-did-explicit-vectorization-buy).

Differences between the fused paths were noisy. At 2049 × 1023 the
10th–90th percentile ranges were 248–605, 261–618 and 265–323 µs.
Padding did not consistently improve the median. Keep it a tuning choice,
not a default. The two-pass median was higher on each size shown, but the
comparison changes both memory traffic and dispatch count.

All paths checked every destination value, expected source contents and
64 trailing guard floats per buffer on 16 shapes, including two empty
shapes with no dispatch. An independent coordinate model checked 3,468
shape and tile combinations and caught a divergent early exit and an
overlapping stride. Neither broken kernel ran on hardware. The model
does not establish a compiler's ability to reject arbitrary divergent
control flow or the runtime's handling of abandoned jobs.

### What did explicit vectorization buy?

The [velocity exercise](design/compute.md) scales contiguous 32-bit floats
by 1.5. A C++20 and Metal control checked every output against an independent
integer-derived reference for 13 lengths, including zero, tails around
four lanes, 256 threads and 16,384-element chunks. Inputs are small exact
multiples of one quarter. This does not test arbitrary floating-point
rounding, NaNs, subnormals or fast math.

Apple M3 Max, macOS 26.7.3, Apple Clang 21, `-O3`. Times in microseconds
for 1,048,579 samples, median [10th, 90th percentile] of 36 rotating-order
runs per path after one warm-up. Each single-pass path starts with host
data and ends with host data. Compare paths with the same output ownership.

| One pass | Time (µs) | What the caller gets |
| --- | ---: | --- |
| Reserve and append | 283 [278, 294] | Independent result |
| Allocate and transform directly into final slots | 77 [74, 87] | Independent result |
| Ordinary mutable loop | 65 [65, 70] | Updated input |
| Explicit four-lane NEON with scalar tail | 70 [70, 78] | Updated input |
| Dispatch over disjoint chunks, including join | 70 [57, 82] | Updated input |
| Metal with private buffer and full round trip | 776 [732, 888] | Updated host input |

Clang reported four-lane vectorization for the ordinary loop and the
direct transform. Reserving enough capacity did not make repeated appends
equivalent to direct initialization here. The two builders also differ in
their library code and storage representation; the timings do not isolate
a single cause. Neither hand vectorization nor parallel scheduling earned
a default for this job.

For **two passes**, two Metal round trips took 910 [868, 1253] µs. Two
ordered dispatches in one command buffer with one round trip took
552 [534, 593] µs. Two ordinary CPU loops took 132 [130, 144] µs. Batching
changed both transfers and synchronization. These were separate trials,
not subtraction of kernel times. The single-command control does not test
the draft's asynchronous handle lifecycle.

The timed region includes result allocation where applicable, host staging,
device copies, encoding, dispatch, completion and publication. It excludes
input reset, validation, result destruction, GPU pipeline creation and
reusable Metal buffer allocation. CPU input was freshly reset and GPU
resources warm. This is one machine and a low-arithmetic workload, not a
ranking of devices or evidence of Vero code generation.

### Can a conversion fail after output starts?

Yes. On macOS arm64, Apple Clang 21 with libc++ in C++23 mode at O0
and O3 formatted a city and then invoked a custom formatter that threw
on a negative count. With a four-byte city, `format_to` through a string
back inserter left the destination empty. With 8,192 bytes, **7,936
bytes had already been appended**. Building with `format` before appending
left it empty in both cases. The prefix length is implementation evidence,
not a portable boundary or a socket measurement.

In Python 3.15.3 the f-string formatted city then count before calling
`print`. A conversion exception left the text writer empty. Printing
a saved string twice didn't invoke either conversion again. In Rust
1.100.1 at opt 0 and 3, a named `format_args!` delayed a custom display
until rendering and invoked it twice on two renders. Clearing the borrowed
city before use failed with E0502. Checking a count with `?` in the argument
before writing left a fixed buffer untouched on failure. For a valid
13-byte line, all 14 destination capacities produced the expected prefix
and status. The instrumented global allocator observed zero allocation
calls writing to the prepared buffer versus two building the owned
12-byte line without LF. The counts describe these calls, not a general
cost guarantee. The [proposed literal](design/formatting.md) permits
only field reads with built-in formatting, not deferred user code.

A second Rust path used a trait returning data. The [Vero proposal](design/formatting.md#prepare-once-then-write-data)
keeps the prepared data but omits the user-defined trait.
One generic writer accepted plain text and a receipt with four inline
pieces. At both optimization levels all 14 capacities preserved the
same prefixes and statuses. The receipt counted one description per
attempt, even for zero capacity. The allocator observed zero calls
across those writes and the plain line into fixed buffers. Changing
the count after construction left the saved value at 1. Clearing the
city before rendering failed (E0502); clearing it after rendering into
an owned vector left that vector intact. This tests neither a real
output lock nor arbitrary trait implementations.

### Does a default protect the retry table?

No. The question for [construction](design/construction.md) isn't whether
`Desk(seats: 1)` can be short. Can the provider add a private history
without changing that caller, sharing state between instances or allowing
a forged receipt? The following are execution and compilation controls
on macOS arm64. The small single-seat probes aren't full implementations
of the [network protocol](#who-got-the-last-seat).

| Control | What changed the decision |
| --- | --- |
| Swift 6.4.4, separate module | Explicit `init(seats: UInt)` kept the same call before and after adding a private dictionary. Two desks made independent sales; a repeated ID replayed after the edit. Writing the private count and supplying a negative literal failed. Checked conversion of a negative variable produced no value. Two tasks competing for an actor's last seat had one winner; synchronous external access failed. |
| Python 3.15.3 dataclass | A per-instance dictionary factory and `init=False` prevented sharing and constructor injection. Post-init validation rejected negative seats, but later assignment was unchecked. `dataclasses.replace` reconstructed a sold-out desk **without** its retry history. |
| Zig 0.17.1, imported aggregate | Defaulting the last ID made omission convenient. The importer could also set it to 42 and obtain a successful replay from a desk that never made that sale. A default is not access control. |
| Java 25 record | A compact constructor rejected negative capacity. Adding a separate instance field for history failed: record fields beyond the components must be static. A class can hide that state without making it a component. |
| Rust 1.100.1, separate crate, opt 0 and 3 | External field construction failed (E0451). A checked factory returned the identical boxed token on refusal; a successful retry stored and returned it without copying the payload. |
| Apple Clang 21, C++23, O0 and O3 | A factory returned a noncopyable, nonmovable desk as a prvalue even with optional elision disabled. Throwing after accepting a unique token destroyed the token; a live success retained it until scope exit. This is cleanup, **not** ownership recovery. |

#### Other ways to separate inputs from storage

These comparisons use language documentation, not local executions.

- [Kotlin](https://kotlinlang.org/docs/classes.html#primary-constructor)
  distinguishes constructor-only parameters from properties. [C#](https://learn.microsoft.com/en-us/dotnet/csharp/whats-new/tutorials/primary-constructors)
  can introduce storage when a member uses a primary parameter. Keep the
  first distinction, but require explicit stored fields so a method edit
  can't silently retain a parameter.
- [OCaml private records](https://ocaml.org/manual/5.3/privatetypes.html)
  allow inspection without client construction or field assignment.
  [Gleam opaque types](https://tour.gleam.run/advanced-features/opaque-types/)
  hide constructors and external pattern matching. The desk needs no
  public history projection. Prefer the opaque boundary here.
- [Julia inner constructors](https://docs.julialang.org/en/v1/manual/constructors/#man-inner-constructor-methods)
  suppress the default constructor. [Mojo initializers](https://mojolang.org/docs/manual/lifecycle/life/)
  can initialize an output directly and must initialize every field.
  Keep both obligations: no alternate raw entry point and no incomplete
  value. They don't require exposing a partially built receiver.
- [Scala constructor proxies](https://docs.scala-lang.org/scala3/reference/other-new-features/creator-applications.html)
  remove `new` at the call. [Dart factories](https://dart.dev/language/constructors#factory-constructors)
  can return a cached instance. Borrow the concise call, not the freedom
  to return an existing mutable desk. Acquiring a shared identity should
  have a name and contract.

### Who got the last seat?

Python 3.15.3 with a lock and Erlang/OTP 29 with one process owning
the inventory served real loopback TCP connections on macOS arm64.
Each ran 16 repetitions of eight [booking histories](design/booking-service.md).
Two clients reached a barrier before racing; the harness alternated
which client it released first. It didn't assume which would win.

| Change | Required client observation in both implementations |
| --- | --- |
| Two IDs, one seat. Suppress the winning reply after the decision. | One EOF without bytes and one `full`. Retrying the winner gives `booked 0`. A different size on that ID conflicts. A new buyer gets `full`. |
| Same ID and size race for one seat. | Both receive `booked 0`; the next ID gets `full`. |
| Two seats. Pause the first writer after one byte. | Another buyer gets `booked 0` before release. The first buyer's retry and resumed reply both say `booked 1`, even though no seats remain. |
| Refuse a new record. | `busy` binds no key and takes no seat. A different size on that ID can get `full`; a fresh buyer can still book. Known IDs replay even under refusal. Cached invalid and full decisions reject changed requests. |

Two more histories [delayed the original request](design/booking-service.md#can-the-client-start-over-after-busy)
before the decision. With two seats left, a duplicate received `busy`.
A third attempt booked one seat. Reusing the original ID left a seat
for another customer; switching IDs sold both seats to the first
customer once the original resumed.

The last pair compared closing before dispatch with closing after
sending all of `booked 1` except the newline. The client required the
terminator and treated both as incomplete. A second buyer then took
one seat. Repeating the original order returned `booked 0` for the
first case and `booked 1` for the second. A third buyer got `full` in
both. Each implementation passed all 128 histories.

The transport fixture gates writes with an explicit acknowledgement,
not a saturated kernel buffer. It closes the winning connection before
writing, not by dropping IP packets. Refusal is injected, not actual
memory exhaustion. These are observable histories, not a race proof,
a load benchmark, an authentication test or evidence of durable recovery.

### What does a stable city cost?

The [route command](design/routes.md) keeps the name sold, even after
a rename. Separate Rust 1.100.1 crates on macOS arm64 (M3 Max, `-O`)
printed the same three lines into a string with owned `String`, a small
string and local `Rc<str>`. Each checked both a stop after an injected
post-append failure and resumption with a different request. A session
borrowing fixed names and exclusively editing inventory could reorder
and sell again. Renaming via the parent before the last receipt read
failed to compile (E0499). This session borrows the parent exclusively;
it doesn't prove every rename requires such a conflict.

For scale, alternate two departures for 65,536 sales. Rename the first
halfway through. Close the desk, compare **every** city and count against
the expected history, then destroy the rows. Include building the desk
and reserving one exact-size row vector, exclude the three source strings,
formatting, audit and I/O. Median microseconds of 15 batches after one
warmup; separate counting builds measured peak live requested heap bytes
above baseline. Times include validation, including UTF-8 checks on the
inline path. They are not isolated string operation costs.

| Name bytes | Copy µs | Inline µs | Local shared µs | Peak bytes: copy / inline / shared |
| ---: | ---: | ---: | ---: | ---: |
| 4 | 1,359 | 643 | 400 | 2,359,304 / 2,621,440 / 1,572,936 |
| 22 | 1,610 | 749 | 370 | 3,538,988 / 2,621,440 / 1,572,984 |
| 23 | 1,632 | 1,693 | 363 | 3,604,526 / 4,128,814 / 1,572,984 |
| 128 | 1,536 | 1,618 | 498 | 10,486,016 / 11,010,304 / 1,573,296 |

Copy made 65,540 allocations. The illustrative 22-byte inline enum made
one through 22 bytes, then 65,540. Its larger rows cost more peak space
than copying four-byte names despite eliminating per-name allocations.
Sharing made four allocations: three name versions and the vector.
This workload strongly favors reuse. It says nothing about unique labels,
atomic sharing, allocator overhead outside requested bytes or Vero speed.

### How much input does a saved name keep alive?

The [route decision](design/routes.md#keep-a-name-not-its-input-buffer)
depends on the source, not just the number of names. Rust 1.100.1
on macOS arm64 (M3 Max, `-O`) kept 1,024 twelve-byte names. The catalog
started with four or 1,024 independent names and replaced its first
entry after saving. The refill case wrote a name and padding into a
64 KiB page each time, reusing the allocation only when unshared.
A third case truncated each page to the name **without** shrinking it.

Compare a copied `String`, a range retaining its `Rc<String>` base, a
compact value (share a whole exact-capacity name, otherwise copy into
a new `Rc<String>`) and the 22-byte inline enum above. All include
source construction, not just the cost of adding a handle to a list.
Each cell is **live requested heap bytes / allocation calls / median µs**.
Live bytes include the result vector and backing after the reader or
catalog dropped its owners, before dropping the saved names. Calls count
the entire build. Neither measure is process RSS.

| Source | Copy | Retain range | Compact value | Inline |
| --- | ---: | ---: | ---: | ---: |
| Four catalog names | 36,864 / 1,036 / 12.5 | 24,784 / 12 / 2.0 | 8,400 / 12 / 1.5 | 32,768 / 12 / 5.4 |
| 1,024 catalog names | 36,864 / 3,076 / 64.7 | 77,824 / 2,052 / 35.0 | 61,440 / 2,052 / 34.6 | 32,768 / 2,052 / 59.8 |
| 1,024 distinct names from pages | 36,864 / 1,027 / 594 | 67,174,400 / 2,049 / 789 | 61,440 / 2,051 / 615 | 32,768 / 3 / 598 |

Repeating four spellings in separate pages left the same live bytes
as distinct names. Sharing an existing owner isn't interning equal
strings. Truncation defeated a tempting optimization: sharing when
the requested text was the **whole current string** kept 67,158,016
bytes live. Checking capacity as well kept 61,440. Exact capacity is a
control, not a proposed allocator rule. A representation that guarantees
compact backing by construction wouldn't need this check on every save.

Separate timing builds took 15 samples after two warmups per case,
through source release but excluding final verification and result
destruction. Each run checked every saved name against the expected
sequence. Counting builds checked return to baseline. The static padding
template, allocator overhead and stack aren't counted. Page filling is
in memory, not file I/O. Don't infer a meaningful speed difference from
the close refill timings.

Swift 6.4.4 (`-O`) retained both `Substring` and `String` snapshots
through source replacement. Each substring still exposed a 65,536-byte
`base`; each converted name compared equal after dropping the slices.
That checks observable contents, not the Swift allocator or whether
conversion physically copied bytes. Neither experiment measured Vero.

### Can a status-only helper retain a receipt?

Yes. The [statement](design/statement.md) deliberately saves independent
text. What if another module appends the borrowed booking itself instead?
Rust 1.100.1 on macOS arm64 compiled the timetable, recorder and client
separately at opt 0 and 3. The recorder could return either success or
a scripted error **after** appending. Its result contained no reference.

- Keeping an owned city and count allowed a second booking on both
  paths. The saved row still read Lima with one seat left.
- Appending a borrowed booking through a generic helper worked if the
  caller discarded the rows before the next sale. Keeping them for a
  later read made the second booking fail to compile (E0499).
- A concrete wrapper with independently elided lifetimes for the stored
  and incoming city failed in its own body: the input might not live as
  long as the destination requires.

The [forwarding edit](design/retention.md#when-does-the-statement-release-the-timetable)
passed an earlier exclusive reference through a second generic helper.
After a scripted post-push failure, reading through that reference saw
Lima with one seat left. Replacing the vector let the client book again,
inspect the empty replacement and still inspect the error. At both
optimization levels Rust rejected three edits (E0499): rebooking before
reading through the earlier reference, substituting an imported clear
before rebooking and later inspecting the vector, and keeping a city
slice across replacement and rebooking. The clear really emptied the
vector. This is evidence about the checked interface, not a dangling
reference at runtime.

The [extraction edit](design/collections.md#grow-the-list-remove-a-row-reuse-the-storage)
used stable city strings independent of the vector. After the failed
confirmation, the client forced capacity growth, removed Lima through
a generic `pop<T>`, inserted Porto and dropped the vector. The removed
receipt still read Lima with one seat left. Both builds rejected a live
slot reference across growth and clearing Lima before using the removed
receipt (E0502). Explicitly tying the removed city's lifetime to the
mutable vector borrow blocked the next insertion (E0499). Capacity
increased; the test didn't require a particular address change.

A second edit reversed the old rows when the incoming sale succeeded.
It stored **nothing** from that sale. With `&mut Vec<Booking<T>>` and
`Booking<T>`, Rust still rejected rebooking before reading the old Oslo
row (E0499). With independently elided `&str` fields in the two parameter
types, the same body compiled and the client read Oslo after rebooking.
Both outcomes held at opt 0 and 3. This is a cost of that shared type
parameter, not an inability to express the distinction in Rust.

The optimized Rust batch clients also used the separate recorder. Both
passed the 120 histories below plus 27 output cutoffs for input
`2, 1, 4` on separate lines with an injected error **after** appending
row two. Both Lima rows were available for printing, Porto stayed at
four, and a short write reported a second error. This exercises neither
allocator exhaustion nor a real audit sink. The [proposed destination
contract](design/retention.md) is paper syntax, not an executed Vero test.

### What survives a failed statement?

The [day's statement](design/statement.md) changes when the command
writes, not just how it formats. Python 3.15.3, Swift 6.4.4 (`-O`),
Go 1.27.5 and two Rust 1.100.1 (`-O`) versions ran on macOS arm64.
Each program read stdin and wrote a regular file. The harness limited
the child process's file size and ignored the file-size signal so that
the writer saw an error. It compared exact bytes, stderr, exit status
and an instrumented final inventory with independent expectations.

All five passed 120 histories each. Empty input, negative and zero-padded
requests, an empty first line and integer overflow were individual cases.
For a full day, a two-sale file without final LF and two sales followed
by a bad line, the limit covered every output prefix through success.
The bad third line stopped input before a fourth request for Porto.
At a three-byte cutoff the file held `Lim`, stderr reported input line
3 **and** output failure, and remaining seats were 0, 0, 4. The direct
counter would still have one Lima seat at that cutoff.

Swift kept the original enum values. Go kept each receipt and error;
Python kept receipts, absence or a message. Rust used the same rendering
loop with owned names or names borrowed from a separate fixed-size
array. Splitting the arrays changed which fields could be mutated, not
the statement. No timing, allocation counts or general parser equivalence
follow. The corpus used ASCII and LF; it didn't test malformed UTF-8,
read faults, durability, allocator exhaustion or failed diagnostics.

### Can the counter print two receipts?

Python 3.15.3, Swift 6.4.4 (`-Onone` and `-O`), Go 1.27.5 and
Rust 1.100.1 (opt 0 and 3) ran the [receipt command](design/trips.md#print-before-the-next-sale)
on macOS arm64 with separate timetable modules. All four wrote exactly `Lima: 1 left`
then `Lima: 0 left`, each with LF. In each build a test writer accepted
every prefix length from 0 through 26 bytes. The first 13 cutoffs left
one Lima seat. At 13 the first line succeeded, so the **second sale**
happened even though none of its line got through. Only 26 succeeded.
Oslo and Porto were unchanged. Requests 0, 5 and 4 separately produced
`Invalid group`, `No fit` and `Porto: 0 left`.

Swift returned a string value in an enum. Its exhaustive switch produced
an interpolated line, passed to a throwing writer. Python returned a
frozen receipt, used `None` for no fit and raised `ValueError` for an
invalid group. Both kept the original name and count after another sale
and city replacement. Python's injected writer counts characters; these
ASCII lines make its cutoffs equivalent to byte offsets, not a test of
split UTF-8. Swift used a throwing sink because ordinary `print` wouldn't
expose the required write error.

Rust rejected a borrowed receipt read after another booking (E0499).
Copying just the city preserved the first count and name through another
sale, clearing the source name and dropping the timetable. Go kept a
string value and count across another sale and name replacement. Its
client prints any booking error as a business outcome; adding a system
error would require revisiting that choice. Rust's exhaustive match would
reject a new variant. These tests cover writer errors, not a process
crash, allocator failure, delivery guarantees or measured formatting cost.

### Did the booking change the timetable?

Start with one, three and four seats. List eligible trips, then subtract
the group size from the first trip that fits. A group of two must leave
one, one and four seats. A success flag alone misses two plausible bugs.

| Model | Update that reaches the caller | Nearby edit |
| --- | --- | --- |
| Python 3.15.3 | Assign a field on the object reached by the loop variable. | Rebinding the variable to a replacement record returned success but left the list unchanged. |
| Go 1.27.5 | Update the slice element by index. | Updating the ranged struct value returned success but changed only the copy. |
| Rust 1.100.1 | Iterate the mutable slice and change the borrowed field. | Iterating a shared slice rejected the write (E0594). Reading a prior loan after reservation rejected the exclusive call (E0502). |

The three corrected programs agreed on eligible cities, results and all
seat counts for groups 2, 1, 4 and 2 in sequence. They also checked empty,
nonpositive and oversized requests. Rust used separate crates at opt 0
and 3. These macOS arm64 runs check state changes, not performance.

[The Vero draft](design/trips.md) keeps the read loop short and marks
exclusive access on the collection. Changing a field then means changing
the entry. The programmer need not remember whether a record happens to
contain references to other objects.

The [counter edit](design/trips.md#when-the-counter-needs-an-answer)
returned an outcome instead of a flag. In Rust, all 64 three-trip
timetables with zero through three seats per trip and seven group sizes
from −1 through 5 gave the expected outcome and final seat counts. Both
optimization levels rejected a client missing the booked case or handling
only zero (E0004). Reversing the general and zero arms compiled with an
unreachable-pattern warning. The draft would reject that ordering.
A saved confirmation of the last seats survived the next refusal and
destruction of the timetable. The test checked in-memory state, not
persistence or real ticket issuance.

### What can the current warning command reuse?

At `c72d49f` on macOS arm64, a native command passed a named stdin
cursor to the then-current `best(mut lines: some EachStream[Str, IoError],
prefix: Str = "WARN ") -> Text ! IoError`. It copied each strictly longer
match with `Text.from`, then wrote the winner and LF and flushed only
after a successful scan. The empty sentinel works because the prefix
is nonempty. This tests the [proposed command](design/candidate.md#a-command-that-reports-the-longest-warning)
against existing behavior, not candidate syntax or allocation recovery.

| Input or edit | Observed during the audit | Proposed contract |
| --- | --- | --- |
| No match, equal lengths, final match without LF | No output, first winner, final line accepted, respectively. | Same. |
| Invalid UTF-8 after a warning | Exit 1, `InvalidUtf8`, empty stdout. | Still no output on late failure. |
| `WARN a\nWARN b\r\n` | Prints `WARN a\n`. The cursor stripped CR before LF, creating a tie. [Current readers](stdlib/text.md#stdtext) do this only with `crlf: true`. | Prints `WARN b\r\n`. Only LF is a delimiter. |
| Six-byte limit | `WARN a\n` succeeds. `WARN a\r\n` and a seven-byte second warning both give `TooLarge` without output. | Same. Count before decoding or stripping anything. |
| Save the line directly in a `Str` winner | V1005 at the assignment in the imported helper, identifying the visit. | A saved view cannot outlive refill. Keep independent text or swap owned buffers. |
| Change only the imported prefix default to `"INFO "` | Normal and uncached builds both printed `INFO b` instead of selecting the warning on mixed input. | Keep declaration-owned defaults. |
| Add an omitted optional limit defaulting to `None` or a predicate defaulting to `\|line\| true` | Both declarations failed with V1010 at the default. An integer default worked. | Both defaults must work without adding overloads. |

After the audit, the imported query could default `limit: int?` to
`None`, `Some(6)` or `Some(0)`. With the caller unchanged, filtering
warnings by length selected the longest, the first six-byte tie or no
warning respectively. Invalid UTF-8 after a match still produced no
output. This filters completed lines, not bytes read. The [cache test](../tests/incremental_cache.rs)
checks omitted and explicit arguments across provider edits. Predicate
defaults were unsupported at that point. [`max_by`](stdlib/io.md#stdquery)
now defaults its predicate to a capture-free closure.

At `fb2a5ff` on macOS arm64 with LLVM 23, the
[inline and imported commands](../tests/stdlib_modules.rs) agreed on
empty input, first tie, final unterminated line, a 128 KiB refill and
late invalid UTF-8. The imported helper then took `mut lines: some LineSource`
and defaulted its prefix to `"WARN "`. Saving the callback argument as a
`Str` instead of keeping an independent winner gave V1005 at the assignment.

With file input repeating `WARN a`, `WARN long`, `INFO longest`, `WARN tied`
25,000 times (one LF per line), changing the prefix between WARN and INFO
switched the output between `WARN long` and `INFO longest`. Median ms
(min–max), 12 alternating samples per version after two warmups:

| Operation | Inline | Imported |
| --- | --- | --- |
| CLI check after edit | 123.15 (117.30–168.38) | 125.17 (116.86–246.98) |
| Cached build after check, opt 2 | 46.28 (44.85–47.73) | 47.15 (45.48–75.26) |
| Process with redirected input | 5.26 (4.58–5.84) | 5.20 (4.79–6.05) |

The ranges overlap. These are not editor latency or cold build numbers.
A separate instrumented run counted one text buffer header created and
released in each version, including a late read failure, and none without
a match. This does not count capacity changes or all process allocations.
Refusing the first header with a two-line test source produced
`Save(Refused)` after line one. Retrying the named source returned line
two, which remained valid after the source was dropped.

At the audit revision, `source.lines()` borrowed a mutable stream.
Standard input now transfers its handle. The short pull loop and
explicit `cursor.next()?` agreed on no match, first tie, a final line
without LF and late invalid UTF-8. Both used a 64 MiB default
limit in that trial. The [current reader](stdlib.md) has no preset cap.
At the audit revision `(mut source).lines()`
reported V1010 about a table column and `(take source).lines()` reported
V1003 about a non-place. Parsing the characters isn't enough. Check
the receiver against the selected operation before reporting an access
error. The current [file cursor tests](../tests/io.rs) separately cover
resumption and cleanup; this probe did not time the compiler or inject
allocation failure.

### Bound a line on an open pipe

The [bounded CLI comparison](design/booking-review.md#1-cli-retain-the-longest-warning)
needs two independent limits: how much storage a record can consume and
how much input the reader waits for before rejecting it. Send 65,537 bytes
without LF and keep the pipe open. A loop accumulating 4 KiB fragments
can fill sixteen fragments, then wait for the rest of the seventeenth even
though the first excess byte has arrived. Closing the pipe in every test
conceals that difference.

On macOS arm64, Rust 1.100.1 with `Read::take(65537)` around `read_until`
and Go 1.27.5 with buffered `ReadByte` both rejected the open stream. Go's
`ReadSlice` also worked with room for the full payload plus one byte. Check
for LF before rejecting the extra byte: it can terminate a valid record.
Validate UTF-8 even on lines the filter ignores.

In the scratch versions, change the winner from a copy to a borrowed slice
and refill the same storage. The Rust loop failed to compile (E0499). The
Go loop compiled but printed bytes from the next record, violating
[`ReadSlice`'s lifetime contract](https://pkg.go.dev/bufio#Reader.ReadSlice).
Both corrected programs passed the same input and output checks. These are
controls for a paper design, not Vero execution or a speed comparison.

The [higher-level filter](design/candidate.md#a-command-that-reports-the-longest-warning)
has a Rust control using a predicate and integer key over the same bounded
reader. It passed the same 46 byte cases and four process checks as the
explicit loop. Separate checks distinguished an empty winner from no match,
skipped scoring rejected lines and kept the first equal score when ranking
by a digit rather than length. For 10,000 increasing four-digit records,
the key function observed just two distinct byte addresses. That checks
reuse at a fixed width, not allocation counts or throughput. Neither the
reader nor its callbacks need to collect the stream.

A second Rust entry point used the same scan and write operations with
plain `?` and standard termination reporting. It passed the 50 checks
for output, exit status and diagnostic presence or cause, without requiring
the explicit version's `input:` and `output:` labels. This is a weaker
diagnostic contract, not a new way to recover a stage. Rust used a boxed
error result in the driver. That tests the process behavior, not Vero's
proposed entry syntax, cost or ability to report borrowed errors.

### Select a value or its slot

Give two queues separate pipe writers and equal depths. Have an imported
generic selector return the shorter queue, left on ties. Save the selected
name, replace the left queue with a third, then send a byte through the
selection. Checking only the saved name misses the difference.

| Edit | Rust 1.100.1 | Go 1.27.5 |
| --- | --- | --- |
| Overwrite the left variable before using the selection | Rejected (E0506). The returned reference can still read it. | A pointer to the variable saw the replacement. The saved name was east, but north received the byte. |
| Rebind a separate pointer while retaining both owners | East received the byte. | East received the byte. |
| End the original resource before using the selection | Moving the borrowed owner into `drop` was rejected (E0505). | After explicit close, writing through the original pointer returned a closed-file error. |

These were single-threaded controls on macOS arm64. The Go queue held a
file pointer. Copying it would not duplicate the pipe. Rust used a writer
owned by the queue. Neither language needs a deep copy to change the active
binding. The [candidate](design/candidate.md#what-did-the-caller-keep)
requires the old owner to remain usable through the last read of a selected
view. It does not promise that a peer or another authorized handle cannot
change the resource.

A fallible comparison adds a second distinction. In Rust, replacing the
left queue while the result could still yield a winner failed. Matching an
independent error first allowed replacement before using that error.
Keeping a reference to the queue inside the error blocked replacement
again. Check what survives the match, not just whether the call succeeded.

### Does a lookup keep its key?

[Hylo 0.0.11](https://github.com/hylo-lang/hylo-new/releases/tag/v0.0.11)
let us test an alternative to naming result sources. A subscript lends
access at a `yield` point. It can run more code after the caller finishes
with the projection. The client needs no lifetime annotation:

```text
let result = select[key, labels.primary, labels.fallback]
&labels.hits = 1
var code = result.copy()
&key = 0
```

On macOS arm64 we compiled the selector to a module archive and object,
removed its source, then compiled each client. The key was an integer;
the two labels were numeric codes. We copied the selected code only at
the final read to return it as the process status.

| Edit before that read | Hylo result |
| --- | --- |
| Update the separate hit counter | Accepted |
| Replace either candidate, even the loser | Rejected: illegal `set` access |
| Reset the borrowed key | Rejected with the same diagnostic |
| Pass `key.copy()` instead, then reset the original | Accepted |

Both choices returned the expected code. The same results held with and
without optimization, and after adding a key check **after** the yield.
That private edit explains why the original key can matter even when it
cannot be the projected value. Copying a small key is reasonable. Copying
a large key merely to end access early would be a different trade-off.
No string-copy or throughput measurement follows from this test.

For a plain lookup Vero can make a stronger promise: the call has finished,
and only the named sources can back the view. To drop the source list,
we could instead compute a decision first and project from just the two
labels. That works for a binary choice. It makes callers split an imported
lookup when the choice is private. Keep the source list for this case.
A suspended accessor with cleanup is a different contract; see the
[yielded mutation gate](design-witnesses.md#gate-2-early-exit-through-a-yielded-map-entry).

### Update one part without rebuilding the owner

Rust's [functional update](https://doc.rust-lang.org/reference/expressions/struct-expr.html#functional-update-syntax)
can move omitted fields and leave an overridden field in the old value.
Constructing the new record also requires access to the omitted fields.
The [route update](../tests/fixtures/json_codec/rehost.vro) changes a public
host while keeping a privately validated port. Assignment destroys the
replaced host at the update and preserves fields the caller cannot name.
To keep the original route as well, the caller must decide which values
to copy, share or construct anew.

Hylo's yielding subscripts illustrate lending a place for a block. Mojo
origins carry borrowing information through calls. Vero distinguishes three
questions: `from` names possible backing for a return, `<=` names sources
for a write through a parameter, and named regions restrict receiver access.
The [log aggregator](specimens/log-aggregator/README.md) tests the difference
between failing before and after a write to a yielded map entry. A completed
write survives either a later failure or an early return.

### Recover the actual item on refusal

A bounded queue can reject a record with the right bytes but lose the
caller's file handle or other unique resource. Linear and affine models make
the transfer visible. In a garbage-collected implementation, returning the
same handle demonstrates identity but doesn't prove exclusive ownership.

The difference shows up even when there is no allocation policy to tune.
Two host controls on macOS arm64:

- **Rust 1.100.1.** A helper took an `Rc` by value, called
  `xs.try_reserve(room)?` and then pushed. Requesting `usize::MAX`
  forced a capacity error. The vector stayed empty and the reference
  count fell back to one: the helper dropped its argument. Reserving
  before passing a `Box` instead left it available for a successful retry.
  This tested overflow, not allocator exhaustion.
- **Zig 0.17.1.** A helper used `try xs.append(allocator, p)` on an
  `ArrayList(*u32)`. The failing allocator returned `OutOfMemory` and the
  list stayed empty. Retrying with the test allocator stored the same
  pointer. Mutating the original integer changed the observed element;
  this verifies aliasing, not an exclusive transfer.

For Vero, separate the ordinary [import](../tests/fixtures/inventory/src/manifest/lib.vro)
from the [retry](../src/backend/container_tests.rs). Both calls can fail.
`rows.push(take row)?` propagates the storage error and destroys the
rejected row. `push_recover` carries the actual row in the error instead.
Making every caller unpack that pair repeated the same discard in the
parser, importer and interpreter. Reserving before transfer is useful
for a batch but shouldn't be necessary to retry one insertion.

Equal keys need not own the same resources. With equality and hashing
based on an ID alone, Rust 1.100.1 kept the original stamp on both
`HashMap::insert` and `HashSet::insert`. `HashSet::replace` returned the
old element and stored the new stamp. Vero [tests the opposite choice
for insertion](../tests/map_gate2.rs): the incoming entry wins, including
its key. Change only the value through `entry` or [`set`](stdlib/map.md).
A separate operation to return the displaced key would need a caller
that uses it. Recovery on refusal returns the **incoming** owners.

Zig 0.17.1's `HashMapUnmanaged.getOrPutContextAdapted` can look up a
borrowed key and expose a slot for initialization. It attempts growth
before probing, retrying lookup on allocation failure. For [word
counting](qualification.md#word-counting-and-buffered-output) keep hits
free of growth and avoid exposing a partially initialized slot. The
cost is a second hash on a miss.

An empty owner and a storage request have different failure contracts.
Rust 1.100.1's `Vec` separates `new` from `with_capacity` and offers
`try_reserve` alongside `reserve`. Zig 0.17.1's `ArrayList` separates
`.empty` from fallible `initCapacity` and `ensureUnusedCapacity`.
Vero keeps the first distinction without asking callers to select a
failure policy. The [JSON importer](../tests/fixtures/inventory/src/manifest/lib.vro)
starts with `List[Entry].new()`; the [binary decoder](../tests/fixtures/inventory/src/wire/lib.vro)
has a validated count and uses `List[Entry].with_capacity(count)?`.
A defaulted capacity argument would either make empty construction
fallible or change the result type when an argument is added.

For bulk operations, look at what the caller already owns. In
`left.append(mut right)?` both lists stay with the caller. Preparing
capacity before moving any elements makes the same call safe to retry.
Returning a third value to recover the source would serve no purpose.

Zig 0.17.1's `std/array_list.zig` distinguishes growing `appendSlice`,
asserting `appendSliceAssumeCapacity` and fallible `appendSliceBounded`.
In Vero the [frequency scanner](../examples/frequency/src/lib.vro) needs
growth: the next read can continue a word. The [buffered writer](../stdlib/buffer.vro)
already checks available space and drains or bypasses a full buffer.
Its `extend_reserved` checks that decision without a growth path or a
new error for every writer. A recoverable “no room” result would mean
checking the same condition twice in this caller.

Vero's `push_recover` and `Arena.alloc_recover` return the unaccepted owner on
allocation refusal. A pool checks identity separately: reusing a slot must
never revive a stale ID. See the [request arena](specimens/request-arena/README.md).
A `send` refusal also returns the item. A `spawn` refusal destroys the
prepared task environment instead. [`spawn_with`](stdlib/sync.md#task-admission)
returns its explicit input and destroys the other owned captures.

### Can two workers read the same batch?

With [Pony 0.78.2](https://github.com/ponylang/ponyc/releases/tag/0.78.2),
a client sent an isolated batch (`iso`) containing a mutable byte array to
a spool actor in a separate package. On refusal the client received the
same object back. It could check identity using a retained `tag` but could
not even read the size through that handle. After resubmission the spool
appended a byte, consumed the isolated reference into an immutable `val`
and sent it to two reader actors. Both observed three bytes. Neither reader
had to return ownership to the other.

The compiler rejected reuse after transfer, keeping a mutable alias to the
nested array, reading via the identity handle, mutating via the immutable
reference and changing a reader's message parameter to read-only `box`.
The last edit matters: a read-only handle can coexist with another writer.
The debug and release programs ran with scheduler thread limits of one and
four on macOS arm64. This tests permissions and observations, not actual
overlap, zero-copy transport or a hard mailbox bound.

For Vero, separate borrowing until workers finish from publishing a value
they can retain. A scoped service can protect an ordinary configuration
until drain. Independent readers need storage that survives their use as
well as protection against mutation. An alternative is to serialize access
through one owner; then the readers exchange messages instead of reading
the batch directly. The [service candidate](design/candidate.md#which-calls-may-overlap)
marks only the callback boundary that permits overlap. These cases do
not require a capability annotation on every sequential argument.

### When is immediate reporting too late?

A Rust 1.100.1 router in a separate crate returned either a borrowed reply
or a rejection borrowing the path. The caller could inspect a rejection
while it held the original request. It could not release the request and
then inspect the rejection (E0505). Normalizing into a local string moved
the lifetime boundary earlier: even with an owned success body, returning
the borrowed rejection from the handler failed (E0515).

For a whole-path rejection the handler instead moved the normalized string
into the error after its last borrowed use. The client could drop the
original request before inspecting either outcome. Normalization failure
and route rejection skipped audit. Audit refusal, storage failure after
audit and success each attempted one audit. Keeping an inspection loan
of the pending normalization result across its transfer failed (E0505).

The same two crates tried [detaching the reply](design/candidate.md#when-can-the-caller-reuse-the-request).
Two Rust helpers both materialized an owned string. Returning `String`
let the caller clear its input before reading the result. Returning
`Cow<'a, str>` tied to the input blocked the same edit (E0502), even
though this implementation always returned `Cow::Owned`. Moving an
already owned string through the first helper preserved its data pointer
in this run. A third helper returned the input on refusal. An unexamined
result and a live refusal each blocked clearing (E0502); after extracting
success the caller could clear immediately. This tests the signatures,
not a particular representation for Vero.

For the [private row edit](design/statement.md#hide-the-saved-row-without-hiding-its-loans),
the same library hid the field of a generic `Stored<T>` and the fields
of two row types. The client cleared the city before reading a stored
owned row. A stored borrowed preview blocked clearing, including after
extracting it from an error (E0502). Changing the private owned field
to `&str` without a lifetime failed in the library (E0106). Returning
a caller's city as a static preview also failed there. Rust requires
an explicit lifetime on the borrowing type; this doesn't demonstrate
automatic interface change detection.

Both optimization levels (0 and 3) agreed on macOS arm64. The five
histories use injected failures and in-memory events, not real allocation
pressure, reporting queues or sockets. The [maintenance exercise](design/reader.md#maintenance-checks)
asks which owner's lifetime matters on each branch.

### Which value did the selector borrow?

A Rust 1.100.1 library exposed two generic selectors. One borrowed both
inputs and returned a reference. The other took both by value, returned
the winner and dropped the loser. A separate client selected queues with
drop counters, then made the same choice between references to queues.

Keeping a reference to a local reference blocked reassignment of that
local (E0506). Returning the outer reference from the function failed
(E0515). Copying out the inner reference or passing the references by
value freed the locals for reassignment. Both still rejected dropping a
possible backing queue before the last read (E0505). Passing actual owners
by value instead dropped one queue before the caller resumed.

In a four-queue tournament, the by-value final round selected the first
minimum in all 81 depth combinations drawn from 0, 1 and 2. Each run made
three comparisons and dropped no queue before the result was read. Rust
also accepted returning the borrowed selector's `&&Queue` where the
declared result was `&Queue`: coercion let the inner reference escape,
not a reference to a local. That version passed the same tournament.
Both optimization levels (0 and 3) agreed on macOS arm64. These are
identity and lifetime checks, not timing or socket tests.

The simplest client called the same typed `shorter(&Queue, &Queue)`
wrapper in all three comparisons. It passed the same 81 cases at both
levels. Reassigning a local reference after selection worked; dropping
a possible owner before reading the winner still failed with E0505.
The wrapper calls the imported selector on queues, so no `&&Queue`
result arises. [Design 10](design/candidate.md#what-moves-when-the-winner-is-a-view)
uses that version. Keep by-value selection for callers that actually
want to dispose of the loser.

### Can the stage name stand alone?

A Swift 6.4.4 service module exposed routing and recording failures with
the same underlying error. A separate client saved the result, then chose
between a fallback needing audit, withholding the response and writing it.
Both qualified constructors and inline closures such as
`mapError { .route($0) }` passed all four combinations of injected faults.
A failed route skipped recording, including when both faults were armed.

Two extractions failed to compile. With `mapError(.route)`, Swift looked
for a member on the converter function type `(IO) -> Failure`, not on
`Failure`. With the first inline mapping saved to an untyped local before
the rest of the chain, the closure lost the destination enum. Qualifying
`Failure.route` restored the stored version.

[Vero](spec/06-callables-and-erasure.md#callables-and-function-values)
allows `.map_err(.Route)` when the expected result already fixes the enum.
Unlike the [proposal](design/candidate.md#name-the-stage-not-the-enum-twice),
`?` does not fix it: a declared wrapper could accept a different error
type. Write `.map_err(Failure.Route)?` or supply a result annotation. These are control-flow
checks with injected errors, not socket tests or evidence about inference
cost.

### Who owns the sharing promise?

Start with a library configuration containing an integer. Two callers read
the same derived limit, one serially and one in concurrent callbacks.
Add a private lazy cache without changing the read signature. Does the
library still build? Can its clients rely on the old contract?

| Library edit | Rust 1.100.1, scoped threads | Swift 6.4.4, explicit `@Sendable` closure |
| --- | --- | --- |
| Plain public integer wrapper | Both clients run | Serial runs; concurrent capture rejected without conformance |
| Add a provider-side check | Assert `Config: Sync`; both run | Declare `Sendable`; both run |
| Private unsynchronized cache, no provider check | Library builds; concurrent client rejected | Library builds; concurrent client rejected |
| Same cache with provider check | Library rejected at the assertion | Library rejected at the cache field |

These were separate crates or modules on macOS arm64. Rust inferred
`Sync` from fields until `OnceCell` broke the bound. The assertion checks
that inference; it does not implement the trait. Replacing the cell with
`OnceLock` restored both clients. Swift used a non-frozen public struct
with library evolution enabled and a private mutable class for the cache.
The explicit closure type matters: passing the literal directly to the
tested Dispatch API produced a warning rather than an error. In both
languages, reading the limit once and capturing just the integer restored
concurrent execution even with the unsynchronized cache.

Swift's transfer rules and Rust's permission to share a reference are not
identical. The common lesson is where an incompatible private edit fails.
For [Vero's service](design/callback-edits.md#cache-a-setting-behind-a-read),
require an exported promise when an importer needs concurrent reads.
A serial library need not publish one. The cost is an explicit opt-in even
for a public wrapper whose fields are all integers. The benefit is that
changing a private cache cannot silently withdraw the guarantee.

### Cancel a queue submission

For the [print client](design/spool.md#cancel-a-pending-submission), Swift
6.4.4 used a noncopyable batch, an actor and task cancellation. C++23
(Apple Clang 21) used a unique pointer, a mutex and a stop token. Both
paused the worker at known points, requested cancellation, then released
it. No sleeps or assumptions about which thread would run first.

| Stop requested | Result | Where the original buffer ended up |
| --- | --- | --- |
| Before checking for stop, empty or full | Stopped | Returned to caller; queue unchanged |
| After checking, before claiming the slot | Unconfirmed | Queue |
| After claiming the slot, before confirmation | Unconfirmed | Queue |
| After recording confirmation | Accepted | Queue |
| No stop, queue already occupied | Full | Returned to caller; old entry untouched |

Both controls checked buffer addresses for 65,536-byte batches in debug and
optimized builds on macOS arm64. Swift rejected reading the consumed batch.
C++ permitted inspecting the moved-from unique pointer, which was empty.
Neither ownership model made a separate stop check atomic with admission.

These are one-slot models with a simulated acknowledgement, not tests of
transport delivery. The harness can inspect the queue even when the caller
cannot. The two unconfirmed runs demonstrate why replay is unsafe, not that
all unconfirmed submissions succeed.

### Can one audit lead to two writes?

In the [service](design/candidate.md), replace a call to `record` with a
request for an audit operation. The application supplies its implementation
in a handler. A handler can stop, or resume the suspended computation with
a result. The useful part is that a test can replace the audit implementation
without threading a parameter through every intervening function. The
question is which work it can repeat.

[Koka 3.2.9](https://github.com/koka-lang/koka/releases/tag/v3.2.9) and
[Effekt 0.89.0](https://github.com/effekt-lang/effekt/releases/tag/v0.89.0)
compiled separate middleware and client modules to JavaScript on macOS arm64.
Both rejected a client that omitted the required handler. In both, an
unrestricted handler produced these traces. Each row starts with one route
and one audit attempt. Preparation stands for post-audit work such as
materializing a body; response is a print, not a socket write.

| Handler edit | Remaining trace in both languages |
| --- | --- |
| Resume once | prepare, response |
| Report failure without resuming | failure |
| Resume twice around the whole send | prepare, response, prepare, response |
| Resume twice, but return the reply before writing | prepare, prepare, response |

Moving the write out protects that write, not everything inside the handler.
In Koka, changing the operation from `effect ctl` to `effect fun` produced a
warning but still ran the double resume. Declaring `linear effect fun`
rejected that handler and accepted a normal `fun` handler. This distinction
concerns the continuation, not how many times the application requests an
audit. The experiment does not compare all effect encodings or runtime cost.

For this service, the audit implementation needs to report failure, not
control the caller's next steps. Keep a direct result and let the server
own the write. If Vero adds replaceable effects, distinguish permission to
perform an operation from permission to repeat its caller. A list of effect
names alone does not answer the latter question.

### Distinguish cleanup from completion

Go evaluates a deferred call's arguments at registration. Vero's `defer`
uses the binding at exit. As with C++ destructors, changing the scope of
an owner can change the observable order of cleanup. Vero protects the
outgoing value, then runs defers and destruction in reverse registration
order. The [recursive scanner](../tests/fixtures/scan_cleanup/main.vro)
shows why replacing a final call with a jump can change the trace. Use a
loop when bounded stack use is part of the contract.

For resumable writes, a byte count must cover only the current offer.
A continuing, lossless buffered writer needs this invariant:

```text
bytes accepted downstream ++ bytes still pending = accepted prefix of the message
```

Draining old bytes doesn't accept them a second time. If a writer accepts
three bytes of `abcdef` and reports an error, the next offer starts at `d`.
Count bytes even for text: a partial write can split a UTF-8 scalar. A full
count with an error leaves no bytes to replay. Go's `bufio.Writer` can
retain a sticky error; retrying `Flush` need not make progress.

Consider a helper sending `aéb` that stops after two of its four bytes.
The caller must resume at the second byte of `é`. A retry from the start
would duplicate the accepted prefix.

- Go’s [`io.Writer`](https://pkg.go.dev/io#Writer) returns a count and an
  error together. Advance the slice by the count before testing the error.
  A short write requires an error.
- Rust’s [`Write::write`](https://doc.rust-lang.org/std/io/trait.Write.html#tymethod.write)
  reports either a count or an error. Advance a borrowed slice after each
  successful call. A short success can precede a failing call. `write_all`
  alone does not tell the caller how far it got.
- Vero’s [byte cursor](stdlib/io.md#exact-write-progress) handles short success
  and acceptance with an error. The [cross-module test](../tests/io.rs)
  interrupts every byte boundary, resumes without duplication and rejects
  replacing the source while the caller still needs the suffix.

This is the opposite of [retrying a Ledger batch](../examples/ledger/README.md#retry-a-batch):
Ledger restores the book, so replay the whole corrected batch. A writer
keeps its accepted prefix, so replay only the suffix.

Vero's ordinary [buffered writer](stdlib/io.md#writer) can discard an
unaccepted suffix on failed drain. Flushing, closing and requesting file
durability are distinct operations. As with Rust's append mode, opening a
file for append doesn't make a multi-write journal record atomic. See the
[journal tests](../tests/append_journal.rs).

### Count accepted connections through close

For the [candidate service](design/candidate.md#a-service-that-records-a-decision-before-writing),
count a socket from successful server accept through local disposal. Client
connects can succeed in the kernel backlog. Counting handlers instead misses
both dispatch refusal and the time between a handler returning and close.

On macOS arm64, Rust 1.100.1 and Go 1.27.5 loopback controls gave the same
observations. Each used one acceptor and two slots. The driver held both
workers just before close, after their responses had arrived.

| Change | Observation |
| --- | --- |
| Connect a third peer, then release one worker | The third connect succeeded. The server accepted it only after the first close. |
| Keep both gates shut until the 30-second deadline | The capacity wait ended without a third accept. Drain finished only after both gates opened and both sockets closed. |
| Inject refusal after the second accept | No second handler ran. The acceptor closed its socket and interrupted the first client's pending read before drain completed. |
| Inject audit failure | No response bytes. A later connection still succeeded. |
| Hold a recorded request past its five-second deadline | No response bytes, but the record stood. |
| Interrupt output after three of eight body bytes | One record, a short body, no automatic replay. |

The last two outcomes distinguish a successful decision from successful
delivery. A client that sees EOF cannot infer that retrying is harmless.
A service needing exactly-once application effects needs its own request
identity and recovery policy.

These controls used fixed HTTP/1.1 inputs and injected dispatch, audit and
output failures. They did not qualify a general HTTP parser, test an idle
listener's shutdown, measure throughput or execute the proposed Vero API.

### Read a file or walk a directory

Like Mojo, Vero distinguishes text `read` from `read_bytes`. Rust's
`fs::read` and Go's `os.ReadFile` return bytes. Vero validates UTF-8 on
the text path and preserves line endings. The distinction matters for
filenames too: not every OS name is valid UTF-8.

Rust's `ReadDir` yields owned entries. Go's `File.ReadDir(n)` can return
batches. Vero's `entries` lends a name for one visit; `entries_bytes`
preserves raw names. Both let a caller stop without allocating a listing.
The [directory cursor tests](../tests/dir_entries.rs) check resumption.

### Move a helper across a module boundary

Go packages collect ordinary files from a directory. In Rust, the module
tree can leave an undeclared file outside the build. Vero uses a directory
as a module, with separate rules for tests and target-qualified files.
Splitting a file preserves declaration identity when its imports follow it.

Zig can discover missing operations while specializing for a concrete
argument. Like Rust, Vero checks a generic body against its declared bounds.
`some Trait` lets the caller choose a type, `opaque Trait` lets the producer
choose one, and `dyn Trait` lets a caller dispatch at runtime. None cancels
a view's backing requirement. The [KV server](specimens/kv-server/README.md)
combines package boundaries, erased storage and scoped tasks.

### Reuse memory after concurrent work

Go channels make backpressure visible, but starting a goroutine doesn't
establish a lexical join. Vero checks captured loans before admission and
drains admitted tasks before their outer storage can be reused. Disjoint
regions can still make progress while a task is active.

CUDA separates submission, ordering and synchronization. Owning a C++ event
or dropping a ticket does not by itself prove that a device has stopped
accessing a buffer. Vero checks lane disjointness and barrier convergence
separately from completion. Compare the [physics table](specimens/physics-table/README.md)
with [GPU transpose](specimens/gpu-transpose/README.md). Matching a scalar
answer on one target does not establish safe storage reuse or identical
rounding under a different reduction order.

## Evidence limits

The original comparison ran 15 ports through 37 fixed and eight generated
CLI cases each on macOS arm64. They agreed on the recorded observations
for record lookup, input recovery, framed processing, policy refusal and
write progress. Those runs did not establish equivalent aliasing guarantees,
native allocation failure behavior, resource release on every exit or
relative performance. For current Vero evidence, use the
[qualification matrix](qualification.md#implementation-and-qualification) and
[cross-module tests](roadmap.md#language-design-review).
