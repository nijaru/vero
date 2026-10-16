import comparison/bytes
import comparison/host.{type Cell}
import gleam/bit_array
import gleam/int
import gleam/option.{type Option, None, Some}

pub type WriteError {
  Refused
  NoSpace
  NoProgress
  Downstream
  Drain(accepted: Int, cause: WriteError)
}

pub type Progress {
  Progress(accepted: Int, result: Result(Nil, WriteError))
}

pub type Writer {
  Writer(
    write_some: fn(BitArray) -> Progress,
    flush: fn() -> Result(Nil, WriteError),
  )
}

pub opaque type Memory {
  Memory(cell: Cell(MemoryState))
}

type MemoryState {
  MemoryState(
    bytes: BitArray,
    capacity: Int,
    allowance: Int,
    failures: Int,
    flushes: Int,
  )
}

pub fn memory(capacity: Int, allowance: Int, failures: Int) -> Memory {
  Memory(host.cell(MemoryState(<<>>, capacity, allowance, failures, 0)))
}

pub fn memory_writer(memory: Memory) -> Writer {
  Writer(fn(input) { memory_write(memory, input) }, fn() {
    memory_flush(memory)
  })
}

fn memory_write(memory: Memory, input: BitArray) -> Progress {
  let state = host.get(memory.cell)
  case bit_array.byte_size(input), state.allowance {
    0, _ -> Progress(0, Ok(Nil))
    _, 0 -> {
      host.put(memory.cell, MemoryState(..state, allowance: -1))
      Progress(0, Error(Refused))
    }
    _, _ -> {
      let n =
        int.min(
          bit_array.byte_size(input),
          state.capacity - bit_array.byte_size(state.bytes),
        )
      let n = case state.allowance > 0 {
        True -> int.min(n, state.allowance)
        False -> n
      }
      case n {
        0 -> Progress(0, Error(NoSpace))
        _ -> {
          let allowance = case state.allowance > 0 {
            True -> state.allowance - n
            False -> state.allowance
          }
          host.put(
            memory.cell,
            MemoryState(
              ..state,
              bytes: <<state.bytes:bits, bytes.slice(input, 0, n):bits>>,
              allowance: allowance,
            ),
          )
          Progress(n, Ok(Nil))
        }
      }
    }
  }
}

fn memory_flush(memory: Memory) -> Result(Nil, WriteError) {
  let state = host.get(memory.cell)
  host.put(
    memory.cell,
    MemoryState(
      ..state,
      flushes: state.flushes + 1,
      failures: int.max(0, state.failures - 1),
    ),
  )
  case state.failures > 0 {
    True -> Error(Downstream)
    False -> Ok(Nil)
  }
}

pub fn contents(memory: Memory) -> BitArray {
  host.get(memory.cell).bytes
}

pub fn flushes(memory: Memory) -> Int {
  host.get(memory.cell).flushes
}

type PrefixPhase {
  ShortSuccess
  ErrorWithPrefix
  PassThrough
}

pub fn prefix_error(sink: Writer, earlier_success: Bool) -> Writer {
  let phase =
    host.cell(case earlier_success {
      True -> ShortSuccess
      False -> ErrorWithPrefix
    })
  Writer(
    fn(input) {
      case bit_array.byte_size(input) {
        0 -> Progress(0, Ok(Nil))
        _ -> {
          case host.get(phase) {
            ShortSuccess -> {
              host.put(phase, ErrorWithPrefix)
              sink.write_some(bytes.slice(input, 0, 1))
            }
            ErrorWithPrefix -> {
              host.put(phase, PassThrough)
              let progress = sink.write_some(bytes.slice(input, 0, 1))
              case progress.result {
                Ok(Nil) -> Progress(progress.accepted, Error(Refused))
                Error(_) -> progress
              }
            }
            PassThrough -> sink.write_some(input)
          }
        }
      }
    },
    sink.flush,
  )
}

pub fn write_all(writer: Writer, input: BitArray) -> Progress {
  write_loop(writer, input, 0)
}

