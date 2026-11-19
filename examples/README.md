# Runnable examples

These sources target the **current compiler**, which is partway through the
[value/reference redesign](../docs/core-design.md). They use owning parameters and
explicit reference types and ordinary Copy-or-transfer matching. The
[language reference](../docs/language.md) owns the remaining migration gaps;
these programs target current APIs, not still-unimplemented design facilities.

## Start small

Each program is standalone. From the repository root:

```sh
cargo run --locked -- check examples/basics/hello.vro
cargo run --locked -- run examples/basics/hello.vro
cargo run --locked -- fmt examples/basics/hello.vro --check
```

Native execution needs the [build toolchain](../README.md#build-and-run).
Replace `hello.vro` with another file to run it.

| Program | What to follow | Expected output lines |
|---|---|---|
| [hello.vro](basics/hello.vro) | Printing, output errors and successful process exit | `Hello, Vero!` |
| [functions.vro](basics/functions.vro) | Function arguments/results, `var`, arithmetic and `while` | `42`, `0`, `1`, `2` |
| [callbacks.vro](basics/callbacks.vro) | A specialized generic function value, an indirect helper call and an owning list factory | `42` |
| [borrowed_callbacks.vro](basics/borrowed_callbacks.vro) | One comparator reused for borrowed rows with independent backing-data scopes | `1`, `0` |
| [sort.vro](basics/sort.vro) | Stable sort of affine rows; retry after a comparison refuses, then search the sorted result | `4`, `0`, `2`, `11`, `12`, `30`, `40` |
| [search.vro](basics/search.vro) | Generic shared-slice lower-bound search with native int indexes and a borrowed comparator | `0`, `0`, `2`, `3`, `4`, `0`, `-1` |
| [retry.vro](basics/retry.vro) | Select an admission policy at runtime; edit and retry the original refused row | `4`, `5` |
| [collections.vro](basics/collections.vro) | A typed list, indexed reads, shared borrowing and ownership transfer | `30`, `2`, `60`, `3` |
| [borrowing.vro](basics/borrowing.vro) | A borrowed record with inferred helper origins; consuming metadata does not copy the bytes | `AB`, `AB` |
| [generics.vro](basics/generics.vro) | One borrowed-record API for different types; select a type without repeating origin arguments | `42`, `65` |
| [errors.vro](basics/errors.vro) | A domain error, `Result`, propagation with `?` and explicit handling | `11`, `division by zero` |

Every output line ends with LF. All programs handle their sample inputs and
exit zero with no stderr. Output failures propagate `IoError` instead.

In `collections.vro`, `total(&values)` borrows the list, so the caller can still
use it. `append(values)` transfers ownership and returns the grown list; the old
`values` binding cannot be used afterward. Lengths and indexes use native int.
In `borrowing.vro`, the record declares that its view depends on external data,
but its ordinary helper signatures need no origin arguments. `view` borrows the
metadata; `into_view` consumes it. Neither duplicates or takes ownership of the
backing bytes, which remain owned by `main`.
In `generics.vro`, `Borrowed[T]` infers the data origin without inferring T in the
function header. `as_ref[I64]` selects only the type; its named result relationship
lets the reference survive the local metadata. The second call infers both type and
origin. Neither helper needs Copy on T or duplicates the referent.
In `borrowed_callbacks.vro`, the pointer captures neither a row nor its backing
buffer. Each call borrows its two rows independently; the same comparator works
with buffers in separate scopes. This does not require a generic Slice or a
closure environment.
In `sort.vro`, one exchange completes before the comparator returns key `4`
as its refusal. The caller checks the retained permutation, retries it, then
searches for keys `1` and `2`. The final four lines are the actual token drops
in stable sorted order. The example uses a plain function pointer with a concrete
error type, not a capturing or generic-error comparator.

In `search.vro`, the caller lends its list to the reusable
[search module](basics/search_algorithm.vro). The comparator borrows each element
and key; neither generic type needs Copy, and the key need not be Sized.
The [native search fixture](../tests/fixtures/shared_search/main.vro) also uses
that module with affine rows containing borrowed keys and observes their cleanup.
In `retry.vro`, the [generic admission helper](basics/retry_policy.vro) owns the
row while the policy only inspects it. Failure returns that same row, so the caller
can edit its key and try again. The list eventually owns both rows; the printed
keys come from their destructors. This split is useful when policy only needs to
inspect the item. A callback that consumes or replaces the item needs a different
contract.

In `errors.vro`, the domain failure is handled by `report`; only a printing
failure propagates from `main`. This is not an implicit error conversion.

The entry tests build these actual files and compare stdout, stderr and exit
status in both profiles. The [ownership walkthrough](../docs/learn.md) explains
the acquisition rules in more detail.

## Borrowed resources and owned recovery

[resources/main.vro](resources/main.vro) combines a public generic
[single-slot pool and lease](resources/pool.vro) with a
[bounded append request](resources/buffer.vro):

```sh
cargo run --locked -- check examples/resources/main.vro
cargo run --locked -- run examples/resources/main.vro
```

It prints `refused`, `AB`, `ABC`, `ABCD`, `ABCD` on separate lines and exits zero.
A refused request returns the actual lease; retry appends AB without checking out a
replacement. Scope cleanup returns it to the pool, so the next checkout appends C
to the same buffer. Consuming detach returns its borrowed descriptor beyond the
pool's metadata scope. Appending D uses that descriptor; the final line comes from
the original backing owner after all retainers end.

The request limit is application policy, not allocator-failure injection. Bytes
allocation remains fatal on refusal; printing failures propagate IoError and may
follow partial output. Pool reuse does not release its borrow of the backing buffer.
The resource tests build these actual sources, exercise imported helper forwarding
and repeated invocation, and reject moved leases, readonly mutation, detachment
with a live getter, and reuse while a refused owner or pool still retains borrowing.

This is a finite resource protocol. It does not qualify mutable iteration, general
lending, fallible List growth, or the design-only pipeline.

### Checked-out buffers in a collection

[resources/leases.vro](resources/leases.vro) moves two Bytes owners into separate
pools, collects their leases in a `List[pool.Lease[Bytes]]`, and forwards the list
through a helper:

```sh
cargo run --locked -- check examples/resources/leases.vro
cargo run --locked -- run examples/resources/leases.vro
```

It prints `A`, `A`, `B` on separate lines and exits zero. The first line reads
through a short getter. Collection cleanup returns each buffer to its original
pool; the last two lines check those buffers out again. A live getter still
prevents consuming the collection, and a pool remains borrowed while its lease
is in the collection. Tests also use owned payloads with Drop hooks: returning
them to their pools does not destroy them early or run their hooks twice.

These pools own their buffers. For pools that borrow buffers stored elsewhere,
use the next example.

### Leases of exclusive borrowed buffers

[resources/borrowed_leases.vro](resources/borrowed_leases.vro) keeps both Bytes
owners outside their pools, forwards a `List[pool.Lease[&mut Bytes]]`, and disposes
it through a generic `List[T] -> void` helper:

```sh
cargo run --locked -- check examples/resources/borrowed_leases.vro
cargo run --locked -- run examples/resources/borrowed_leases.vro
```

It prints `A`, `A`, `B`, `AC`, `BD` on separate lines and exits zero. Generic
disposal runs the leases' cleanup, returning their borrowed descriptors; both pools
can check out their buffers again. The pools still retain the backing loans, so
only after the pools end can the original buffers grow. A live getter still
prevents consuming the collection. This concrete route does not qualify general
nested resource recovery; ordinary checked List indexing has its own access rules.

### Leases of shared buffer views

[resources/views.vro](resources/views.vro) keeps two buffers outside their pools.
Each pool holds a shared ByteView; a `List[pool.Lease[ByteView]]` forwards their
leases through an ordinary helper:

```sh
cargo run --locked -- check examples/resources/views.vro
cargo run --locked -- run examples/resources/views.vro
```

It prints `A`, `A`, `B`, `A`, `AC`, `BD` on separate lines and exits zero.
Collection cleanup returns the actual views to their pools for another checkout.
Copying a ByteView through `*forwarded[0].get()` copies only the shared descriptor,
not a lease or buffer. That copy remains valid after both the collection and pools
end. Only after its last use can the original buffers grow.

Shared borrowing is not a promise of independent storage: a retained pool, copied
view, or observing payload destructor still protects its backing data. Tests also
forward leases of non-Copy payloads containing shared views; their observing Drop
hooks run once, when the pools end, not when the lease collection ends.
Unlike Exclusive descriptors in the preceding example, a copied shared view may
remain usable after its carriers end.

### Borrowed writers in a collection

[resources/batch.vro](resources/batch.vro) stores two
[Line writers](resources/line.vro) in an ordinary concrete List and forwards it
through concrete helpers:

```sh
cargo run --locked -- check examples/resources/batch.vro
cargo run --locked -- run examples/resources/batch.vro
```

It prints `A`, `A`, `B`, `A`, `C` on separate lines. Each writer borrows
its actual backing Bytes. Explicit `finish` and Drop share an idempotent newline
operation: the first writer is already finished, and collection cleanup finishes
the second. Both original buffers are available after the collection ends.
`lines[0].get()` reads through a short getter. Shared access to the List still
cannot call `finish`; indexing no longer imposes a separate read-only-element rule.

This qualifies terminal borrowing hooks with borrow-free Exclusive referents,
not every resource type. The shared-view example also permits Shared-only borrowing
inside those referents. Nested descriptor lists can also forward through concrete
helpers. The exclusive borrowed-buffer example qualifies its concrete pool
publication route, not unknown owned referent contents. Mutable iteration, allocator recovery, and fallible
completion remain outside this example. The tests also compose this Line with an outer counting
guard: both hooks run, each newline
is written once, and both original buffers become reusable. Other cases exercise
post-hook variant swaps, nested lists, whole opaque owners, retained independent
views, and temporary-backed cleanup.

## Records parser and queries

records/main.vro reads a bounded file, transfers input to the parser, and prints the
count and borrowed keys. records/query.vro looks up a key and prints its value. Both
use records/rows.vro (owned input and offsets) and records/report.vro (parse failures).
They are the CPU qualification workload; [conformance](../docs/conformance.md) owns
which exact revisions/routes were run.

```sh
cargo run --locked -- check examples/records/main.vro
cargo run --locked -- build examples/records/main.vro -o target/records
target/records examples/records/input.txt
cargo run --locked -- run examples/records/main.vro -- examples/records/input.txt
cargo run --locked -- run examples/records/query.vro -- examples/records/input.txt mode
```

The query prints cpu followed by LF. Lookup compares exact case-sensitive bytes and
returns the first matching record on duplicate keys. A found empty value prints LF
and exits zero. A missing key prints nothing and exits 3.

## Input and results

Each record is key=value terminated by LF. Keys contain nonempty ASCII letters,
digits, or underscores; values contain printable ASCII and may be empty or contain
additional equals signs. Empty input is valid; blank records and CRLF are not.
Input is at most 1 MiB. Argument indexes/read limits, lengths, and offsets use
native int; print_int prints them without conversion to I64.

main.vro prints count and one key per line, then exits zero. Both commands report
malformed input with reason and zero-based byte offset, then exit 2:

- invalid key/value byte or empty key: invalid byte at OFFSET;
- LF without an equals sign: missing equals at RECORD_START;
- unfinished final record: missing newline at INPUT_LENGTH.

Argument, file, and output failures propagate IoError; entry reporting names its
variant on stderr and exits 1. Output success includes flushing, not atomicity;
retrying a failed print from the beginning may duplicate previously emitted bytes.

## Follow the ownership through the program

1. `read_file` returns owned Bytes; `rows.parse` receives that owner.
2. A successful Index retains the input and offsets. Inspectors borrow it rather
   than duplicate the file buffer.
3. `entry` and `find` return descriptors into retained input. The query's search
   key is an input to comparison, not an owner retained by the result.
4. `into_bytes` transfers the retained input back out. Views must stop being used
   before recovery, editing, and re-parsing can occur.
5. Typed parse failures and IoError propagate or report as described above; success
   output is not a guarantee that an error path emitted nothing.

For the basic acquisition rules, start with the [ownership walkthrough](../docs/learn.md)
and [current reference](../docs/language.md#types-and-access). The runnable examples
and their tests retain the exact output/error contract; this walkthrough adds no
new API or capability claim.

## Index access and ownership

Index keeps private input/offset storage. count returns the record count; entry(row)
returns borrowed key/value views and traps on an invalid row. find(key) returns
Lookup.Found(entry) or Lookup.Missing and borrows from the index, not the search key.
into_bytes consumes the index and recovers its input; callers may edit/re-parse only
after dependent views cease to be used.

Entry[T] and its generic construction preserve both values' borrowed dependencies.
Lookup[T] is a local enum, not a builtin. tests/semantics/records.rs composes stored entries,
lookup with a temporary key, input recovery, and re-parsing. It compares independent
grammar/lookup expectations and distinguishes current staging friction from genuine
lifetime/ownership failures. New [design witnesses](../docs/design-witnesses.md) extend
qualification requirements but do not claim those new semantics already execute.
