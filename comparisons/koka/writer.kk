module writer

pub struct progress(accepted: int, fault: string = "")
pub struct writer<e::E>
  write-some: list<int> -> <div|e> progress
  flush-sink: () -> <div|e> string

pub fun write-all<e::E>(w: writer<e>, input: list<int>): <div|e> progress
  fun loop(rest: list<int>, done: int)
    if rest.is-empty then Progress(done)
    else
      val p = (w.write-some)(rest)
      if p.accepted < 0 || p.accepted > rest.length then Progress(done,"InvalidProgress")
      elif p.fault != "" then Progress(done + p.accepted,p.fault)
      elif p.accepted == 0 then Progress(done,"NoProgress")
      else loop(rest.drop(p.accepted),done + p.accepted)
  loop(input,0)

pub struct memory<h>
  output: ref<h,list<int>>
  allowance: ref<h,int>
  flush-failures: ref<h,int>
  flushes: ref<h,int>
  prefix-error: ref<h,bool>

pub fun new-memory(allowance: int = -1, flush-failures: int = 0, prefix-error: bool = False): alloc<h> memory<h>
  Memory(ref([]),ref(allowance),ref(flush-failures),ref(0),ref(prefix-error))

pub fun memory-writer<h>(m: memory<h>): writer<<st<h>,exn>>
  fun write(input: list<int>)
    if input.is-empty then return Progress(0)
    if !m.allowance == 0 then
      m.allowance.set(-1)
      return Progress(0,"Refused")
    val capacity = 8 - (!m.output).length
    val permitted = if !m.allowance < 0 then capacity else min(capacity,!m.allowance)
    val count = min(input.length, if !m.prefix-error then min(1,permitted) else permitted)
    if count == 0 then return Progress(0,"NoSpace")
    m.output.set(!m.output ++ input.take(count))
    if !m.allowance > 0 then m.allowance.set(!m.allowance - count)
    if !m.prefix-error then
      m.prefix-error.set(False)
      Progress(count,"Refused")
    else Progress(count)
  fun flush()
    m.flushes.set(!m.flushes + 1)
    if !m.flush-failures > 0 then
      m.flush-failures.set(!m.flush-failures - 1)
      "Downstream"
    else ""
  Writer(write,flush)

pub struct buffered<h>
  sink: writer<<st<h>,exn>>
  pending: ref<h,list<int>>
  live: ref<h,bool>

pub fun new-buffered(sink: writer<<st<h>,exn>>): alloc<h> buffered<h>
  Buffered(sink,ref([]),ref(True))

pub fun drain(b: buffered<h>): <st<h>,exn,div> progress
  val saved = !b.pending
  val p = write-all(b.sink,saved)
  b.pending.set(saved.drop(p.accepted))
  p

pub fun buffered-writer<h>(b: buffered<h>): writer<<st<h>,exn>>
  fun write(input: list<int>)
    if not(!b.live) then return Progress(0,"Consumed")
    if input.is-empty then return Progress(0)
    if (!b.pending).length == 2 then
      val p = b.drain
      // Old drain progress must never be attributed to NEW input.
      if p.fault != "" then return Progress(0,p.fault)
    val count = min(input.length,2 - (!b.pending).length)
    b.pending.set(!b.pending ++ input.take(count))
    Progress(count)
  fun flush()
    if not(!b.live) then return "Consumed"
    val p = b.drain
    if p.fault != "" then p.fault else (b.sink.flush-sink)()
  Writer(write,flush)

pub fun finish(b: buffered<h>): <st<h>,exn,div> string
  val fault = (b.buffered-writer.flush-sink)()
  if fault == "" then b.live.set(False)
  fault

pub fun discard(b: buffered<h>): <st<h>> ()
  b.pending.set([])
  b.live.set(False)

pub type completion<h,a>
  Finished(value: a, sink: writer<<st<h>,exn>>)
  Body-failed(cause: string)
  Finish-failed(cause: string, output: buffered<h>)

// Explicit disposal is necessary: reference counting does not express an affine
// held-success contract, nor does discarding a buffer own/close a shared sink.
pub fun with-buffer(b: buffered<h>, body: buffered<h> -> <st<h>,exn,div> result<a,string>,
  destroy: a -> <st<h>,exn,div> ()): <st<h>,exn,div> completion<h,a>
  val result = try(fn(exn) { b.discard; exn.throw-exn },fn() body(b))
  match result
    Error(err) ->
      b.discard
      Body-failed(err)
    Ok(value) ->
      var transferred := False
      with on-exit(fn() { if not(transferred) then destroy(value) })
      val fault = b.finish
      if fault != "" then Finish-failed(fault,b)
      else
        transferred := True
        Finished(value,b.sink)
