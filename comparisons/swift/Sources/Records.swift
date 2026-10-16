struct ParseFailure: Error {
  let reason: String
  let offset: Int
}

private struct Span {
  let start: Int
  let equals: Int
  let end: Int
}

struct Entry {
  let key: ArraySlice<UInt8>
  let value: ArraySlice<UInt8>
}

// The index owns the original COW array and offsets. Entries share that array.
// Swift does not tie Entry's lifetime statically to this noncopyable owner.
struct Records: ~Copyable {
  private var input: [UInt8]
  private var spans: [Span] = []

  init(_ input: consuming [UInt8]) throws {
    self.input = consume input
    var start = 0
    var equals: Int?
    for (i, byte) in self.input.enumerated() {
      if byte == 10 {
        guard let eq = equals else {
          throw ParseFailure(reason: "missing equals", offset: start)
        }
        spans.append(Span(start: start, equals: eq, end: i))
        start = i + 1
        equals = nil
      } else if equals == nil {
        if byte == 61 && i > start {
          equals = i
        } else if !Self.keyByte(byte) {
          throw ParseFailure(reason: "invalid byte", offset: i)
        }
      } else if byte < 32 || byte > 126 {
        throw ParseFailure(reason: "invalid byte", offset: i)
      }
    }
    guard start == self.input.count else {
      throw ParseFailure(reason: "missing newline", offset: self.input.count)
    }
  }

  private static func keyByte(_ byte: UInt8) -> Bool {
    (65...90).contains(byte) || (97...122).contains(byte)
      || (48...57).contains(byte) || byte == 95
  }

  var count: Int { spans.count }

  borrowing func entry(_ index: Int) -> Entry {
    let span = spans[index]
    return Entry(key: input[span.start..<span.equals], value: input[(span.equals + 1)..<span.end])
  }

  borrowing func find(_ key: String) -> Entry? {
    for i in spans.indices {
      let entry = entry(i)
      if entry.key.elementsEqual(key.utf8) { return entry }
    }
    return nil
  }

  consuming func intoBytes() -> [UInt8] { input }
}