fn write_loop(writer: Writer, input: BitArray, done: Int) -> Progress {
  case bit_array.byte_size(input) {
    0 -> Progress(done, Ok(Nil))
    length -> {
      let Progress(n, result) = writer.write_some(input)
      let assert True = n >= 0 && n <= length
      case result, n {
        Error(error), _ -> Progress(done + n, Error(error))
        Ok(Nil), 0 -> Progress(done, Error(NoProgress))
        Ok(Nil), _ ->
          write_loop(writer, bytes.slice(input, n, length - n), done + n)
      }
    }
  }
}

pub opaque type Buffered {
  Buffered(cell: Cell(BufferState))
}

type BufferState {
  BufferState(live: Bool, pending: BitArray, sink: Option(Writer))
}

pub type FinishError {
  FinishError(held: Buffered, cause: WriteError)
}

pub type ScopeError(body_error) {
  Body(body_error)
  Finish(FinishError)
}

pub fn buffered(sink: Writer) -> Buffered {
  Buffered(host.cell(BufferState(True, <<>>, Some(sink))))
}

pub fn writer(buffer: Buffered) -> Writer {
  Writer(fn(input) { buffer_write(buffer, input) }, fn() { flush(buffer) })
}

pub fn pending(buffer: Buffered) -> BitArray {
  host.get(buffer.cell).pending
}

pub fn is_live(buffer: Buffered) -> Bool {
  host.get(buffer.cell).live
}

pub fn drain(buffer: Buffered) -> Progress {
  let state = host.get(buffer.cell)
  let assert True = state.live
  let assert Some(sink) = state.sink
  let Progress(n, result) = write_all(sink, state.pending)
  host.put(
    buffer.cell,
    BufferState(
      ..state,
      pending: bytes.slice(
        state.pending,
        n,
        bit_array.byte_size(state.pending) - n,
      ),
    ),
  )
  case result {
    Ok(Nil) -> Progress(n, Ok(Nil))
    Error(error) -> Progress(n, Error(Drain(n, error)))
  }
}

fn buffer_write(buffer: Buffered, input: BitArray) -> Progress {
  case bit_array.byte_size(input) {
    0 -> Progress(0, Ok(Nil))
    length -> {
      let state = host.get(buffer.cell)
      let assert True = state.live
      let result = case bit_array.byte_size(state.pending) == 2 {
        True -> drain(buffer).result
        False -> Ok(Nil)
      }
      case result {
        Error(error) -> Progress(0, Error(error))
        Ok(Nil) -> {
          let state = host.get(buffer.cell)
          let n = int.min(length, 2 - bit_array.byte_size(state.pending))
          host.put(
            buffer.cell,
            BufferState(..state, pending: <<
              state.pending:bits,
              bytes.slice(input, 0, n):bits,
            >>),
          )
          Progress(n, Ok(Nil))
        }
      }
    }
  }
}

pub fn flush(buffer: Buffered) -> Result(Nil, WriteError) {
  case drain(buffer).result {
    Error(error) -> Error(error)
    Ok(Nil) -> {
      let assert Some(sink) = host.get(buffer.cell).sink
      sink.flush()
    }
  }
}

pub fn finish(buffer: Buffered) -> Result(Writer, FinishError) {
  case flush(buffer) {
    Error(error) -> Error(FinishError(buffer, error))
    Ok(Nil) -> {
      let state = host.get(buffer.cell)
      let assert Some(sink) = state.sink
      host.put(buffer.cell, BufferState(False, <<>>, None))
      Ok(sink)
    }
  }
}

pub fn with_buffer(
  buffer: Buffered,
  body: fn(Buffered) -> Result(a, e),
  dispose: fn(a) -> Nil,
) -> Result(#(a, Writer), ScopeError(e)) {
  case body(buffer) {
    Error(error) -> {
      host.put(buffer.cell, BufferState(False, <<>>, None))
      Error(Body(error))
    }
    Ok(value) -> {
      case finish(buffer) {
        Ok(sink) -> Ok(#(value, sink))
        Error(error) -> {
          dispose(value)
          Error(Finish(error))
        }
      }
    }
  }
}
