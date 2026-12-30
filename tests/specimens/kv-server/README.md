# KV server

A client sends writes and lookups to an in-memory worker over a bounded
command channel. A second channel carries replies. Both tasks run in one
process; there is no network listener. Run `vero run` from `server` with
zlib available to the native linker.

## Packages and visibility

| Package | Source |
| --- | --- |
| [storage](storage/vero.toml) | [Store and MemoryStore](storage/src/lib.vro) and their [private record codec](storage/src/codec.vro). |
| [checksum](checksum/vero.toml) | [Safe CRC-32 wrapper](checksum/src/lib.vro) over the native zlib library. |
| [server](server/vero.toml) | [Client and worker](server/src/main.vro) with [request dispatch](server/src/handler/lib.vro). |

The two files in `storage/src` form one root module. `lib.vro` calls the
private codec helpers directly, and tests in either file can see those helpers.
Test declarations are checked when testing their own package. Testing the
server compiles storage as an ordinary dependency.
The collection imports in `codec.vro` are file-local. The server imports `Command`, `Reply` and
`handle_command` from its `handler` submodule.
Cross-package access enters through a dependency root's `pub` declarations
and `pub import` re-exports. Both libraries expose their APIs directly with
`pub`. [Module and import rules](../../../docs/spec/01-syntax-and-modules.md#modules-imports-and-visibility)

## Writes and lookups

The worker owns a `Box[dyn Store[Error = StoreError] + Send]` and lends
it to the handler for each request. On `Put`, the handler checks the CRC
of the value’s bytes before handing both `Text` owners to `put`.
`MemoryStore.put` and the private encoder share `check_record`: the key
must be nonempty and neither field may exceed 65,535 bytes. Validation
precedes insertion, so a refused replacement leaves the old value intact.

On `Get`, `Store.get` borrows the command’s existing key as a `Str`. `Map[Text, Text].inspect` looks up
that view without copying the key or allocating another `Text`. On a hit,
`value.clone()` gives the reply its own handle to the same bytes. No
loan of the map or request key crosses the reply channel.

The storage tests exercise the codec separately. A frame contains a `K`
tag, two big-endian 16-bit byte lengths, then the UTF-8 key and value.
Decoding lends both strings from the caller’s frame.

The [checksum wrapper](checksum/src/lib.vro) uses `CULong` for zlib’s seed
and result and `CSize` for the byte count. It returns zero for empty input.
Otherwise [zlib’s `crc32_z`](https://zlib.net/manual.html) reads the bytes
synchronously without retaining the pointer.

## Expected outcomes

- `main` and `server_put_get_flow` both call `run_flow`. In order, the
  client observes `Stored(1)`, `Failed(.InvalidFrame)` for a corrupt
  checksum, `Value(Some("Zürich"))` from the original write, and
  `Value(None)` for a missing key. The command queue closes, the worker
  drains it, and the client joins the worker. The executable exits
  successfully without output on normal completion.
- `lost_reply_does_not_undo_write` closes the reply receiver after dispatch.
  The sender recovers `Stored(1)` in the channel error. The write remains
  visible, and the lookup reply survives destruction of the store.
- A separate integration test makes the client leave the scope with an
  error while the worker is parked in `recv`. Cancellation wakes the
  worker before the scope drains, even though the command sender belongs
  to an enclosing block and stays open.
- `deadline_cancels_blocked_send` fills a one-slot channel before starting
  a 1 ms deadline. The receiver stays open and leaves the slot filled
  until the timed scope exits. The second send returns its original
  command in `Err(.Cancelled(cmd))`, and the first command stays queued.

Run `vero test` in each package. `storage` checks a value at the size limit,
refuses an oversized replacement, round-trips UTF-8 and rejects a truncated
frame. `checksum` checks the empty CRC and a known vector. `server` runs
`server_put_get_flow`, `lost_reply_does_not_undo_write` and
`deadline_cancels_blocked_send`.

The [integration suite](../../kv_server.rs) checks the packages,
runs the server, and exercises the rejection cases below.

## Rejection witnesses

- In `server`, `import storage.encode_record` fails because the helper in
  `storage/src/codec.vro` is private to the dependency root.
- In `server`, `store.entry_mut("city")` on a `MemoryStore` rejects: callers
  cannot replace a stored value without going through `put`.
- Replacing `Get { key: Text }` with `Get { key: Str }` rejects at the
  `Command` declaration (`V1006`). An ordinary enum cannot store a dependent
  view such as `Str`, even before any channel is created.
- In [the checksum wrapper](checksum/src/lib.vro), remove just the `unsafe`
  keyword. The checker rejects the call to the foreign function `crc32_z`.
