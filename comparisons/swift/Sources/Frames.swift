// A single-slot pool owns the scratch allocation. Leases are affine values;
// escaped views are guarded by a generation check, not a static lifetime.
final class Scratch {
  var bytes = [UInt8](repeating: 0, count: 4)
  var generation = 0
  var checkedOut = false
}

struct ByteView {
  let storage: Scratch
  let generation: Int
  let count: Int

  var isValid: Bool {
    storage.checkedOut && storage.generation == generation
  }

  subscript(index: Int) -> UInt8 {
    precondition(isValid && index >= 0 && index < count, "expired frame view")
    return storage.bytes[index]
  }

  // This is the explicit selected-row ownership copy.
  func ownedCopy() -> [UInt8] {
    (0..<count).map { self[$0] }
  }
}

final class Pool {
  private var free: Scratch?
  private(set) var checkouts = 0
  private(set) var returns = 0

  init(_ storage: Scratch) { free = storage }

  func checkout() throws -> Lease {
    guard let storage = free else { throw Fault("NoBuffer") }
    free = nil
    storage.generation += 1
    storage.checkedOut = true
    checkouts += 1
    return Lease(pool: self, storage: storage)
  }

  fileprivate func putBack(_ storage: Scratch) {
    precondition(free == nil && storage.checkedOut)
    storage.checkedOut = false
    free = storage
    returns += 1
  }

  func close() {
    precondition(free != nil)
    free = nil
  }
}

struct Lease: ~Copyable {
  let pool: Pool
  let storage: Scratch

  deinit { pool.putBack(storage) }

  borrowing func view(count: Int) -> ByteView {
    ByteView(storage: storage, generation: storage.generation, count: count)
  }

  borrowing func set(_ index: Int, _ value: UInt8) {
    precondition(storage.checkedOut)
    storage.bytes[index] = value
  }
}

struct Record {
  let kind: UInt8
  let value: UInt8
  let payload: ByteView
}

struct Frame: ~Copyable {
  let lease: Lease
  let length: Int

  borrowing func decode() throws -> Record {
    guard length == 2 else { throw Fault("WrongLength") }
    let payload = lease.view(count: length)
    return Record(kind: payload[0], value: payload[1], payload: payload)
  }
}

final class Framed {
  let input: [UInt8]
  let pool: Pool
  private(set) var cursor = 0
  private(set) var frames = 0

  init(input: [UInt8], pool: Pool) {
    self.input = input
    self.pool = pool
  }

  func next() throws -> Frame? {
    guard cursor < input.count else { return nil }
    let length = Int(input[cursor])
    cursor += 1
    let lease = try pool.checkout()
    guard length <= lease.storage.bytes.count else { throw Fault("TooLong") }
    guard length <= input.count - cursor else { throw Fault("Truncated") }
    for i in 0..<length { lease.set(i, input[cursor + i]) }
    cursor += length
    frames += 1
    return Frame(lease: consume lease, length: length)
  }
}

// Each rejected frame dies before the next checkout. The accepted frame, including
// its original noncopyable lease, is returned, rather than a payload substitute.
func nextSelected<P: RecordPredicate>(_ source: Framed, _ predicate: P) throws -> Frame? {
  while let frame = try source.next() {
    if try predicate.includes(frame.decode()) { return consume frame }
  }
  return nil
}

protocol RecordPredicate {
  func includes(_ record: Record) -> Bool
}

struct Selection: RecordPredicate {
  let minimum: UInt8
  func includes(_ record: Record) -> Bool {
    record.kind == 1 && record.value >= minimum
  }
}
