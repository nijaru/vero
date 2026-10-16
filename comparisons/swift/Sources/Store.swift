struct Fault: Error {
  let reason: String
  init(_ reason: String) { self.reason = reason }
}

// Nodes permit noncopyable T without putting it into Swift's Copyable Array.
// Heap allocation/ARC are real costs; the limit is policy, not an OOM contract.
private final class Node<T: ~Copyable> {
  var item: T
  var next: Node<T>?
  init(_ item: consuming T) { self.item = consume item }
}

enum Insertion<T: ~Copyable>: ~Copyable {
  case accepted
  case refused(T, String)
}

final class Bounded<T: ~Copyable> {
  private var head: Node<T>?
  private var tail: Node<T>?
  private(set) var count = 0
  let limit: Int

  init(limit: Int) { self.limit = limit }

  func insert(_ item: consuming T) -> Insertion<T> {
    guard count < limit else { return .refused(consume item, "Policy") }
    let node = Node(consume item)
    if let tail { tail.next = node } else { head = node }
    tail = node
    count += 1
    return .accepted
  }

  func forEach(_ visit: (borrowing T) -> Void) {
    var current = head
    while let node = current {
      visit(node.item)
      current = node.next
    }
  }
}

struct Row {
  let value: UInt8
  let payload: [UInt8]

  init(_ record: Record) {
    value = record.value
    payload = record.payload.ownedCopy()
  }

  var json: [String: Any] { ["value": Int(value), "payload": payload.map(Int.init)] }
}

extension Bounded where T == Row {
  var json: [[String: Any]] {
    var result: [[String: Any]] = []
    forEach { result.append($0.json) }
    return result
  }
}

struct RowRefusal: Error {
  let item: Row
  let cause: String
}
