import comparison/bytes
import comparison/host.{type Cell}
import comparison/pool.{type Lease, type Pool}
import gleam/bit_array
import gleam/option.{type Option, None, Some}

pub type ReadError {
  NoBuffer
  TooLong
  Truncated
  WrongLength
}

pub type Record {
  Record(kind: Int, value: Int, payload: View)
}

pub type View {
  View(cell: Cell(BitArray), length: Int)
}

pub opaque type Frame {
  Frame(lease: Lease(Cell(BitArray)), length: Int)
}

pub type State {
  State(input: BitArray, cursor: Int, frames: Int, pool: Pool(Cell(BitArray)))
}

pub opaque type Framed {
  Framed(cell: Cell(State))
}

// A function dictionary is a useful generic boundary: selection returns the
// original item, not just a decoded value or count. No lifetime is encoded.
pub type Source(item) {
  Source(
    next: fn() -> Result(Option(item), ReadError),
    decode: fn(item) -> Result(Record, ReadError),
    release: fn(item) -> Nil,
  )
}

pub fn new(input: BitArray, pool: Pool(Cell(BitArray))) -> Framed {
  Framed(host.cell(State(input, 0, 0, pool)))
}

pub fn state(source: Framed) -> State {
  host.get(source.cell)
}

pub fn adapter(source: Framed) -> Source(Frame) {
  Source(fn() { next(source) }, decode, release)
}

pub fn next(source: Framed) -> Result(Option(Frame), ReadError) {
  let state = state(source)
  case state.cursor == bit_array.byte_size(state.input) {
    True -> Ok(None)
    False -> {
      let length = bytes.at(state.input, state.cursor)
      let state = State(..state, cursor: state.cursor + 1)
      host.put(source.cell, state)
      case pool.checkout(state.pool) {
        Error(_) -> Error(NoBuffer)
        Ok(lease) -> {
          case read_into(state, lease, length) {
            Error(error) -> {
              pool.release(lease)
              Error(error)
            }
            Ok(Nil) -> {
              host.put(
                source.cell,
                State(
                  ..state,
                  cursor: state.cursor + length,
                  frames: state.frames + 1,
                ),
              )
              Ok(Some(Frame(lease, length)))
            }
          }
        }
      }
    }
  }
}

fn read_into(
  state: State,
  lease: Lease(Cell(BitArray)),
  length: Int,
) -> Result(Nil, ReadError) {
  case length > 4, length > bit_array.byte_size(state.input) - state.cursor {
    True, _ -> Error(TooLong)
    _, True -> Error(Truncated)
    _, _ -> {
      let cell = pool.get(lease)
      let old = host.get(cell)
      // The cell identity is reused; this immutable binary is newly assembled.
      host.put(cell, <<
        bytes.slice(state.input, state.cursor, length):bits,
        bytes.slice(old, length, 4 - length):bits,
      >>)
      Ok(Nil)
    }
  }
}

pub fn decode(frame: Frame) -> Result(Record, ReadError) {
  case frame.length {
    2 -> {
      let cell = pool.get(frame.lease)
      let data = host.get(cell)
      Ok(Record(bytes.at(data, 0), bytes.at(data, 1), View(cell, 2)))
    }
    _ -> Error(WrongLength)
  }
}

pub fn payload(view: View) -> BitArray {
  bytes.slice(host.get(view.cell), 0, view.length)
}

pub fn release(frame: Frame) -> Nil {
  pool.release(frame.lease)
}

pub fn next_selected(
  source: Source(item),
  predicate: fn(Record) -> Bool,
) -> Result(Option(item), ReadError) {
  case source.next() {
    Ok(Some(item)) -> {
      case source.decode(item) {
        Error(error) -> {
          source.release(item)
          Error(error)
        }
        Ok(record) -> {
          case predicate(record) {
            True -> Ok(Some(item))
            False -> {
              source.release(item)
              next_selected(source, predicate)
            }
          }
        }
      }
    }
    other -> other
  }
}

pub fn error_name(error: ReadError) -> String {
  case error {
    NoBuffer -> "NoBuffer"
    TooLong -> "TooLong"
    Truncated -> "Truncated"
    WrongLength -> "WrongLength"
  }
}
