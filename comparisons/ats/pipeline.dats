#define ATS_DYNLOADFLAG 0
#include "share/atspre_staload.hats"
staload "host.sats"
staload "app.sats"
staload _ = "prelude/DATS/list_vt.dats"
staload _ = "prelude/DATS/array.dats"
staload _ = "prelude/DATS/arrayptr.dats"
#include "store.hats"
#include "source.hats"
#include "writer.hats"
#include "process.hats"
#include "json.hats"

fun buffer_address (buf: !buffer): ptr = let
  val+ @Buffer(a) = buf
  val address = arrayptr2ptr(a)
  prval () = fold@(buf)
in address end
fun pool_reusable (p: &pool): bool = let
  val buf = checkout(p)
  val () = release(p, buf)
in true end
fun sentinel (p: &pool): bool = let
  val first = checkout(p)
  val address = buffer_address(first)
  val () = buffer_set(first, 3, 99)
  val () = release(p, first)
  val second = checkout(p)
  val same = buffer_address(second) = address
  val value = buffer_get(second, 3)
  val () = release(p, second)
in same && (value = 99) end
fun pipeline_records (name: string): void = let
  val backing = arrayptr_make_elt<uchar>(i2sz(4), int2uchar0(0))
  var input_source: source = @{input=host_read("", 0), cursor=0, frames=0,
    pool= @{slot=Some_vt(Buffer(backing)), checkouts=0, returns=0}}
  var st: stats = @{accepted=0, sum=0, audit=0}
  val minimum: int = if name = "threshold" then 20 else 10
  val limit: int = if name = "refused_item" then 1 else 8
  var rows: store(row) = @{items=list_vt_nil(), count=0, limit=limit}
  var out: writer = new_writer(new_sink(~1, false, 0))
  val result = forward_process(input_source, minimum, st, rows, out)
  val src: source = input_source
  val stored = rows.items
  val buffered = out
  val () = host_out("{")
in
  case+ result of
  | ~Report(r) => let
      var active: source = src
      val finished = into_flushed(buffered)
      val- ~Flushed(sink) = finished
      val reused = sentinel(active.pool)
      val checkouts = active.pool.checkouts
      val returns = active.pool.returns
      val frames = active.frames
      val recovered = close_source(active)
    in
      host_out("\"accepted\":"); host_num(r.accepted);
      host_out(",\"sum\":"); host_num(r.sum);
      host_out(",\"checksum\":"); host_num(r.checksum);
      host_out(",\"audit_calls\":"); host_num(st.audit);
      host_out(",\"frames\":"); host_num(frames);
      host_out(",\"rows\":"); rows_json(stored);
      host_out(",\"output\":"); output_json(sink);
      host_out(",\"flushes\":"); host_num(sink.flushes);
      host_out(",\"reused\":"); json_bool(reused);
      host_out(",\"backing\":"); host_num(uchar2int0(recovered[3]));
      arrayptr_free(recovered);
      host_out(",\"checkouts\":"); host_num(checkouts);
      host_out(",\"returns\":"); host_num(returns);
      destroy_sink(sink); host_out("}\n"); host_done(0)
    end
  | ~Policy(actual) => let
      // On body failure, discard pending output without trying to flush it.
      var active: source = src
      val sink = discard_writer(buffered)
      val reusable = pool_reusable(active.pool)
      val recovered = close_source(active)
      val () = arrayptr_free(recovered)
    in
      host_out("\"error\":\"Policy\",\"refused\":"); row_json(actual);
      host_out(",\"rows\":"); rows_json(stored);
      host_out(",\"accepted\":"); host_num(st.accepted);
      host_out(",\"sum\":"); host_num(st.sum);
      host_out(",\"audit_calls\":"); host_num(st.audit);
      host_out(",\"output\":"); output_json(sink);
      host_out(",\"pool_reusable\":"); json_bool(reusable);
      destroy_sink(sink); host_out("}\n"); host_done(0)
    end
  | ~BodyError(error) => let
      var active: source = src
      val sink = discard_writer(buffered)
      val cursor = active.cursor
      val reusable = pool_reusable(active.pool)
      val recovered = close_source(active)
      val () = arrayptr_free(recovered)
    in
      host_out("\"error\":\""); host_out(error); host_out("\",\"cursor\":"); host_num(cursor);
      host_out(",\"rows\":"); rows_json(stored);
      host_out(",\"output\":"); output_json(sink);
      host_out(",\"pool_reusable\":"); json_bool(reusable);
      destroy_sink(sink); host_out("}\n"); host_done(0)
    end
