import comparison/bytes
import comparison/host.{type Cell}
import comparison/output.{type Buffered, type Writer}
import comparison/source.{type Record, type Source}
import comparison/store.{type Store}
import gleam/option.{None, Some}
import gleam/result

pub type Row {
  Row(value: Int, payload: BitArray)
}

pub type Stats {
  Stats(accepted: Int, sum: Int, audit_calls: Int)
}

pub type Phase {
  Before
  Accepted
}

pub type Report {
  Report(accepted: Int, sum: Int, checksum: Int)
}

pub type ProcessError {
  Read(source.ReadError)
  Refused(store.Refused(Row))
  Write(output.WriteError)
}

pub fn stats() -> Cell(Stats) {
  host.cell(Stats(0, 0, 0))
}

pub fn account(stats: Cell(Stats), phase: Phase, value: Int) -> Nil {
  let state = host.get(stats)
  let state = Stats(..state, audit_calls: state.audit_calls + 1)
  let state = case phase {
    Before -> state
    Accepted ->
      Stats(..state, accepted: state.accepted + 1, sum: state.sum + value)
  }
  host.put(stats, state)
}

pub fn run(
  source: Source(item),
  rows: Store(Row),
  sink: Writer,
  stats: Cell(Stats),
  minimum: Int,
) -> Result(#(Report, Writer), output.ScopeError(ProcessError)) {
  let select = fn(record: Record) {
    record.kind == 1 && record.value >= minimum
  }
  let accounting = fn(phase, value) { account(stats, phase, value) }
  output.with_buffer(
    output.buffered(sink),
    fn(buffer) { process(source, rows, buffer, stats, select, accounting, 0) },
    fn(_report) { Nil },
  )
}

fn process(
  source: Source(item),
  rows: Store(Row),
  buffer: Buffered,
  stats: Cell(Stats),
  select: fn(Record) -> Bool,
  accounting: fn(Phase, Int) -> Nil,
  checksum: Int,
) -> Result(Report, ProcessError) {
  use selected <- result.try(
    source.next_selected(source, select) |> result.map_error(Read),
  )
  case selected {
    None -> {
      let state = host.get(stats)
      Ok(Report(state.accepted, state.sum, checksum))
    }
    Some(item) -> {
      let result = process_item(source, item, rows, buffer, accounting)
      source.release(item)
      use sum <- result.try(result)
      process(source, rows, buffer, stats, select, accounting, checksum + sum)
    }
  }
}

fn process_item(
  source: Source(item),
  item: item,
  rows: Store(Row),
  buffer: Buffered,
  accounting: fn(Phase, Int) -> Nil,
) -> Result(Int, ProcessError) {
  use record <- result.try(source.decode(item) |> result.map_error(Read))
  accounting(Before, record.value)
  // This is the explicit selected-row ownership copy, not a concealed way to
  // let every incoming view escape the resource scope.
  let row = Row(record.value, host.copy(source.payload(record.payload)))
  use _ <- result.try(store.insert(rows, row) |> result.map_error(Refused))
  use _ <- result.try(
    output.write_all(output.writer(buffer), <<record.value>>).result
    |> result.map_error(Write),
  )
  accounting(Accepted, record.value)
  Ok(bytes.checksum(source.payload(record.payload)))
}
