# Stream validated text through a byte writer

Render `[é] 0x0a` from a shared formatter. First keep it as owned text, then
send it to an existing byte writer that accepts only two bytes. Each writing
control leaves `5b c3` (`[` and the first byte of `é`), which is not valid
UTF-8. The caller needs the refusal and the writer's updated state, not a
generic formatting error or a replay of the whole message.

| Route | What the control observes |
|---|---|
| [Rust 1.100.1](notice.rs) | `write!` on `io::Write` uses the [`write_fmt` adapter](https://doc.rust-lang.org/1.100.1/src/core/io/write.rs.html#356-428). `write_all` continues after short success; the first I/O error stops formatting, before the effect that follows the label. The adapter returns the `io::Error` containing the original payload. It does not flush. This is not a borrowed associated error. |
| [Go 1.27.4](notice.go) | [`fmt.Fprintf`](https://github.com/golang/go/blob/go1.27.4/src/fmt/print.go#L214-L220) assembles the entire notice before calling `Write`. The writer still returns the original error and a count of two, but the effect after the label has already happened. The test checks one byte-writer call; it does not measure allocations. |

## Keep the bridge scoped

A concrete port can opt into `TextSink`. Requiring that trait of all
callers would make an API such as `print_to` unusable with an existing writer
that only implements `Write`. A blanket `TextSink` implementation for `Write`
would also prevent a port from choosing a different text policy of its own.
Instead, `print_to` selects `Write` for this call, even when a port offers both
interfaces. Text-only destinations such as `TextBuilder` still take `Display`
without going through bytes.

One possible private implementation is a nominal text sink that holds an
exclusive reborrow of `W`, sets its error to `W.Error`, skips empty fragments,
and passes `text.as_bytes()` directly to `Write.write_all`. Such a helper
wouldn't take ownership of the writer, flush it, or retain the text request.
It also wouldn't provide a retry cursor. For resumption use retained encoded
bytes and `ProgressWrite`, not repeated `Display` calls. This design doesn't
require a public adapter type or a special formatting language.

For Vero, see the [inventory renderer](../../../tests/fixtures/inventory/README.md#formatting-workload)
and the [presentation contract](../../../docs/stdlib.md#presentation).

## Reproduce

Both controls ran on macOS arm64 with Rust 1.100.1 and Go 1.27.4. Both exit silently on success.

```sh
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
rustc --edition=2024 comparisons/probes/text-write/notice.rs -o "$work/notice"
"$work/notice"
go run comparisons/probes/text-write/notice.go
```
