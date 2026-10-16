import comparison/host
import comparison/output
import comparison/pool
import comparison/source
import comparison/store
import gleam/io

pub fn main() -> Nil {
  lease_identity_and_stale_view()
  accumulated_prefix_and_zero_progress()
  failed_drain_accepts_no_new_input()
  completion_lifetime()
  success_and_body_failure()
  io.println("focused resource/progress checks passed")
}

fn lease_identity_and_stale_view() -> Nil {
  let cell = host.cell(<<1, 10, 0, 0>>)
  let pool = pool.new(cell)
  let assert Ok(lease) = pool.checkout(pool)
  let assert Error(Nil) = pool.checkout(pool)
  let assert Error(store.Policy(actual)) = store.insert(store.new(0), lease)
  let assert True = actual == lease
  let assert True = pool.get(actual) == cell
  let view = source.View(cell, 2)
  let old_binary = source.payload(view)
  pool.release(actual)
  let assert Ok(next) = pool.checkout(pool)
  let assert True = next != lease
  let assert True = pool.get(next) == cell
  host.put(cell, <<1, 20, 0, 0>>)
  let assert <<1, 20>> = source.payload(view)
  let assert <<1, 10>> = old_binary
  pool.release(next)
  pool.close(pool)
  let assert <<1, 20, 0, 0>> = host.get(cell)
  let assert Error(Nil) = pool.checkout(pool)
  Nil
}

fn accumulated_prefix_and_zero_progress() -> Nil {
  let memory = output.memory(8, -1, 0)
  let writer = output.prefix_error(output.memory_writer(memory), True)
  let assert output.Progress(2, Error(output.Refused)) =
    output.write_all(writer, <<10, 20, 30>>)
  let assert <<10, 20>> = output.contents(memory)
  let assert output.Progress(1, Ok(Nil)) = output.write_all(writer, <<30>>)
  let assert <<10, 20, 30>> = output.contents(memory)
  let zero =
    output.Writer(fn(_) { output.Progress(0, Ok(Nil)) }, fn() { Ok(Nil) })
  let assert output.Progress(0, Error(output.NoProgress)) =
    output.write_all(zero, <<1>>)
  Nil
}

fn failed_drain_accepts_no_new_input() -> Nil {
  let memory = output.memory(8, 1, 0)
  let buffer = output.buffered(output.memory_writer(memory))
  let writer = output.writer(buffer)
  let assert output.Progress(2, Ok(Nil)) = output.write_all(writer, <<10, 20>>)
  let assert output.Progress(0, Error(output.Drain(1, output.Refused))) =
    writer.write_some(<<30>>)
  let assert <<20>> = output.pending(buffer)
  let assert <<10>> = output.contents(memory)
  let assert 0 = output.flushes(memory)
  let assert output.Progress(1, Ok(Nil)) = writer.write_some(<<30>>)
  let assert Ok(_) = output.finish(buffer)
  let assert <<10, 20, 30>> = output.contents(memory)
  Nil
}

fn completion_lifetime() -> Nil {
  let resource = host.cell(<<1>>)
  let pool = pool.new(resource)
  let assert Ok(success) = pool.checkout(pool)
  let memory = output.memory(8, -1, 1)
  let buffer = output.buffered(output.memory_writer(memory))
  let result =
    output.with_buffer(
      buffer,
      fn(out) {
        let assert True = pool.get(success) == resource
        let assert Error(Nil) = pool.checkout(pool)
        let assert output.Progress(1, Ok(Nil)) =
          output.write_all(output.writer(out), <<9>>)
        let assert 0 = output.flushes(memory)
        Ok(success)
      },
      pool.release,
    )
  let assert Error(output.Finish(output.FinishError(held, output.Downstream))) =
    result
  let assert True = held == buffer
  let assert True = output.is_live(held)
  let assert <<>> = output.pending(held)
  let assert 1 = pool.state(pool).returns
  let assert True = pool.reusable(pool)
  let assert Ok(_) = output.finish(held)
  let assert False = output.is_live(held)
  let assert 2 = output.flushes(memory)
  let assert <<9>> = output.contents(memory)
  Nil
}

fn success_and_body_failure() -> Nil {
  let pool = pool.new(host.cell(<<>>))
  let assert Ok(success) = pool.checkout(pool)
  let memory = output.memory(8, -1, 0)
  let result =
    output.with_buffer(
      output.buffered(output.memory_writer(memory)),
      fn(_) { Ok(success) },
      pool.release,
    )
  let assert Ok(#(returned, _)) = result
  let assert True = returned == success
  let assert Error(Nil) = pool.checkout(pool)
  let _ = pool.get(returned)
  pool.release(returned)

  let buffer = output.buffered(output.memory_writer(memory))
  let result =
    output.with_buffer(
      buffer,
      fn(out) {
        let assert output.Progress(1, Ok(Nil)) =
          output.write_all(output.writer(out), <<9>>)
        Error("stopped")
      },
      fn(_) { panic as "no success exists to dispose" },
    )
  let assert Error(output.Body("stopped")) = result
  let assert <<>> = output.pending(buffer)
  let assert False = output.is_live(buffer)
  let assert <<>> = output.contents(memory)
  let assert 1 = output.flushes(memory)
  Nil
}
