import gleam/bit_array
import gleam/list

pub fn slice(bytes: BitArray, start: Int, length: Int) -> BitArray {
  let assert Ok(part) = bit_array.slice(bytes, start, length)
  part
}

pub fn at(bytes: BitArray, offset: Int) -> Int {
  let assert <<byte>> = slice(bytes, offset, 1)
  byte
}

pub fn replace(bytes: BitArray, offset: Int, value: Int) -> BitArray {
  <<
    slice(bytes, 0, offset):bits,
    value,
    slice(bytes, offset + 1, bit_array.byte_size(bytes) - offset - 1):bits,
  >>
}

pub fn numbers(bytes: BitArray) -> List(Int) {
  to_list(bytes, []) |> list.reverse
}

fn to_list(bytes: BitArray, acc: List(Int)) -> List(Int) {
  case bytes {
    <<>> -> acc
    <<first, rest:bits>> -> to_list(rest, [first, ..acc])
    _ -> panic as "unaligned byte input"
  }
}

pub fn checksum(bytes: BitArray) -> Int {
  numbers(bytes) |> list.fold(0, fn(sum, byte) { sum + byte })
}
