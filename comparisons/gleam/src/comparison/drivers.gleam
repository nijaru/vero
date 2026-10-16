import comparison/bytes
import comparison/host
import comparison/observations.{type Json, Array, Boolean, Number, Object, Text} as json
import comparison/output
import comparison/pool
import comparison/process
import comparison/source
import comparison/store
import gleam/bit_array
import gleam/list

pub fn run(name: String, input: BitArray) -> Json {
  case name {
    "borrowed_refusal" -> borrowed_refusal()
    "partial_write_retry"
    | "error_with_prefix_retry"
    | "empty_buffer_retries_flush" -> retry(name)
    "completion_failure_destroys_success" -> completion_failure()
    "success"
    | "threshold"
    | "refused_item"
    | "parse_error_returns_buffer"
    | "too_long_returns_buffer"
    | "truncated_returns_buffer" -> pipeline(name, input)
    _ -> panic as "unknown pipeline case"
  }
}

fn row(row: process.Row) -> Json {
  Object([
    #("value", Number(row.value)),
    #("payload", json.numbers(row.payload)),
  ])
}

fn observe_rows(store: store.Store(process.Row)) -> Json {
  store.items(store) |> list.map(row) |> Array
}

fn pipeline(name: String, input: BitArray) -> Json {
  let backing = host.cell(<<0, 0, 0, 0>>)
  let pool = pool.new(backing)
  let source = source.new(input, pool)
  let limit = case name {
    "refused_item" -> 1
    _ -> 8
  }
  let minimum = case name {
    "threshold" -> 20
    _ -> 10
  }
  let rows = store.new(limit)
  let stats = process.stats()
  let sink = output.memory(8, -1, 0)
  let result =
    process.run(
      source.adapter(source),
      rows,
      output.memory_writer(sink),
      stats,
      minimum,
    )
  case result {
    Ok(#(report, _)) if name == "success" || name == "threshold" -> {
      pool.with_lease(pool, fn(lease) {
        let cell = pool.get(lease)
        host.put(cell, bytes.replace(host.get(cell), 3, 99))
      })
      let reused =
        pool.with_lease(pool, fn(lease) {
          bytes.at(host.get(pool.get(lease)), 3) == 99
        })
      pool.close(pool)
      let counts = pool.state(pool)
      Object([
        #("accepted", Number(report.accepted)),
        #("sum", Number(report.sum)),
        #("checksum", Number(report.checksum)),
        #("audit_calls", Number(host.get(stats).audit_calls)),
        #("frames", Number(source.state(source).frames)),
        #("rows", observe_rows(rows)),
        #("output", json.numbers(output.contents(sink))),
        #("flushes", Number(output.flushes(sink))),
        #("reused", Boolean(reused)),
        #("backing", Number(bytes.at(host.get(backing), 3))),
        #("checkouts", Number(counts.checkouts)),
        #("returns", Number(counts.returns)),
      ])
    }
    Error(output.Body(process.Refused(store.Policy(item))))
      if name == "refused_item"
    -> {
      let state = host.get(stats)
      Object([
        #("error", Text("Policy")),
        #("refused", row(item)),
        #("rows", observe_rows(rows)),
        #("accepted", Number(state.accepted)),
        #("sum", Number(state.sum)),
        #("audit_calls", Number(state.audit_calls)),
        #("output", json.numbers(output.contents(sink))),
        #("pool_reusable", Boolean(pool.reusable(pool))),
      ])
    }
    Error(output.Body(process.Read(error)))
      if name == "parse_error_returns_buffer"
      || name == "too_long_returns_buffer"
      || name == "truncated_returns_buffer"
    -> {
      Object([
        #("error", Text(source.error_name(error))),
        #("cursor", Number(source.state(source).cursor)),
        #("rows", observe_rows(rows)),
        #("output", json.numbers(output.contents(sink))),
        #("pool_reusable", Boolean(pool.reusable(pool))),
      ])
    }
    _ -> panic as "unexpected pipeline outcome"
  }
}

fn borrowed_refusal() -> Json {
  let backing = host.cell(<<0, 0, 0, 0>>)
  let pool = pool.new(backing)
  let #(identity, cell) =
    pool.with_lease(pool, fn(lease) {
      let assert Error(store.Policy(actual)) = store.insert(store.new(0), lease)
      let cell = pool.get(actual)
      host.put(cell, bytes.replace(host.get(cell), 0, 7))
      #(actual == lease, cell)
    })
  let #(reused, value) =
    pool.with_lease(pool, fn(lease) {
      let current = pool.get(lease)
      #(current == cell, bytes.at(host.get(current), 0))
    })
  pool.close(pool)
  Object([
    #("refused_identity", Boolean(identity)),
    #("reused", Boolean(reused)),
    #("value", Number(value)),
  ])
}

fn retry(name: String) -> Json {
  let allowance = case name {
    "partial_write_retry" -> 1
    _ -> -1
  }
  let failures = case name {
    "empty_buffer_retries_flush" -> 1
    _ -> 0
  }
  let sink = output.memory(8, allowance, failures)
  let writer = output.memory_writer(sink)
  let writer = case name {
    "error_with_prefix_retry" -> output.prefix_error(writer, False)
    _ -> writer
  }
  let buffer = output.buffered(writer)
  let assert output.Progress(2, Ok(Nil)) =
    output.write_all(output.writer(buffer), <<10, 20>>)
  let assert Error(output.FinishError(held, _)) = output.finish(buffer)
  let accepted = bit_array.byte_size(output.contents(sink))
  let pending = output.pending(held)
  let assert Ok(_) = output.finish(held)
  Object([
    #("accepted_before_retry", Number(accepted)),
    #("pending_before_retry", json.numbers(pending)),
    #("output", json.numbers(output.contents(sink))),
    #("flushes", Number(output.flushes(sink))),
  ])
}

fn completion_failure() -> Json {
  let guard = pool.new(host.cell(<<>>))
  let assert Ok(success) = pool.checkout(guard)
  let sink = output.memory(8, -1, 1)
  let result =
    output.with_buffer(
      output.buffered(output.memory_writer(sink)),
      fn(buffer) {
        let assert output.Progress(1, Ok(Nil)) =
          output.write_all(output.writer(buffer), <<9>>)
        Ok(success)
      },
      pool.release,
    )
  let assert Error(output.Finish(output.FinishError(held, _))) = result
  Object([
    #("output", json.numbers(output.contents(sink))),
    #("destroyed", Number(pool.state(guard).returns)),
    #("flushes", Number(output.flushes(sink))),
    #("pending", json.numbers(output.pending(held))),
  ])
}
