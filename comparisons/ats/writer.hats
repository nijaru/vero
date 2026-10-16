typedef progress = @{accepted=int, error=bool}
vtypedef sink = @{output=arrayptr(uchar, 8), written=int, allowance=int,
  prefix_error=bool, flushFailures=int, flushes=int}
vtypedef writer = @{sink=sink, first=uchar, second=uchar, pending=int}
datavtype finished = Flushed of sink | FinishError of writer

fun new_sink (allowance: int, prefix_error: bool, failures: int): sink =
  @{output=arrayptr_make_elt<uchar>(i2sz(8), int2uchar0(0)), written=0,
    allowance=allowance, prefix_error=prefix_error, flushFailures=failures, flushes=0}
fun new_writer (s: sink): writer =
  @{sink=s, first=int2uchar0(0), second=int2uchar0(0), pending=0}
fun destroy_sink (s: sink): void = arrayptr_free(s.output)
fun sink_append (s: &sink, value: int): void = let
  val i = g1ofg0(s.written)
  val () = assertloc(i >= 0)
  val () = assertloc(i < 8)
  val () = arrayptr_set_at<uchar>(s.output, i, int2uchar0(value))
in s.written := s.written+1 end
fun sink_write (s: &sink, first: int, second: int, n: int): progress =
  if n = 0 then @{accepted=0, error=false}
  else if s.allowance = 0 then
    (s.allowance := ~1; @{accepted=0, error=true})
  else let
    val cap = 8 - s.written
    val by_capacity: int = if n < cap then n else cap
    val by_allowance: int = if s.allowance > 0 then
      (if s.allowance < by_capacity then s.allowance else by_capacity) else by_capacity
    val fail: bool = s.prefix_error
    val k: int = if fail then (if g0int_gt_int(by_allowance, 1) then 1 else by_allowance) else by_allowance
  in
    if g0int_eq_int(k, 0) then @{accepted=0, error=true}
    else let
      val () = sink_append(s, first)
      val () = if g0int_eq_int(k, 2) then sink_append(s, second)
      val () = if s.allowance > 0 then s.allowance := g0int_sub_int(s.allowance, k)
      val () = s.prefix_error := false
    in @{accepted=k, error=fail} end
  end
// Cumulative same-call Error.accepted and short-success are handled together.
fun drain_loop (w: &writer, done: int): progress =
  if w.pending = 0 then @{accepted=done, error=false}
  else let
    val p = sink_write(w.sink, uchar2int0(w.first), uchar2int0(w.second), w.pending)
    val () = if p.accepted = 1 then w.first := w.second
    val () = w.pending := w.pending-p.accepted
  in
    if p.error || (p.accepted = 0) then @{accepted=done+p.accepted, error=true}
    else drain_loop(w, done+p.accepted)
  end
fun drain (w: &writer): progress = drain_loop(w, 0)
fun write_one (w: &writer, value: int): progress = let
  val p = (if w.pending = 2 then drain(w) else @{accepted=0, error=false}): progress
in
  if p.error then @{accepted=0, error=true} // old progress is NOT new input
  else let
    val () = if w.pending = 0 then w.first := int2uchar0(value) else w.second := int2uchar0(value)
    val () = w.pending := w.pending+1
  in @{accepted=1, error=false} end
end
fun flush (w: &writer): bool = let
  val p = drain(w)
in
  if p.error then false
  else let
    val () = w.sink.flushes := w.sink.flushes+1
  in
    if w.sink.flushFailures > 0 then
      (w.sink.flushFailures := w.sink.flushFailures-1; false)
    else true
  end
end
fun discard_writer (w: writer): sink = w.sink
fun into_flushed (w: writer): finished = let
  var state: writer = w
  val ok = flush(state)
  val owned = state
in
  if ok then Flushed(discard_writer(owned)) else FinishError(owned)
end
// Explicit generic disposal obligation, not an invented fallible destructor.
datavtype completed(a:vt0p) = Complete of (a, sink) | CompletionFailure of writer
fun{a:vt0p} complete (w: writer, success: a, dispose: a -<fun1> void): completed(a) = let
  val result = into_flushed(w)
in
  case+ result of
  | ~Flushed(s) => Complete(success, s)
  | ~FinishError(w) => (dispose(success); CompletionFailure(w))
end
