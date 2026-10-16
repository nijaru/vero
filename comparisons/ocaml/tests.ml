let check condition message = if not condition then failwith message
let ok = Drivers.require_ok
let view text = Slice.of_bytes (Bytes.of_string text)

let raises_invalid f =
  match f () with
  | _ -> false
  | exception Invalid_argument _ -> true

exception Stop

let raises_stop f =
  match f () with
  | _ -> false
  | exception Stop -> true

let pool_lifecycle () =
  let backing = Bytes.make 4 '\000' in
  let pool = Pool.create backing in
  let lease = Option.get (Pool.checkout pool) in
  check (Pool.get lease == backing) "checkout copied resource";
  check (Pool.checkout pool = None) "pool lent resource twice";
  check (raises_invalid (fun () -> Pool.dispose pool)) "disposed a checked-out resource";
  Pool.release lease;
  Pool.release lease;
  check (Pool.returns pool = 1) "double release returned twice";
  check (raises_invalid (fun () -> Pool.get lease)) "released lease remained usable";
  check (Pool.dispose pool == backing) "disposal changed resource identity";
  check (raises_invalid (fun () -> Pool.checkout pool)) "disposed pool remained usable";
  let pool = Pool.create backing in
  let lease = Option.get (Pool.checkout pool) in
  check (Pool.detach lease == backing) "detach copied resource";
  Pool.release lease;
  check (Pool.checkout pool = None && Pool.returns pool = 0) "detach returned resource";
  check (raises_invalid (fun () -> Pool.get lease)) "detached lease remained usable"

