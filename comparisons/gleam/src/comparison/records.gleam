import comparison/bytes
import comparison/host
import gleam/bit_array
import gleam/list
import gleam/option.{type Option, None, Some}

pub type ReadError {
  Io
  TooLarge
}

pub type ParseError {
  ParseError(reason: String, offset: Int)
}

pub type Span {
  Span(start: Int, equals: Int, end: Int)
}

pub opaque type Index {
  Index(input: BitArray, rows: List(Span))
}

pub fn read(path: String) -> Result(BitArray, ReadError) {
  case host.open(path) {
    Error(_) -> Error(Io)
    Ok(file) -> {
      let result = read_more(file, 1_048_577, [])
      host.close(file)
      result
    }
  }
}

fn read_more(
  file: host.File,
  remaining: Int,
  chunks: List(BitArray),
) -> Result(BitArray, ReadError) {
  case remaining {
    0 -> Error(TooLarge)
    _ -> {
      case host.read(file, remaining) {
        Error(_) -> Error(Io)
        Ok(None) -> Ok(chunks |> list.reverse |> bit_array.concat)
        Ok(Some(chunk)) ->
          read_more(file, remaining - bit_array.byte_size(chunk), [
            chunk,
            ..chunks
          ])
      }
    }
  }
}

pub fn parse(input: BitArray) -> Result(Index, ParseError) {
  scan(input, input, 0, 0, None, [])
}

fn scan(
  rest: BitArray,
  input: BitArray,
  offset: Int,
  start: Int,
  equals: Option(Int),
  rows: List(Span),
) -> Result(Index, ParseError) {
  case rest {
    <<>> -> {
      case start == offset {
        True -> Ok(Index(input, list.reverse(rows)))
        False -> Error(ParseError("missing newline", offset))
      }
    }
    <<byte, tail:bits>> -> {
      case byte, equals {
        10, None -> Error(ParseError("missing equals", start))
        10, Some(eq) ->
          scan(tail, input, offset + 1, offset + 1, None, [
            Span(start, eq, offset),
            ..rows
          ])
        61, None if offset > start ->
          scan(tail, input, offset + 1, start, Some(offset), rows)
        _, None -> {
          case key_byte(byte) {
            False -> Error(ParseError("invalid byte", offset))
            True -> scan(tail, input, offset + 1, start, equals, rows)
          }
        }
        _, Some(_) if byte < 32 || byte > 126 ->
          Error(ParseError("invalid byte", offset))
        _, _ -> scan(tail, input, offset + 1, start, equals, rows)
      }
    }
    _ -> panic as "unaligned byte input"
  }
}

fn key_byte(byte: Int) -> Bool {
  byte >= 97
  && byte <= 122
  || byte >= 65
  && byte <= 90
  || byte >= 48
  && byte <= 57
  || byte == 95
}

pub fn count(index: Index) -> Int {
  list.length(index.rows)
}

pub fn keys(index: Index) -> List(BitArray) {
  list.map(index.rows, fn(span) {
    bytes.slice(index.input, span.start, span.equals - span.start)
  })
}

pub fn find(index: Index, key: String) -> Result(BitArray, Nil) {
  find_in(index.rows, index.input, bit_array.from_string(key))
}

fn find_in(
  rows: List(Span),
  input: BitArray,
  key: BitArray,
) -> Result(BitArray, Nil) {
  case rows {
    [] -> Error(Nil)
    [span, ..rest] -> {
      case bytes.slice(input, span.start, span.equals - span.start) == key {
        True ->
          Ok(bytes.slice(input, span.equals + 1, span.end - span.equals - 1))
        False -> find_in(rest, input, key)
      }
    }
  }
}

// Returning an immutable owner does not consume this index or invalidate views.
pub fn recover(index: Index) -> BitArray {
  index.input
}
