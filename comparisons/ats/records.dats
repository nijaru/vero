#define ATS_DYNLOADFLAG 0
#include "share/atspre_staload.hats"
staload "host.sats"
staload "app.sats"
staload _ = "prelude/DATS/list_vt.dats"
typedef entry = @(int, int, int) // record start, equals, newline
datavtype parsed = Good of List0_vt(entry) | Bad of (string, int)
datavtype records = Records of (bytes, List0_vt(entry))

fun keybyte (c: int): bool =
  (c >= 48 && c <= 57) || (c >= 65 && c <= 90) ||
  (c >= 97 && c <= 122) || c = 95

// Single pass validates each byte before considering an unfinished line.
fun scan (input: !bytes): parsed = let
  val n = host_len(input)
  fun bad (rows: List0_vt(entry), reason: string, offset: int): parsed =
    (list_vt_free(rows); Bad(reason, offset))
  fun loop (input: !bytes, i: int, start: int, eq: int, rows: List0_vt(entry)): parsed =
    if i = n then
      if i = start then Good(list_vt_reverse(rows)) else bad(rows, "missing newline", i)
    else let val c = host_get(input, i) in
      if c = 10 then
        if eq < 0 then bad(rows, "missing equals", start)
        else loop(input, i+1, i+1, ~1, list_vt_cons(@(start,eq,i), rows))
      else if eq < 0 then
        if c = 61 then
          if i = start then bad(rows, "invalid byte", i)
          else loop(input, i+1, start, i, rows)
        else if keybyte(c) then loop(input, i+1, start, eq, rows)
        else bad(rows, "invalid byte", i)
      else if c >= 32 && c <= 126 then loop(input, i+1, start, eq, rows)
      else bad(rows, "invalid byte", i)
    end
in loop(input, 0, 0, ~1, list_vt_nil()) end

fun emit (input: !bytes, begin_: int, end_: int): void =
  if begin_ < end_ then (host_byte(host_get(input, begin_)); emit(input, begin_+1, end_))

fun equal (input: !bytes, begin_: int, end_: int, key: string): bool = let
  val key = g1ofg0(key)
  val len = sz2i(string_length(key))
  fun loop {n:nat}{i:nat | i <= n}
    (input: !bytes, key: string(n), len: int(n), i: int(i)): bool =
    if i < len then
      if host_get(input, begin_+i) = char2int0(string_get_at(key, i))
        then loop(input, key, len, i+1) else false
    else true
in if end_-begin_ = len then loop(input, key, len, 0) else false end

fun lookup (input: !bytes, rows: !List0_vt(entry), key: string): bool =
  case+ rows of
  | list_vt_nil() => false
  | @list_vt_cons(row, rest) => let
      val result = if equal(input, row.0, row.1, key) then
        (emit(input, row.1+1, row.2); host_byte(10); true)
        else lookup(input, rest, key)
      prval () = fold@(rows)
    in result end
fun keys (input: !bytes, rows: !List0_vt(entry)): void =
  case+ rows of
  | list_vt_nil() => ()
  | @list_vt_cons(row, rest) => let
      val () = emit(input, row.0, row.1)
      val () = host_byte(10)
      val () = keys(input, rest)
      prval () = fold@(rows)
    in () end

implement records_main (mode, path, key) = let
  val input = host_read(path, 1)
  val parsed = scan(input)
in
  case+ parsed of
  | ~Bad(reason, offset) => (host_free(input); host_error(reason, offset); host_done(2))
  | ~Good(rows) => let
      // Metadata travels with its sole input owner until explicit recovery.
      val owner = Records(input, rows)
      val+ @Records(input, rows) = owner
      val status: int =
        if mode = "records" then (host_num(list_vt_length(rows)); host_byte(10); keys(input, rows); 0)
        else if mode = "query" then (if lookup(input, rows, key) then 0 else 3)
        else (if lookup(input, rows, "a") then 0 else 3)
      prval () = fold@(owner)
      val+ ~Records(input, rows) = owner
      val () = list_vt_free(rows)
    in
      if eq_string_string(mode, "recover") * g0int_eq_int(status, 0) then let
        val () = host_set(input, 2, 110)
        val again = scan(input)
        val status: int = case+ again of
          | ~Good(rows) => let
              val found = lookup(input, rows, "a")
              val () = list_vt_free(rows)
            in if found then 0 else 3 end
          | ~Bad(reason, offset) => (host_error(reason, offset); 2)
      in host_free(input); host_done(status) end
      else (host_free(input); host_done(status))
    end
end