(* An unrelated implementation exercises the functor's abstract item-returning
   contract and cleanup without depending on Framed's lease representation. *)
module Counting_source = struct
  type item = { payload : Slice.t; mutable released : bool }
  type t = { mutable remaining : item list }
  let next t =
    match t.remaining with
    | [] -> Ok None
    | item :: rest -> t.remaining <- rest; Ok (Some item)
  let decode item = Source.decode item.payload
  let release item =
    check (not item.released) "generic source released twice";
    item.released <- true
end

module Generic = Pipeline.Make (Counting_source)

let counting_source texts =
  let items = List.map (fun text ->
    { Counting_source.payload = view text; released = false }) texts in
  { Counting_source.remaining = items }, items

let generic_selection () =
  let source, items = counting_source ["\000\003"; "\001\010"] in
  let selected = Option.get (ok (Generic.next_selected source (fun row -> row.kind = 1))) in
  check (selected == List.nth items 1) "generic selection reconstructed its item";
  check ((List.hd items).released && not selected.released) "selected/rejected cleanup wrong";
  Counting_source.release selected;
  check (ok (Generic.next_selected source (fun _ -> true)) = None) "source not exhausted";
  let source, items = counting_source ["\001"] in
  check (Generic.next_selected source (fun _ -> true) = Error (Pipeline.Parse Wrong_length))
    "decode error changed";
  check ((List.hd items).released) "decode failure leaked item";
  let source, items = counting_source ["\001\010"] in
  check (raises_stop (fun () -> Generic.next_selected source (fun _ -> raise Stop)))
    "selection exception changed";
  check ((List.hd items).released) "selection exception leaked item";
  let source, items = counting_source ["\001\010"] in
  check (raises_stop (fun () ->
    Generic.fold_selected source ~select:(fun _ -> true) ~init:()
      ~f:(fun () _ -> raise Stop))) "fold exception changed";
  check ((List.hd items).released) "fold exception leaked item";
  let source, items = counting_source ["\000\003"; "\001\010"; "\001\020"] in
  let total = ok (Generic.fold_selected source ~select:(fun row -> row.kind = 1)
    ~init:0 ~f:(fun total item ->
      Result.map (fun row -> total + row.Source.value)
        (Result.map_error (fun e -> Pipeline.Parse e) (Counting_source.decode item)))) in
  check (total = 30 && List.for_all (fun item -> item.Counting_source.released) items)
    "functional fold lost values or cleanup"

let stale_view_and_owned_row () =
  let result, backing = Drivers.with_scratch (fun pool ->
    let source = Source.create (view "\002\001\010\002\001\020") pool in
    let first = Option.get (ok (Source.Framed.next source)) in
    let record = ok (Source.Framed.decode first) in
    let stale = record.payload in
    let owned = Store.own record in
    Source.Framed.release first;
    let second = Option.get (ok (Source.Framed.next source)) in
    Fun.protect ~finally:(fun () -> Source.Framed.release second) (fun () ->
      check (Slice.to_list stale = [1; 20]) "live-backing stale view did not observe reuse";
      check (Bytes.to_string owned.payload = "\001\010") "owned row aliased scratch";
      Slice.get stale 1)) in
  check (result = Char.code (Bytes.get backing 1)) "backing not retained";
  (* This is intentionally accepted by OCaml, not a dangling-pointer probe. *)
  let input = view "a=old\n" in
  let records = ok (Records.parse input) in
  let stale = (Option.get (Records.find records "a")).value in
  let recovered = Records.into_bytes records in
  check (recovered == input) "record recovery copied input";
  check (raises_invalid (fun () -> Records.count records)) "consumed index remained usable";
  Bytes.set recovered.bytes 2 'n';
  check (Slice.equals_string stale "nld") "retained record view did not observe mutation"

let write_progress () =
  let memory = Writer.Memory.create 8 in
  let calls = ref 0 in
  let sink = Writer.Memory.writer memory in
  let write input =
    incr calls;
    if !calls <= 2 then (
      let accepted = ok (sink.write (Slice.sub input 0 1)) in
      if !calls = 1 then Ok accepted
      else Error { Writer.accepted; kind = Refused })
    else sink.write input
  in
  let output = Writer.Buffered.create { sink with write } in
  let writer = Writer.Buffered.writer output in
  ignore (ok (writer.write (view "\010\020")));
  (* Drain's accepted count belongs to OLD pending bytes, not the new input. *)
  let failure =
    match writer.write (view "\030") with
    | Error failure -> failure
    | Ok _ -> failwith "expected prefix drain failure"
  in
  check (failure.accepted = 0) "drain progress counted against new input";
  check ((Writer.Buffered.pending output).length = 0) "accepted prefix retained";
  ignore (ok (writer.write (view "\030")));
  ignore (ok (Writer.Buffered.finish output));
  check (Slice.to_list (Writer.Memory.output memory) = [10; 20; 30])
    "combined successful/error prefixes duplicated or lost";
  let zero = { sink with write = (fun _ -> Ok 0) } in
  check (Writer.write_all zero (view "x") = Error { accepted = 0; kind = No_progress })
    "zero progress not rejected";
  let invalid = { sink with write = (fun _ -> Ok 2) } in
  check (raises_invalid (fun () -> Writer.write_all invalid (view "x")))
    "out-of-bounds progress accepted"

let completion_ownership () =
  let memory = Writer.Memory.create 8 in
  let destroyed = ref 0 in
  let guard = ref true in
  let destroy held =
    check !held "double success destruction";
    held := false;
    incr destroyed
  in
  let held, _sink = ok (Writer.Buffered.with_buffer
    (Writer.Buffered.create (Writer.Memory.writer memory)) ~destroy
    (fun _ -> Ok guard)) in
  check (held == guard && !destroyed = 0 && !held) "successful completion destroyed guard";
  destroy held;
  check (!destroyed = 1) "explicit success destruction failed";
  let memory = Writer.Memory.create 8 in
  let output = Writer.Buffered.create (Writer.Memory.writer memory) in
  let result = Writer.Buffered.with_buffer output ~destroy:(fun () -> incr destroyed)
    (fun output ->
      ignore (ok (Writer.write_all (Writer.Buffered.writer output) (view "\001\002\003")));
      Error Stop) in
  check (result = Error (Writer.Buffered.Body Stop)) "body failure changed";
  check (Slice.to_list (Writer.Memory.output memory) = [1; 2]) "body failure rolled back prefix";
  check ((Writer.Buffered.pending output).length = 0 && Writer.Memory.flushes memory = 0)
    "body failure flushed or retained pending bytes";
  check (!destroyed = 1) "body failure invented success destruction";
  let output = Writer.Buffered.create (Writer.Memory.writer memory) in
  check (raises_stop (fun () -> Writer.Buffered.with_buffer output ~destroy:(fun () -> ())
    (fun output ->
      ignore (ok (Writer.write_all (Writer.Buffered.writer output) (view "x")));
      raise Stop))) "body exception changed";
  check ((Writer.Buffered.pending output).length = 0) "body exception retained pending bytes"

let () =
  let tests = ["pool lifecycle", pool_lifecycle;
               "generic selection and exception cleanup", generic_selection;
               "stale views and owned rows", stale_view_and_owned_row;
               "writer progress", write_progress;
               "completion ownership", completion_ownership] in
  List.iter (fun (name, test) -> test (); Printf.printf "ok: %s\n%!" name) tests;
  Printf.printf "%d focused checks passed\n" (List.length tests)
