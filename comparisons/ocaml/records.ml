type reason = Invalid_byte | Missing_equals | Missing_newline
type error = { reason : reason; offset : int }
type entry = { key : Slice.t; value : Slice.t }
type offsets = { start : int; equals : int; ending : int }
type t = { mutable input : Slice.t option; rows : offsets array }

let reason = function
  | Invalid_byte -> "invalid byte"
  | Missing_equals -> "missing equals"
  | Missing_newline -> "missing newline"

let key_byte byte =
  (byte >= 65 && byte <= 90) || (byte >= 97 && byte <= 122)
  || (byte >= 48 && byte <= 57) || byte = 95

let parse input =
  let fail reason offset = Error { reason; offset } in
  let rec record start rows =
    if start = input.Slice.length then
      Ok { input = Some input; rows = Array.of_list (List.rev rows) }
    else key start start rows
  and key start pos rows =
    if pos = input.length then fail Missing_newline pos
    else
      match Slice.get input pos with
      | 10 -> fail Missing_equals start
      | 61 when pos = start -> fail Invalid_byte pos
      | 61 -> value start pos (pos + 1) rows
      | byte when key_byte byte -> key start (pos + 1) rows
      | _ -> fail Invalid_byte pos
  and value start equals pos rows =
    if pos = input.length then fail Missing_newline pos
    else
      match Slice.get input pos with
      | 10 -> record (pos + 1) ({ start; equals; ending = pos } :: rows)
      | byte when byte >= 32 && byte <= 126 -> value start equals (pos + 1) rows
      | _ -> fail Invalid_byte pos
  in
  record 0 []

let input t =
  match t.input with
  | Some bytes -> bytes
  | None -> invalid_arg "consumed record index"

let count t =
  let _ = input t in
  Array.length t.rows

let entry t i =
  let input = input t in
  let row = t.rows.(i) in
  { key = Slice.sub input row.start (row.equals - row.start);
    value = Slice.sub input (row.equals + 1) (row.ending - row.equals - 1) }

let find t key =
  let rec search i =
    if i = count t then None
    else
      let row = entry t i in
      if Slice.equals_string row.key key then Some row else search (i + 1)
  in
  search 0

let into_bytes t =
  let bytes = input t in
  t.input <- None;
  bytes
