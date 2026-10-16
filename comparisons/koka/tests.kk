import storage
import source
import process
import records
import writer
import host
import std/core/bytes
import std/core/unsafe

fun check(ok: bool, message: string): exn ()
  if not(ok) then throw(message)

fun must(r: result<a,e>): exn a
  match r
    Ok(value) -> value
    Error(_) -> throw("expected Ok")

fun records-control(): <exn,div> ()
  with run
  val owner = from-bytes("a=old\n".bytes)
  val x = records/parse(owner).must
  val original = x.recover
  check(owner.same(original),"recover original logical backing")
  original.put(2,110)
  val again = records/parse(original).must
  val found = again.find("a").expect("find a")
  check(again.value(found) == "nld","observe recovered mutation")
  val rejected = try(fn() x.find("a"))
  check(rejected.is-error,"consumed index rejects observation")

fun resources-control(): <exn,div> ()
  with run
  val backing = scratch()
  val pool = new-pool(backing)
  val first = pool.checkout
  first.get.put(0,7)
  val raw-view = first.get
  check(try(fn() pool.checkout).is-error,"held lease blocks checkout")
  val store = new-store(0)
  val refused = store.insert(first).expect("actual refusal")
  check(unsafe-ptr-eq(first,refused),"generic refused resource identity")
  refused.release
  check(try(fn() first.get).is-error,"released lease rejects access")
  val second = pool.checkout
  second.get.put(0,9)
  check(raw-view.same(second.get),"scratch backing identity")
  check(raw-view.at(0) == 9,"live raw alias observes later mutation")
  second.release
  check(!pool.checkouts == 2 && !pool.returns == 2,"actual lease counters")
  pool.close
  check(try(fn() pool.checkout).is-error,"closed pool rejects checkout")

fun filter-control(): <exn,div> ()
  with run
  val pool = new-pool(scratch())
  val s = new-source([2,0,8,2,1,30,2,1,40].vector.bytes,pool)
  val selected = next-selected(fn() s.next, source/decode, source/release,threshold(10))
  val first = match selected
    Ok(Just(item)) -> item
    _ -> throw("selected frame")
  check(!s.frames == 2 && first.lease.get.at(1) == 30,"filter returns actual accepted loan")
  check(try(fn() pool.checkout).is-error,"returned selected loan remains held")
  first.release
  val later = match next-selected(fn() s.next, source/decode, source/release,threshold(10))
    Ok(Just(item)) -> item
    _ -> throw("later selected frame")
  check(later.lease.get.at(1) == 40,"filter retries using actual scratch")
  later.release
  check(!pool.checkouts == !pool.returns,"filter returns rejected and accepted resources")

  val throwing = new-source([2,1,10].vector.bytes,pool)
  val failed = try(fn() next-selected(fn() throwing.next, source/decode, source/release,
    fn(_) throw("predicate failure")))
  check(failed.is-error && pool.reusable,"predicate exception returns resource")

fun progress-control(): <exn,div> ()
  with run
  val calls = ref(0)
  val bytes-out = ref([])
  val flushes = ref(0)
  val combined = Writer(fn(input) {
      calls.set(!calls + 1)
      bytes-out.set(!bytes-out ++ input.take(1))
      Progress(1,if !calls == 2 then "Injected" else "")
    },fn() { flushes.set(!flushes + 1); "" })
  val p = write-all(combined,[10,20,30])
  check(p.accepted == 2 && p.fault == "Injected","cumulative success plus same-call error prefix")
  check(!bytes-out == [10,20],"exact accepted prefix")
  val retried = write-all(combined,[10,20,30].drop(p.accepted))
  check(retried.accepted == 1 && !bytes-out == [10,20,30],"retry exact suffix")

  calls.set(0)
  bytes-out.set([])
  val b = new-buffered(combined)
  check(write-all(b.buffered-writer,[10,20]).accepted == 2,"buffer old bytes")
  val failed = write-all(b.buffered-writer,[30])
  check(failed.accepted == 0 && failed.fault == "Injected","failed old drain accepts zero NEW bytes")
  check((!b.pending).is-empty && !bytes-out == [10,20],"consumed error prefix leaves exact empty pending")
  check(!flushes == 0,"write failure does not flush")
  check(write-all(b.buffered-writer,[30]).accepted == 1,"retry fresh bytes once")
  check(b.finish == "" && !bytes-out == [10,20,30],"finish never replays accepted prefix")

  val enabled = ref(True)
  val memory = new-memory()
  val low = memory.memory-writer
  val zero = Writer(fn(input) { if !enabled then Progress(0) else (low.write-some)(input) },low.flush-sink)
  val stalled = new-buffered(zero)
  write-all(stalled.buffered-writer,[10,20])
  val no-progress = write-all(stalled.buffered-writer,[30])
  check(no-progress.accepted == 0 && no-progress.fault == "NoProgress","zero progress terminates")
  check(!stalled.pending == [10,20],"zero progress preserves exact pending")
  enabled.set(False)
  check(stalled.finish == "" && !memory.output == [10,20],"live stalled buffer retries")

