type read_error = No_buffer | Too_long | Truncated
type parse_error = Wrong_length
type record = { kind : int; value : int; payload : Slice.t }

(* Pure extracted decoder: the resulting payload is the same view, not a copy. *)
val decode : Slice.t -> (record, parse_error) result

module type S = sig
  type t
  type item
  val next : t -> (item option, read_error) result
  val decode : item -> (record, parse_error) result
  val release : item -> unit
end

type t
val create : Slice.t -> bytes Pool.t -> t
val cursor : t -> int
val frames : t -> int

module Framed : S with type t = t
