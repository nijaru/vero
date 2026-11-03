// Focused controls supplement the shared CLI corpus; they inspect resource and
// progress invariants that cannot be inferred from a final JSON snapshot.
func require(_ condition: @autoclosure () -> Bool, _ message: String) {
  if !condition() {
    try? writeHost(2, Array("FAILED: \(message)\n".utf8))
    fatalError(message)
  }
}

func release<T: ~Copyable>(_ value: consuming T) {}

final class Scripted: ProgressWriter {
  var calls = 0
  var output: [UInt8] = []
  var steps: [Progress]
  init(_ steps: [Progress]) { self.steps = steps }
  func writeSome(_ input: ArraySlice<UInt8>) -> Progress {
    calls += 1
    let step = steps.removeFirst()
    output.append(contentsOf: input.prefix(step.accepted))
    return step
  }
  func flush() -> String? { nil }
}

final class Lifetime {
  var destroyed = 0
  var flushes = 0
}

final class TrackedSink: ProgressWriter {
  let state: Lifetime
  init(_ state: Lifetime) { self.state = state }
  deinit { state.destroyed += 1 }
  func writeSome(_ input: ArraySlice<UInt8>) -> Progress { Progress(0, "Refused") }
  func flush() -> String? {
    state.flushes += 1
    return "Downstream"
  }
}

func leaseControls() throws {
  let backing = Scratch()
  let pool = Pool(backing)
  let lease = try pool.checkout()
  let old = lease.view(count: 4)
  let identity = ObjectIdentifier(lease.storage)
  do {
    let unexpected = try pool.checkout()
    release(consume unexpected)
    preconditionFailure("double checkout")
  } catch let error as Fault { require(error.reason == "NoBuffer", "checkout error") }
  let target = Bounded<Lease>(limit: 0)
  switch target.insert(consume lease) {
  case .accepted: preconditionFailure("expected refusal")
  case .refused(let actual, let cause):
    require(cause == "Policy", "policy cause")
    require(ObjectIdentifier(actual.storage) == identity, "actual refused resource")
    actual.set(0, 7)
    release(consume actual)
  }
  require(!old.isValid, "released view invalidated while backing remains alive")
  let again = try pool.checkout()
  again.set(0, 99)
  require(ObjectIdentifier(again.storage) == identity, "scratch reused")
  require(!old.isValid && backing.bytes[0] == 99, "generation blocks stale view")
  release(consume again)
  require(pool.checkouts == 2 && pool.returns == 2, "balanced leases")
  pool.close()
  require(backing.bytes[0] == 99, "backing alive after pool close")
}

func progressControls() {
  let scripted = Scripted([Progress(1), Progress(1, "Refused")])
  let combined = writeAll(scripted, [10, 20, 30, 40][...])
  require(combined.accepted == 2 && combined.error == "Refused", "cumulative prefix")
  require(scripted.output == [10, 20], "no replay or suffix acceptance")

  let zero = Scripted([Progress(0)])
  let stopped = writeAll(zero, [10][...])
  require(stopped.accepted == 0 && stopped.error == "NoProgress", "zero progress")
  require(zero.calls == 1, "zero progress terminates")

  let memory = Memory()
  let output = Buffered(PrefixError(memory))
  require(writeAll(output, [10, 20][...]).error == nil, "initial buffer fill")
  let refused = output.writeSome([30, 40][...])
  require(refused.accepted == 0 && refused.error == "Refused", "new input not accepted")
  require(memory.output == [10] && output.pending == [20], "old suffix retained")
  require(writeAll(output, [30, 40][...]).error == nil, "retry new input")
  require(output.flush() == nil && memory.output == [10, 20, 30, 40], "retry exact bytes")
}

