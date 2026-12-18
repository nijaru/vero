# Configuration: who keeps the name alive?

Early alternatives, not language contracts. Compare three ways to
represent a result with the [working ownership rules](candidate.md#which-loans-survive-a-call).

A service reads a single setting, `name=atlas`. The value is the nonempty
UTF-8 suffix after the first `=`. No trimming or escaping. Missing `name=`
or an empty suffix is an error. The file reader validates UTF-8. At first
we only display the name. Later we must compare it with a new setting after
replacing the input. Keep the parser in an imported module.

## A. Let the value keep its own backing

```text
// settings
pub fn name(input: Text) -> Text throws InvalidSetting {
    let value = input.strip_prefix("name=") ?? fail InvalidSetting
    if value.empty() { fail InvalidSetting }
    value
}

// main
import settings.name
import std.fs

fn main() throws {
    var input = fs.read_text("active")?
    let old = name(input)?
    input = fs.read_text("pending")?
    let new = name(input)?
    if old != new { print("{old} -> {new}")? }
}
```

Suppose `Text` is immutable and each substring retains its backing storage.
The code works unchanged after extraction. A small result can keep a large
allocation alive. Passing it between threads requires an appropriate shared
ownership policy. A freestanding caller with borrowed input may have to
allocate just to call the parser. The implementation cannot rely on a
compiler always proving these costs unnecessary.

## B. Make retention the caller's decision

```text
// settings
pub fn name(input: Str) -> Str from input throws InvalidSetting {
    let value = input.strip_prefix("name=") ?? fail InvalidSetting
    if value.empty() { fail InvalidSetting }
    value
}

// main
import settings.name
import std.fs

fn main() throws {
    var input = fs.read_text("active")?
    let old = name(input.view())?.to_text()?
    input = fs.read_text("pending")?
    let new = name(input.view())?
    if old.view() != new { print("{old} -> {new}")? }
}
```

The first caller could print a view directly. Now only the retained name
needs an owned copy. Remove `to_text()` and the later use of `old` must
prevent replacement of `input`. Explain this at the replacement, pointing
to the retained result and the use after replacement. A second valid repair
is to keep two immutable inputs. That uses more backing storage, not more
language machinery. With one source, try inferring `from input`. Add a
fallback parameter from a separate file and check whether the published
signature still tells the caller which files can be replaced.

## C. Parse into caller storage

```text
// settings
pub fn name(input: Str, mut out: Bytes) throws SettingError {
    let value = input.strip_prefix("name=") ?? fail .InvalidSetting
    if value.empty() { fail .InvalidSetting }
    out.replace(value.bytes()) catch _ => fail .NoSpace
}

// main
import settings.name
import std.fs

fn main() throws {
    var saved = Bytes.fixed(64)
    var pending = Bytes.fixed(64)
    var input = fs.read_text("active")?
    name(input.view(), mut saved)?
    input = fs.read_text("pending")?
    name(input.view(), mut pending)?
    if saved != pending { print("{saved.utf8()?} -> {pending.utf8()?}")? }
}
```

Here `replace` must check capacity before changing the destination. This
version fits a controller with fixed storage, but **does not meet the
original job**: a 65-byte name accepted by A and B now fails. Allowing
`Bytes` to grow restores the domain at the cost of fallible allocation.
File input still allocates in this sketch. A complete fixed-budget version
would need bounded input too.

## Deciding case

Run the comparison on `name=atlas` and `name=vega`: one line, `atlas -> vega`.
Equal values produce nothing. An invalid second setting produces no output.
A third edit changes the format to a megabyte of comments followed by a
short name. Keep the old name while loading the next file. A may retain a
megabyte. B can copy five bytes. C rejects a long valid name. Conversely,
when most of the input is retained, A avoids B's copy. Do not infer a
universal winner from the short-name case.

**Open question:** can one text abstraction offer A's ease of extraction
and B's explicit retention without hiding sharing or requiring conversions
at every read? Compare a caller that only prints, one that caches thousands
of names, and one taking input from fixed storage. Account for backing
lifetime, allocation failure and cross-thread transfer in each.
