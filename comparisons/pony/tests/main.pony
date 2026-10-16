use app = ".."

actor Main
  new create(env: Env) =>
    let tests: Controls = Controls
    try
      tests.run()?
      env.out.print("Pony focused controls passed")
    else
      env.err.print("focused control failed: " + tests.current)
      env.exitcode(1)
    end

// First a short success, then an error accepting another byte in that SAME call.
class Combined is app.Writer
  let bytes: Array[U8] = Array[U8]
  var calls: USize = 0
  var flushes: USize = 0
  fun ref write_some(input: Array[U8] box, start: USize, count: USize): app.Progress =>
    if count == 0 then return app.Progress(0) end
    calls = calls + 1
    try bytes.push(input(start)?) else return app.Progress(0, "BadInput") end
    if calls == 2 then app.Progress(1, "Injected") else app.Progress(1) end
  fun ref flush(): String => flushes = flushes + 1; ""

class Stalling is app.Writer
  let memory: app.Memory = app.Memory
  var enabled: Bool = true
  fun ref write_some(input: Array[U8] box, start: USize, count: USize): app.Progress =>
    if enabled then app.Progress(0) else memory.write_some(input, start, count) end
  fun ref flush(): String => memory.flush()

class Controls
  var current: String = "startup"
  fun ref require(name: String, condition: Bool) ? =>
    current = name
    if not condition then error end

  fun ref run() ? =>
    _records()?
    _resources()?
    _progress()?
    _completion()?
    _body_failure()?

  fun ref _records() ? =>
    current = "record recovery"
    let bytes: Array[U8] = [97; 61; 111; 108; 100; 10]
    let index = app.Parse(bytes)? as app.Index
    let original = index.recover_bytes()?
    require("original owner identity", original is bytes)?
    original(2)? = 110
    let again = app.Parse(original)? as app.Index
    let span = again.find("a")? as app.Span
    require("recovery value", again.value(span)? == "nld")?
    let rejected = try index.find("a")?; false else true end
    require("consumed index rejects observations", rejected)?

  fun ref _resources() ? =>
    current = "resource leases"
    let pool: app.Pool = app.Pool
    let first = pool.checkout()?
    first.put(0, 7)?
    let raw = first.backing // All backing remains live for the alias observation.
    let blocked = try pool.checkout()?; false else true end
    require("held lease blocks checkout", blocked)?
    let store = app.Bounded[app.Lease](0)
    let refused = store.insert(first) as app.Refused[app.Lease]
    require("generic refused resource identity", refused.item is first)?
    refused.item.release()?
    let stale_rejected = try first.at(0)?; false else true end
    require("released lease rejects access", stale_rejected)?
    let second = pool.checkout()?
    second.put(0, 9)?
    require("same live backing reused", second.backing is raw)?
    require("raw alias sees later mutation", raw(0)? == 9)?
    second.release()?
    require("actual checkout return counters", (pool.checkouts == 2) and (pool.returns == 2))?
    let detached = pool.close()?
    require("close detaches actual resource", (detached is raw) and not pool.available())?
    let closed_rejected = try pool.checkout()?; false else true end
    require("closed pool rejects checkout", closed_rejected)?

    let input: Array[U8] = [2; 0; 8; 2; 1; 30; 2; 1; 40]
    let next_pool: app.Pool = app.Pool
    let source = app.Framed(input, next_pool)
    let predicate = {(r: app.Decoded box): Bool => r.kind == 1 }
    let selected = app.Select[app.Frame](source, predicate) as app.Frame
    require("returning filter skips rejected frame", source.frames == 2)?
    require("returned frame still owns actual loan", selected.lease.at(1)? == 30)?
    selected.release()?
    let later = app.Select[app.Frame](source, predicate) as app.Frame
    require("returning filter reuses scratch", later.lease.backing is selected.lease.backing)?
    require("selected contents", later.lease.at(1)? == 40)?
    later.release()?
    require("returning filter end", app.Select[app.Frame](source, predicate) is None)?

  fun ref _progress() ? =>
    current = "writer progress"
    let invalid: app.Memory = app.Memory
    let short_input: Array[U8] = [10; 20]
    let rejected = invalid.write_some(short_input, 1, 2)
    require("invalid span rejects before copying a prefix", (rejected.accepted == 0) and (rejected.fault == "InvalidInput") and (invalid.bytes.size() == 0))?
    let sink: Combined = Combined
    let input: Array[U8] = [10; 20; 30]
    let p = app.WriteAll(sink, input)
    require("cumulative prior success plus error prefix", (p.accepted == 2) and (p.fault == "Injected"))?
    require("exact accepted prefix", app.Observe.bytes(sink.bytes) == "[10,20]")?
    let retry = app.WriteAll(sink, input, p.accepted, input.size() - p.accepted)
    require("retry exact suffix", (retry.accepted == 1) and (app.Observe.bytes(sink.bytes) == "[10,20,30]"))?

    let combined: Combined = Combined
    let b = app.Buffered(combined)
    let old: Array[U8] = [10; 20]
    let fresh: Array[U8] = [30]
    require("buffer takes old bytes", app.WriteAll(b, old).accepted == 2)?
    let failed = app.WriteAll(b, fresh)
    require("old drain error accepts no new input", (failed.accepted == 0) and (failed.fault == "Injected"))?
    require("same-call prefix consumed all pending", b.pending.size() == 0)?
    require("no implicit flush on write error", combined.flushes == 0)?
    require("retry fresh input once", app.WriteAll(b, fresh).accepted == 1)?
    require("complete after old drain failure", b.finish() == "")?
    require("no accepted prefix replay", app.Observe.bytes(combined.bytes) == "[10,20,30]")?

    let zero: Stalling = Stalling
    let stalled = app.Buffered(zero)
    app.WriteAll(stalled, old)
    let no_progress = app.WriteAll(stalled, fresh)
    require("zero progress terminates", (no_progress.accepted == 0) and (no_progress.fault == "NoProgress"))?
    require("zero progress preserves exact pending", app.Observe.bytes(stalled.pending) == "[10,20]")?
    zero.enabled = false
    require("live failed buffer retries", stalled.finish() == "")?
    require("zero retry contents", app.Observe.bytes(zero.memory.bytes) == "[10,20]")?

  fun ref _completion() ? =>
    current = "completion ownership"
    let success: app.Guard = app.Guard
    let sink: app.Memory = app.Memory
    let result = app.WithBuffer[app.Guard](app.Buffered(sink),
      {ref(b: app.Buffered): (app.Held[app.Guard] | String) => app.Held[app.Guard](success) },
      {ref(g: app.Guard) => try g.destroy()? end })
    require("successful completion transfers held value", ((result.value as app.Held[app.Guard]).item is success) and success.live)?
    require("success not destroyed early", success.destroyed == 0)?
    require("even empty successful completion flushes", sink.flushes == 1)?
    success.destroy()?
    require("caller destroys success once", success.destroyed == 1)?

    let guard: app.Guard = app.Guard
    let failed_sink: app.Memory = app.Memory(-1, 1)
    let failure = app.WithBuffer[app.Guard](app.Buffered(failed_sink),
      {ref(b: app.Buffered): (app.Held[app.Guard] | String) =>
        let bytes: Array[U8] = [9]
        app.WriteAll(b, bytes)
        app.Held[app.Guard](guard) },
      {ref(g: app.Guard) => try g.destroy()? end })
    require("completion failure destroys held success", (guard.destroyed == 1) and not guard.live)?
    require("completion failure retains live buffer", failure.output.live and (failure.fault == "Downstream"))?
    require("flush failure pending is exactly empty", failure.output.pending.size() == 0)?
    require("failed completion can retry flush", failure.output.finish() == "")?
    require("empty retry flushes again without replay", (failed_sink.flushes == 2) and (app.Observe.bytes(failed_sink.bytes) == "[9]"))?
    require("retry does not destroy held success twice", guard.destroyed == 1)?

  fun ref _body_failure() ? =>
    current = "body failure after intermediate drain"
    let input: Array[U8] = [2; 1; 10; 2; 1; 20; 2; 1; 30; 1; 1]
    let pool: app.Pool = app.Pool
    let source = app.Framed(input, pool)
    let processor = app.Processor[app.Frame](source, 10)
    let rows = app.Bounded[app.Row](8)
    let sink: app.Memory = app.Memory
    let result = processor.run(rows, sink)
    require("body failure reason", result.fault == "WrongLength")?
    require("body failure never completes sink", sink.flushes == 0)?
    require("previous emitted prefix cannot roll back", app.Observe.bytes(sink.bytes) == "[10,20]")?
    require("body failure discards only pending suffix", (result.output.pending.size() == 0) and not result.output.live)?
    require("body failure returns frame resource", pool.available() and (pool.checkouts == pool.returns))?
    require("rows explicitly own selected payload", (rows.items.size() == 3) and (app.Observe.bytes(rows.items(0)?.payload) == "[1,10]"))?
