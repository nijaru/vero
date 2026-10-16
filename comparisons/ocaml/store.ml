type cause = Policy
type 'a refused = { item : 'a; cause : cause }
type 'a t = { limit : int; mutable size : int; mutable reversed : 'a list }

let create limit =
  if limit < 0 then invalid_arg "negative store limit";
  { limit; size = 0; reversed = [] }

let insert t item =
  if t.size = t.limit then Error { item; cause = Policy }
  else (
    t.reversed <- item :: t.reversed;
    t.size <- t.size + 1;
    Ok ())

let items t = List.rev t.reversed

type row = { value : int; payload : bytes }

(* This is the one deliberate frame-payload ownership copy. *)
let own (record : Source.record) =
  { value = record.value; payload = Slice.copy record.payload }
