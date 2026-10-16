class Refused[A: Any #alias]
  let item: A
  new create(value: A) => item = value

interface ref Store[A: Any #alias]
  fun ref insert(item: A): (None | Refused[A])

class Bounded[A: Any #alias] is Store[A]
  let items: Array[A] = Array[A]
  let limit: USize
  new create(n: USize) => limit = n
  fun ref insert(item: A): (None | Refused[A]) =>
    if items.size() >= limit then Refused[A](item) else items.push(item); None end

class Row
  let value: U8
  let payload: Array[U8] = Array[U8]
  new create(record: Decoded) ? =>
    value = record.value
    // Deliberate selected-row ownership copy; frames themselves are never cloned.
    payload.push(record.payload.at(0)?); payload.push(record.payload.at(1)?)

class Stats
  var accepted: USize = 0
  var sum: USize = 0

class Audit
  var calls: USize = 0
  fun ref account(stats: Stats, accepted: Bool, value: U8) =>
    calls = calls + 1
    if accepted then stats.accepted = stats.accepted + 1; stats.sum = stats.sum + value.usize() end

class Report
  let checksum: USize
  new create(sum: USize) => checksum = sum

class Processor[A: Message ref]
  let source: Source[A]
  let stats: Stats = Stats
  let audit: Audit = Audit
  let minimum: U8
  var refused: (Row | None) = None
  new create(s: Source[A], threshold: U8) => source = s; minimum = threshold

  fun ref process(target: Store[Row], output: Buffered,
    select_record: {(Decoded box): Bool} box,
    account: {ref(Bool, U8)} ref): (Report | String)
  =>
    var checksum: USize = 0
    while true do
      match Select[A](source, select_record)
      | let item: A =>
        let result = _item(item, target, output, account)
        try item.release()? else return "InvalidLease" end
        match result
        | let sum: USize => checksum = checksum + sum
        | let fault: String => return fault
        end
      | let fault: String => return fault
      | None => return Report(checksum)
      end
    end
    Report(checksum)

  fun ref _item(item: A, target: Store[Row], output: Buffered,
    account: {ref(Bool, U8)} ref): (USize | String)
  =>
    match item.decode()
    | let record: Decoded =>
      account(false, record.value)
      try
        match target.insert(Row(record)?)
        | let refusal: Refused[Row] => refused = refusal.item; return "Policy"
        end
        let one: Array[U8] = [record.value]
        let progress = WriteAll(output, one)
        if progress.fault != "" then return progress.fault end
        account(true, record.value)
        record.checksum()?
      else "InvalidLease" end
    | let fault: String => fault
    end

  fun ref run(target: Store[Row], memory: Writer): Completion[Report] =>
    let threshold = minimum
    let select_record = {(r: Decoded box): Bool => (r.kind == 1) and (r.value >= threshold) }
    let a = audit
    let s = stats
    let account = {ref(accepted: Bool, value: U8) => a.account(s, accepted, value) }
    let processor = this
    WithBuffer[Report](Buffered(memory),
      {ref(b: Buffered): (Held[Report] | String) =>
        match processor.process(target, b, select_record, account)
        | let report: Report => Held[Report](report)
        | let fault: String => fault
        end },
      {ref(r: Report) => None })
