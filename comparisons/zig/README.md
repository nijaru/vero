# Zig records and streaming pipeline

A retained-input record index and a reusable-buffer pipeline implementing the
[shared CLI and fixtures](../README.md). Requires Zig 0.17.0 and a POSIX host with
libc; no packages or generated sources.

From the repository root:

```sh
out=$(mktemp -d)
sh comparisons/zig/build.sh "$out/records"
printf 'a=old\n' > "$out/input"
"$out/records" records "$out/input"
"$out/records" query "$out/input" a
"$out/records" recover "$out/input"
printf '\002\001\012\002\000\003\002\001\024' | "$out/records" pipeline success

zig fmt --check comparisons/zig/*.zig
for opt in Debug ReleaseSafe; do
    zig test comparisons/zig/tests.zig -O "$opt" -lc \
        --cache-dir "$out/zig-cache" --global-cache-dir "$out/zig-global-cache" \
        -femit-bin="$out/tests-$opt"
done
python3 comparisons/run.py --binary "$out/records" --generated
```

The build script accepts one absolute executable destination;
it puts the executable and both compiler caches in that directory. It uses
`ReleaseSafe`: optimization with runtime safety checks, not a benchmark setting.
`-lc` supplies hosted POSIX descriptor I/O through the installed `std.c` bindings.
Reads request at most 1 MiB plus one sentinel, retry interruptions, and retain one
allocation. Output writes loop over partial acceptance; no userspace output buffer
remains to flush. This is not a filesystem durability guarantee.

## Structure and ownership

- `records.zig` owns input and an offset vector; entries and first-match lookup
  return slices into that input. `intoBytes` frees only the offsets and transfers
  the original allocation for recovery and reparsing. The CLI retains the full
  1 MiB + 1 allocation even for short files.
- `source.zig` implements the four-byte pool, ticket-checked leases, length-prefix
  source, extracted decode helper, and generic **item-returning** `nextSelected`.
  It releases rejected/error frames and transfers selected frames to the caller.
- `processing.zig` splits processor state, forwards through a named generic wrapper,
  invokes a nominal accounting callback twice, and checksums the borrowed payload
  afterward. `store.zig` explicitly allocates each owned row payload and provides
  `Bounded(T)` for both rows and borrowed leases. Refusal returns the actual `T`;
  container cleanup structurally requires `T.deinit`, unlike compiler-owned generic Drop.
- `writer.zig` uses tagged progress, including `Err.accepted`, suffix-preserving
  drain, and live failed-completion owners. Its structural sink protocol includes
  `deinit`; discard destroys the sink without flushing. Completion destroys a held
  success on failure and transfers it on success. The memory sink borrows a live
  capture, so the driver can observe emitted prefixes even after body failure.
- `drivers.zig` serializes observations; `main.zig` and `host.zig` adapt the CLI.
  JSON snapshots allocate, but frame processing makes no hidden payload copies.
  Besides reading a packet into scratch, the explicit owned row is the only
  application payload copy.

## Guarantees and comparison witnesses

Zig does not enforce affine ownership or borrowed lifetimes here. `defer`,
`errdefer`, invalidation, and caller discipline implement transfers. Copying an
owning struct can still cause double cleanup. A pool must not move or die while a
lease needs it. Tickets check lease operations, not previously returned raw slices;
`const` is not a transitive borrowing capability.

The live-alias test holds a slice, releases its lease, reuses the same scratch,
and observes 9 through the old slice after writing 7 initially. The backing array
stays alive throughout: this is a protocol alias, not a dangling-pointer probe.
Vero's retained-view restriction would prevent that overlap; these runtime checks
are not an equivalent static guarantee.

The second-source test returns an accepted borrowed item through the generic filter
while rejected items are destroyed. The production path also exercises extracted
helpers, a generic forwarding wrapper, a scalar threshold snapshot, and repeated
named accounting. Zig specializes these structural generics per instantiation; it
does not establish Vero's abstract, check-once lender/rejection-recovery proof.
These witnesses argue for qualifying that proof through the whole forwarding path,
not replacing it with a scoped consumer or hidden copy.

Tagged unions naturally preserve refused owners and progress where builtin error
sets cannot carry them. This supports keeping Vero's refusal/progress payloads
ordinary library values. Conversely, Zig needs explicit sink destruction and a
`body.destroy` hook to protect held success across completion: convenient propagation
alone is not sufficient cleanup. Policy refusal and allocator refusal stay distinct.

## Verified results

On Darwin arm64 with Zig **0.17.0** and Python **3.15.0**:

- Shared runner: **45/45**, including 26 records, 11 pipeline and eight generated-input cases, in ReleaseSafe and Debug.
- Focused tests: **7/7** in ReleaseSafe and Debug, with allocator leak checking and
  `checkAllAllocationFailures` for record recovery and successful/refused processing.
- `zig fmt --check comparisons/zig/*.zig`: passed.

Focused checks also cover resource identity, accepted borrowed-lease storage,
detachment, emitted-prefix preservation on later body failure, combined short-write
and error progress, zero progress, allocating-sink disposal, and success-guard
lifetime. Allocator failures use Zig's test allocator, not simulated policy refusal
and not native platform OOM qualification. Other platforms and Zig versions are
unqualified. These results establish application behavior, not Vero compiler support,
static lifetime equivalence, performance, or a soundness proof.