func completionControls() throws {
  let destroyed = DestructionCount()
  let lifetime = Lifetime()
  weak var weakSink: TrackedSink?
  let output: Output = {
    let sink = TrackedSink(lifetime)
    weakSink = sink
    return Output(sink)
  }()
  weak var originalBuffer: Buffered?
  let result = try withOutput(consume output) { buffer in
    originalBuffer = buffer
    require(writeAll(buffer, [7][...]).error == nil, "body buffered")
    return Guard(count: destroyed)
  }
  require(destroyed.value == 1, "held success disposed before returning failure")
  switch consume result {
  case .done: preconditionFailure("expected failure")
  case .failed(let held, let error):
    require(error == "Refused" && held.buffer.pending == [7], "live completion suffix")
    withExtendedLifetime(held) {
      require(held.buffer === originalBuffer, "error retains same buffer object")
      require(weakSink != nil && lifetime.destroyed == 0, "error retains actual sink")
    }
    release(consume held)
  }
  require(weakSink == nil && lifetime.destroyed == 1, "sink released with error")
  require(lifetime.flushes == 0, "failed drain never calls flush")

  let memory = Memory()
  do {
    let result: Completion<Guard> = try withOutput(Output(memory)) { buffer in
      _ = writeAll(buffer, [9][...])
      throw Fault("Body")
    }
    release(consume result)
    preconditionFailure("body should fail")
  } catch let error as Fault { require(error.reason == "Body", "body error preserved") }
  require(memory.output.isEmpty && memory.flushes == 0, "body failure does not flush")
}

func reloadControls() throws {
  var input = Array("a=old\nb=keep\npadding=".utf8)
  input.append(contentsOf: repeatElement(120, count: 8191 - input.count))
  input.append(10)
  var current = try Records(consume input)
  var first: ArraySlice<UInt8>? = current.find("a")!.value
  var second: ArraySlice<UInt8>? = current.find("b")!.value
  require(first!.count + second!.count == 7, "selected payload size")

  do {
    let next = try Records(Array("a=broken".utf8))
    current = consume next
    preconditionFailure("malformed reload should fail")
  } catch let error as ParseFailure {
    // The parser returns this diagnostic, not the rejected input array.
    require(error.reason == "missing newline" && error.offset == 8, "reload diagnostic")
  }
  require(current.find("a")!.value.elementsEqual("old".utf8), "failed reload keeps current")
  require(first!.elementsEqual("old".utf8), "failed reload keeps first cache")
  require(second!.elementsEqual("keep".utf8), "failed reload keeps second cache")

  let next = try Records(Array("a=new\nb=fresh\n".utf8))
  var oldBytes = current.intoBytes()
  current = consume next
  require(oldBytes.count == 8192, "old input size")
  // Compare addresses only while both buffers are alive. These slices retain
  // the recovered array's backing, not separate seven-byte payload copies.
  oldBytes.withUnsafeBufferPointer { whole in
    first!.withUnsafeBufferPointer { part in
      require(part.baseAddress == whole.baseAddress!.advanced(by: 2), "first shares backing")
    }
    second!.withUnsafeBufferPointer { part in
      require(part.baseAddress == whole.baseAddress!.advanced(by: 8), "second shares backing")
    }
  }

  oldBytes[2] = 110
  let edited = try Records(consume oldBytes)
  require(edited.find("a")!.value.elementsEqual("nld".utf8), "recovered input can be edited")
  release(consume edited)
  require(first!.elementsEqual("old".utf8), "COW preserves old first cache")
  require(second!.elementsEqual("keep".utf8), "old second cache survives")
  require(current.find("a")!.value.elementsEqual("new".utf8), "new version is independent")
  require(current.find("b")!.value.elementsEqual("fresh".utf8), "new second value")

  first = nil
  require(second!.elementsEqual("keep".utf8), "one cache survives releasing the other")
  second = nil
  require(current.find("a")!.value.elementsEqual("new".utf8), "cache release leaves current")
}

@main
struct Tests {
  static func main() throws {
    try leaseControls()
    progressControls()
    try completionControls()
    try reloadControls()
    print("Swift focused controls passed")
  }
}
