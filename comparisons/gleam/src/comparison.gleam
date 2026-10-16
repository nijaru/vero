import comparison/bytes
import comparison/drivers
import comparison/host
import comparison/observations as json
import comparison/records
import gleam/bit_array
import gleam/int
import gleam/list
import gleam/option.{None, Some}

pub fn main() -> Nil {
  host.start(fn() { host.halt(dispatch(host.arguments())) })
}

fn fail(message: String, status: Int) -> Int {
  host.diagnostic(bit_array.from_string(message))
  status
}

fn write(bytes: BitArray) -> Int {
  case host.write(bytes) {
    Ok(Nil) -> 0
    Error(_) -> fail("io error\n", 1)
  }
}

fn dispatch(args: List(String)) -> Int {
  case args {
    ["pipeline", name] -> {
      case read_stdin([]) {
        Error(_) -> fail("io error\n", 1)
        Ok(input) ->
          drivers.run(name, input)
          |> json.encode
          |> fn(text) { write(<<text:utf8, 10>>) }
      }
    }
    [command, path, ..rest] -> {
      case records.read(path) {
        Error(records.TooLarge) -> fail("too large\n", 1)
        Error(records.Io) -> fail("io error\n", 1)
        Ok(input) -> {
          case records.parse(input) {
            Error(records.ParseError(reason, offset)) ->
              fail(reason <> " at " <> int.to_string(offset) <> "\n", 2)
            Ok(index) -> records_command(command, index, rest)
          }
        }
      }
    }
    _ -> fail("io error\n", 1)
  }
}

fn read_stdin(chunks: List(BitArray)) -> Result(BitArray, Nil) {
  case host.read(host.stdin(), 4096) {
    Error(_) -> Error(Nil)
    Ok(None) -> Ok(chunks |> list.reverse |> bit_array.concat)
    Ok(Some(chunk)) -> read_stdin([chunk, ..chunks])
  }
}

fn records_command(
  command: String,
  index: records.Index,
  rest: List(String),
) -> Int {
  case command, rest {
    "records", [] -> {
      let head = <<int.to_string(records.count(index)):utf8, 10>>
      let keys = records.keys(index) |> list.map(fn(key) { <<key:bits, 10>> })
      write(bit_array.concat([head, ..keys]))
    }
    "query", [key] -> {
      case records.find(index, key) {
        Ok(value) -> write(<<value:bits, 10>>)
        Error(_) -> 3
      }
    }
    "recover", [] -> {
      let assert Ok(before) = records.find(index, "a")
      let owner = records.recover(index)
      // Immutable binary replacement allocates, unlike native owner recovery.
      let assert Ok(changed) = records.parse(bytes.replace(owner, 2, 110))
      let assert Ok(after) = records.find(changed, "a")
      write(<<before:bits, 10, after:bits, 10>>)
    }
    _, _ -> fail("io error\n", 1)
  }
}
