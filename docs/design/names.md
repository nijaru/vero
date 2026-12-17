# Count the same service twice

The [warning counter](collection.md) groups by exact spelling. One deployment
uses ASCII service identifiers but producers disagree about capitalization.
It wants `API`, `db`, `api` to print `API 2` then `db 1`. Keep the first
spelling and position. Other deployments still need three distinct rows.

## One decision at construction

```text
import std.io.{stdin, next}
import warnings.service_name
import tally.{Counts, record, print_rows}

fn main() {
    var counts = Counts.new()
    var input = stdin().lines()
    while let Some(line) = next(mut input)? {
        if let Some(name) = service_name(line)? {
            record(mut counts, name)?
        }
    }
    print_rows(counts)?
}
```

For the second deployment change one line:

```text
var counts = Counts.ascii_insensitive()
```

`service_name(line: Str) -> Result[Str?, ParseError] from(line)` returns
a view into the line, `None` for other records and
an error for a malformed warning. `record` must finish with that view
before the next read. The cursor owns the reusable line storage. Saving
`name` for use after `next(mut input)` must fail at that next call. A
caller needing independent text can copy the name, not the entire line.
`print_rows` walks first appearances without sorting.
As in the [single winner](candidate.md#when-the-caller-wants-the-buffers),
there is no output until scanning succeeds. Direct `?` reports failures.

The cursor gives this caller more power than it needs: it can pause
between records. [Try a loop instead](iteration.md) when the producer
can lend a line only while the body runs.

## Only specify a budget when there is one

Both constructors start empty and grow on demand. There is no implicit
4,096-name cutoff. Growth can fail. Choose each control independently:

| Requirement | Change |
| --- | --- |
| Reject a 4,097th distinct name | `Counts.new(limit: 4096)` |
| Apply that rule to folded names | `Counts.ascii_insensitive(limit: 4096)` |
| Expect about 4,096 names but accept more | After construction, `reserve(mut counts, capacity: 4096)?` |
| Reject lines over 65,536 bytes | `var input = stdin().lines(limit: 65536)` |

The [bounded workload](collection.md#start-with-the-caller) uses the first
and last controls together. A name limit counts distinct entries, not
bytes. Zero accepts no new names. It does not preallocate anything.
Reservation requests room for entries and can fail now, which is why
it is a separate operation. It doesn't prepay the cost of copying strings,
change the name limit or prevent later growth. Reserving more than a limit
doesn't authorize another name. Neither option sets a line length.

## Give one rule to the whole table

Inside `tally`, both constructors store a `Map[Text, Int]`. The ordinary
one builds `Map.new()`. The second builds `Map.ascii_insensitive()`.
The expected field type determines the value type. Both use the same
update below. This paper API uses the [replacement approach](collection.md#a-compute-a-replacement-then-write-it)
for a small, copyable count.

```text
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

A named constructor suffices for these two text policies. It doesn't give
every generic function a new bound, or make callers spell a policy type.
The tradeoff is that `Map[Text, Int]` alone doesn't promise exact matching.
An API that requires exact matching must own that choice, as the counter
owns its construction, or expose a narrower type. Don't infer it from the
key type. Revisit user-defined key contracts with an actual non-text key,
not another spelling of this example.

The [reference implementation](../comparisons.md#can-a-borrowed-query-preserve-first-spelling)
checks the storage and identity rules. It does not settle whether a second
lookup is worth avoiding or how to specialize a general map.
