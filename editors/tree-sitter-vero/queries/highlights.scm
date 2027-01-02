(comment) @comment

[
  "as" "break" "catch" "comptime" "const" "continue" "defer" "dyn" "else"
  "enum" "extern" "fail" "fn" "for" "if" "impl" "import" "in" "kernel" "let"
  "match" "mut" "once" "opaque" "own" "portable" "pub" "pure" "via" "read" "region"
  "return" "scope" "some" "struct" "take" "test" "trait" "type" "unsafe" "var"
  "view" "where"
] @keyword

(function_declaration ["accessor" "always"] @keyword)
(with_expression "with" @keyword)
(yield_statement "yield" @keyword)
(lends_clause "lends" @keyword)
(lending_bound "from" @keyword)
(lending_source "value" @keyword)
(substitution ["value" "from"] @keyword)
((identifier) @type.builtin (#any-of? @type.builtin "Real" "Cursor"))
(from_clause "from" @keyword)
(from_clause ["value" "shape"] @keyword)
(component_clause "from" @keyword)
(component_clause ["value" "shape"] @keyword)
(writeback_clause "value" @keyword)
(requires_clause "requires" @keyword)
"self" @variable.special
"Self" @type.builtin
(label) @label

(attribute) @attribute
(primitive_type) @type.builtin
(type_identifier) @type
(named_type name: (identifier) @type)
(type_arguments (identifier) @type)
[(struct_declaration name: (identifier) @type)
 (trait_declaration name: (identifier) @type)
 (enum_declaration name: (identifier) @type)
 (type_declaration name: (identifier) @type)
 (generic_parameter name: (identifier) @type)]

(const_declaration name: (identifier) @constant)
(enum_variant name: (identifier) @constructor @variant)
(case_expression name: (identifier) @constructor @variant)
(variant_pattern (identifier) @constructor @variant .)
(constructor_pattern constructor: (identifier) @constructor)
(record_pattern constructor: (identifier) @type)
(record_expression constructor: (identifier) @type)

(function_declaration name: (identifier) @function)
(call_expression function: (identifier) @function)
(call_expression function: (field_expression member: (identifier) @function))
(call_expression function: (specialization_expression value: (identifier) @function))
[(parameter name: (identifier) @variable.parameter)
 (closure_parameter name: (identifier) @variable.parameter)]
[(field_declaration name: (identifier) @property)
 (result_field_path (identifier) @property)
 ; Keep the parent check in the query (a leading concrete child lets
 ; Tree-sitter skip a wildcard parent, including its negated field).
 (_ !function (_)? (field_expression member: (identifier) @property))
 (record_field name: (identifier) @property)
 (field_pattern field: (identifier) @property)
 (named_argument name: (identifier) @property)]

[(integer_literal) (float_literal) (tuple_index)] @number
(boolean_literal) @boolean
[(string_literal) (byte_string_literal) (byte_literal) (interpolated_content)] @string
(interpolated_string ["f\"" "\""] @string)
(escape_sequence) @string.escape
(interpolation ["{" "}"] @punctuation.special)

[
  "=" "+=" "-=" "*=" "/=" "%=" "<<=" ">>=" "&=" "^=" "|="
  "+" "-" "*" "/" "%" "<<" ">>" "&" "^" "|" "~"
  "==" "!=" "<" "<=" ">" ">=" "implements" "and" "or" "not"
  ".." "..=" "..." "?" "!" "??"
] @operator
["," "." ":" ";" "->" "=>"] @punctuation.delimiter
["(" ")" "[" "]" "{" "}"] @punctuation.bracket
(closure_parameters ["|" "||"] @punctuation.bracket)
(wildcard_pattern) @variable.special
(rest_pattern) @operator
