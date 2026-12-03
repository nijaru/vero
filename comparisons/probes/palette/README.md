# Runtime palette snapshot

Both controls construct a 256-entry grayscale table, snapshot it, then change
entry zero in the original. Indexing the snapshot must still compute `255 - x`
for every byte, including zero and 255. The [Vero design caller](../../../docs/specimens/parallel-compute/README.md#reuse-a-palette-across-two-renders)
keeps lookup and placement separate without publishing the callback's fields.

- [Mojo 1.2.0](palette.mojo) uses a fixed `Array[UInt8, 256]`, explicit `.copy()`,
  and an ordinary read-only helper. All 256 indices and the source edit passed
  on macOS arm64 with build `2016d0cd`. This is a CPU control. The tagged
  [`DevicePassable`](https://github.com/modular/modular/blob/mojo/v1.2.0/Mojo/stdlib/std/builtin/device_passable.mojo)
  trait names a `device_type` and supports encoding, a broader boundary than
  copying the data fields of this particular table. No Mojo GPU run was needed.
- [Swift/Metal 6.4.2](palette.swift) explicitly sends the table with `setBytes`
  and compares GPU output after completion with ordinary Swift indexing and
  the arithmetic oracle. The Apple M3 Max matched all 263 pixels across three
  images. It uses a separate Metal kernel, not shared CPU/GPU source or a test
  of how many copies a Vero implementation would make.

The checked Vero rule should admit indexing with a widened byte in a fixed
256-entry table, reject the same totality claim for 255 entries, and distinguish
borrowing target-local data from transporting a host reference. The controls
run values, not those static checks or any failure/admission path. They do not
qualify Vero GPU execution or a general transfer trait.

```sh
mojo run comparisons/probes/palette/palette.mojo
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
xcrun swiftc -O comparisons/probes/palette/palette.swift -o "$work/palette"
"$work/palette"
```
