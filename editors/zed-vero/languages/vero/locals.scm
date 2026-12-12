; Syntactic scopes only; the compiler resolves names and checks visibility.
[
  (source_file)
  (function_declaration)
  (block)
  (closure_expression)
  (scope_expression)
  (for_expression)
  (if_expression)
  (with_expression)
  (while_expression)
  (match_arm)
  (catch_expression)
] @local.scope

(binding
  pattern: (binding_pattern (identifier) @local.definition)
  value: (_) @local.definition-value)
(binding_pattern (identifier) @local.definition)
(field_pattern name: (identifier) @local.definition)
(parameter name: (identifier) @local.definition)
(closure_parameter name: (identifier) @local.definition)
(scope_expression name: (identifier) @local.definition)
(const_declaration
  name: (identifier) @local.definition
  value: (_) @local.definition-value)
(import_declaration alias: (identifier) @local.definition)
(import_item alias: (identifier) @local.definition)
(import_item !alias name: (identifier) @local.definition)

[(_expression/identifier) (_head_expression/identifier)] @local.reference
(from_clause origin: (identifier) @local.reference)
(writeback_clause origin: (identifier) @local.reference)
