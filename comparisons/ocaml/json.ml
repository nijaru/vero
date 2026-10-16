type t =
  | Int of int
  | Bool of bool
  | String of string
  | Array of t list
  | Object of (string * t) list

let bytes view = Array (List.map (fun n -> Int n) (Slice.to_list view))

let quoted channel s =
  output_char channel '"';
  String.iter
    (function
      | '"' -> output_string channel "\\\""
      | '\\' -> output_string channel "\\\\"
      | '\n' -> output_string channel "\\n"
      | '\r' -> output_string channel "\\r"
      | '\t' -> output_string channel "\\t"
      | c when Char.code c < 32 -> Printf.fprintf channel "\\u%04x" (Char.code c)
      | c -> output_char channel c)
    s;
  output_char channel '"'

let separated channel emit = function
  | [] -> ()
  | first :: rest ->
      emit first;
      List.iter (fun value -> output_char channel ','; emit value) rest

let rec output channel = function
  | Int n -> output_string channel (string_of_int n)
  | Bool b -> output_string channel (string_of_bool b)
  | String s -> quoted channel s
  | Array values ->
      output_char channel '[';
      separated channel (output channel) values;
      output_char channel ']'
  | Object fields ->
      output_char channel '{';
      separated channel
        (fun (key, value) ->
          quoted channel key;
          output_char channel ':';
          output channel value)
        fields;
      output_char channel '}'
