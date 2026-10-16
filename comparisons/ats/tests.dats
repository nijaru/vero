#include "share/atspre_staload.hats"
staload "host.sats"
staload _ = "prelude/DATS/list_vt.dats"
staload _ = "prelude/DATS/array.dats"
staload _ = "prelude/DATS/arrayptr.dats"
#include "store.hats"
#include "writer.hats"

datavtype resource = Resource of ref(int)
fun destroy_resource (item: resource): void = let
  val+ ~Resource(counter) = item
in !counter := !counter+1 end
fun generic_controls (): void = let
  val destroyed = ref<int>(0)
  var target: store(resource) = @{items=list_vt_nil(), count=0, limit=0}
  val result = insert<resource>(target, Resource(destroyed))
  val- ~Refused(actual) = result
  val () = assertloc(!destroyed = 0)
  val () = destroy_resource(actual)
  val () = assertloc(!destroyed = 1)
  val- ~list_vt_nil() = target.items
  var output: writer = new_writer(new_sink(~1, false, 0))
  val _ = write_one(output, 7)
  val result = complete<resource>(output, Resource(destroyed), destroy_resource)
  val- ~Complete(actual, sink) = result
  val () = assertloc(!destroyed = 1) // no destruction on successful completion
  val () = assertloc(sink.written = 1)
  val () = assertloc(sink.flushes = 1)
  val () = destroy_resource(actual)
  val () = assertloc(!destroyed = 2)
in destroy_sink(sink) end

// Shared retry cases call finish; this control fails during a NEW write call.
fun old_pending_failure (): void = let
  var out: writer = new_writer(new_sink(1, false, 0))
  val _ = write_one(out, 10)
  val _ = write_one(out, 20)
  val progress = write_one(out, 99)
  val () = assertloc(progress.error)
  val () = assertloc(progress.accepted = 0)
  val () = assertloc(out.sink.written = 1)
  val () = assertloc(out.pending = 1)
  val () = assertloc(uchar2int0(out.first) = 20)
  val retry = write_one(out, 99)
  val () = assertloc(retry.accepted = 1)
  val () = assertloc(~retry.error)
  val result = into_flushed(out)
  val- ~Flushed(sink) = result
  val () = assertloc(sink.written = 3)
  val () = assertloc(uchar2int0(arrayptr_get_at<uchar>(sink.output, 0)) = 10)
  val () = assertloc(uchar2int0(arrayptr_get_at<uchar>(sink.output, 1)) = 20)
  val () = assertloc(uchar2int0(arrayptr_get_at<uchar>(sink.output, 2)) = 99)
in destroy_sink(sink) end

fun full_sink_failure (): void = let
  var out: writer = new_writer(new_sink(~1, false, 0))
  fun fill (out: &writer, i: int): void =
    if i < 10 then let
      val p = write_one(out, i)
      val () = assertloc(~p.error)
    in fill(out, i+1) end
  val () = fill(out, 0)
  val result = write_one(out, 99)
  val () = assertloc(result.error)
  val () = assertloc(result.accepted = 0)
  val () = assertloc(out.pending = 2)
  val () = assertloc(uchar2int0(out.first) = 8)
  val () = assertloc(uchar2int0(out.second) = 9)
  val () = assertloc(out.sink.flushes = 0)
  val sink = discard_writer(out) // body error must not attempt completion
  val () = assertloc(sink.written = 8)
in destroy_sink(sink) end

implement main0 () = (generic_controls(); old_pending_failure(); full_sink_failure())
