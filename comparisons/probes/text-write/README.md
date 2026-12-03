# Stream validated text through a byte writer

Render `[é] 0x0a` from a shared formatter. First keep it as owned text, then
send it to an existing byte writer that accepts only two bytes. Each writing
control leaves `5b c3` (`[` and the first byte of `é`), which is not valid
UTF-8. The caller needs the refusal and the writer's updated state, not a
generic formatting error or a replay of the whole message.

| Route | What the control observes |
|---|---|
| [Vero](notice.vro) | The `TextBuilder` result is the complete notice. The port's `TextSink` implementation skips empty fragments and forwards to its own `Write` implementation. The writer refuses halfway through `é` and is never called again. The error carries its actual token and a view of independent advice; the caller can edit the label while that view is live. Attempting to edit the advice before its last use rejects with `B002`. |
| [Rust 1.100.1](notice.rs) | `write!` on `io::Write` uses the [`write_fmt` adapter](https://doc.rust-lang.org/1.100.1/src/core/io/write.rs.html#356-428). `write_all` continues after short success; the first I/O error stops formatting, before the effect that follows the label. The adapter returns the `io::Error` containing the original payload. It does not flush. This is not a borrowed associated error. |
| [Go 1.27.4](notice.go) | [`fmt.Fprintf`](https://github.com/golang/go/blob/go1.27.4/src/fmt/print.go#L214-L220) assembles the entire notice before calling `Write`. The writer still returns the original error and a count of two, but the effect after the label has already happened. The test checks one byte-writer call; it does not measure allocations. |

## Keep the bridge scoped

A concrete port can opt into `TextSink`, as above. Requiring that trait of all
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

**Compiler boundary.** The runnable Vero control uses a concrete `Port` that
implements both traits. A private generic wrapper with `where W: Write` and
`type Error = W.Error` rejected with `T010` at the guarded implementation.
Even the concrete refactor that wraps `mut Stdout` instead of owning a
`Stdout` rejected at `Display` with `T010` (the supported route requires a
finite shared-descriptor receiver layout). Neither check qualifies the
intended generic bridge or `print_to`. To qualify that bridge, repeat the
same refusal with an unchanged `Write`-only port behind a generic helper.
Then add a distinguishable `TextSink` implementation and verify that the
byte-writer route still selects `Write`.

## Reproduce

The three controls ran on macOS arm64 (Rust 1.100.1, LLVM 23.1.6 for Vero,
Go 1.27.4). Each exits zero without output. In the Vero source, moving
`advice[0] = b'.'` to just before the final use of `error.advice` is the checked
negative; changing the label instead already succeeds in the program.

```sh
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
cargo run --locked -- run comparisons/probes/text-write/notice.vro
rustc --edition=2024 comparisons/probes/text-write/notice.rs -o "$work/notice"
"$work/notice"
go run comparisons/probes/text-write/notice.go
```
