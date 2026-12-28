; Syntactic scopes only; the compiler resolves names and checks visibility.
[
  (source_file)
  (function_declaration)
  (block)
  (closure_expression)
  (incomplete_closure)
  (scope_expression)
  (for_expression)
  (if_expression)
  (with_expression)
  (match_arm)
  (catch_expression)
] @local.scope

(binding
  pattern: (binding_pattern (identifier) @local.definition)
  value: (_) @local.definition-value)
; Keep the parent check for nested patterns, excluding simple bindings
; already paired with their value above. Other value-bearing parents follow.
(_ !value (_)? (binding_pattern (identifier) @local.definition))
(let_condition pattern: (binding_pattern (identifier) @local.definition))
(with_expression pattern: (binding_pattern (identifier) @local.definition))
(match_arm pattern: (binding_pattern (identifier) @local.definition))
(catch_expression pattern: (binding_pattern (identifier) @local.definition))
(field_pattern name: (identifier) @local.definition)
(parameter name: (identifier) @local.definition)
(closure_parameter name: (identifier) @local.definition)
(scope_expression name: (identifier) @local.definition)
(const_declaration
  name: (identifier) @local.definition
  value: (_) @local.definition-value)
(import_declaration alias: (identifier) @local.definition)
(import_declaration !alias path: (import_path (identifier) @local.definition .) .)
(import_item alias: (identifier) @local.definition)
(import_item !alias name: (identifier) @local.definition)

[(_plain/identifier) (_head_plain/identifier)] @local.reference
(lending_source (operation_path . (identifier) @local.reference))
(closure_captures name: (identifier) @local.reference)
(from_clause origin: (identifier) @local.reference)
(component_clause origin: (identifier) @local.reference)
(writeback_clause origin: (identifier) @local.reference)
