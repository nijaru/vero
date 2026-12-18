# Count the same service twice

The [warning counter](collection.md) groups by exact spelling. One deployment
uses ASCII service identifiers but producers disagree about capitalization.
It wants `API`, `db`, `api` to print `API 2` then `db 1`. Keep the first
spelling and position. Other deployments still need three distinct rows.

## One decision at construction

```text
import std.io.stdin
import warnings.service_name
import tally.{Counts, record, print_rows}

fn main() {
    var counts = Counts()
    for line? in stdin().lines() {
        if let Some(name) = service_name(line)? {
            record(mut counts, name)?
        }
    }
    print_rows(counts)?
}
```

For the second deployment change one line:

```text
var counts = Counts(identity: .AsciiInsensitive)
```

`service_name(line: Str) -> Result[Str?, ParseError] from(line)` returns
a view into the line, `None` for other records and
an error for a malformed warning. `record` must finish with that view
before the next read. The cursor owns the reusable line storage. Saving
`name` across iterations must fail at the loop header, where the next
read can invalidate it. Copy just the name if it needs to survive.
`print_rows` walks first appearances without sorting.
As in the [single winner](candidate.md#when-the-caller-wants-the-buffers),
there is no output until scanning succeeds. Direct `?` reports failures.

To pause after a match, name the [cursor](iteration.md#from-a-file-filter-to-a-compressed-stream)
and call `next(mut input)?` directly. The parser and table don't change.

## Only specify a budget when there is one

Both configurations start empty and grow on demand. There is no implicit
4,096-name cutoff. Growth can fail. Choose each control independently:

| Requirement | Change |
| --- | --- |
| Reject a 4,097th distinct name | `Counts(limit: 4096)` |
| Apply that rule to folded names | `Counts(identity: .AsciiInsensitive, limit: 4096)` |
| Expect about 4,096 names but accept more | After construction, `reserve(mut counts, capacity: 4096)?` |
| Reject lines over 65,536 bytes | `for line? in stdin().lines(limit: 65536)` |

The [bounded workload](collection.md#start-with-the-caller) uses the first
and last controls together. A name limit counts distinct entries, not
bytes. Zero accepts no new names. It does not preallocate anything.
`Counts` keeps entries in first-seen order and indexes them by key. A
rehash may change the index, never the order. A failed insertion must
leave neither a row without an index entry nor an entry without a row.
The counter uses the map's insertion-order traversal, never its
bucket order.

Reservation covers both rows and the index and can fail now, which is why
it is a separate operation. It doesn't prepay the cost of copying strings,
change the name limit or prevent later growth. Reserving more than a limit
doesn't authorize another name. Neither option sets a line length.

## Give one rule to the whole table

The counter owns its configuration. A caller can't replace the index
or change its identity rule after inserting a name. Both modes use
the same [replacement operation](collection.md#a-compute-a-replacement-then-write-it)
for a small, copyable count.

```text
// tally
import std.map.{Map, TextIdentity, set_copy}
import std.memory.StorageError
import std.io.{write_line, IoError}

pub struct Counts(identity: TextIdentity = .Exact, limit: UInt? = None) {
    data: Map[Text, Int] = Map(identity: identity),
    limit: UInt? = limit
}

pub enum Problem { TooManyNames, Overflow, Storage(StorageError) }

pub fn record(mut counts: Counts, name: Str) -> Result[Unit, Problem] {
    if let Some(n) = counts.data.get_copy(name) {
        if let Some(next) = n.checked_add(1) {
            return set_copy(mut counts.data, name, next).map_error(.Storage)
        }
        return Err(.Overflow)
    }
    if let Some(limit) = counts.limit {
        if counts.data.len() == limit { return Err(.TooManyNames) }
    }
    set_copy(mut counts.data, name, 1).map_error(.Storage)
}

pub fn print_rows(counts: Counts) -> Result[Unit, IoError] {
    for row in counts.data {
        write_line(f"{row.key} {row.value}")?
    }
    Ok(())
}
```

`set_copy` updates an existing value without replacing its key. Only a
miss needs an owned copy of the name. The result covers both paths.
Refusal leaves every row unchanged. A hit can search twice but must not
allocate a key. Check for a hit before enforcing the name limit. An
overflow never becomes a missing entry.

A `Str` query and an owned `Text` key both supply UTF-8 bytes. Exact tables
use them unchanged. The other table maps ASCII `A` through `Z` to their
lowercase bytes **while reading**, including during rehash. All other
bytes are unchanged. `É` and `é` stay distinct. This isn't locale-aware
matching or Unicode normalization. Store the original spelling once.

Feed the same byte rule into hashing and equality. Equal keys must hash
alike under the table's seed. Equal hashes do not establish equality.
A collision still needs a comparison. The rule is immutable for the life
of the table. Switching an existing table requires rebuilding and deciding
how to merge counts, handle overflow and choose spelling. An exact table
cannot recover distinctions already discarded by a folded one.

### One lookup contract for names and order IDs

The [booking desk](booking-service.md#give-a-request-an-identity) uses
the same two operations with integer keys. Their declarations in
`std.map` are:

```text
fn get_copy[K: Key, V: Copy](self: Map[K, V], query: K.Query) -> V? from(value self)
fn set_copy[K: Key, V: Copy](mut self: Map[K, V] from(value item), query: K.Query, item: V)
    -> Result[Unit, StorageError]
```

The standard library supplies `Key` for integers and owned text.
It guarantees a stable key, agreement between hashing and equality,
and a checked way to make an independent key on a miss. Declaring
two type members alone cannot establish these laws. User code can
project a domain key to one of these representations, as in the
[tenant table](#an-external-naming-rule-for-tenant-reports); arbitrary
user-defined key implementations aren't part of this baseline.

The map fixes `K` and `V` before the query is checked. The key's
[associated types](candidate.md#types-chosen-by-a-conformance)
fix both the lookup type and the optional constructor input
`identity: K.Identity? = None`. Omission selects exact identity.
For `Text`, the types are `Str` and `TextIdentity`; for `Int`, they
are `Int` and `Unit`. Passing `.AsciiInsensitive` to an integer map
is a type error, not an ignored setting. An identity rule is immutable
and independent of caller storage.

Neither operation retains the query. On a miss the map builds an
independent key before publishing a new entry. A copied value can
still carry dependencies: the [value source](candidate.md#which-loans-survive-a-call) on
`set_copy` permits those in the stored item, and `get_copy` can return
them without borrowing a slot. An unchanged map on refusal doesn't
mean the checker releases the proposed value's backing. For a
`Map[Text, Str]`, even a failed insertion can keep a document live
[while the map is used](retention.md#what-an-importer-can-rely-on).
Use owned labels if documents must be released independently.

Replacing an existing value keeps its position. Remove and reinsert to put it last.
Iteration lends the key and value until their last use and excludes a
structural change while either is live. A copyable count is safe to save.
`len()` counts entries as `UInt`; reaching the configured limit doesn't
prevent updating one of them.

## When a write survives failure

Now each service owns a histogram as well as a count. Updating a live
service must increment the count **before** auditing the new total.
A failed audit must not undo the increment. Don't copy a histogram or
teach the application how a table lends its storage.

```text
// monitoring
import catalog.{Catalog, edit}
import stats.{Stats, Problem, increment, audit}

fn bump(mut stats: Stats) -> Result[Unit, Problem] {
    increment(mut stats.total)?
    audit(stats.total)
}

pub fn update(mut services: Catalog[Stats], name: Str) -> Result[Bool, Problem] {
    edit(mut services, name, bump)
}
```

`increment` checks overflow before writing. `audit` returns an independent
diagnostic with the attempted total. `Ok(false)` means no service was
present. `Ok(true)` means both operations completed. An overflow error
leaves the old count. An audit error leaves the new one. A caller must
not retry the whole update merely because it received an error.

The [ordinary counter](#give-one-rule-to-the-whole-table) computes a
replacement before committing. It promises unchanged rows on failure.
That remains the simpler contract for a copyable count. The monitoring
operation has a different promise, not a faster spelling of `record`.

### Cross the catalog boundary

```text
// catalog
import std.map.{Map, visit}

pub struct Catalog[V] { data: Map[Text, V] }

pub fn edit[V, E](mut catalog: Catalog[V], key: Str, mut apply: fn(mut V) -> Result[Unit, E])
    -> Result[Bool, E] {
    visit(mut catalog.data, key, mut apply)
}
```

```text
fn visit[K: Key, V, E](mut self: Map[K, V], key: K.Query, mut apply: fn(mut V) -> Result[Unit, E])
    -> Result[Bool, E]
```

The callback may update the histogram, but it can't store a borrowed
label from its captures in the entry. Neither `visit` nor `edit` declares
that dependency. Instead, the callback can make an independent
copy with `text(label)?` and move it into the entry if its error
contract covers storage failure.

The library looks up the key once. On a miss it returns `Ok(false)`
without entering the body. On a hit it calls the body once, then releases
access before returning success or the body's error. No insertion or
retry. The catalog forwards a named callback with `mut` because its
environment may change. The caller passes the plain function `bump`
without a marker. The map and catalog need no knowledge of `Stats`.

### Trace a failed update without retrying it

Add tracing in a separate module. Give it observations, not the callback
or the catalog. Here are the replacements in monitoring, with the
original operations and imports still in scope:

```text
import trace.{observed, attempted}

fn traced_bump(mut stats: Stats) -> Result[Unit, Problem] {
    let outcome = bump(mut stats)
    observed(stats.total)
    outcome
}

pub fn traced_update(mut services: Catalog[Stats], name: Str) -> Result[Bool, Problem] {
    let outcome = edit(mut services, name, traced_bump)
    attempted()
    outcome
}
```

Both trace operations are infallible. Putting `?` on either saved call
would skip the following observation on failure. The inner one must see
the live entry; the outer one must run even on a miss. Neither needs a
cleanup stack. The provider ends the child access after `traced_bump`
returns and before returning from `visit`. Mark that boundary as
`release` in the trace, not as a manual unlock in application code.

Start at 6:

| Path | Trace in order | Next lookup |
| --- | --- | --- |
| Absent | attempt | Absent |
| Hit, audit succeeds | audit 7, total 7, release, attempt | 7 |
| Hit, audit fails | audit 7, total 7, release, attempt | 7 |

On failure the owned error must survive all three cleanups. No error
may borrow the entry. The caller can use the table again, even to grow
it, before inspecting the saved error. That would be invalid if the error
could still refer to a displaced value.

### What must fail

- Capture `services` to insert another row inside the visit. Reject the
  capture: **The catalog is already lent to `edit`. Insert after it
  returns.** Spare capacity doesn't make overlapping access legal.
- Save a view of the entry in an outer variable or return it inside
  `Err`. Reject the assignment or error construction. `E` is fixed by
  the caller, not chosen afresh for each entry loan. Copy the scalar or
  transfer an independent diagnostic instead.
- Replace the catalog with an enabled-or-disabled slot. The same callback
  works. An unconditional slot can instead return `Result[Unit, E]`.
  Changing it to optional access breaks a wrapper forwarding that result:
  **Expected completion, found a presence flag. Handle absence.** Neither
  signature proves that the provider actually called the body.

The [reference controls](../comparisons.md#does-an-entry-error-undo-a-write)
caught a provider that incremented twice. A one-shot callable rejected
that edit but still admitted a provider that returned success without
calling it. Exactly once on a hit is a **library obligation**, not a
property inferred from a callback type.

For [the second safety gate](../design-witnesses.md#gate-2-early-exit-through-a-yielded-map-entry),
keep this scoped operation. A mandatory projection needs a separate
test of its all-path yield guarantee. This example doesn't justify
adding a second way to lend a value, a new callback mode or a general
`defer` syntax. A program requiring compiler proof that every successful
path yielded exactly once is outside this choice.

## What belongs in a generic interface?

The [first-result scan](first-success.md) can accept a different callback
on every call. A table cannot switch identity rules between insertion and
lookup. Don't ask each caller for two callbacks, and don't change `Text`
equality everywhere to satisfy one report. Even a perfectly typed pair of
hash and comparison functions can disagree.

| Edit | Consequence |
| --- | --- |
| Lowercase every incoming name into owned text | Can allocate on a hit and loses the display spelling unless stored separately. |
| Fold only in lookup | A stored `API` can be in a different bucket from the query `api`. Apply the rule on both paths. |
| Pass `name` to an exact table elsewhere | Still compares exactly. No global change to strings. |
| Merge two tables by copying their buckets | Invalid assumption even with matching key types. Reinsert under the destination rule and explicitly resolve duplicates. |
| Retain a row across `record(mut counts, name)` | Reject the mutation if the row is used later. Copy what must survive. The independent input line need not stay live. |

A named argument suffices for these two text policies. It doesn't give
every generic function a new bound, or make callers spell a policy type.
The tradeoff is that `Map[Text, Int]` alone doesn't promise exact matching.
An API that requires exact matching must own that choice, as the counter
owns its construction, or expose a narrower type. Don't infer it from the
key type.

The [reference implementation](../comparisons.md#can-a-borrowed-query-preserve-first-spelling)
checks the storage and identity rules. It does not settle whether a second
lookup is worth avoiding or how to specialize a general map.

## An external naming rule for tenant reports

A hosted deployment now receives warnings from several tenants. Its
gateway sometimes appends `.svc` to a service name. For tenant 7, count
`api.svc` and `api` together. Tenant 8's `api` must never join that row.
Keep the first submitted spelling, not the shortened one. Other reports
still use `Counts()`.

```text
import gateway.names
import hosted.{Services, record, print_rows}

fn main() {
    var counts = Services(names())
    record(mut counts, 7, "api.svc")?
    record(mut counts, 8, "api")?
    record(mut counts, 7, "api")?
    print_rows(counts)?
}
```

Print `7 api.svc 2` then `8 api 1`. The input deployment chooses its
policy once. It never supplies a seed, a comparator or an owned key on
each lookup. The hosted table, **not the extension**, supplies the tenant
part of the key. No spelling rule gets to weaken that boundary.

### Give the provider less power

An interface with `equal(a, b)` and `hash(a, seed)` would let the gateway
strip the suffix in comparisons but forget it in hashing. Both methods
would type-check. Instead, use the [same static rule](candidate.md#when-a-generic-needs-a-trait) with
a single operation that returns the bytes to compare:

```text
// hosted
pub trait ServiceNames {
    fn stem(self: Self, name: Str) -> Str from(name)
}
```

```text
// gateway
import hosted.ServiceNames
import spelling.strip_nonempty_suffix

pub struct Gateway: ServiceNames { suffix: Text }

pub fn stem(self: Gateway, name: Str) -> Str from(name) {
    strip_nonempty_suffix(name, self.suffix)
}
```

Here `names()` supplies a fresh gateway value configured with `.svc`.
The `Services` constructor takes the policy by value. A named owner
would need `take`. This is stored data, not a borrowed callback smuggled
out of the constructor. The provider reads its suffix but may lend bytes
only from the supplied name. A return borrowing the policy's own text
would violate `from(name)`.

### Store the policy, not a callback

```text
// inside hosted
pub struct Services[P: ServiceNames](take policy: P) {
    policy: P = take policy,
    rows: Rows = Rows()
}

fn matches[P: ServiceNames](policy: P, stored: Str, query: Str) -> Bool {
    stem(policy, stored) == stem(policy, query)
}
```

`Services(names())` infers `Services[Gateway]`. `Rows` is private
table storage. After checking the tenant, the table can call
`matches(self.policy, row.name, query)`. The two loans are independent
and neither survives the comparison. Replacing `P` with a scoped
`fn(Str) -> Str` would lose both the right to retain the callable and
the source of the returned bytes. Passing a projection on every update
would let callers accidentally switch rules halfway through a report.

The table hashes the tenant and the projected bytes under its own seed.
For candidates in that bucket it compares both tenants and the same
projected bytes. It derives this pair from the **original** spelling on
insertion, lookup and rebuild. Never project the result again: stripping
one nonempty suffix maps `api.svc.svc` to `api.svc`, whereas `api.svc`
maps to `api`. These are distinct rows. Storing only the shortened key
and stripping again on rehash could merge them.

The lookup can borrow a slice without allocating. The table still has
to store an independent spelling on a miss. This particular interface
can't express arbitrary Unicode normalization or even synthesizing
lowercase bytes. Keep the streaming ASCII option above. Don't
promise every identity rule can return a slice.

### Change the rule after insertion

Start with exact rows `7 api.svc 2`, `7 api 3`, `8 api 1`. To adopt the
gateway policy, build a new table from the old rows in order. Checked
addition gives `7 api.svc 5`, `8 api 1`. Publish only on success. On
overflow or allocation failure keep the old table. Changing back cannot
reconstruct the two original counts without the events.

Taking a policy by value keeps an owned suffix stable when the caller
changes its own settings. It doesn't prevent an implementation consulting
a live alias list or the clock. A read parameter and `from(name)` constrain
access and lifetime, **not determinism**. Require stable projections for
the lifetime of the table. Keep memory safety independent of that promise:
a bad policy can produce wrong counts, never permission to skip a bounds
check or assume a bucket exists.

The [separate-module comparison](../comparisons.md#can-two-well-typed-key-operations-disagree)
caught duplicate rows under ordinary hashing that disappeared under
forced collisions. Use both checks. For this table, prefer a single
projection over a pair of methods whose agreement the caller can't see.
That is a decision about the hosted report, not a universal hash trait.
