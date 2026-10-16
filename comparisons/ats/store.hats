// Linear generic storage: refusal returns the actual owned a, including a lease.
vtypedef store(a:vt0p) = @{items=List0_vt(a), count=int, limit=int}
datavtype insertion(a:vt0p) = Inserted of () | Refused of a
fun{a:vt0p} insert (target: &store(a), item: a): insertion(a) =
  if target.count >= target.limit then Refused(item)
  else let
    val old = target.items
    val () = target.items := list_vt_cons(item, old)
    val () = target.count := target.count + 1
  in Inserted() end
