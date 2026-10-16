type read_error = No_buffer | Too_long | Truncated
type parse_error = Wrong_length
type record = { kind : int; value : int; payload : Slice.t }

let decode payload =
  if payload.Slice.length <> 2 then Error Wrong_length
  else Ok { kind = Slice.get payload 0; value = Slice.get payload 1; payload }

module type S = sig
  type t
  type item
  val next : t -> (item option, read_error) result
  val decode : item -> (record, parse_error) result
  val release : item -> unit
end

type t = {
  input : Slice.t;
  pool : bytes Pool.t;
  mutable cursor : int;
  mutable frames : int;
}

let create input pool = { input; pool; cursor = 0; frames = 0 }
let cursor t = t.cursor
let frames t = t.frames

module Framed = struct
  type nonrec t = t
  type item = { lease : bytes Pool.lease; length : int }

  let next t =
    if t.cursor = t.input.length then Ok None
    else (
      let length = Slice.get t.input t.cursor in
      t.cursor <- t.cursor + 1;
      match Pool.checkout t.pool with
      | None -> Error No_buffer
      | Some lease ->
          let transferred = ref false in
          Fun.protect
            ~finally:(fun () -> if not !transferred then Pool.release lease)
            (fun () ->
              let target = Pool.get lease in
              if length > Bytes.length target then Error Too_long
              else if length > t.input.length - t.cursor then Error Truncated
              else (
                Bytes.blit t.input.bytes (t.input.offset + t.cursor) target 0 length;
                let item = { lease; length } in
                t.cursor <- t.cursor + length;
                t.frames <- t.frames + 1;
                transferred := true;
                Ok (Some item))))

  let decode item = decode (Slice.make (Pool.get item.lease) 0 item.length)
  let release item = Pool.release item.lease
end
