module drivers

import storage
import source
import process
import writer
import std/core/unsafe

fun json(fields: list<(string,string)>)
  "{" ++ fields.map(fn(field) "\"" ++ field.fst ++ "\":" ++ field.snd).join(",") ++ "}"
fun numbers(xs: list<int>)
  "[" ++ xs.map(fn(i) i.show).join(",") ++ "]"
fun row-json(r: row)
  json([("value",r.value.show),("payload",numbers(r.payload))])
fun rows-json(rows: list<row>)
  "[" ++ rows.map(row-json).join(",") ++ "]"
fun quoted(s: string)
  "\"" ++ s ++ "\""
fun boolean(b: bool)
  if b then "true" else "false"

fun records-case(name: string, input: bytes): <exn,div> string
  with run
  val backing = scratch()
  val pool = new-pool(backing)
  val source = new-source(input,pool)
  val stats = new-stats()
  val audit = new-audit()
  val rows : bounded<_,row> = new-store(if name == "refused_item" then 1 else 8)
  val refused = ref(Nothing)
  val sink = new-memory()
  val buffered-output = new-buffered(sink.memory-writer)
  val minimum = if name == "threshold" then 20 else 10
  val result = with-buffer(buffered-output,
    fn(b) forward(fn() source.next, source/decode, source/release, threshold(minimum),
      fn(accepted,value) audit.account(stats,accepted,value), fn(row) rows.insert(row),
      stats,refused,b.buffered-writer),
    fn(_) ())
  if name == "success" || name == "threshold" then
    match result
      Finished(report,_) ->
        val l = pool.checkout
        l.get.put(3,99)
        l.release
        val again = pool.checkout
        val reused = again.get.at(3) == 99
        again.release
        pool.close
        json([("accepted",report.accepted.show),("sum",report.sum.show),
          ("checksum",report.checksum.show),("audit_calls",(!audit.calls).show),
          ("frames",(!source.frames).show),("rows",rows-json(!rows.items)),
          ("output",numbers(!sink.output)),("flushes",(!sink.flushes).show),
          ("reused",boolean(reused)),("backing",backing.at(3).show),
          ("checkouts",(!pool.checkouts).show),("returns",(!pool.returns).show)])
      _ -> throw("expected success")
  elif name == "refused_item" then
    match result
      Body-failed(err) ->
        match !refused
          Nothing -> throw("expected actual refused row")
          Just(row) -> json([("error",quoted(err)),("refused",row-json(row)),
            ("rows",rows-json(!rows.items)),("accepted",(!stats.accepted).show),
            ("sum",(!stats.sum).show),("audit_calls",(!audit.calls).show),
            ("output",numbers(!sink.output)),("pool_reusable",boolean(pool.reusable))])
      _ -> throw("expected refusal")
  else
    match result
      Body-failed(err) -> json([("error",quoted(err)),("cursor",(!source.cursor).show),
        ("rows",rows-json(!rows.items)),("output",numbers(!sink.output)),
        ("pool_reusable",boolean(pool.reusable))])
      _ -> throw("expected body failure")

fun borrowed-refusal(): <exn,div> string
  with run
  val backing = scratch()
  val pool = new-pool(backing)
  val lease = pool.checkout
  val store = new-store(0)
  match store.insert(lease)
    Nothing -> throw("expected refusal")
    Just(actual) ->
      val identity = unsafe-ptr-eq(lease,actual)
      val resource = actual.get
      resource.put(0,7)
      actual.release
      val again = pool.checkout
      val reused = resource.same(again.get)
      val value = again.get.at(0)
      again.release
      pool.close
      json([("refused_identity",boolean(identity)),("reused",boolean(reused)),("value",value.show)])

fun retry(name: string): <exn,div> string
  with run
  val allowance = if name == "partial_write_retry" then 1 else -1
  val failures = if name == "empty_buffer_retries_flush" then 1 else 0
  val sink = new-memory(allowance,failures,name == "error_with_prefix_retry")
  val b = new-buffered(sink.memory-writer)
  val p = write-all(b.buffered-writer,[10,20])
  if p.fault != "" then throw("body failed")
  if b.finish == "" then throw("expected failed completion")
  val accepted = (!sink.output).length
  val pending-text = numbers(!b.pending)
  if b.finish != "" then throw("retry failed")
  json([("accepted_before_retry",accepted.show),("pending_before_retry",pending-text),
    ("output",numbers(!sink.output)),("flushes",(!sink.flushes).show)])

fun completion-failure(): <exn,div> string
  with run
  val destroyed = ref(0)
  val live = ref(True)
  val sink = new-memory(-1,1)
  val b = new-buffered(sink.memory-writer)
  val result = with-buffer(b,
    fn(output) {
      val p = write-all(output.buffered-writer,[9])
      if p.fault == "" then Ok(live) else Error(p.fault)
    },
    fn(guard) {
      if not(!guard) then throw("double destruction")
      guard.set(False)
      destroyed.set(!destroyed + 1)
    })
  match result
    Finish-failed(_,failed) -> json([("output",numbers(!sink.output)),
      ("destroyed",(!destroyed).show),("flushes",(!sink.flushes).show),
      ("pending",numbers(!failed.pending))])
    _ -> throw("expected failed completion")

pub fun pipeline(name: string, input: bytes): <exn,div> string
  if name == "borrowed_refusal" then borrowed-refusal()
  elif name == "partial_write_retry" || name == "error_with_prefix_retry" || name == "empty_buffer_retries_flush" then retry(name)
  elif name == "completion_failure_destroys_success" then completion-failure()
  elif name == "success" || name == "threshold" || name == "refused_item" ||
       name == "parse_error_returns_buffer" || name == "too_long_returns_buffer" ||
       name == "truncated_returns_buffer" then records-case(name,input)
  else throw("unknown pipeline case")
