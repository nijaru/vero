fun json_bool (b: bool): void = host_out(if b then "true" else "false")
fun output_json (s: !sink): void = let
  fun loop (a: !arrayptr(uchar, 8), i: int, n: int): void =
    if i < n then let
      val i = g1ofg0(i)
      val () = assertloc(i >= 0)
      val () = assertloc(i < 8)
      val () = if i > 0 then host_out(",")
      val () = host_num(uchar2int0(a[i]))
    in loop(a, i+1, n) end
in host_out("["); loop(s.output, 0, s.written); host_out("]") end
fun pending_json (w: &writer): void = (
  host_out("[");
  if w.pending > 0 then host_num(uchar2int0(w.first));
  if w.pending = 2 then (host_out(","); host_num(uchar2int0(w.second)));
  host_out("]"))
fun row_json (r: row): void = let val+ ~Row(value, payload) = r in
  host_out("{\"value\":"); host_num(value);
  host_out(",\"payload\":["); host_num(uchar2int0(payload.0)); host_out(","); host_num(uchar2int0(payload.1)); host_out("]}")
end
fun rows_body (rows: List0_vt(row), first: bool): void =
  case+ rows of
  | ~list_vt_nil() => ()
  | ~list_vt_cons(r, rest) => (if ~first then host_out(","); row_json(r); rows_body(rest, false))
fun rows_json (rows: List0_vt(row)): void =
  (host_out("["); rows_body(list_vt_reverse(rows), true); host_out("]"))
