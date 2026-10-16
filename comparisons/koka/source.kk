module source

import storage
import std/core/bytes

pub struct frame<h>(lease: lease<h,buffer<h>>, length: int)
pub struct decoded<h>(kind: int, value: int, payload: lease<h,buffer<h>>)
pub struct framed<h>
  input: bytes
  home: pool<h,buffer<h>>
  cursor: ref<h,int>
  frames: ref<h,int>

pub fun new-source(input: bytes, home: pool<h,buffer<h>>): alloc<h> framed<h>
  Framed(input, home, ref(0), ref(0))

pub fun decode(f: frame<h>): <st<h>,exn,div> result<decoded<h>,string>
  if f.length != 2 then Error("WrongLength")
  else
    val b = f.lease.get
    Ok(Decoded(b.at(0), b.at(1), f.lease))

pub fun release(f: frame<h>): <st<h>,exn,div> ()
  f.lease.release

pub fun checksum(r: decoded<h>): <st<h>,exn,div> int
  val b = r.payload.get
  b.at(0) + b.at(1)

pub fun next(s: framed<h>): <st<h>,exn,div> result<maybe<frame<h>>,string>
  val position = !s.cursor
  if position == s.input.length then Ok(Nothing)
  else
    val count = s.input[position]
    s.cursor.set(position + 1)
    val l = s.home.checkout
    if count > 4 then
      l.release
      Error("TooLong")
    elif count > s.input.length - (position + 1) then
      l.release
      Error("Truncated")
    else
      val b = l.get
      for(0, count - 1) fn(i)
        b.put(i, s.input[position + 1 + i])
      s.cursor.set(position + 1 + count)
      s.frames.set(!s.frames + 1)
      Ok(Just(Frame(l,count)))

fun inspect<a,r,e::E>(item: a, decode: a -> <div|e> result<r,string>,
  release: a -> <div|e> (), select: r -> <div|e> bool): <div|e> result<bool,string>
  var transferred := False
  with on-exit(fn() { if not(transferred) then release(item) })
  match decode(item)
    Error(err) -> Error(err)
    Ok(record) ->
      val keep = select(record)
      transferred := keep
      Ok(keep)

// Functions are the source/message dictionary. This is generic over the item,
// not merely over the predicate: the actual selected item crosses the retry loop.
pub fun next-selected<a,r,e::E>(next: () -> <div|e> result<maybe<a>,string>,
  decode: a -> <div|e> result<r,string>, release: a -> <div|e> (), select: r -> <div|e> bool): <div|e> result<maybe<a>,string>
  match next()
    Error(err) -> Error(err)
    Ok(Nothing) -> Ok(Nothing)
    Ok(Just(item)) ->
      match inspect(item,decode,release,select)
        Error(err) -> Error(err)
        Ok(True) -> Ok(Just(item))
        Ok(False) -> next-selected(next,decode,release,select)
