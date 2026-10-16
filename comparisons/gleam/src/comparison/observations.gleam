import comparison/bytes
import gleam/int
import gleam/list
import gleam/string

pub type Json {
  Number(Int)
  Boolean(Bool)
  Text(String)
  Array(List(Json))
  Object(List(#(String, Json)))
}

pub fn numbers(data: BitArray) -> Json {
  data |> bytes.numbers |> list.map(Number) |> Array
}

pub fn encode(value: Json) -> String {
  case value {
    Number(value) -> int.to_string(value)
    Boolean(True) -> "true"
    Boolean(False) -> "false"
    Text(value) -> quote(value)
    Array(values) -> "[" <> string.join(list.map(values, encode), ",") <> "]"
    Object(fields) -> {
      let fields =
        list.map(fields, fn(field) { quote(field.0) <> ":" <> encode(field.1) })
      "{" <> string.join(fields, ",") <> "}"
    }
  }
}

// Observation strings are schema names/error tags; bytes are numeric arrays.
fn quote(value: String) -> String {
  let escaped =
    value
    |> string.replace("\\", "\\\\")
    |> string.replace("\"", "\\\"")
    |> string.replace("\n", "\\n")
    |> string.replace("\r", "\\r")
    |> string.replace("\t", "\\t")
  "\"" <> escaped <> "\""
}
