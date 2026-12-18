# Small programs

Early alternatives, not [working syntax](candidate.md#pocket-reference)
or executable examples. Read the programs before the rules.
The question is how far ordinary code can go before it has to explain its
resources or failure policy.

## Greeting

```text
fn main() {
    print("Hello, world!")
}
```

Redirect stdout to a closed pipe. Should this still exit successfully?

- **Diagnostic output:** `print` is best effort. A separate operation writes
  required output. Easy to start, but converting a demo into a CLI requires
  finding every call that can lose data.
- **Checked output:** `print` can fail. The program becomes:

```text
fn main() throws {
    print("Hello, world!")?
}
```

In the second design `print` writes a line and checks delivery to the host,
including any library flush. The entry point reports an uncaught error to
stderr if possible and exits unsuccessfully. This is not a durability promise.
The cost is teaching propagation immediately and potentially flushing per
line. A buffered report should instead choose its own completion boundary.

**First choice to test:** checked output. Ask a reader to redirect the
program and predict exit status. Compare a third option where `main` alone
implicitly propagates errors: does extracting a helper then change the rules?

## Calculator

A single operation is enough to expose three separate decisions: input
syntax, arithmetic range and the treatment of an ignored error.

```text
// arithmetic
pub enum Problem { BadNumber, Overflow }

pub fn add(a: Str, b: Str) -> i64 throws Problem {
    let x = i64.parse(a) catch _ => fail .BadNumber
    let y = i64.parse(b) catch _ => fail .BadNumber
    x.checked_add(y) ?? fail .Overflow
}

// main
import arithmetic.add
import std.env.args

fn main() throws {
    let [a, b] = args() else { fail "expected two integers" }
    let result = add(a, b)?
    print("{result}")?
}
```

Here `args` excludes the executable. Parsing accepts signed decimal integers
in range. `checked_add` returns an optional value. `??` evaluates its right
side only on absence. The application boundary accepts multiple error types;
this sketch does not settle their representation or conversion costs.

| Arguments | Required outcome |
| --- | --- |
| `-2 5` | `3` and a newline |
| `2x 5` | `BadNumber`, no result line |
| `9223372036854775807 1` | `Overflow`, no result line, in every build mode |
| `2` | Usage error before arithmetic |

**Counterdesign:** use a single failure mechanism. Make `checked_add` return
a typed arithmetic error and translate it with `catch`, just like parsing.
That removes `??` here but forces a failure type on every absent result.
Compare the two again with a missing optional configuration key. A missing
key, a malformed value and a failed input read must remain distinguishable.

## Word count

```text
import std.io.stdin

fn main() throws {
    let text = stdin.read_text()?
    let count = text.words().count()
    print("{count}")?
}
```

For this candidate `read_text` owns and validates the entire UTF-8 input.
`words` visits maximal runs separated by Unicode whitespace. It produces
views on demand, without building a list or copying each word. `count`
consumes the traversal, not the text. It must not silently wrap.

Input `one` followed by two spaces, `two`, a nonbreaking space and `三`
counts as three words. Empty input counts as zero. Invalid UTF-8 produces
no count. No claim about natural-language word segmentation is intended.

**Change the constraint:** the input now exceeds memory. A loop that runs
`words()` on each byte chunk independently is wrong: a chunk can split a
word or a UTF-8 scalar. Counting needs decoder state and an in-word flag,
not storage for an arbitrarily long word. Returning whole word views would
require a different bound. The [report edit](report.md) explores that
boundary with a fixed maximum record size.
