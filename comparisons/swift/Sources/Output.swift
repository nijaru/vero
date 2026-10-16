struct Progress {
  let accepted: Int
  let error: String?
  init(_ accepted: Int, _ error: String? = nil) {
    self.accepted = accepted
    self.error = error
  }
}

protocol ProgressWriter: AnyObject {
  func writeSome(_ input: ArraySlice<UInt8>) -> Progress
  func flush() -> String?
}

func writeAll(_ writer: any ProgressWriter, _ input: ArraySlice<UInt8>) -> Progress {
  var done = 0
  while done < input.count {
    let step = writer.writeSome(input.dropFirst(done))
    precondition(step.accepted >= 0 && step.accepted <= input.count - done)
    done += step.accepted
    if let error = step.error { return Progress(done, error) }
    if step.accepted == 0 { return Progress(done, "NoProgress") }
  }
  return Progress(done)
}

final class Memory: ProgressWriter {
  private let capacity: Int
  private(set) var output: [UInt8] = []
  var allowance: Int?
  var flushFailures: Int
  private(set) var flushes = 0

  init(capacity: Int = 8, allowance: Int? = nil, flushFailures: Int = 0) {
    self.capacity = capacity
    self.allowance = allowance
    self.flushFailures = flushFailures
  }

  func writeSome(_ input: ArraySlice<UInt8>) -> Progress {
    guard !input.isEmpty else { return Progress(0) }
    if allowance == 0 {
      allowance = nil
      return Progress(0, "Refused")
    }
    let n = min(input.count, capacity - output.count, allowance ?? input.count)
    guard n > 0 else { return Progress(0, "NoSpace") }
    output.append(contentsOf: input.prefix(n))
    if let remaining = allowance { allowance = remaining - n }
    return Progress(n)
  }

  func flush() -> String? {
    flushes += 1
    if flushFailures > 0 {
      flushFailures -= 1
      return "Downstream"
    }
    return nil
  }
}

final class PrefixError: ProgressWriter {
  let sink: any ProgressWriter
  private var armed = true
  init(_ sink: any ProgressWriter) { self.sink = sink }

  func writeSome(_ input: ArraySlice<UInt8>) -> Progress {
    if armed && !input.isEmpty {
      armed = false
      let step = sink.writeSome(input.prefix(1))
      return Progress(step.accepted, step.error ?? "Refused")
    }
    return sink.writeSome(input)
  }

  func flush() -> String? { sink.flush() }
}

final class Buffered: ProgressWriter {
  let sink: any ProgressWriter
  private(set) var pending: [UInt8] = []

  init(_ sink: any ProgressWriter) { self.sink = sink }

  private func drain() -> Progress {
    let step = writeAll(sink, pending[...])
    pending.removeFirst(step.accepted)
    return step
  }

  func writeSome(_ input: ArraySlice<UInt8>) -> Progress {
    guard !input.isEmpty else { return Progress(0) }
    if pending.count == 2 {
      let step = drain()
      // Old drain progress must not be reported as acceptance of NEW input.
      if let error = step.error { return Progress(0, error) }
    }
    let n = min(input.count, 2 - pending.count)
    pending.append(contentsOf: input.prefix(n))
    return Progress(n)
  }

  func flush() -> String? {
    if let error = drain().error { return error }
    return sink.flush()
  }
}

// A noncopyable handle transfers the actual live buffer on completion failure.
// ARC references inside it retain the real sink; there is no destructor flush.
struct Output: ~Copyable {
  let buffer: Buffered
  init(_ sink: any ProgressWriter) { buffer = Buffered(sink) }
  init(buffer: Buffered) { self.buffer = buffer }

  consuming func finish() -> Finish {
    if let error = buffer.flush() {
      return .failed(Output(buffer: buffer), error)
    }
    return .flushed(buffer.sink)
  }
}

enum Finish: ~Copyable {
  case flushed(any ProgressWriter)
  case failed(Output, String)
}

enum Completion<T: ~Copyable>: ~Copyable {
  case done(T, any ProgressWriter)
  case failed(Output, String)
}

func withOutput<T: ~Copyable>(
  _ output: consuming Output,
  body: (Buffered) throws -> T
) throws -> Completion<T> {
  let value = try body(output.buffer)
  // On a body error, output simply dies: no implicit flush. On a completion
  // error, value dies here even if T owns a noncopyable resource.
  switch output.finish() {
  case .flushed(let sink): return .done(consume value, sink)
  case .failed(let held, let error): return .failed(consume held, error)
  }
}
