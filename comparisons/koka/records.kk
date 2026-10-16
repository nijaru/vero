module records

import storage
import std/core/bytes

pub struct span(start: int, equals: int, finish: int)
pub struct parse-fault(reason: string, offset: int)
pub struct index<h>(owner: buffer<h>, rows: list<span>, active: ref<h,bool>)

fun key-byte(b: int)
  (b >= 65 && b <= 90) || (b >= 97 && b <= 122) || (b >= 48 && b <= 57) || b == 95

pub fun parse<h>(owner: buffer<h>): <st<h>,exn,div> result<index<h>,parse-fault>
  fun walk(i: int, start: int, equals: int, rows: list<span>)
    if i == owner.length then
      if start != i then Error(Parse-fault("missing newline", i))
      else Ok(Index(owner, rows.reverse, ref(True)))
    else
      val b = owner.at(i)
      if b == 10 then
        if equals < 0 then Error(Parse-fault("missing equals", start))
        else walk(i + 1, i + 1, -1, Cons(Span(start, equals, i), rows))
      elif equals < 0 then
        if b == 61 && i > start then walk(i + 1, start, i, rows)
        elif not(key-byte(b)) then Error(Parse-fault("invalid byte", i))
        else walk(i + 1, start, equals, rows)
      elif b < 32 || b > 126 then Error(Parse-fault("invalid byte", i))
      else walk(i + 1, start, equals, rows)
  walk(0, 0, -1, [])

fun check(x: index<h>): <read<h>,exn> ()
  if not(!x.active) then throw("consumed index")

// Materialize only at the observation boundary, never inside retained indexing.
fun text(b: buffer<h>, start: int, count: int): <read<h>,exn> string
  b.snapshot(start,count).map(fn(i) i.char).string

pub fun key(x: index<h>, s: span): <read<h>,exn> string
  x.check
  x.owner.text(s.start, s.equals - s.start)

pub fun value(x: index<h>, s: span): <read<h>,exn> string
  x.check
  x.owner.text(s.equals + 1, s.finish - s.equals - 1)

pub fun find<h>(x: index<h>, name: string): <read<h>,exn,div> maybe<span>
  x.check
  val key-bytes = name.bytes.vector
  fun equal(s: span)
    if s.equals - s.start != key-bytes.length then False
    else
      fun loop(i: int)
        if i == key-bytes.length then True
        elif x.owner.at(s.start + i) != key-bytes[i] then False
        else loop(i + 1)
      loop(0)
  x.rows.find(equal)

pub fun recover(x: index<h>): <st<h>,exn> buffer<h>
  x.check
  x.active.set(False)
  x.owner

fun fault-text(e: parse-fault)
  e.reason ++ " at " ++ e.offset.show ++ "\n"

pub fun command(name: string, input: bytes, query: string): <exn,div> (int,string)
  with run
  val owner = from-bytes(input)
  match parse(owner)
    Error(e) -> (2, e.fault-text)
    Ok(x) ->
      if name == "records" then
        (0, x.rows.length.show ++ "\n" ++ x.rows.map(fn(s) x.key(s) ++ "\n").join(""))
      else
        val key = if name == "recover" then "a" else query
        match x.find(key)
          Nothing -> (3, "")
          Just(s) ->
            val first = x.value(s) ++ "\n"
            if name != "recover" then (0, first)
            else
              val original = x.recover
              original.put(2, 110)
              match parse(original)
                Error(e) -> (2, e.fault-text)
                Ok(again) ->
                  match again.find("a")
                    Nothing -> (3, first)
                    Just(next) -> (0, first ++ again.value(next) ++ "\n")
