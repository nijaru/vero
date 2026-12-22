# Vero standard library

Start with [prelude types and conventions](core.md) or look up an
operation by module. The [language specification](../spec/README.md) defines
ownership, error propagation and evaluation order.

## Module Map

| Module | Owns | Related APIs |
|---|---|---|
| [`std.collections`](collections.md#stdcollections) | Containers (`List`, `Deque`, `Map`, `Set`, `Table`), spans, and traversal traits | Re-exports `Box`, `Pool`, `Id`, `PoolView`, `PoolError`, and `AllocationError` from `std.mem`. |
| [`std.map`](map.md#stdmap) | Fallible updates from integer or borrowed text keys | Re-exports `Map` from `std.collections`. |
| [`std.mem`](memory.md#stdmem) | Allocation errors, boxes, arenas, pools, and raw span construction | Re-exports the raw pointer types from `std.ffi`. |
| [`std.ffi`](memory.md#stdffi) | Raw pointer types and C ABI types | Raw pointer operations are also described under `std.mem`. |
| [`std.ops`](core.md#core-traits) | Comparison, hashing and cloning traits, `Ordering` and `CloneError` | `Hasher` is in `std.collections`. |
| [`std.text`](text.md#stdtext) | UTF-8 and byte text types, text sinks, parsing, presentation, and formatting | `Bytes` is `List[u8]`; `print` accepts a `TextSink` or `std.io.Write`. |
| [`std.fmt`](text.md#stdfmt) | Streaming alignment, radix and fixed-point adapters | Implements `std.text.Display` for use with any `TextSink`. |
| [`std.json`](json.md#stdjson) | Bounded validation, indexed views, and streaming JSON output | Borrows UTF-8 `Str`; file I/O and typed interpretation are separate. |
| [`std.io`](io.md#stdio) | `IoError`, reader and writer traits, progress helpers, and process standard streams | Files in `std.fs` implement the stream traits. |
| [`std.query`](io.md#stdquery) | Streaming line selection | `find` lends the first match; `max_by` returns independent text. |
| [`std.buffer`](io.md#stdbuffer) | Bounded input and output buffering | `Reader[R]` implements `Read`; `Writer[W]` implements `Write` and `TextSink`, plus `ProgressWrite` when `W` does. |
| [`std.fs`](files.md#stdfs) | Files, directory operations, and filesystem metadata | Uses `std.io.IoError`, `Write`, and `Output`. |
| [`std.path`](files.md#stdpath) | Lexical path operations | Does not access the filesystem. |
| [`std.env`](system.md#stdenv) | Process arguments, environment variables, and directory discovery | Does not mutate the process environment. |
| [`std.process`](system.md#stdprocess) | Child command execution and process exit | Captures output as `std.text.Bytes`. |
| [`std.net`](system.md#stdnet) | Numeric socket addresses and TCP/UDP sockets | Uses `std.io.IoError` and writer traits. |
| [`std.math`](math.md#stdmath) | Scalar math and mathematical constants | Uses the built-in numeric types. |
| [`std.sync`](sync.md#stdsync) | Shared ownership, atomics, mutexes, task scopes, and channels | Its atomic `Ordering` is distinct from `std.ops.Ordering`. |
| [`std.time`](sync.md#stdtime) | Wall and monotonic clocks, durations, and sleeps | Supplies deadlines for `std.sync` scopes. |
| [`std.simd`](compute.md#stdsimd) | SIMD vectors, masks, and lane operations | Operates on built-in scalar lanes. |
| [`std.compute`](compute.md#stdcompute-and-stdgpu) | Host-side compute placement, storage, and transfers | Works with kernels from `std.gpu`. |
| [`std.gpu`](compute.md#stdcompute-and-stdgpu) | Explicit device kernels and device operations | Shares device storage and views with `std.compute`. |
| `std.prelude` | Explicit access to prelude names | Re-exports common names; it does not own their contracts. |
