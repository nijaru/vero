func reusable(_ pool: Pool) -> Bool {
  do {
    let lease = try pool.checkout()
    _ = lease.view(count: 4)
    return true
  } catch { return false }
}

private func setSentinel(_ pool: Pool) throws {
  let lease = try pool.checkout()
  lease.set(3, 99)
}

private func checkSentinel(_ pool: Pool) throws -> Bool {
  let lease = try pool.checkout()
  return lease.view(count: 4)[3] == 99
}

func pipelineRecords(_ name: String, _ input: [UInt8]) throws -> [String: Any] {
  let backing = Scratch()
  let pool = Pool(backing)
  let source = Framed(input: input, pool: pool)
  let processor = Processor(
    source: source, config: Config(minimum: name == "threshold" ? 20 : 10, enabled: true))
  let rows = Bounded<Row>(limit: name == "refused_item" ? 1 : 8)
  let sink = Memory()
  do {
    let completion = try processor.run(target: rows, sink: sink)
    switch consume completion {
    case .done(let report, _):
      guard name == "success" || name == "threshold" else { throw Fault("expected error") }
      try setSentinel(pool)
      let reused = try checkSentinel(pool)
      pool.close()
      return [
        "accepted": report.accepted, "sum": report.sum, "checksum": report.checksum,
        "audit_calls": processor.audit.calls, "frames": source.frames,
        "rows": rows.json, "output": sink.output.map(Int.init), "flushes": sink.flushes,
        "reused": reused, "backing": Int(backing.bytes[3]),
        "checkouts": pool.checkouts, "returns": pool.returns,
      ]
    case .failed(_, let error): throw Fault(error)
    }
  } catch let refusal as RowRefusal {
    return [
      "error": refusal.cause, "refused": refusal.item.json, "rows": rows.json,
      "accepted": processor.stats.accepted, "sum": processor.stats.sum,
      "audit_calls": processor.audit.calls, "output": sink.output.map(Int.init),
      "pool_reusable": reusable(pool),
    ]
  } catch let error as Fault {
    if name == "success" || name == "threshold" { throw error }
    return [
      "error": error.reason, "cursor": source.cursor, "rows": rows.json,
      "output": sink.output.map(Int.init), "pool_reusable": reusable(pool),
    ]
  }
}

private func mutateRefused(_ pool: Pool) throws -> ObjectIdentifier {
  let lease = try pool.checkout()
  let identity = ObjectIdentifier(lease.storage)
  let store = Bounded<Lease>(limit: 0)
  switch store.insert(consume lease) {
  case .accepted: throw Fault("expected refusal")
  case .refused(let actual, _):
    precondition(ObjectIdentifier(actual.storage) == identity)
    actual.set(0, 7)
    return ObjectIdentifier(actual.storage)
  }
}

func borrowedRefusal() throws -> [String: Any] {
  let backing = Scratch()
  let pool = Pool(backing)
  let identity = try mutateRefused(pool)
  let lease = try pool.checkout()
  return [
    "refused_identity": ObjectIdentifier(backing) == identity,
    "reused": ObjectIdentifier(lease.storage) == identity,
    "value": Int(lease.view(count: 4)[0]),
  ]
}

func retryOutput(_ name: String) throws -> [String: Any] {
  let memory = Memory(
    allowance: name == "partial_write_retry" ? 1 : nil,
    flushFailures: name == "empty_buffer_retries_flush" ? 1 : 0)
  let sink: any ProgressWriter = name == "error_with_prefix_retry" ? PrefixError(memory) : memory
  let output = Output(sink)
  let step = writeAll(output.buffer, [10, 20][...])
  if let error = step.error { throw Fault(error) }
  switch output.finish() {
  case .flushed: throw Fault("expected completion failure")
  case .failed(let held, _):
    let accepted = memory.output.count
    let pending = held.buffer.pending.map(Int.init)
    switch held.finish() {
    case .failed(_, let error): throw Fault(error)
    case .flushed:
      return [
        "accepted_before_retry": accepted, "pending_before_retry": pending,
        "output": memory.output.map(Int.init), "flushes": memory.flushes,
      ]
    }
  }
}

final class DestructionCount { var value = 0 }

struct Guard: ~Copyable {
  let count: DestructionCount
  deinit { count.value += 1 }
}

func completionFailure() throws -> [String: Any] {
  let destroyed = DestructionCount()
  let sink = Memory(flushFailures: 1)
  let result = try withOutput(Output(sink)) { output in
    let step = writeAll(output, [9][...])
    if let error = step.error { throw Fault(error) }
    return Guard(count: destroyed)
  }
  switch consume result {
  case .done: throw Fault("expected completion failure")
  case .failed(let held, _):
    return [
      "output": sink.output.map(Int.init), "destroyed": destroyed.value,
      "flushes": sink.flushes, "pending": held.buffer.pending.map(Int.init),
    ]
  }
}

func runPipeline(_ name: String, _ input: [UInt8]) throws -> [String: Any] {
  switch name {
  case "success", "threshold", "refused_item", "parse_error_returns_buffer",
    "too_long_returns_buffer", "truncated_returns_buffer":
    return try pipelineRecords(name, input)
  case "borrowed_refusal": return try borrowedRefusal()
  case "partial_write_retry", "error_with_prefix_retry", "empty_buffer_retries_flush":
    return try retryOutput(name)
  case "completion_failure_destroys_success": return try completionFailure()
  default: throw Fault("unknown case")
  }
}
