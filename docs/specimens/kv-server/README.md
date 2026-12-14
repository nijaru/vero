# KV server

A client sends checksummed writes and lookups to an in-memory worker.
The two bounded queues model the boundary between request ingestion and
storage. The client and worker run in one hosted process.

## Packages and visibility

| Package | Source |
| --- | --- |
| [storage](storage/vero.toml) | [Store and MemoryStore](storage/src/lib.vro) and their [private record codec](storage/src/codec.vro). |
| [checksum](checksum/vero.toml) | [Safe CRC-32 wrapper](checksum/src/lib.vro) over the native zlib library. |
| [server](server/vero.toml) | [Client and worker](server/src/main.vro) with [request dispatch](server/src/handler.vro). |

The two files in `storage/src` form one root module. `lib.vro` calls the
private codec helpers directly, and tests in either file can see those helpers.
Test declarations are checked when testing their own package. Testing the
server compiles storage as an ordinary dependency.
The collection imports in `codec.vro` are file-local. The server files also
share a module, so each file imports the external names it uses.
Cross-package access enters through a dependency root's `pub` declarations
and `pub import` re-exports. Both libraries expose their APIs directly with
`pub`. [Module and import rules](../../spec/01-syntax-and-modules.md#modules-imports-and-visibility)

A record has a tag byte, two big-endian 16-bit byte lengths, and the key
and value in UTF-8. Decoding lends both strings from the caller's frame.
All inserts and replacements go through `put`. It rejects empty keys and
fields longer than 65,535 bytes before changing the map, so a refused
replacement leaves the old record intact. On a hit, `get` retains an
independent `Text` owner rather than lending a mutable slot.

The worker owns the erased `Box[dyn Store[Error = StoreError] + Send]`
and lends mutable dispatch access to the handler for each request. A Get
keeps its lookup context in a request-local arena and sends back an owned
result. Put checks the value directly through its byte view. The checksum
wrapper uses target C aliases for zlib's seed, length, and result on LP64,
LLP64, and ILP32. The synchronous `crc32_z` call borrows the bytes without
copying, allocating, or retaining the pointer.
[zlib checksum API](https://zlib.net/manual.html)

## Expected outcomes

- `vero run` from `server` and `server_put_get_flow` exercise the same
  untimed flow. In order,
  the client observes `Stored(1)`, `Failed(.InvalidFrame)` for a corrupt
  checksum, `Value(Some("Zürich"))` from the original write, and
  `Value(None)` for a missing key. The command queue closes, the worker
  drains it, and the client joins the worker. The executable exits
  successfully without output on normal completion.
- If the client propagates an error out of the scope while the worker
  is parked in `recv`, scope cancellation wakes the receive before
  the scope drains. This ordering also works if the command sender
  belongs to an enclosing block and stays live during the drain.
- `deadline_cancels_blocked_send` fills a one-slot channel before starting
  a 1 ms deadline. The receiver stays open and leaves the slot filled
  until the timed scope exits. The second send returns its original
  command in `Err(.Cancelled(cmd))`, and the first command stays queued.
- `vero test` in `storage` checks replacement at and above the size limit,
  a UTF-8 frame roundtrip, and rejection of a truncated frame. In `checksum`
  it checks the empty CRC and a known vector. In `server` it runs both cases above.
  Fallible tests propagate typed errors, which the runner renders via `Debug`.

The [integration suite](../../../tests/kv_server.rs) checks the packages,
runs the server, and exercises the rejection cases below.

## Rejection witnesses

- In `server`, `import storage.encode_record` rejects because the helper in `storage/src/codec.vro` is private to the dependency root.
- In `server`, `store.entry_mut("city")` on a `MemoryStore` rejects: callers
  cannot replace a stored value without going through `put`.
- Replacing `Get { key: Text }` with `Get { key: Str }` rejects at the
  `Command` declaration (`V1006`). An ordinary enum cannot store a dependent
  view such as `Str`, even before any channel is created.
- In `checksum`, calling `crc32_z(0, data.as_ptr(), CSize.from(data.len()))`
  with `data: Span[u8]` outside an `unsafe` block rejects.
