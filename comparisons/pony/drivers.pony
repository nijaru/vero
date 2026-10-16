class Json
  let text: String ref = String.>push(123)
  var first: Bool = true
  fun ref field(name: String, value: String box): Json =>
    if not first then text.push(44) end
    first = false
    text.push(34); text.append(name); text.append("\":"); text.append(value)
    this
  fun ref number(name: String, value: USize): Json => field(name, value.string())
  fun ref boolean(name: String, value: Bool): Json => field(name, value.string())
  fun ref quoted(name: String, value: String): Json => field(name, "\"" + value + "\"")
  fun string(): String iso^ => text.clone().>push(125)

primitive Observe
  fun bytes(bytes': Array[U8] box): String iso^ =>
    let text = recover String.>push(91) end
    var first = true
    for b in bytes'.values() do
      if not first then text.push(44) end
      first = false; text.append(b.string())
    end
    text.push(93); consume text
  fun row(r: Row box): String iso^ =>
    Json.>number("value", r.value.usize()).>field("payload", bytes(r.payload)).string()
  fun rows(items: Array[Row] box): String iso^ =>
    let text = recover String.>push(91) end
    var first = true
    for r in items.values() do
      if not first then text.push(44) end
      first = false; text.append(row(r))
    end
    text.push(93); consume text

primitive Drivers
  fun reusable(pool: Pool): Bool =>
    try let l = pool.checkout()?; l.release()?; true else false end

  fun run(name: String, input: Array[U8]): String ? =>
    if name == "borrowed_refusal" then return _borrowed()? end
    if (name == "partial_write_retry") or (name == "error_with_prefix_retry") or
      (name == "empty_buffer_retries_flush") then return _retry(name)? end
    if name == "completion_failure_destroys_success" then return _completion()? end
    if (name != "success") and (name != "threshold") and (name != "refused_item") and
      (name != "parse_error_returns_buffer") and (name != "too_long_returns_buffer") and
      (name != "truncated_returns_buffer") then error end
    let pool: Pool = Pool
    let source = Framed(input, pool)
    let minimum: U8 = if name == "threshold" then 20 else 10 end
    let processor = Processor[Frame](source, minimum)
    let limit: USize = if name == "refused_item" then 1 else 8 end
    let rows = Bounded[Row](limit)
    let sink: Memory = Memory
    let result = processor.run(rows, sink)
    let json: Json = Json
    if (name == "success") or (name == "threshold") then
      if result.fault != "" then error end
      let report = (result.value as Held[Report]).item
      let first = pool.checkout()?
      first.put(3, 99)?; first.release()?
      let second = pool.checkout()?
      let reused = second.at(3)? == 99
      second.release()?
      let detached = pool.close()?
      json.number("accepted", processor.stats.accepted).number("sum", processor.stats.sum)
        .number("checksum", report.checksum).number("audit_calls", processor.audit.calls)
        .number("frames", source.frames).field("rows", Observe.rows(rows.items))
        .field("output", Observe.bytes(sink.bytes)).number("flushes", sink.flushes)
        .boolean("reused", reused).number("backing", detached(3)?.usize())
        .number("checkouts", pool.checkouts).number("returns", pool.returns)
    elseif name == "refused_item" then
      if result.fault != "Policy" then error end
      let refused = processor.refused as Row
      json.quoted("error", result.fault).field("refused", Observe.row(refused))
        .field("rows", Observe.rows(rows.items)).number("accepted", processor.stats.accepted)
        .number("sum", processor.stats.sum).number("audit_calls", processor.audit.calls)
        .field("output", Observe.bytes(sink.bytes)).boolean("pool_reusable", reusable(pool))
    else
      if result.fault == "" then error end
      json.quoted("error", result.fault).number("cursor", source.cursor)
        .field("rows", Observe.rows(rows.items)).field("output", Observe.bytes(sink.bytes))
        .boolean("pool_reusable", reusable(pool))
    end
    json.string()

  fun _borrowed(): String ? =>
    let pool: Pool = Pool
    let lease = pool.checkout()?
    let store = Bounded[Lease](0)
    let failure = store.insert(lease) as Refused[Lease]
    let identity = failure.item is lease
    failure.item.put(0, 7)?
    let backing = failure.item.backing
    failure.item.release()?
    let again = pool.checkout()?
    let reused = again.backing is backing
    let value = again.at(0)?
    again.release()?; pool.close()?
    Json.>boolean("refused_identity", identity).>boolean("reused", reused)
      .>number("value", value.usize()).string()

  fun _retry(name: String): String ? =>
    let allowance: ISize = if name == "partial_write_retry" then 1 else -1 end
    let failures: USize = if name == "empty_buffer_retries_flush" then 1 else 0 end
    let sink: Memory = Memory(allowance, failures, name == "error_with_prefix_retry")
    let buffer = Buffered(sink)
    let bytes: Array[U8] = [10; 20]
    if WriteAll(buffer, bytes).fault != "" then error end
    if buffer.finish() == "" then error end
    let accepted = sink.bytes.size()
    let pending: String val = Observe.bytes(buffer.pending)
    if buffer.finish() != "" then error end
    Json.>number("accepted_before_retry", accepted).>field("pending_before_retry", pending)
      .>field("output", Observe.bytes(sink.bytes)).>number("flushes", sink.flushes).string()

  fun _completion(): String ? =>
    let guard: Guard = Guard
    let sink: Memory = Memory(-1, 1)
    let result = WithBuffer[Guard](Buffered(sink),
      {ref(b: Buffered): (Held[Guard] | String) =>
        let bytes: Array[U8] = [9]
        let p = WriteAll(b, bytes)
        if p.fault == "" then Held[Guard](guard) else p.fault end },
      {ref(g: Guard) => try g.destroy()? end })
    if result.fault == "" then error end
    Json.>field("output", Observe.bytes(sink.bytes)).>number("destroyed", guard.destroyed)
      .>number("flushes", sink.flushes).>field("pending", Observe.bytes(result.output.pending)).string()
