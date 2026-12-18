# The report edit: keep one match

Earlier alternatives. For the working command and its storage choices,
see [the longest warning](candidate.md#a-command-that-reports-the-longest-warning).
These sketches don't establish compiler support or performance.

## The job

Read UTF-8 service logs from stdin. Count lines beginning with `WARN ` and
report the first such line. Validate the entire input before writing a
result. On input failure, exit unsuccessfully with no result. Output failure
also fails the command, but cannot retract bytes the host already accepted.

```text
INFO ready
WARN slow disk
WARN retrying
```

Expected stdout:

```text
warnings: 2
WARN slow disk
```

With no matches write just `warnings: 0` and a newline. Lines end at LF or
EOF. LF is excluded. An unterminated final line counts. Reject any line
longer than 65,536 bytes before LF, including an irrelevant line. The limit
is in bytes, not characters.

## First draft: keep the input

```text
import std.io.stdin

fn main() throws {
    let text = stdin.read_text()?
    var count: u64 = 0
    var first: Str? = None

    for line in text.lines() {
        if line.byte_len() > 65536 { fail "line too long" }
        if line.starts_with("WARN ") {
            count = count.checked_add(1) ?? fail "too many warnings"
            if first == None { first = Some(line) }
        }
    }

    print("warnings: {count}")?
    if let Some(line) = first { print(line)? }
}
```

`text` owns all bytes until reporting finishes. `Str` is a non-owning text
view in this draft. No line copy is necessary. The line limit does **not**
bound peak memory: the first call has already read the whole file.

## Change request

Support pipes larger than memory. Extract the scan into a library. Keep only
one bounded input record and at most one retained match, independent of the
number of lines. A reader can fail after any record. The caller must still
be able to distinguish malformed input, a read failure and an output failure.

### A. A borrowed visit, with explicit retention

```text
// report
import std.io.{Reader, LineError}

pub struct Report { count: u64, first: Text? }
pub enum ScanError[E] { Input(LineError[E]), Overflow, NoMemory }

pub fn scan[R: Reader](mut source: R) -> Report throws ScanError[R.Error] {
    var count: u64 = 0
    var first: Text? = None

    for line in source.lines(max_bytes: 65536) {
        if line.starts_with("WARN ") {
            count = count.checked_add(1) ?? fail .Overflow
            if first == None {
                let saved = line.to_text() catch _ => fail .NoMemory
                first = Some(take saved)
            }
        }
    } catch error => fail .Input(error)

    Report { count, first: take first }
}

// main
import report.scan
import std.io.stdin

fn main() throws {
    var input = stdin
    let result = scan(mut input)?
    print("warnings: {result.count}")?
    if let Some(line) = result.first { print(line)? }
}
```

In A, `lines` owns bounded scratch space, validates each complete record and
lends `line` only for the loop body. Its `LineError` distinguishes source,
encoding, length and scratch allocation errors. The loop's `catch` handles
producer failures only. A `fail` in the body leaves `scan` directly. The
first match is copied once into independent storage. A subsequent failure
destroys that copy and the scratch space before the caller handles the error.
No automatic retry or rewind is promised.

**Rejected edit:** change `first` to `Str?` and store `Some(line)`. Even if
no second warning occurs, the next refill can overwrite the saved bytes.
The diagnostic should identify the assignment, the visit boundary and the
retaining operation. Saying only “type mismatch” misses the repair.

### B. Transfer a record only when requested

Keep the same public `scan`, `Report`, errors and caller. Replace the loop:

```text
var lines = source.records(max_bytes: 65536)
loop {
    let next = lines.next() catch e => fail .Input(e)
    let Some(record) = next else { break }
    if record.text().starts_with("WARN ") {
        count = count.checked_add(1) ?? fail .Overflow
        if first == None {
            first = Some(record.detach() catch _ => fail .NoMemory)
        }
    }
}
```

In B, `next` lends a record until release. `detach` consumes that record,
transfers its buffer to the result and arranges replacement storage before
the next read. Detaching can fail. Calling `next` while a record is still
in use must be rejected. `record.text()` cannot outlive the record.

B can avoid copying the first match but may retain an entire 64 KiB buffer
for a ten-byte line. A decoder that reads several lines ahead cannot simply
hand off shared backing. It must split storage, copy, or expose a different
record contract. The cursor also makes the origin of failure explicit,
without special loop error syntax.

## Separate the decisions

Run the cursor form again with `record.text().to_text()` instead of
`record.detach()`, keeping the same mapping to `.NoMemory`. This isolates loop syntax from
buffer transfer. Then change the caller to keep only the count. Neither
version should allocate a retained record. A reader should not need to
understand detachment to write that version.

| Challenge | Prediction required of either candidate |
| --- | --- |
| `WARN a` then a different line reusing the same storage | Report still contains `WARN a` |
| Invalid UTF-8 after a valid warning | No stdout, encoding error, saved record released |
| Read fails halfway through the next record | No stdout, original source error distinguishable |
| Exactly 65,536 bytes, then LF; repeat with one extra byte | Accept the first, reject the second without growing unbounded storage |
| Result output fails after the count | Nonzero exit, no automatic replay |
| Replace the source with a decoder that reuses its buffer | Caller unchanged, stale-view edit still rejected |

**Provisional preference:** copy the one retained line. It works with both
single-record and read-ahead sources. Do not require a detachable record
protocol until an application demonstrates that copying is material.
The loop syntax is a separate open choice. Ask a reader to route a producer
error and a body error to different handlers before choosing it.
