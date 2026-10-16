type error =
  | Read of Source.read_error
  | Parse of Source.parse_error
  | Refused of Store.row Store.refused
  | Write of Writer.write_error

type phase = Before | Accepted
type stats = { mutable accepted : int; mutable sum : int }
type audit = { mutable calls : int }
type config = { minimum : int; enabled : bool }
type report = { accepted : int; sum : int; checksum : int }

let ( let* ) = Result.bind

(* S is opaque here. This really returns the selected resource, not a count or
   reconstructed frame. The caller must release it; no lifetime is encoded. *)
module Make (S : Source.S) = struct
  let rec next_selected source select =
    let* next = Result.map_error (fun e -> Read e) (S.next source) in
    match next with
    | None -> Ok None
    | Some item ->
        let transferred = ref false in
        let decision =
          Fun.protect
            ~finally:(fun () -> if not !transferred then S.release item)
            (fun () ->
              let* record = Result.map_error (fun e -> Parse e) (S.decode item) in
              if select record then (
                transferred := true;
                Ok (Some item))
              else Ok None)
        in
        match decision with
        | Ok None -> next_selected source select
        | other -> other

  (* A scoped fold is the alternative when selected items need not escape. *)
  let rec fold_selected source ~select ~init ~f =
    let* item = next_selected source select in
    match item with
    | None -> Ok init
    | Some item ->
        let step =
          Fun.protect ~finally:(fun () -> S.release item)
            (fun () -> f init item)
        in
        let* init = step in
        fold_selected source ~select ~init ~f

  let process source (stats : stats) config ~account ~select ~insert output =
    let* checksum =
      fold_selected source ~select ~init:0 ~f:(fun checksum item ->
        let* record = Result.map_error (fun e -> Parse e) (S.decode item) in
        account stats config Before record.value;
        let row = Store.own record in
        let* () = Result.map_error (fun e -> Refused e) (insert row) in
        let one = Slice.of_bytes (Bytes.make 1 (Char.chr record.value)) in
        let* () =
          Result.map_error (fun e -> Write e)
            (Writer.write_all (Writer.Buffered.writer output) one)
        in
        account stats config Accepted record.value;
        (* Keep the actual borrowed payload live through both unknown calls. *)
        Ok (checksum + Slice.checksum record.payload))
    in
    Ok { accepted = stats.accepted; sum = stats.sum; checksum }
end

module Framed = Make (Source.Framed)

(* Named accounting works through exactly the same generic call site. *)
let account audit (stats : stats) config phase value =
  audit.calls <- audit.calls + 1;
  match phase with
  | Before -> ()
  | Accepted ->
      if config.enabled then (
        stats.accepted <- stats.accepted + 1;
        stats.sum <- stats.sum + value)

let at_least minimum = fun value -> value >= minimum

let run source stats audit config rows sink =
  let threshold = at_least config.minimum in
  let select (record : Source.record) =
    record.kind = 1 && threshold record.value
  in
  Writer.Buffered.with_buffer (Writer.Buffered.create sink) ~destroy:(fun _ -> ())
    (fun output ->
      Framed.process source stats config ~account:(account audit) ~select
        ~insert:(Store.insert rows) output)
