# Group warnings without keeping the log

Earlier paper designs, not compiler examples. For the working syntax and
a change to service identity, see [the two deployments](names.md). For a
noncopyable value, see the [working entry operation](names.md#when-a-write-survives-failure). This changes the [warning command](candidate.md#a-command-that-reports-the-longest-warning)
from one retained line to one counter per service. The central question is
whether a library can make a cheap update easy without teaching every caller
how a hash table lends its storage.

## Start with the caller

A warning now has the form `WARN service message`. The service is the
nonempty byte sequence between the first two ASCII spaces. The message may
be empty. Reject malformed warnings, ignore other lines, and keep the
report's UTF-8 validation and 65,536-byte line limit. Service names compare
by exact UTF-8 bytes. Print in order of first appearance.

```text
WARN db slow query
INFO worker started
WARN api timeout
WARN db retrying
```

```text
db 2
api 1
```

This workload deliberately sets two budgets. Neither is required by the
[ordinary counter](names.md#only-specify-a-budget-when-there-is-one).
Reuse one line buffer. Allow up to 4,096 distinct names and
keep counting known names at the limit. A hit must not allocate a key or
copy its bytes into persistent storage. On a miss, retain only the name,
not the record. Finish scanning before writing anything.

```text
// main
import std.io.stdin
import tally.Counts

fn main() throws {
    var counts = Counts.new(limit: 4096)
    for line in stdin.lines(max_bytes: 65536) {
        if let Some(rest) = line.strip_prefix("WARN ") {
            let (name, _) = rest.split_once(" ") ?? fail "missing message separator"
            if name.empty() { fail "missing service" }
            counts.record(name)?
        }
    } catch error => fail error

    for (name, n) in counts.rows() {
        print("{name} {n}")?
    }
}
```

The imported interface is the same in all three drafts:

```text
// tally
pub enum Problem { TooManyNames, NoMemory, Overflow }

pub struct Counts {
    pub fn new(limit: int) -> Self
    pub fn record(mut self, name: Str) throws Problem
    pub fn rows(self) -> Rows from self
}
```

`record` borrows the name only for the call. It either increments exactly
one counter or leaves all counts and their order unchanged. An error does
not rewind stdin. `rows` lends names while walking the table in insertion
order, without a sorted copy. A retained row cannot survive mutation of the
table. The CLI abandons the report on input or counting failure. A library
caller can inspect earlier successful updates. An output error can leave
partial output.

## A. Compute a replacement, then write it

Use an insertion-ordered `Map[Text, u64]`. An owned key and a borrowed
query must use the same equality and hash. The public interface above
hides the map and its `limit`. Construction starts empty. `rows` forwards
the map's borrowed traversal. Only `record` varies.

```text
fn record(mut self, name: Str) throws Problem {
    if let Some(n) = self.map.get_copy(name) {
        let next = n.checked_add(1) ?? fail .Overflow
        self.map.replace_existing(name, next)
        return
    }

    if self.map.len() == self.limit { fail .TooManyNames }
    let key = name.to_text() catch _ => fail .NoMemory
    self.map.insert_new(take key, 1) catch refused => {
        drop(take refused)
        fail .NoMemory
    }
}
```

The hit path can search twice. Copying a `u64` buys a simple lifetime:
there is no live table access when the write begins. `replace_existing`
must not grow the map or change order. No other code can mutate this map
between the two calls. Both `replace_existing` and `insert_new` have a
precondition that the caller must maintain. A checked library should
report a violated precondition rather than permit invalid memory access.

On a miss, `insert_new` can refuse growth after key creation. Its refusal
owns the unaccepted pair. This wrapper deliberately destroys it once. A
wrapper promising retry with the same owner would need a different error.

**Where A breaks down:** change the counter to a histogram with owned
buckets. Copying the whole value on every observation is no longer a
credible default. Try the same interface with an update in place.

## B. Lend the existing entry for one call

The reusable operation works for any stored value `V`, not just counts.
The query is still text. Keeping the key type fixed avoids making every
user design a cross-type hashing protocol.

```text
// map library, on Map[Text, V]
pub fn visit[E](mut self, name: Str, body: scoped fn(mut V) throws E)
    -> bool throws E
```

On absence return `false` without calling `body`. Otherwise call it once
on the entry and return `true` on success. The callback cannot escape with
the entry. A failure propagates after releasing access. It does not undo
writes. `visit` itself neither allocates nor grows the map.

```text
fn record(mut self, name: Str) throws Problem {
    let found = self.map.visit(name, |mut n| {
        let next = n.checked_add(1) ?? fail .Overflow
        n = next
    })?
    if found { return }
    self.insert_first(name)?
}
```

`insert_first` is exactly A's miss path. The only possible callback failure
precedes the assignment. Moving the assignment above a fallible audit call
would break `record`'s unchanged-on-error promise, even though the map
remained memory-safe.

### The extraction test

Move `visit` behind another module and let a client change one field of a
stored value. The wrapper must pass the callback through without copying
`V`, keeping the entry or needing the private map layout.

```text
// catalog, with a private Map[Text, V] named data
pub fn edit[V, E](mut catalog: Catalog[V], key: Str,
                  apply: scoped fn(mut V) throws E) -> bool throws E {
    catalog.data.visit(key, apply)?
}

// client: an existing Stats value owns a histogram as well as a count
let found = edit(mut services, "db", |mut stats| {
    stats.count = 7
    audit.write("db")?
})?
```

If the audit fails, a handler outside `edit` must see `7`. It can use the
catalog again because the visit ended. The histogram never moved. On a
miss there is no audit. If the caller needs rollback, it must choose when
to commit, not infer a transaction from `?`.

```text
// Must reject even when today's table happens to have spare capacity.
edit(mut services, "db", |mut stats| {
    services.insert("api", Stats.new())?
    stats.count += 1
})?
```

Point to the conflicting insert and the exclusive access through `edit`.
The repair is to finish the visit, then insert. A callback that saves a
view into `stats` for later must also fail. `scoped` must constrain both
callback storage and the lifetime of the argument; merely running the
callback synchronously is insufficient.

### Does the caller need a callback?

Try the ordinary conditional binding from A instead. Here the binding grants
exclusive access to a stored value rather than copying it.

```text
fn record(mut self, name: Str) throws Problem {
    if let Some(mut n) = self.map.entry(name) {
        n = n.checked_add(1) ?? fail .Overflow
        return
    }
    self.insert_first(name)?
}
```

This reads well, but `mut n` could also mean a mutable local copy. Ask a
reader what a subsequent lookup returns. Now forward `entry` through the
catalog. The return contract must express an exclusive projection tied to
the catalog, not to the lookup key, and release access on the absent branch.
B instead needs a way to pass a scoped callback through a wrapper. Prefer
the binding if the language already needs this projection for indexing and
readers can tell a local copy from a write through the binding. Do not
introduce both forms just for this map.

## C. Give the library a rule for replacing a value

Instead of lending a mutable entry, give the caller a snapshot and commit
only a successful replacement. Specialize this operation to copyable values.

```text
// map library, on Map[Text, V] where V is copyable
pub fn revise[E](mut self, name: Str, decide: scoped fn(V?) -> V throws E)
    throws RevisionError[E]

// tally
fn record(mut self, name: Str) throws Problem {
    let full = self.map.len() == self.limit
    self.map.revise(name, |old| {
        if let Some(n) = old {
            return n.checked_add(1) ?? fail .Overflow
        }
        if full { fail .TooManyNames }
        1
    }) catch error => match error {
        .Decision(e) => fail e
        .NoMemory => fail .NoMemory
    }
}
```

`revise` calls `decide` once, before reserving space or owning the missing
key. Never repeat the callback after growth. On a hit, write back in the
same slot. On a miss, copy the name and append the pair only if both the
copy and growth succeed. On refusal release temporary storage and keep the
map unchanged. Rehashing can require another search. No promise of a single
probe belongs in the interface.

**Counterexample:** a callback sends an audit event, returns `1`, and then
key allocation fails. The event survives even though the map is unchanged.
This is conditional replacement of one value, not an atomic transaction
with the outside world. Unlike B, C cannot update an arbitrary owned
histogram in place. It also hides the point of key allocation inside the
library. The operation name and contract must make that cost discoverable.

## Decide by changing the job

| Case | Expected observation |
| --- | --- |
| Limit one, `db`, `db`, `api`, `db` through the library | Counts `1`, `2`, refusal, `3`. No key allocation on either hit or the limit refusal. |
| Refill the same input bytes with `db`, `xy`, `db` | Rows `db 2`, `xy 1`. No retained input view. |
| Counter at `u64.max` | `Overflow`, same value and order. |
| Fail the key copy, then separately fail growth after copying | No new row, no leaked key, prior rows still available. |
| Retain a row, mutate the table, use the row | Reject at the mutation. Copy the name first if it must survive. |
| Replace counters with noncopyable statistics | B can update one field. A and C need a different operation. |

**Working choice:** expose `record` to the application. Use A as the
ordinary library baseline and B when the stored value cannot reasonably be
copied. C is not yet worth a third standard operation. If repeated lookup matters, compare the two forms of B on hits and misses
separately, including long names, refused growth and retained bytes.
These are predictions, not benchmarks.

A substring that retains an entire log buffer violates the storage budget.
A fixed-size key changes
which logs are valid. An explicit copy of just the name on a miss satisfies
the job without imposing a storage policy on every caller.