end

fun borrowed_refusal (): void = let
  val backing = arrayptr_make_elt<uchar>(i2sz(4), int2uchar0(0))
  var pool: pool = @{slot=Some_vt(Buffer(backing)), checkouts=0, returns=0}
  var store: store(buffer) = @{items=list_vt_nil(), count=0, limit=0}
  val buf = checkout(pool)
  val before = buffer_address(buf)
  val result = insert<buffer>(store, buf)
  val- ~Refused(actual) = result
  val identity = buffer_address(actual) = before
  val () = buffer_set(actual, 0, 7)
  val () = release(pool, actual)
  val again = checkout(pool)
  val reused = buffer_address(again) = before
  val value = buffer_get(again, 0)
  val () = release(pool, again)
  val recovered = close_pool(pool)
  val () = arrayptr_free(recovered)
  val- ~list_vt_nil() = store.items
in
  host_out("{\"refused_identity\":"); json_bool(identity);
  host_out(",\"reused\":"); json_bool(reused);
  host_out(",\"value\":"); host_num(value); host_out("}\n"); host_done(0)
end

fun retry_output (name: string): void = let
  val allowance: int = if name = "partial_write_retry" then 1 else ~1
  val failures: int = if name = "empty_buffer_retries_flush" then 1 else 0
  val prefix_error = name = "error_with_prefix_retry"
  var out: writer = new_writer(new_sink(allowance, prefix_error, failures))
  val _ = write_one(out, 10)
  val _ = write_one(out, 20)
  val first = into_flushed(out)
  val- ~FinishError(failed) = first
  var failed: writer = failed
  val () = host_out("{\"accepted_before_retry\":")
  val () = host_num(failed.sink.written)
  val () = host_out(",\"pending_before_retry\":")
  val () = pending_json(failed)
  val retry = into_flushed(failed)
  val- ~Flushed(sink) = retry
in
  host_out(",\"output\":"); output_json(sink);
  host_out(",\"flushes\":"); host_num(sink.flushes);
  destroy_sink(sink); host_out("}\n"); host_done(0)
end

datavtype held = Held of ref(int)
fun dispose_held (value: held): void = let
  val+ ~Held(counter) = value
in !counter := !counter + 1 end
fun completion_failure (): void = let
  val destroyed = ref<int>(0)
  var out: writer = new_writer(new_sink(~1, false, 1))
  val _ = write_one(out, 9)
  val result = complete<held>(out, Held(destroyed), dispose_held)
  val- ~CompletionFailure(failed) = result
  var failed: writer = failed
  val () = host_out("{\"output\":")
  val () = output_json(failed.sink)
  val () = host_out(",\"destroyed\":")
  val () = host_num(!destroyed)
  val () = host_out(",\"flushes\":")
  val () = host_num(failed.sink.flushes)
  val () = host_out(",\"pending\":")
  val () = pending_json(failed)
  val sink = discard_writer(failed)
  val () = destroy_sink(sink)
in host_out("}\n"); host_done(0) end

implement pipeline_main (name) =
  if name = "borrowed_refusal" then borrowed_refusal()
  else if name = "partial_write_retry" then retry_output(name)
  else if name = "error_with_prefix_retry" then retry_output(name)
  else if name = "empty_buffer_retries_flush" then retry_output(name)
  else if name = "completion_failure_destroys_success" then completion_failure()
  else pipeline_records(name)
