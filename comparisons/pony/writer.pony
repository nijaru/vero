class val Progress
  let accepted: USize
  let fault: String
  new val create(n: USize, e: String = "") => accepted = n; fault = e

interface ref Writer
  fun ref write_some(bytes: Array[U8] box, start: USize, count: USize): Progress
  fun ref flush(): String

primitive WriteAll
  fun apply(w: Writer, bytes: Array[U8] box, start: USize = 0,
    count: USize = USize.max_value()): Progress
  =>
    if start > bytes.size() then return Progress(0, "InvalidInput") end
    let length = if count == USize.max_value() then bytes.size() - start else count end
    if length > (bytes.size() - start) then return Progress(0, "InvalidInput") end
    var done: USize = 0
    while done < length do
      let p = w.write_some(bytes, start + done, length - done)
      if p.accepted > (length - done) then return Progress(done, "InvalidProgress") end
      done = done + p.accepted
      if p.fault != "" then return Progress(done, p.fault) end
      if p.accepted == 0 then return Progress(done, "NoProgress") end
    end
    Progress(done)

class Memory is Writer
  let bytes: Array[U8] = Array[U8]
  var allowance: ISize
  var flush_failures: USize
  var flushes: USize = 0
  var prefix_error: Bool
  new create(a: ISize = -1, f: USize = 0, prefix: Bool = false) =>
    allowance = a; flush_failures = f; prefix_error = prefix
  fun ref write_some(input: Array[U8] box, start: USize, count: USize): Progress =>
    if (start > input.size()) or (count > (input.size() - start)) then return Progress(0, "InvalidInput") end
    if count == 0 then return Progress(0) end
    if allowance == 0 then allowance = -1; return Progress(0, "Refused") end
    var n = count.min(8 - bytes.size())
    if allowance > 0 then n = n.min(allowance.usize()) end
    if prefix_error then n = n.min(1) end
    if n == 0 then return Progress(0, "NoSpace") end
    try
      var i: USize = 0
      while i < n do bytes.push(input(start + i)?); i = i + 1 end
    else return Progress(0, "InvalidInput") end
    if allowance > 0 then allowance = allowance - n.isize() end
    if prefix_error then prefix_error = false; Progress(n, "Refused") else Progress(n) end
  fun ref flush(): String =>
    flushes = flushes + 1
    if flush_failures > 0 then flush_failures = flush_failures - 1; "Downstream" else "" end

class Buffered is Writer
  let sink: Writer
  let pending: Array[U8] = Array[U8]
  var live: Bool = true
  new create(w: Writer) => sink = w
  fun ref drain(): Progress =>
    let p = WriteAll(sink, pending)
    // Keep the exact suffix after cumulative success and same-call Err.accepted.
    try
      var i: USize = p.accepted
      while i < pending.size() do pending(i - p.accepted)? = pending(i)?; i = i + 1 end
      pending.truncate(pending.size() - p.accepted)
    end
    p
  fun ref write_some(input: Array[U8] box, start: USize, count: USize): Progress =>
    if not live then return Progress(0, "Consumed") end
    if (start > input.size()) or (count > (input.size() - start)) then return Progress(0, "InvalidInput") end
    if count == 0 then return Progress(0) end
    if pending.size() == 2 then
      let p = drain()
      if p.fault != "" then return Progress(0, p.fault) end
    end
    let n = count.min(2 - pending.size())
    try
      var i: USize = 0
      while i < n do pending.push(input(start + i)?); i = i + 1 end
      Progress(n)
    else Progress(0, "InvalidInput") end
  fun ref flush(): String =>
    if not live then return "Consumed" end
    let p = drain()
    if p.fault != "" then return p.fault end
    sink.flush()
  fun ref finish(): String =>
    let fault = flush()
    if fault == "" then live = false end
    fault
  fun ref discard() => pending.clear(); live = false

class Guard
  var destroyed: USize = 0
  var live: Bool = true
  fun ref destroy() ? =>
    if not live then error end
    live = false; destroyed = destroyed + 1

class Held[A: Any #alias]
  let item: A
  new create(a: A) => item = a

class Completion[A: Any #alias]
  let value: (Held[A] | None)
  let fault: String
  let output: Buffered
  new create(v: (Held[A] | None), e: String, b: Buffered) => value = v; fault = e; output = b

primitive WithBuffer[A: Any #alias]
  fun apply(output: Buffered, body: {ref(Buffered): (Held[A] | String)} ref,
    destroy: {ref(A)} ref): Completion[A]
  =>
    match body(output)
    | let fault: String => output.discard(); Completion[A](None, fault, output)
    | let success: Held[A] =>
      let fault = output.finish()
      if fault != "" then
        destroy(success.item)
        Completion[A](None, fault, output)
      else Completion[A](success, "", output)
      end
    end
