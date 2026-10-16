type reason = Invalid_byte | Missing_equals | Missing_newline
type error = { reason : reason; offset : int }
type entry = { key : Slice.t; value : Slice.t }
type t

val parse : Slice.t -> (t, error) result
val count : t -> int
val entry : t -> int -> entry
val find : t -> string -> entry option
(* Invalidates the index, but OCaml cannot invalidate previously returned views. *)
val into_bytes : t -> Slice.t
val reason : reason -> string
