type write_kind = Refused | No_space | No_progress
type write_error = { accepted : int; kind : write_kind }
type flush_error = Drain of write_error | Downstream

type t = {
  write : Slice.t -> (int, write_error) result;
  flush : unit -> (unit, flush_error) result;
}

let check_progress length count =
  if count < 0 || count > length then invalid_arg "writer progress out of bounds"

let write_all writer input =
  let rec loop done_ =
    if done_ = input.Slice.length then Ok ()
    else
      let remaining = Slice.sub input done_ (input.length - done_) in
      match writer.write remaining with
      | Ok count ->
          check_progress remaining.length count;
          if count = 0 then Error { accepted = done_; kind = No_progress }
          else loop (done_ + count)
      | Error error ->
          check_progress remaining.length error.accepted;
          Error { error with accepted = done_ + error.accepted }
  in
  loop 0

module Memory = struct
  type memory = {
    bytes : bytes;
    mutable written : int;
    mutable allowance : int option;
    mutable flush_failures : int;
    mutable flush_calls : int;
  }

  let create ?allowance ?(flush_failures = 0) capacity =
    if capacity < 0 || flush_failures < 0
       || Option.fold ~none:false ~some:(fun n -> n < 0) allowance then
      invalid_arg "negative memory writer limit";
    { bytes = Bytes.make capacity '\000'; written = 0; allowance;
      flush_failures; flush_calls = 0 }

  let write m input =
    if input.Slice.length = 0 then Ok 0
    else
      match m.allowance with
      | Some 0 ->
          m.allowance <- None;
          Error { accepted = 0; kind = Refused }
      | allowance ->
          let allowed = Option.value allowance ~default:input.length in
          let count = min (min input.length allowed) (Bytes.length m.bytes - m.written) in
          if count = 0 then Error { accepted = 0; kind = No_space }
          else (
            Bytes.blit input.bytes input.offset m.bytes m.written count;
            m.written <- m.written + count;
            m.allowance <- Option.map (fun n -> n - count) allowance;
            Ok count)

  let flush m () =
    m.flush_calls <- m.flush_calls + 1;
    if m.flush_failures = 0 then Ok ()
    else (
      m.flush_failures <- m.flush_failures - 1;
      Error Downstream)

  let writer m = { write = write m; flush = flush m }
  let output m = Slice.make m.bytes 0 m.written
  let flushes m = m.flush_calls
end

let prefix_error sink =
  let armed = ref true in
  let write input =
    if !armed && input.Slice.length <> 0 then (
      armed := false;
      match sink.write (Slice.sub input 0 1) with
      | Ok accepted -> Error { accepted; kind = Refused }
      | Error error -> Error error)
    else sink.write input
  in
  { write; flush = sink.flush }

module Buffered = struct
  type buffer = { sink : t; bytes : bytes; mutable count : int }
  type finish_error = { output : buffer; error : flush_error }
  type 'e output_error = Body of 'e | Completion of finish_error

  let create sink = { sink; bytes = Bytes.make 2 '\000'; count = 0 }
  let pending output = Slice.make output.bytes 0 output.count

  let retain_suffix output sent =
    Bytes.blit output.bytes sent output.bytes 0 (output.count - sent);
    output.count <- output.count - sent

  let drain output =
    match write_all output.sink (pending output) with
    | Ok () -> output.count <- 0; Ok ()
    | Error error ->
        retain_suffix output error.accepted;
        Error error

  let write output input =
    if input.Slice.length = 0 then Ok 0
    else
      let ready = if output.count = 2 then drain output else Ok () in
      match ready with
      | Error error -> Error { error with accepted = 0 }
      | Ok () ->
          let count = min input.length (2 - output.count) in
          Bytes.blit input.bytes input.offset output.bytes output.count count;
          output.count <- output.count + count;
          Ok count

  let flush output () =
    match drain output with
    | Error error -> Error (Drain error)
    | Ok () -> output.sink.flush ()

  let writer output = { write = write output; flush = flush output }

  let finish output =
    match flush output () with
    | Ok () -> Ok output.sink
    | Error error -> Error { output; error }

  let with_buffer output ~destroy body =
    let body_result =
      match body output with
      | result -> result
      | exception exn -> output.count <- 0; raise exn
    in
    match body_result with
    | Error error ->
        output.count <- 0;
        Error (Body error)
    | Ok value ->
        let transferred = ref false in
        Fun.protect
          ~finally:(fun () -> if not !transferred then destroy value)
          (fun () ->
            match finish output with
            | Ok sink -> transferred := true; Ok (value, sink)
            | Error failure -> Error (Completion failure))
end