fun completion-control(): <exn,div> ()
  with run
  val destroyed = ref(0)
  val guard-live = ref(True)
  fun destroy(guard: ref<_,bool>)
    check(!guard,"guard destroyed once")
    guard.set(False)
    destroyed.set(!destroyed + 1)
  val sink = new-memory()
  val success-result = with-buffer(new-buffered(sink.memory-writer),fn(_) Ok(guard-live),destroy)
  match success-result
    Finished(value,_) ->
      check(unsafe-ptr-eq(value,guard-live) && !guard-live,"success transfers actual held resource")
      check(!destroyed == 0 && !sink.flushes == 1,"empty completion flushes without early destruction")
      destroy(value)
    _ -> throw("expected successful completion")
  check(!destroyed == 1,"caller destroys transferred success")

  destroyed.set(0)
  guard-live.set(True)
  val failing = new-memory(-1,1)
  val failure-result = with-buffer(new-buffered(failing.memory-writer),fn(b) {
    write-all(b.buffered-writer,[9]); Ok(guard-live)
  },destroy)
  match failure-result
    Finish-failed(err,failed) ->
      check(err == "Downstream" && !destroyed == 1 && not(!guard-live),"completion failure destroys held success")
      check(!failed.live && (!failed.pending).is-empty,"failed completion retains live exact pending state")
      check(failed.finish == "","empty failed completion retries flush")
      check(!failing.flushes == 2 && !failing.output == [9],"empty flush retry never replays accepted data")
      check(!destroyed == 1,"retry does not destroy success twice")
    _ -> throw("expected completion failure")

  val body-sink = new-memory()
  val body-buffer = new-buffered(body-sink.memory-writer)
  val body = try(fn() with-buffer(body-buffer,fn(b) {
    write-all(b.buffered-writer,[9]); throw("body exception")
  },fn(_: int) ()))
  check(body.is-error && !body-sink.flushes == 0,"body exception never flushes")
  check(not(!body-buffer.live) && (!body-buffer.pending).is-empty,"body exception discards pending buffer")

fun body-control(): <exn,div> ()
  with run
  val pool = new-pool(scratch())
  val s = new-source([2,1,10,2,1,20,2,1,30,1,1].vector.bytes,pool)
  val rows: bounded<_,row> = new-store(8)
  val stats = new-stats()
  val audit = new-audit()
  val refused = ref(Nothing)
  val sink = new-memory()
  val b = new-buffered(sink.memory-writer)
  val result = with-buffer(b,fn(output) forward(fn() s.next,source/decode,source/release,
    threshold(10),fn(phase,value) audit.account(stats,phase,value),fn(row) rows.insert(row),
    stats,refused,output.buffered-writer),fn(_) ())
  match result
    Body-failed(err) -> check(err == "WrongLength","intended body failure")
    _ -> throw("expected body error")
  check(!sink.flushes == 0 && !sink.output == [10,20],"body failure preserves emitted prefix without completion")
  check(not(!b.live) && (!b.pending).is-empty,"body failure discards only pending suffix")
  check(pool.reusable && !pool.checkouts == !pool.returns,"body failure returns live frame")
  check((!rows.items).length == 3,"selected rows retained")
  match !rows.items
    Cons(first,_) -> check(first.payload == [1,10],"selected rows explicitly own payloads")
    _ -> throw("expected stored rows")

pub fun main()
  host/setup()
  val result = try fn()
    records-control()
    resources-control()
    filter-control()
    progress-control()
    completion-control()
    body-control()
  match result
    Error(e) ->
      host/output("focused control failed: " ++ e.message ++ "\n",True)
      host/exit-with(1)
    Ok(_) ->
      host/output("Koka focused controls passed\n",False)
      host/exit-with(0)
