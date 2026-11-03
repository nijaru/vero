# Swift records and streaming controls

This standalone Swift program implements `records FILE`, `query FILE KEY`,
`recover FILE`, and `pipeline CASE`. It uses Foundation only for JSON serialization;
parsing, framing, selection, storage, progress, and completion run in Swift.

```sh
comparisons/swift/build.sh /tmp/vero-swift
python3 comparisons/run.py --binary /tmp/vero-swift --generated
comparisons/swift/test.sh
printf 'a=old\n' >/tmp/vero-records
/tmp/vero-swift recover /tmp/vero-records
```

`build.sh` requires `swiftc`, uses Swift 6 mode with `-O` and warnings as errors,
and rejects output paths inside this project. No packages or experimental flags
are needed. `test.sh` builds focused controls and checks the unproved generic-copy
rejection with both `-Onone` and `-O`, then runs all 45 shared cases against both
CLI profiles. Build products are temporary, not placed beside sources. Missing
tools fail the scripts.

Verified 2026-11-03 UTC on macOS 26.7.2 arm64 with Apple Swift 6.4.2
(`swiftlang-6.4.2.1.9`, driver 1.168.6), Python 3.15.2:

- `comparisons/swift/test.sh`: focused controls pass in both profiles; each CLI
  profile passes 45/45 cases, including actual closed-stdout failure.
- `controls/UnprovedFanout.swift` rejects for missing Copyable proof in both profiles,
  even with a Copyable argument; the script checks the intended copy diagnostic.
- The changed focused controls and negative control pass Xcode `swift-format` 6.4.4 strict lint.
  Other sources retain their earlier formatting; this is not a new whole-source lint run.

Other Swift versions/platforms, native allocation failure, and performance are
not qualified. The conditional POSIX imports are not a Linux test result.

## Representation and ownership

`Records.swift` keeps a noncopyable index containing the original byte array and
integer offsets. Entry slices share Swift's COW array. Recovery consumes the
index after the first value has been serialized, then mutates the recovered array
and reparses. It does not clone the input to implement recovery. An escaped entry
would retain storage and could force a COW copy on later mutation: the type does
not statically prevent that escape.

`Frames.swift` separates the source, single-slot pool, noncopyable `Lease` and
`Frame`, and read-only view. Lease destruction returns the actual scratch object.
The returning predicate filter discards each rejected frame before retrying and
returns the selected frame unchanged. `processItem` borrows it. A view retains
its backing object through ARC and checks checkout/generation on access. This is
runtime invalidation, not a borrow checker; classes are not static lifetimes.
There are no dangling-pointer probes or hidden frame-payload clones. Selected
rows explicitly copy payload bytes in `ByteView.ownedCopy()`.

`Bounded<T: ~Copyable>` uses ARC-linked nodes so the same generic insertion API
can store rows or accept/refuse a noncopyable lease. Refusal transfers the actual
`T`. The row limit is a policy limit, not a recoverable allocator or exact native
memory bound. Nodes, arrays, ARC, and serialization allocate. The four-byte scratch
and two-byte logical output buffer do not bound total native allocation.

`Processing.swift` uses a generic predicate, an extracted borrowing item helper,
and a named accounting method captured as a closure. Rejected frames never reach
accounting; refused rows reach only the before phase. No signature adapter or
payload copy is needed to extract the helper.

`Output.swift` distinguishes accepted input from errors in `Progress`. Draining
accumulates earlier short successes plus a same-call error prefix, removes only
that prefix, and never counts old pending bytes as acceptance of new input.
A noncopyable completion result holds the actual live output on failure.
`withOutput` destroys a resource-bearing success if completion fails and never
flushes on body failure. ARC can shorten reference lifetimes after their last use;
the lifetime control uses `withExtendedLifetime` while observing the held output,
not an assumption that lexical scope keeps classes alive. `Buffered` and writers
remain reference types: the noncopyable handle does not prevent caller-retained
aliases or supply exclusive sink ownership.

## Reload and retained snapshots

`reloadControls` keeps two value slices from an 8192-byte document, rejects a malformed
replacement before publication, then installs a new document while both old slices
remain usable. Nested live-buffer comparisons verify that the slices initially share
the recovered old input's backing. Mutation and reparsing of that input leave the
cached values unchanged through COW. Releasing one cache leaves the other usable;
clearing both leaves the new document intact.

The two slices contain seven selected bytes but can retain the full old backing.
They do not retain the old index's span array. This control does not observe the
array storage's destruction, allocator calls, resident/peak memory or exact ARC release
timing. The [comparative review](../contracts.md#native-reloadcache-controls)
owns the design conclusions and the parser's rejected-input recovery gap.

Generic composition controls separately borrow a noncopyable Lease for two reads
and fork a shared snapshot between admission and a deferred reader. Both acceptance
and policy refusal preserve the reader; refusal carries the actual snapshot object.
After cache/refusal release, the reader still works twice. Explicitly releasing
its final owner ends the Weak-observed snapshot object lifetime, not a measured
backing-allocation lifetime.

Ordinary `T` requires Copyable and permits implicit copying; explicitly consuming
that same T requires `copy item` at the fork. Explicit owned captures avoid conflating
this result with a change to capture defaults. The
[acquisition comparison](../contracts.md#snapshot-acquisition-through-helpers-and-captures)
owns the cross-language interpretation, including what the resource-capable
`T: ~Copyable` control rejects.

## Focused controls and language observations

`Tests.swift` checks actual refused scratch identity/reuse, unavailable checkout,
and stale-generation rejection with all storage still alive. It also covers
combined short-success/error progress, zero-progress termination, failed drain
accepting zero new input and retrying the exact suffix, live completion ownership,
success destruction, and no flush on body failure. These protect intermediate
state and resource lifetimes beyond the shared final JSON observations.

Swift's noncopyable generics compose usefully across refusal and completion,
without experimental lifetime features. They do not by themselves express a
source-dependent lending family. An ARC-backed, generation-checked view is a
practical alternative with different costs and guarantees. COW makes retaining a
slice easy but changes the cost of later recovery/mutation; Vero's retained-owner
contract should make that distinction clear rather than treating every read-only
view as equivalent. No result here executes Vero's intended pipeline or proves
Vero safety, allocation bounds, or performance superiority.
