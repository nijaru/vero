(function_declaration
  ["fn" "accessor"] @context
  name: (identifier) @name) @item

(struct_declaration "struct" @context name: (identifier) @name) @item
(enum_declaration "enum" @context name: (identifier) @name) @item
(trait_declaration "trait" @context name: (identifier) @name) @item
(impl_declaration "impl" @context !trait target: (_) @name) @item
(impl_declaration
  "impl" @context
  trait: (_) @context
  "for" @context
  target: (_) @name) @item
(type_declaration "type" @context name: (identifier) @name) @item
(const_declaration "const" @context name: (identifier) @name) @item
(test_declaration "test" @context name: (string_literal) @name) @item

(field_declaration name: (identifier) @name) @item
(enum_variant name: (identifier) @name) @item
(region_declaration "region" @context name: (identifier) @name) @item
[(attribute) (from_attribute)] @annotation
