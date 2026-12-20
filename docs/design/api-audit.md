# One operation or two?

Change one caller requirement at a time. A different spelling earns its
place when the caller must supply different evidence, recover an owner,
preserve a prefix or wait for completion. The [library reference](../stdlib.md)
owns current signatures. These are the cases to check before changing them.

## Insertion and replacement

- **Who owns a rejected item?** The [importer](../../tests/fixtures/inventory/src/manifest/lib.vro)
  abandons its partial list. The [deque test](../../src/backend/deque_tests.rs)
  retries an owner after ring growth fails. Both need a fallible push;
  only the latter needs the rejected item. The [table test](../../src/backend/table_tests.rs)
  refuses a second column after staging the first. Neither call may
  publish a partial row. [Bulk transfer](../comparisons.md#recover-the-actual-item-on-refusal)
  needs no recovery variant when the caller still owns both lists.
- **Does a hit require an owned key?** [Frequency](../../examples/frequency/src/lib.vro)
  probes with a borrowed word. On a hit it checks overflow before updating
  the count. On a miss it copies the key and hashes again. Compare a
  retained vacant slot against this extra work, including the loan the
  caller would have to keep. The [hash counter](../../tests/stdlib_contracts.rs)
  measures calls to user code, not buckets examined.
- **What survives replacement?** In the [router](../../tests/map_gate2.rs),
  failure after assignment leaves the new service installed. A writable
  entry is not a transaction. Check the resident key, the outgoing value,
  destruction order, and whether a default factory runs on a hit.
  [Borrowed-key updates](../../stdlib/map.vro) can combine probing, key
  creation and insertion in library code. The [native implementation](../../src/backend/mlir/map.rs)
  can retain a vacant position while invoking a factory.

## Input and output

- **What stopped the read?** A short read, premature EOF and a delimiter
  are different outcomes. [Buffered reads](../../tests/stdlib_breadth.rs)
  can return a prefix and owe the next call an error. Switching a bounded
  whole-file read to [streaming](../stdlib/io.md#stdquery) also changes
  which failure is observed first.
- **What work repeats?** [JSON configuration](../../tests/fixtures/e2e_apps/json_config.vro)
  validates one schema. [Inventory](../../tests/fixtures/inventory/src/manifest/lib.vro)
  reuses a field index across records. Don't hide repeated quadratic schema
  validation behind a shorter call.
- **Who chose the destination?** [Logscope](../../examples/logscope/src/output/lib.vro)
  renders to memory and buffered output. A [generic provider](../../tests/variadic_packs.rs)
  checked against a byte writer must not switch methods or error types
  when the caller also implements a text sink. [Writer tests](../../tests/io.rs)
  distinguish accepting a prefix, draining a buffer and flushing a device.
  Syncing a file is a further commitment.

## Placement and completion

Use a method for an operation on a distinguished owner. Keep path functions,
selection over arbitrary sources and adapters in their modules. Importing
another helper must not silently change dispatch. Prefer a checked library
body over another primitive when it can express the same storage, evaluation
order and lifetime rules. Compare [push methods](../../src/checked/check/list.rs)
with the storage operations they call.

For asynchronous work, distinguish refusal before admission, cancellation
while waiting and completion after acceptance. The [task tests](../../tests/scope_gate3.rs)
separate returning an input from dropping captures, and joining a task from
draining its descendants. [Channels](../../tests/mutex_channel.rs) distinguish
closure from timeout. [Device completion](completion.md) determines when
storage is reusable, independently of host control flow.
