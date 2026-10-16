let require_ok = function
  | Ok value -> value
  | Error _ -> failwith "unexpected driver failure"

let with_lease pool f =
  match Pool.checkout pool with
  | None -> failwith "scratch buffer unavailable"
  | Some lease -> Fun.protect ~finally:(fun () -> Pool.release lease) (fun () -> f lease)

(* All leases must be returned before disposal. The caller observes backing only
   after this scope, although OCaml itself cannot enforce that ordering. *)
let with_scratch f =
  let backing = Bytes.make 4 '\000' in
  let pool = Pool.create backing in
  let result =
    Fun.protect ~finally:(fun () -> ignore (Pool.dispose pool)) (fun () -> f pool)
  in
  result, backing

let reusable pool =
  match Pool.checkout pool with
  | None -> false
  | Some lease -> Fun.protect ~finally:(fun () -> Pool.release lease) (fun () -> true)

let row (row : Store.row) =
  Json.Object ["value", Int row.value; "payload", Json.bytes (Slice.of_bytes row.payload)]

let rows store = Json.Array (List.map row (Store.items store))

type context = {
  pool : bytes Pool.t;
  source : Source.t;
  stats : Pipeline.stats;
  audit : Pipeline.audit;
  config : Pipeline.config;
  rows : Store.row Store.t;
  memory : Writer.Memory.memory;
}

let context input pool ~minimum ~limit =
  { pool; source = Source.create input pool;
    stats = { accepted = 0; sum = 0 }; audit = { calls = 0 };
    config = { minimum; enabled = true }; rows = Store.create limit;
    memory = Writer.Memory.create 8 }

let run c =
  Pipeline.run c.source c.stats c.audit c.config c.rows (Writer.Memory.writer c.memory)

let body_error c =
  match run c with
  | Error (Writer.Buffered.Body error) -> error
  | _ -> failwith "expected pipeline body failure"

let error_name = function
  | Pipeline.Read No_buffer -> "NoBuffer"
  | Pipeline.Read Too_long -> "TooLong"
  | Pipeline.Read Truncated -> "Truncated"
  | Pipeline.Parse Wrong_length -> "WrongLength"
  | Pipeline.Refused { cause = Policy; _ } -> "Policy"
  | Pipeline.Write _ -> "Write"

let success input minimum =
  let fields, backing =
    with_scratch (fun pool ->
      let c = context input pool ~minimum ~limit:8 in
      let report, _sink = require_ok (run c) in
      with_lease pool (fun lease -> Bytes.set (Pool.get lease) 3 (Char.chr 99));
      let reused = with_lease pool (fun lease -> Char.code (Bytes.get (Pool.get lease) 3) = 99) in
      ["accepted", Json.Int report.accepted;
       "sum", Int report.sum;
       "checksum", Int report.checksum;
       "audit_calls", Int c.audit.calls;
       "frames", Int (Source.frames c.source);
       "rows", rows c.rows;
       "output", Json.bytes (Writer.Memory.output c.memory);
       "flushes", Int (Writer.Memory.flushes c.memory);
       "reused", Bool reused;
       "checkouts", Int (Pool.checkouts pool);
       "returns", Int (Pool.returns pool)])
  in
  Json.Object (("backing", Json.Int (Char.code (Bytes.get backing 3))) :: fields)

let refused_item input =
  let fields, _backing =
    with_scratch (fun pool ->
      let c = context input pool ~minimum:10 ~limit:1 in
      let refused =
        match body_error c with
        | Pipeline.Refused refused -> refused
        | _ -> failwith "expected policy refusal"
      in
      ["error", Json.String (error_name (Pipeline.Refused refused));
       "refused", row refused.item;
       "rows", rows c.rows;
       "accepted", Int c.stats.accepted;
       "sum", Int c.stats.sum;
       "audit_calls", Int c.audit.calls;
       "output", Json.bytes (Writer.Memory.output c.memory);
       "pool_reusable", Bool (reusable c.pool)])
  in
  Json.Object fields

