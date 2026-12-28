# JSON

[Standard library](README.md)

## `std.json`

```vero
@derive(Debug)
pub enum JsonError { Argument, Syntax(int), Depth(int), Nodes(int), Allocation(AllocationError) }

fn validate(input: Str, max_depth: int = 64) -> void ! JsonError
fn parse(input: Str, max_depth: int = 64, max_nodes: int = 65536) -> Document ! JsonError from input
```

Validate one complete [JSON text](https://www.rfc-editor.org/rfc/rfc8259),
including scalar roots, without building a value tree. Only space, tab, LF,
and CR count as whitespace. A leading BOM is not skipped. Numbers are
checked against the JSON grammar, not converted to a machine number, so
large integers and exponents do not overflow validation. Object names may
repeat; callers that interpret objects choose their own duplicate-name policy.
Strings must represent Unicode scalar values: paired UTF-16 escapes are
accepted, but isolated surrogate escapes are rejected.

`Syntax(offset)` gives a zero-based UTF-8 byte offset, including
`input.len()` when a byte is required at EOF. An escaped low surrogate
without a preceding high surrogate reports its backslash; a syntactically
valid non-low escape after a high surrogate reports the second backslash.
`Depth(offset)` identifies the opening bracket or brace that would exceed
the limit. A root container counts as one, even when empty. The limit can
be set from 0 through 64; zero permits only scalars. Other limits return
`Argument` before parsing.

Validation borrows the input through the call, scans in linear time, and uses
a fixed 64-entry stack without heap allocation. It returns no view or decoded
text. File reading and UTF-8 decoding are separate operations.

`parse` uses the same syntax rules and owns a flat index, not a copy of the
input. The node limit counts each value (including containers) and each
object key. A nonnegative limit can override the default; `Nodes(offset)`
identifies the first node over the limit at its starting byte. A negative
limit returns `Argument`. Allocation refusal returns `Allocation` and drops
any partial index. Parsing takes linear time with index space proportional
to the accepted node count and a fixed container stack.

```vero
pub enum Kind { Null, Bool, Number, String, Array, Object }

# Document
fn root(self) -> Value from self

# Value
fn kind(self) -> Kind
fn offset(self) -> int
fn raw(self) -> Str from value self
fn boolean(self) -> bool?
fn string_view(self) -> Str? from value self
fn decode_string(self) -> Text? ! AllocationError
fn items(self) -> Items? from value self
fn members(self) -> Members? from value self

# Items, Members
fn Items.next(mut self) -> Value? from value self
fn Members.next(mut self) -> (Value, Value)? from value self
```

`offset` is the start of the value in UTF-8 bytes. `raw` is its original
spelling, including string quotes and whitespace inside containers. Convert
numbers from `raw()` with a caller-selected numeric parser when needed,
for example `f64.parse(value.raw())` after checking `value.kind() == .Number`.
`boolean`, `items`, and `members` return `None` on a different kind.
`string_view` lends the unquoted contents of an unescaped string and returns
`None` otherwise. `decode_string` returns owned, unquoted text for either
string form; it decodes escapes and can report allocation refusal. A
non-string returns `None`.

`Items` implements `Cursor[Value]`; `Members` implements
`Cursor[(Value, Value)]`. A `for (key, value) in mut members` traversal and explicit
`next()` calls advance the same cursor. Breaking leaves it just past the
item that was visited.

Cursors advance in source order in constant time per item or member, skipping
each indexed subtree without rescanning it. Member visits return the string
key and value; repeated names remain visible. Once exhausted, a cursor stays
at EOF. Advancing changes only the position. For `Items`, `Members` and `Fields`, the inherent `next` takes precedence
and returns `from value self`, so results can coexist across steps.
Generic `Cursor` callers see the trait's `from self` instead.
Keep the document and source live as you read their dependent views; copy or
decode the pieces that must outlive them.

### Reading a closed set of object fields

```vero
pub enum FieldsError { NotObject(int), Unknown(int), Duplicate(int), Schema(int), Allocation(AllocationError) }
fn Value.fields[K: Copy, const N: int](self, take schema: Array[(Str, K), N]) -> Fields[K, N] ! FieldsError from (self, schema)
# Schema[K: Copy, const N: int]
fn Schema.new(take entries: Array[(Str, K), N]) -> Schema[K, N] ! FieldsError from entries
fn Value.fields_with[K: Copy, const N: int](self, index: Schema[K, N]) -> Fields[K, N] ! FieldsError from (self, value index)
# Fields[K, N] implements Cursor[Result[(K, Value), FieldsError]].
```

`fields` accepts wire names paired with caller-chosen tags. For example, a
patch reader can use the same field to distinguish an absent title from an
explicit `null` without allocating a table of object members:

```vero
var fields = object.fields([("title", Key.Title), ("labels", Key.Labels)])?
for pair in mut fields {
    let (key, value) = pair?
    match key {
        .Title => { title = if value.kind() == .Null { .Clear } else { .Replace(read_text(value)?) } },
        .Labels => { labels = if value.kind() == .Null { .Clear } else { .Replace(read_labels(value)?) } },
    }
}
```

A slot initialized to `.Keep` remains untouched when its name is absent.
A required-field reader instead checks its typed output slots after exhausting
`fields`. The schema declares **allowed** names, not required names. Tags need
not be distinct: duplicate detection compares decoded UTF-8 names exactly,
without case folding or Unicode normalization.

`fields` first rejects a non-object with `NotObject(value.offset())`, then
builds an index. Repeated names in the *schema* return `Schema(i)`, the
zero-based index of the first repeated declaration. To validate and index
names once for many objects, use `let index = json.Schema.new(entries)?`
and `var fields = object.fields_with(index)?`. Each cursor copies the
index and starts with independent seen flags. The index and cursors retain
the backing dependencies of the `Str` names and any dependent tags. Neither
constructor inspects the object's members.

Traversal follows source order. An unlisted name returns `Unknown(offset)`;
revisiting a name returns `Duplicate(offset)`. Both offsets point to the
opening quote in the input. The cursor does not advance on either error or
on a key decoding failure. It advances before visiting an accepted field,
so a caller can break and resume without seeing that field again. A break
does **not** certify the rest of the object. A caller's value-conversion
error therefore need not lose to a later duplicate; JSON *syntax* errors
are still reported earlier by `parse`.

Indexing uses O(`N`) inline space, no heap allocation and one hash per
name. With well-distributed hashes, construction takes linear time in the
number of entries and name bytes. Lookup hashes the member name and checks
only its bucket. Collisions can require up to `N` name comparisons per
lookup and quadratic comparisons during construction. `fields_with` takes
O(`N`) time without rehashing or revalidating the schema. Unescaped keys
are borrowed directly. Each attempted visit to an escaped key decodes it
once into temporary owned text; allocation refusal returns `FieldsError.Allocation`.

### Writing a JSON string

```vero
fn write_string[S: TextSink](mut sink: S, input: Str) -> void ! S.Error
fn quote(input: Str) -> Text ! AllocationError
```

Both produce one JSON string literal, including its quotes. They escape
`"`, `\`, and the five controls with short JSON escapes; other bytes below
0x20 become lowercase `\u00xx`. Slash and all other Unicode scalars are
preserved. This is JSON escaping, not HTML or shell escaping.

`write_string` takes linear time and needs no growing buffer of its own.
It stops at the first sink error; bytes already accepted by the sink remain
written. Use it to write a key or value into a larger document. `quote`
writes to a new builder and returns the finished text or an allocation
error, never a partial result.

### Streaming JSON output

```vero
pub enum WriteError[E] { State, Depth, NonFinite, Sink(E) }

# view struct json.Writer[S] for S: TextSink
fn new(mut sink: S) -> Self from sink
fn null(mut self) -> ! WriteError[S.Error]
fn boolean(mut self, v: bool) -> ! WriteError[S.Error]
fn integer(mut self, v: int) -> ! WriteError[S.Error]
fn float(mut self, v: f64) -> ! WriteError[S.Error]
fn str(mut self, v: Str) -> ! WriteError[S.Error]
fn begin_array(mut self) -> ! WriteError[S.Error]
fn end_array(mut self) -> ! WriteError[S.Error]
fn begin_object(mut self) -> ! WriteError[S.Error]
fn key(mut self, name: Str) -> ! WriteError[S.Error]
fn end_object(mut self) -> ! WriteError[S.Error]
fn finish(take self) -> ! WriteError[S.Error]
```

```vero
var buf = TextBuilder.new()
var out = json.Writer.new(mut buf)
out.begin_object()?
out.key("name")?
out.str(name)?
out.end_object()?
(take out).finish()?
let text = (take buf).finish()
```

The writer borrows the sink exclusively via `Mut[S]` and emits one compact
JSON text. It inserts commas and colons, escapes keys and strings as
`write_string` does, and streams numbers through `Display`. Use `boolean` and
`integer` because `bool` and `int` are reserved type names. The writer keeps
an inline stack of up to 64 containers. It neither builds a tree nor allocates
a growing buffer. The sink may allocate or buffer output.

Supply a key before each object value. A misplaced token, mismatched close
or second root returns `State`; excess nesting returns `Depth` and a NaN
or infinity returns `NonFinite`. These mistakes emit nothing for that call
and can be corrected. A sink failure returns `Sink(e)` and may leave a
partial token. No further output is accepted. `finish` validates that a
complete root value was written and releases the writer. Because the writer
borrows `sink` instead of owning it, early exits (`?`) and completion both
leave `sink` with the caller—no `into_inner` recovery is needed. Neither
dropping nor finishing flushes the sink.
