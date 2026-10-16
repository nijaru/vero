module process

import source
import storage
import writer

pub struct bounded<h,a>(items: ref<h,list<a>>, limit: int)
pub fun new-store(limit: int): alloc<h> bounded<h,a>
  Bounded(ref([]),limit)

// Refusal returns the actual generic argument; there is no reconstruction.
pub fun insert(s: bounded<h,a>, item: a): <st<h>,div> maybe<a>
  if (!s.items).length >= s.limit then Just(item)
  else
    s.items.set(!s.items ++ [item])
    Nothing

pub struct row(value: int, payload: list<int>)
pub fun own(record: decoded<h>): <st<h>,exn,div> row
  Row(record.value, record.payload.get.snapshot(0,2))

pub struct stats<h>(accepted: ref<h,int>, sum: ref<h,int>)
pub struct audit<h>(calls: ref<h,int>)
pub struct report(accepted: int, sum: int, checksum: int)

pub fun new-stats(): alloc<h> stats<h>
  Stats(ref(0),ref(0))
pub fun new-audit(): alloc<h> audit<h>
  Audit(ref(0))

pub fun account(a: audit<h>, stats: stats<h>, was-accepted: bool, value: int): <st<h>> ()
  a.calls.set(!a.calls + 1)
  if was-accepted then
    stats.accepted.set(!stats.accepted + 1)
    stats.sum.set(!stats.sum + value)

pub fun threshold(minimum: int): (decoded<h> -> e bool)
  fn(r) r.kind == 1 && r.value >= minimum

fun process-item(item: a, decode: a -> <st<h>,exn,div> result<decoded<h>,string>, release: a -> <st<h>,exn,div> (),
  account: (bool,int) -> <st<h>,exn,div> (), insert: row -> <st<h>,exn,div> maybe<row>,
  refused: ref<h,maybe<row>>, output: writer<<st<h>,exn>>): <st<h>,exn,div> result<int,string>
  with on-exit(fn() release(item))
  match decode(item)
    Error(err) -> Error(err)
    Ok(record) ->
      account(False,record.value)
      match insert(own(record))
        Just(row) ->
          refused.set(Just(row))
          Error("Policy")
        Nothing ->
          val progress = write-all(output,[record.value])
          if progress.fault != "" then Error(progress.fault)
          else
            account(True,record.value)
            Ok(record.checksum)

pub fun process<a,h>(next: () -> <st<h>,exn,div> result<maybe<a>,string>, decode: a -> <st<h>,exn,div> result<decoded<h>,string>,
  release: a -> <st<h>,exn,div> (), select: decoded<h> -> <st<h>,exn,div> bool, account: (bool,int) -> <st<h>,exn,div> (),
  insert: row -> <st<h>,exn,div> maybe<row>, stats: stats<h>, refused: ref<h,maybe<row>>,
  output: writer<<st<h>,exn>>): <st<h>,exn,div> result<report,string>
  fun loop(total: int)
    match next-selected(next,decode,release,select)
      Error(err) -> Error(err)
      Ok(Nothing) -> Ok(Report(!stats.accepted,!stats.sum,total))
      Ok(Just(item)) ->
        match process-item(item,decode,release,account,insert,refused,output)
          Error(err) -> Error(err)
          Ok(sum) -> loop(total + sum)
  loop(0)

// The forwarding boundary preserves generic item identity and effect rows.
pub fun forward(next: () -> <st<h>,exn,div> result<maybe<a>,string>, decode: a -> <st<h>,exn,div> result<decoded<h>,string>,
  release: a -> <st<h>,exn,div> (), select: decoded<h> -> <st<h>,exn,div> bool, account: (bool,int) -> <st<h>,exn,div> (),
  insert: row -> <st<h>,exn,div> maybe<row>, stats: stats<h>, refused: ref<h,maybe<row>>,
  output: writer<<st<h>,exn>>): <st<h>,exn,div> result<report,string>
  process(next,decode,release,select,account,insert,stats,refused,output)
