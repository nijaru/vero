exception Too_large

let read_records path =
  let channel = open_in_bin path in
  Fun.protect ~finally:(fun () -> close_in_noerr channel) (fun () ->
    let limit = 1024 * 1024 in
    let bytes = Bytes.create (limit + 1) in
    let rec read length =
      if length > limit then raise Too_large;
      let count = input channel bytes length (limit + 1 - length) in
      if count = 0 then Slice.make bytes 0 length else read (length + count)
    in
    read 0)

let with_records input f =
  match Records.parse input with
  | Error error ->
      Printf.eprintf "%s at %d\n" (Records.reason error.reason) error.offset;
      2
  | Ok records -> f records

let print_value records key =
  match Records.find records key with
  | None -> 3
  | Some entry -> Slice.output stdout entry.value; output_char stdout '\n'; 0

let command = function
  | [_; "records"; path] ->
      with_records (read_records path) (fun records ->
        Printf.printf "%d\n" (Records.count records);
        for i = 0 to Records.count records - 1 do
          Slice.output stdout (Records.entry records i).key;
          output_char stdout '\n'
        done;
        0)
  | [_; "query"; path; key] ->
      with_records (read_records path) (fun records -> print_value records key)
  | [_; "recover"; path] ->
      with_records (read_records path) (fun records ->
        let status = print_value records "a" in
        if status <> 0 then status
        else (
          let original = Records.into_bytes records in
          if original.length < 3 then invalid_arg "recover input too short";
          Bytes.set original.bytes (original.offset + 2) 'n';
          with_records original (fun reparsed -> print_value reparsed "a")))
  | [_; "pipeline"; name] ->
      let input = Slice.of_bytes (Bytes.of_string (In_channel.input_all stdin)) in
      Json.output stdout (Drivers.pipeline name input);
      output_char stdout '\n';
      0
  | _ ->
      prerr_endline "usage: program records FILE | query FILE KEY | recover FILE | pipeline CASE";
      2

let () =
  (* Match the CLI's typed output-failure policy rather than SIGPIPE termination. *)
  Sys.set_signal Sys.sigpipe Sys.Signal_ignore;
  let status =
    try
      let status = command (Array.to_list Sys.argv) in
      flush stdout;
      status
    with
    | Too_large -> prerr_endline "too large"; 1
    | Sys_error _ -> prerr_endline "io error"; 1
    | Invalid_argument message | Failure message ->
        prerr_endline ("driver error: " ^ message);
        1
  in
  exit status
