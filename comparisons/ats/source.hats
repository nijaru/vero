// The linear Buffer is the sole capability for accessing the reusable scratch.
// Closing the pool returns the actual allocation for final inspection and freeing.
datavtype buffer = Buffer of arrayptr(uchar, 4)
vtypedef pool = @{slot=Option_vt(buffer), checkouts=int, returns=int}
datavtype frame = Frame of (buffer, int)
vtypedef source = @{input=bytes, cursor=int, frames=int, pool=pool}
datavtype next = End of () | ReadError of string | Item of frame

fun buffer_get (buf: !buffer, i: int): int = let
  val i = g1ofg0(i)
  val () = assertloc(i >= 0)
  val () = assertloc(i < 4)
  val+ @Buffer(a) = buf
  val x = uchar2int0(a[i])
  prval () = fold@(buf)
in x end
fun buffer_set (buf: !buffer, i: int, x: int): void = let
  val i = g1ofg0(i)
  val () = assertloc(i >= 0)
  val () = assertloc(i < 4)
  val+ @Buffer(a) = buf
  val () = a[i] := int2uchar0(x)
  prval () = fold@(buf)
in () end
fun checkout (p: &pool): buffer = let
  val old = p.slot
  val () = p.slot := None_vt()
  val- ~Some_vt(buf) = old
  val () = p.checkouts := p.checkouts + 1
in buf end
fun release (p: &pool, buf: buffer): void = let
  val- ~None_vt() = p.slot
  val () = p.slot := Some_vt(buf)
  val () = p.returns := p.returns + 1
in () end
fun close_pool (p: pool): arrayptr(uchar, 4) = let
  val- ~Some_vt(buf) = p.slot
  val+ ~Buffer(backing) = buf
in backing end
fun release_frame (p: &pool, f: frame): void = let
  val+ ~Frame(buf, _) = f
in release(p, buf) end
fun decode (f: !frame): @(int, int) = let
  val+ @Frame(buf, _) = f
  val r = @(buffer_get(buf, 0), buffer_get(buf, 1))
  prval () = fold@(f)
in r end
fun frame_length (f: !frame): int = let
  val+ @Frame(_, n) = f
  val result = n
  prval () = fold@(f)
in result end
fun fill (input: !bytes, buf: !buffer, start: int, n: int, i: int): void =
  if i < n then (buffer_set(buf, i, host_get(input, start+i)); fill(input, buf, start, n, i+1))
fun read_next (s: &source): next =
  if s.cursor = host_len(s.input) then End()
  else let
    val buf = checkout(s.pool)
    val n = host_get(s.input, s.cursor)
    val () = s.cursor := s.cursor + 1
  in
    if n > 4 then (release(s.pool, buf); ReadError("TooLong"))
    else if n > host_len(s.input) - s.cursor then
      (release(s.pool, buf); ReadError("Truncated"))
    else let
      val () = fill(s.input, buf, s.cursor, n, 0)
      val () = s.cursor := s.cursor + n
      val () = s.frames := s.frames + 1
    in Item(Frame(buf, n)) end
  end
// Returning selected owner; rejected frames are returned before the recursive read.
fun next_selected (s: &source, minimum: int): next = let
  val result = read_next(s)
in
  case+ result of
  | ~End() => End()
  | ~ReadError(e) => ReadError(e)
  | ~Item(f) =>
    if frame_length(f) != 2 then (release_frame(s.pool, f); ReadError("WrongLength"))
    else let val r = decode(f) in
      if r.0 = 1 && r.1 >= minimum then Item(f)
      else (release_frame(s.pool, f); next_selected(s, minimum))
    end
end
