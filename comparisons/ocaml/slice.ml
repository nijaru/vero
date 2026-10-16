(* A descriptor, never a payload copy. Its backing remains GC-reachable. *)
type t = { bytes : bytes; offset : int; length : int }

let make bytes offset length =
  if offset < 0 || length < 0 || offset > Bytes.length bytes - length then
    invalid_arg "Slice.make";
  { bytes; offset; length }

let of_bytes bytes = make bytes 0 (Bytes.length bytes)
let get t i =
  if i < 0 || i >= t.length then invalid_arg "Slice.get";
  Char.code (Bytes.get t.bytes (t.offset + i))

let sub t offset length =
  if offset < 0 || length < 0 || offset > t.length - length then
    invalid_arg "Slice.sub";
  make t.bytes (t.offset + offset) length

let copy t = Bytes.sub t.bytes t.offset t.length
let output channel t = output channel t.bytes t.offset t.length
let to_list t = List.init t.length (get t)

let equals_string t s =
  t.length = String.length s
  && let rec loop i =
       i = t.length || (get t i = Char.code s.[i] && loop (i + 1))
     in
     loop 0

let checksum t =
  let total = ref 0 in
  for i = 0 to t.length - 1 do
    total := !total + get t i
  done;
  !total
