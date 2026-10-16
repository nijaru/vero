type write_kind = Refused | No_space | No_progress
type write_error = { accepted : int; kind : write_kind }
type flush_error = Drain of write_error | Downstream

type t = {
  write : Slice.t -> (int, write_error) result;
  flush : unit -> (unit, flush_error) result;
}

val write_all : t -> Slice.t -> (unit, write_error) result
val prefix_error : t -> t

module Memory : sig
  type memory
  val create : ?allowance:int -> ?flush_failures:int -> int -> memory
  val writer : memory -> t
  val output : memory -> Slice.t
  val flushes : memory -> int
end

module Buffered : sig
  type buffer
  type finish_error = { output : buffer; error : flush_error }
  val create : t -> buffer
  val writer : buffer -> t
  val pending : buffer -> Slice.t
  val finish : buffer -> (t, finish_error) result

  type 'e output_error = Body of 'e | Completion of finish_error
  (* Explicitly destroys a held success on failed completion, never on success. *)
  val with_buffer :
    buffer -> destroy:('a -> unit) -> (buffer -> ('a, 'e) result) ->
    ('a * t, 'e output_error) result
end
