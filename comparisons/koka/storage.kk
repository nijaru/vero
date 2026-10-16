module storage

import std/core/bytes
import std/core/unsafe

// Mutable logical bytes: views share cell references, not COW byte snapshots.
pub struct buffer<h>
  cells: vector<ref<h,int>>

pub fun from-bytes(input: bytes): alloc<h> buffer<h>
  Buffer(input.vector.map(fn(b) ref(b)))

pub fun scratch(): alloc<h> buffer<h>
  Buffer(vector-init(4, fn(_) ref(0)))

pub fun length(b: buffer<h>)
  b.cells.length

pub fun at(b: buffer<h>, i: int): <read<h>,exn> int
  (!b.cells[i])

pub fun put(b: buffer<h>, i: int, value: int): <write<h>,exn> ()
  b.cells[i].set(value)

pub fun snapshot(b: buffer<h>, start: int, count: int): <read<h>,exn> list<int>
  vector-init(count, fn(i) b.at(start + i)).list

pub fun same(b: buffer<h>, other: buffer<h>)
  unsafe-ptr-eq(b.cells, other.cells)

pub struct pool<h,a>
  free: ref<h,maybe<a>>
  closed: ref<h,bool>
  checkouts: ref<h,int>
  returns: ref<h,int>
  generation: ref<h,int>

pub struct lease<h,a>
  home: pool<h,a>
  item: a
  ticket: int
  live: ref<h,bool>

pub fun new-pool(item: a): alloc<h> pool<h,a>
  Pool(ref(Just(item)), ref(False), ref(0), ref(0), ref(0))

pub fun checkout(p: pool<h,a>): <st<h>,exn,div> lease<h,a>
  if !p.closed then throw("closed pool")
  match p.free.swap(Nothing)
    Nothing -> throw("occupied pool")
    Just(item) ->
      p.checkouts.set(!p.checkouts + 1)
      p.generation.set(!p.generation + 1)
      Lease(p, item, !p.generation, ref(True))

pub fun get(l: lease<h,a>): <read<h>,exn,div> a
  if not(!l.live) || !l.home.closed || l.ticket != !l.home.generation then throw("invalid lease")
  l.item

pub fun release(l: lease<h,a>): <st<h>,exn,div> ()
  val item = l.get
  l.live.set(False)
  l.home.free.set(Just(item))
  l.home.returns.set(!l.home.returns + 1)

pub fun close(p: pool<h,a>): <st<h>,exn,div> ()
  if !p.closed || (!p.free).is-nothing then throw("occupied or closed pool")
  p.closed.set(True)
  p.free.set(Nothing)

pub fun reusable(p: pool<h,a>): <st<h>,exn,div> bool
  val l = p.checkout
  l.release
  True
