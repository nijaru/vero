datavtype row = Row of (int, @(uchar, uchar))
typedef stats = @{accepted=int, sum=int, audit=int}
typedef report = @{accepted=int, sum=int, checksum=int}
datavtype body = Report of report | BodyError of string | Policy of row
fun account (s: &stats, value: int, accepted: bool): void = let
  val () = s.audit := s.audit+1
in
  if accepted then (s.accepted := s.accepted+1; s.sum := s.sum+value)
end
// Both helpers borrow the still-live frame; only own_row retains a payload copy.
fun own_row (f: !frame): row = let
  val r = decode(f)
in Row(r.1, @(int2uchar0(r.0), int2uchar0(r.1))) end
fun frame_checksum (f: !frame): int = let
  val+ @Frame(buf, _) = f
  val total = buffer_get(buf, 0) + buffer_get(buf, 1)
  prval () = fold@(f)
in total end
fun destroy_row (r: row): void = let val+ ~Row(_, _) = r in () end
fun destroy_rows (rows: List0_vt(row)): void =
  case+ rows of
  | ~list_vt_nil() => ()
  | ~list_vt_cons(r, rest) => (destroy_row(r); destroy_rows(rest))
fun process_item (f: frame, s: &source, st: &stats, rows: &store(row), w: &writer): body = let
  val r = decode(f)
  val () = account(st, r.1, false)
  val owned = own_row(f)
  val inserted = insert<row>(rows, owned)
in
  case+ inserted of
  | ~Refused(actual) => (release_frame(s.pool, f); Policy(actual))
  | ~Inserted() => let
      val p = write_one(w, r.1)
    in
      if p.error then (release_frame(s.pool, f); BodyError("Write"))
      else let
        val () = account(st, r.1, true)
        val checksum = frame_checksum(f)
        val () = release_frame(s.pool, f)
      in Report(@{accepted=st.accepted, sum=st.sum, checksum=checksum}) end
    end
end
fun process (s: &source, minimum: int, st: &stats, rows: &store(row), w: &writer, checksum: int): body = let
  val item = next_selected(s, minimum)
in
  case+ item of
  | ~End() => Report(@{accepted=st.accepted, sum=st.sum, checksum=checksum})
  | ~ReadError(e) => BodyError(e)
  | ~Item(f) => let val result = process_item(f, s, st, rows, w) in
      case+ result of
      | ~Report(r) => process(s, minimum, st, rows, w, checksum+r.checksum)
      | ~BodyError(e) => BodyError(e)
      | ~Policy(r) => Policy(r)
    end
end
// A real forwarding boundary shares the same owned-source/store/writer contracts.
fun forward_process (s: &source, minimum: int, st: &stats, rows: &store(row), w: &writer): body =
  process(s, minimum, st, rows, w, 0)
fun close_source (s: source): arrayptr(uchar, 4) = (host_free(s.input); close_pool(s.pool))