let borrowed_refusal () =
  let fields, _backing =
    with_scratch (fun pool ->
      let identity =
        with_lease pool (fun lease ->
          let target = Store.create 0 in
          match Store.insert target lease with
          | Ok () -> failwith "expected lease refusal"
          | Error refusal ->
              let identity = refusal.item == lease in
              Bytes.set (Pool.get refusal.item) 0 (Char.chr 7);
              identity)
      in
      let value = with_lease pool (fun lease -> Char.code (Bytes.get (Pool.get lease) 0)) in
      ["refused_identity", Json.Bool identity; "reused", Bool (value = 7); "value", Int value])
  in
  Json.Object fields

let source_error input =
  let fields, _backing =
    with_scratch (fun pool ->
      let c = context input pool ~minimum:0 ~limit:8 in
      let error = body_error c in
      ["error", Json.String (error_name error);
       "cursor", Int (Source.cursor c.source);
       "rows", rows c.rows;
       "output", Json.bytes (Writer.Memory.output c.memory);
       "pool_reusable", Bool (reusable pool)])
  in
  Json.Object fields

let retry mode =
  let memory =
    match mode with
    | `Partial -> Writer.Memory.create ~allowance:1 8
    | `Prefix -> Writer.Memory.create 8
    | `Flush -> Writer.Memory.create ~flush_failures:1 8
  in
  let sink = Writer.Memory.writer memory in
  let sink = if mode = `Prefix then Writer.prefix_error sink else sink in
  let output = Writer.Buffered.create sink in
  require_ok (Writer.write_all (Writer.Buffered.writer output)
                (Slice.of_bytes (Bytes.of_string "\010\020")));
  let failure =
    match Writer.Buffered.finish output with
    | Error failure -> failure
    | Ok _ -> failwith "expected completion failure"
  in
  let accepted = (Writer.Memory.output memory).Slice.length in
  (* Snapshot before retry mutates the buffer; processing still uses views. *)
  let pending = Json.bytes (Writer.Buffered.pending failure.output) in
  ignore (require_ok (Writer.Buffered.finish failure.output));
  Json.Object ["accepted_before_retry", Int accepted;
               "pending_before_retry", pending;
               "output", Json.bytes (Writer.Memory.output memory);
               "flushes", Int (Writer.Memory.flushes memory)]

let completion_failure () =
  let destroyed = ref 0 in
  let guard = ref true in
  let destroy held =
    if not !held then failwith "success destroyed twice";
    held := false;
    incr destroyed
  in
  let memory = Writer.Memory.create ~flush_failures:1 8 in
  let result =
    Writer.Buffered.with_buffer (Writer.Buffered.create (Writer.Memory.writer memory))
      ~destroy (fun output ->
        Result.map (fun () -> guard)
          (Writer.write_all (Writer.Buffered.writer output)
             (Slice.of_bytes (Bytes.of_string "\009"))))
  in
  let failure =
    match result with
    | Error (Writer.Buffered.Completion failure) -> failure
    | _ -> failwith "expected completion failure"
  in
  Json.Object ["output", Json.bytes (Writer.Memory.output memory);
               "destroyed", Int !destroyed;
               "flushes", Int (Writer.Memory.flushes memory);
               "pending", Json.bytes (Writer.Buffered.pending failure.output)]

let pipeline name input =
  match name with
  | "success" -> success input 10
  | "threshold" -> success input 20
  | "refused_item" -> refused_item input
  | "borrowed_refusal" -> borrowed_refusal ()
  | "parse_error_returns_buffer" | "too_long_returns_buffer"
  | "truncated_returns_buffer" -> source_error input
  | "partial_write_retry" -> retry `Partial
  | "error_with_prefix_retry" -> retry `Prefix
  | "empty_buffer_retries_flush" -> retry `Flush
  | "completion_failure_destroys_success" -> completion_failure ()
  | _ -> invalid_arg "unknown pipeline scenario"
