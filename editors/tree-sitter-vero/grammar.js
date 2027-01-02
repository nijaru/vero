// Editor grammar for the Vero frontend in src/syntax/.
const PREC = { catch: 1, coalesce: 2, range: 8, or: 4, and: 5, compare: 7, unary: 15, postfix: 16 };
const binary = [
  [PREC.coalesce, '??'], [PREC.or, 'or'], [PREC.and, 'and'],
  [9, '|'], [10, '^'], [11, '&'], [12, '<<', '>>'],
  [13, '+', '-'], [14, '*', '/', '%'],
];
const comparison = ['==', '!=', '<', '<=', '>', '>=', 'implements'];
const integerSuffix = '(?:int|uint|i8|i16|i32|i64|u8|u16|u32|u64)?';
const digits = '[0-9](?:_?[0-9])*';
const exponent = `[eE][+-]?${digits}`;
const byteEscape = /\\(?:[nrt0\\"']|x[0-9a-fA-F]{2})/;

const commaList = rule => optional(commaList1(rule));
const commaList1 = rule => seq(rule, repeat(seq(',', rule)), optional(','));
const separated = (rule, separator) => seq(repeat(separator), optional(seq(rule, repeat(seq(repeat1(separator), rule)), repeat(separator))));

// The compiler bans postfix record construction in control heads, where `{`
// opens the body. A prefix block is still legal; delimiters reset the layout.
// Use aliases so both expression contexts expose the same node names to queries.
function expression(context, $) {
  const ref = name => context ? alias($[`_head_${name}`], $[name]) : $[name];
  return choice(
    $._expression_name, $.primitive_type, 'Self', 'self', $._literal, $.interpolated_string,
    $.parenthesized_expression, $.tuple_expression, $.array_expression, $.repeat_expression,
    $.case_expression, $.if_expression, $.with_expression, $.for_expression,
    $.labeled_loop, $.match_expression, $.scope_expression, $.unsafe_expression, $.comptime_expression,
    $.block, ...(context ? [] : [$.record_expression, $.incomplete_closure, $.uncertain_propagation, alias($._ambiguous_closure, $.closure_expression)]),
    ...['call_expression', 'field_expression', 'bracket_expression', 'specialization_expression', 'propagation_expression',
      'binary_expression', 'comparison_expression', 'range_expression', 'pipe_expression',
      'unary_expression', 'spread_expression', 'closure_expression'].map(ref),
  );
}

function expressionRules(context) {
  const ruleName = name => context ? `_head_${name}` : name;
  const expr = $ => context ? $._head_expression : $._expression;
  const exprRule = (name, rule) => [ruleName(name), $ => rule($, plain($))];
  const optionalOperand = ($, name, e) => optional(context
    ? choice($._head_operand_end, field(name, e))
    : field(name, e));
  // A recovery boundary is non-associative. Grouping and blocks reopen
  // the full expression grammar; a transfer in a handler does not.
  const plain = $ => context ? $._head_plain : $._plain;
  const ref = ($, name) => context ? alias($[ruleName(name)], $[name]) : $[name];
  const transfer = ($, e) => prec.right(choice(
    seq('return', optionalOperand($, 'value', e)),
    seq('fail', field('value', e)),
    seq('break', optional(field('label', $.label)), optionalOperand($, 'value', e)),
    seq('continue', optional(field('label', $.label))),
  ));
  return Object.fromEntries([
    [context ? '_head_expression' : '_expression', $ => choice(plain($), ref($, 'catch_expression'), ref($, 'transfer_expression'))],
    [context ? '_head_plain' : '_plain', $ => expression(context, $)],
    [context ? '_head_handler_exit' : '_handler_exit', $ => transfer($, plain($))],
    exprRule('call_expression', ($, e) => prec.left(PREC.postfix, seq(field('function', e), field('arguments', $.arguments)))),
    exprRule('field_expression', ($, e) => prec.left(PREC.postfix, seq(
      field('object', e), '.', field('member', choice($.identifier, $.tuple_index, 'view')),
    ))),
    exprRule('bracket_expression', ($, e) => prec.left(PREC.postfix, seq(field('value', e), field('arguments', $.bracket_arguments)))),
    exprRule('specialization_expression', ($, e) => prec.left(PREC.postfix, seq(field('value', e), '.', field('arguments', $.type_arguments)))),
    exprRule('propagation_expression', ($, e) => prec.left(PREC.postfix, seq(field('value', e), '?'))),
    exprRule('pipe_expression', ($, e) => prec.left(1, seq(
      field('left', e), field('operator', '|>'), field('right', e),
    ))),
    exprRule('binary_expression', ($, e) => choice(...binary.map(([level, ...ops]) => prec.left(level, seq(
      field('left', e), field('operator', ops.length === 1 ? ops[0] : choice(...ops)),
      field('right', level === PREC.coalesce ? choice(e, ref($, 'transfer_expression')) : e),
    ))))),
    exprRule('comparison_expression', ($, e) => prec.left(PREC.compare, seq(
      field('left', e), field('operator', choice(...comparison)), field('right', e),
    ))),
    exprRule('range_expression', ($, e) => prec.left(PREC.range, seq(
      optional(field('start', e)),
      choice(seq('..', optionalOperand($, 'end', e)), seq('..=', field('end', e))),
    ))),
    exprRule('catch_expression', ($, e) => prec.right(PREC.catch, seq(
      field('value', e), 'catch', field('pattern', $._pattern), choice(
        seq('=>', field('handler', choice(e, alias(context ? $._head_handler_exit : $._handler_exit, $.transfer_expression)))),
        ...(!context ? [seq($._missing_arrow, field('handler', $.uncertain_handler))] : []),
      ),
    ))),
    exprRule('unary_expression', ($, e) => choice(
      prec.right(PREC.compare - 1, seq(field('operator', 'not'), field('operand', e))),
      prec.right(PREC.unary, seq(field('operator', choice('-', '~', 'mut', 'take', 'deref', 'ref', 'move')), field('operand', e))),
    )),
    exprRule('spread_expression', ($, e) => prec.right(PREC.unary, seq('...', field('value', e)))),
    exprRule('closure_expression', $ => prec.right(seq(
      $._closure_header, field('body', expr($)),
    ))),
    [ruleName('transfer_expression'), $ => transfer($, expr($))],
  ]);
}

function signature($, kind) {
  const acrossLines = rule => seq(optional($._signature_line), rule);
  return seq(
    field('name', choice($.identifier, alias('view', $.identifier), alias('always', $.identifier))), optional(field('generics', $.generic_parameters)), field('parameters', $.parameters),
    optional(acrossLines(kind === 'accessor' ? $._accessor_result : $._function_result)),
    optional(acrossLines($.from_clause)), optional(acrossLines($.lends_clause)), optional(acrossLines($.where_clause)),
    ...(kind === 'kernel' ? [optional(acrossLines($.requires_clause))] : []),
  );
}

function functionDeclaration($, bodyRequired) {
  const body = seq(optional($._signature_line), field('body', $.block));
  const optionalBody = optional(body);
  const methodBody = bodyRequired ? body : optionalBody;
  return seq(repeat($.attribute), optional($._visibility), choice(
    seq(optional(choice('const', 'unsafe', $._portable, seq('pure', optional($._portable)))), 'fn', $._signature,
      optional(seq(optional($._signature_line), 'via', field('action', $.identifier))), methodBody),
    seq('accessor', optional('always'), $._accessor_signature, methodBody),
    seq('kernel', '[', field('profile', $.identifier), optional(seq(',', field('capability', alias('f64', $.primitive_type)))), ']', 'fn', $._kernel_signature, methodBody),
    seq('extern', field('abi', $.string_literal), 'fn', $._signature, optionalBody),
  ));
}

module.exports = grammar({
  name: 'vero',
  word: $ => $.identifier,
  extras: $ => [/[ \t]+/, $._soft_break, $.comment],
  externals: $ => [$._line_break, $._else_line, $._signature_line, $._field_comma_line, $._head_operand_end,
    $._block_end, $._impl_tail, $._closure_tail, $._broken_call, $._broken_group,
    $._bar_gap, $._arrow_gap, $._broken_const, $._open_arguments, $._equals_gap, $._in_gap, $._record_end,
    $._call_end, $._group_end, $._soft_break, $._block_close, $._group_close, $._capture_take],
  reserved: {
    // `read`, `test`, `accessor`, `yield`, `from`, `lends` and `requires` are contextual.
    global: _ => [
      'and', 'as', 'break', 'catch', 'comptime', 'const', 'continue', 'defer', 'dyn', 'else',
      'enum', 'extern', 'fail', 'false', 'fn', 'for', 'if', 'impl', 'implements', 'import', 'in',
      'kernel', 'let', 'match', 'mut', 'not', 'once', 'opaque', 'or', 'own', 'portable',
      'pub', 'region', 'return', 'scope', 'self', 'Self', 'some', 'struct', 'take',
      'trait', 'true', 'type', 'unsafe', 'var', 'view', 'bool', 'void', 'never',
      'int', 'uint', 'i8', 'i16', 'i32', 'i64', 'u8', 'u16', 'u32', 'u64', 'f32', 'f64',
    ],
  },
  conflicts: $ => [
    // `?? return` can also finish a handler.
    [$._handler_exit, $.transfer_expression],
    // Before `in`, a traversal pattern can also start a boolean condition.
    [$.intent, $.for_expression],
    [$.negative_pattern, $._literal],
    [$._pattern_atom, $._plain],
    [$._pattern_constructor, $._plain],
    [$.variant_pattern, $._plain],
    [$.tuple_pattern, $.tuple_expression],
    [$.variant_pattern, $.case_expression],
    [$._pattern_atom, $._head_plain],
    [$._head_plain, $.for_expression],
    [$._pattern_constructor, $._expression_name],
    [$.variant_pattern, $._expression_name],
    [$._pattern_constructor, $._head_plain],
    [$.variant_pattern, $._head_plain],
    [$.binding_pattern, $._expression_name],
    [$.generic_parameter, $._type_identifier],
    // A dot can continue the path or introduce a group/wildcard.
    [$.import_path],
    // The next line can continue the signature or start the body.
    [$._signature], [$._accessor_signature], [$._kernel_signature],
    // `mut fn(...)` is a callable mode; `mut T` an intent type.
    [$.intent, $.callable_mode],
    [$.intent, $.binding_pattern],

    // Type paths can have arguments on each segment.
    [$.type_segment],
    [$.named_type, $._type_identifier],
    [$._origin],
    [$.named_type],
    [$.field_sourced_type, $._type_atom],
    [$._type_atom, $.named_type],
    // Empty parentheses, and callable parameters before the arrow, overlap.
    [$.tuple_type, $.callable_parameters],
    [$._expression_name, $.yield_statement],
  ],
  supertypes: $ => [$._expression, $._head_expression, $._plain, $._head_plain, $._type, $._pattern, $._declaration, $._statement],

  rules: {
    source_file: $ => separated($._declaration, $._separator),
    _separator: $ => choice($._line_break, ';', $._newline),
    _newline: _ => /\r?\n/,
    _declaration: $ => choice($._non_method_declaration, $.function_declaration, $.type_declaration, $.test_declaration),
    _non_method_declaration: $ => choice(
      $.import_declaration, $.const_declaration, $.struct_declaration, $.enum_declaration, $.trait_declaration, $.impl_declaration,
    ),
    _trait_member: $ => choice($._non_method_declaration, alias($._trait_method, $.function_declaration), alias($._associated_type, $.type_declaration)),
    _visibility: _ => 'pub',

    import_declaration: $ => seq(optional($._visibility), 'import', $._import_spec),
    _import_spec: $ => choice(
      seq(field('path', $.string_literal), optional(seq('as', field('alias', $.identifier)))),
      seq(field('path', $.import_path), optional(seq('as', field('alias', $.identifier)))),
      seq(optional(seq(field('path', $.import_path), '.')), choice($.import_group, $.wildcard_import)),
      seq(field('path', $.relative_prefix), choice(
        seq('as', field('alias', $.identifier)), $.import_group, $.wildcard_import,
      )),
    ),
    import_path: $ => seq(optional($.relative_prefix), $.identifier, repeat(seq('.', $.identifier))),
    relative_prefix: _ => repeat1(choice('.', '..', '...')),
    import_group: $ => seq('{', commaList1(choice($.import_item, $.wildcard_import)), '}'),
    import_item: $ => seq(field('name', $.identifier), optional(seq('as', field('alias', $.identifier)))),
    wildcard_import: _ => '*',

    attribute: $ => seq('@', choice(
      seq('derive', '(', commaList1($.identifier), ')'), seq('repr', '(', 'C', ')'), 'must_use',
    )),
    const_declaration: $ => seq(
      optional($._visibility), 'const', field('name', $.identifier), optional(seq(':', field('type', $._type))),
      '=', field('value', $._expression),
    ),
    // Share header productions instead of expanding every combination of
    // line breaks, clauses, result types and optional bodies at each use.
    _function_result: $ => seq('->', field('result', choice($.intent_type, $.result_type, $._type, $.callable_result))),
    _accessor_result: $ => seq('->', optional($.intent), field('result', $._type)),
    _signature: $ => signature($),
    _accessor_signature: $ => signature($, 'accessor'),
    _portable: $ => seq('portable', optional(seq('[', field('capability', alias('f64', $.primitive_type)), ']'))),
    _kernel_signature: $ => signature($, 'kernel'),
    function_declaration: $ => functionDeclaration($, true),
    _trait_method: $ => functionDeclaration($, false),
    parameters: $ => seq('(', commaList($.parameter), ')'),
    parameter: $ => seq(
      repeat($.parameter_access), field('name', choice($.identifier, alias('read', $.identifier), 'self', 'view')), optional(seq(':', field('type', choice($.intent_type, $._type, $.marked_callable_type)))),
      optional($.writeback_clause), optional($.lends_clause), optional(seq('=', field('default', $._expression))),
    ),
    intent: _ => choice('read', 'mut', 'take', 'ref', 'var'),
    parameter_access: $ => seq($.intent, optional(seq('(', choice(
      commaList1(choice($.identifier, alias('region', $.identifier))),
      seq(choice($.identifier, alias('region', $.identifier)), $.writeback_clause, optional(',')),
    ), ')'))),
    // A parameter named `value` or `shape` is still a bare source when no name follows.
    _origin: $ => choice(
      seq(field('origin', choice($.identifier, 'self', alias('value', $.identifier), alias('shape', $.identifier))), repeat($.dependency_selector), optional($.substitutions)),
      seq(choice('value', 'shape'), field('origin', choice($.identifier, 'self')), repeat($.dependency_selector)),
    ),
    lends_clause: $ => seq('lends', '(', commaList1($.lending_bound), ')'),
    lending_bound: $ => seq(field('operation', $.operation_path), choice('from', '<='), $._lending_sources),
    operation_path: $ => seq(choice($.identifier, 'self'), repeat($.dependency_selector)),
    _lending_sources: $ => choice($.lending_source, seq('(', commaList($.lending_source), ')')),
    lending_source: $ => seq(optional('value'), $.operation_path, optional($.substitutions)),
    substitutions: $ => seq('(', commaList($.substitution), ')'),
    substitution: $ => seq(optional('value'), field('formal', $.identifier), 'from', $._lending_sources),
    dependency_selector: $ => choice(seq('.', choice($.identifier, $.integer_literal)), seq('[', '*', ']')),
    _origin_group: $ => seq('(', commaList1($._origin), ')'),
    from_clause: $ => seq('from', choice(seq('(', ')'), $._origin_group, seq($._origin, repeat(seq(',', $._origin))))),
    component_clause: $ => seq('from', choice($._origin, seq('(', commaList($._origin), ')'))),
    sourced_type: $ => seq($._type, $.component_clause),
    field_sourced_type: $ => prec.right(seq(field('base', choice($.named_type, 'Self')), $.result_field_sources)),
    result_field_sources: $ => seq('(', commaList1($.result_field), ')'),
    result_field: $ => seq(field('field', $.result_field_path), $.component_clause),
    result_field_path: $ => seq($.identifier, repeat(seq('.', $.identifier))),
    writeback_clause: $ => seq('<=', choice($._origin, $._origin_group)),
    requires_clause: $ => seq('requires', field('condition', $._head_expression)),
    test_declaration: $ => seq('test', field('name', $.string_literal), optional(seq('->', field('result', choice($.intent_type, $.result_type, $._type)))), field('body', $.block)),

    struct_declaration: $ => seq(
      repeat($.attribute), optional($._visibility), optional('view'), 'struct', field('name', $.identifier),
      optional(field('generics', $.generic_parameters)), optional($.where_clause), field('body', $.struct_body),
    ),
    // Regions end in a brace, which is itself sufficient to separate the next member.
    struct_body: $ => seq('{', repeat($._line_break), repeat(choice(
      seq($.region_declaration, repeat($._line_break)),
      seq($.field_declaration, repeat1(choice($._line_break, seq(optional($._field_comma_line), ',')))),
    )), optional($.field_declaration), '}'),
    field_declaration: $ => seq(optional($._visibility), field('name', $.identifier), ':', field('type', $._type)),
    region_declaration: $ => seq(optional($._visibility), 'region', field('name', $.identifier), '{', commaList($.identifier), '}'),
    enum_declaration: $ => seq(
      repeat($.attribute), optional($._visibility), optional('view'), 'enum', field('name', $.identifier),
      optional(field('generics', $.generic_parameters)), optional($.where_clause), field('body', $.enum_body),
    ),
    enum_body: $ => seq('{', separated($.enum_variant, choice(',', $._line_break)), '}'),
    enum_variant: $ => seq(field('name', $.identifier), optional(choice($.tuple_payload, $.record_payload))),
    tuple_payload: $ => seq('(', commaList($._type), ')'),
    record_payload: $ => seq('{', commaList($.field_declaration), '}'),
    trait_declaration: $ => seq(
      optional($._visibility), 'trait', field('name', $.identifier), optional(field('generics', $.generic_parameters)),
      optional(seq(':', field('bounds', $.bounds))), field('body', $.trait_body),
    ),
    trait_body: $ => seq('{', separated($._trait_member, $._separator), '}'),
    impl_declaration: $ => seq(
      optional($._visibility), 'impl', optional(field('generics', $.generic_parameters)), optional(seq(field('trait', $._type), 'for')),
      field('target', $._type), optional($.where_clause), field('body', $.impl_body),
    ),
    impl_body: $ => seq('{', separated($._declaration, $._separator), optional($.uncertain_declaration), '}'),
    uncertain_declaration: $ => seq($._impl_tail, $.function_declaration),
    type_declaration: $ => seq($._type_header, '=', field('value', $._type)),
    _associated_type: $ => seq($._type_header, optional(seq('=', field('value', $._type)))),
    _type_header: $ => seq(
      optional($._visibility), 'type', field('name', $.identifier), optional(field('generics', $.generic_parameters)),
      optional(seq(':', field('bounds', $.bounds))),
    ),
    generic_parameters: $ => seq('[', commaList($.generic_parameter), ']'),
    generic_parameter: $ => choice(
      seq(optional('...'), field('name', $.identifier), optional(seq(':', field('bounds', $.bounds))), optional(seq('=', field('default', $._type)))),
      seq('const', field('name', $.identifier), optional(seq(':', field('bounds', $.bounds))), optional(seq('=', field('default', $._expression)))),
      seq('origin', field('name', $.identifier)),
    ),
    bounds: $ => seq($._type, repeat(seq('+', $._type))),
    where_clause: $ => seq('where', commaList1($.where_predicate)),
    where_predicate: $ => seq(field('type', $._type), ':', field('bounds', $.bounds)),

    _type: $ => choice($._type_atom, $.option_type),
    _type_atom: $ => choice($.range_type, $.field_sourced_type, $.named_type, $.primitive_type, 'Self', $.tuple_type, $.parenthesized_type,
      $.callable_type, $.projection_type, $.pack_type, $.bound_type, $.origin_ref),
    range_type: $ => seq(optional(seq('view', optional('mut'))), '[', field('element', $._type), ']'),
    named_type: $ => choice(
      field('name', $._type_identifier),
      prec.left(seq(field('name', choice($._type_identifier, $.primitive_type, 'Self')), optional($.type_arguments), '.', $.type_segment, repeat(seq('.', $.type_segment)))),
      seq(field('name', choice($.identifier, $.primitive_type, 'Self')), $.type_arguments),
    ),
    type_segment: $ => seq(field('name', choice($._type_identifier, $.primitive_type, 'Self')), optional($.type_arguments)),
    _type_identifier: $ => alias($.identifier, $.type_identifier),
    primitive_type: _ => choice('int', 'uint', 'i8', 'i16', 'i32', 'i64', 'u8', 'u16', 'u32', 'u64', 'f32', 'f64', 'bool', 'void', 'never'),
    type_arguments: $ => seq('[', commaList($._type_argument), ']'),
    // Bare names are unresolved paths. Only `const` opens expression grammar;
    // a nested bracket suffix here is always a type application.
    _type_argument: $ => choice($.named_type_argument, $.origin_type_argument, $.sourced_type, $.marked_callable_type,
      $._type, $._literal, $.const_argument, prec(1, $.identifier), prec(1, alias($.primitive_type, $.identifier))),
    const_argument: $ => choice(seq('const', field('value', $._expression)),
      seq(alias($._broken_const, 'const'), field('value', alias($._incomplete_binary, $.binary_expression)))),
    _incomplete_binary: $ => seq(field('left', $._expression),
      field('operator', choice(...binary.flatMap(([, ...ops]) => ops), ...comparison)),
      // A recovery operand may not skip a separator and bind the next argument.
      field('right', alias(token.immediate(/[a-zA-Z_][a-zA-Z_0-9]*/), $.identifier))),
    origin_type_argument: $ => seq('origin', field('origin', $.identifier)),
    origin_ref: $ => prec(2, seq('origin', field('origin', $.identifier))),
    named_type_argument: $ => seq(field('name', $.identifier), '=', field('value', $._type_argument)),
    option_type: $ => prec.left(2, seq(field('value', $._type_atom), '?')),
    result_type: $ => prec.right(1, seq(optional(field('success', choice($._type_atom, $.option_type))), '!', field('error', $._type))),
    parenthesized_type: $ => seq('(', choice($._type, $.sourced_type), ')'),
    tuple_type: $ => seq('(', optional(seq(choice($._type, $.sourced_type), ',', commaList(choice($._type, $.sourced_type)))), ')'),
    callable_type: $ => prec.right(seq(
      optional(field('mode', $.callable_mode)), choice(
        seq($.callable_parameters, '->', field('result', choice($.intent_type, $.result_type, $._type))),
        seq($.named_callable_parameters, '->', field('result', choice($.result_type, $._type)), optional($.component_clause), optional($.lends_clause)),
      ),
    )),
    named_callable_parameters: $ => seq('(', commaList1($.callable_parameter), ')'),
    callable_parameter: $ => seq(optional($.intent), field('name', choice($.identifier, alias('read', $.identifier))), ':', field('type', $._type), optional($.writeback_clause), optional($.lends_clause)),
    callable_parameters: $ => seq('(', commaList(choice($.intent_type, $._type)), ')'),
    intent_type: $ => seq($.intent, field('type', $._type)),
    marked_callable_type: $ => prec.right(seq($.parenthesized_type, repeat1(seq('+', $.named_type)))),
    callable_result: $ => seq($.parenthesized_type, repeat1(seq('+', $.named_type)), optional(seq('!', $._type))),
    callable_mode: $ => choice($._closure_mode, seq('pure', 'own'), 'pure', 'fn', 'fnptr', seq('unsafe', 'fn'), seq('mut', 'fn'), seq('own', 'fn'), seq('once', 'fn'), seq('extern', $.string_literal, 'fn')),
    // A leading `mut` before closure parameters is the mode, not unary `mut`.
    _closure_mode: _ => choice(prec(PREC.unary + 1, 'mut'), 'once', seq('own', optional(choice('mut', 'once')))),
    projection_type: $ => seq('type', '[', field('receiver', $._type), 'as', field('trait', $._type), ']', '.', field('name', $._type_identifier)),
    pack_type: $ => prec.right(PREC.unary, seq('...', $._type_atom)),
    bound_type: $ => prec.right(seq(field('mode', choice('dyn', 'opaque', 'some')), $._type_atom, repeat(seq('+', $._type_atom)))),

    block: $ => seq('{', optional($._statements), choice('}', seq($._block_end, alias($._block_close, '}')))),
    _statements: $ => choice(repeat1($._separator), seq(repeat($._separator), $._statement, repeat(seq(repeat1($._separator), $._statement)), repeat($._separator))),
    _closure_header: $ => seq(optional(choice($.closure_captures, field('mode', alias($._closure_mode, $.callable_mode)))),
      field('parameters', $.closure_parameters), optional(seq('->', field('result', choice($.intent_type, $.result_type, $._type))))),
    _ambiguous_closure: $ => seq($._closure_header, field('body', alias($._ambiguous_block, $.block))),
    _ambiguous_block: $ => seq(alias($._closure_tail, '{'), alias($._statements, $.uncertain_statements), '}'),
    _statement: $ => choice($.binding, alias($._block_import, $.import_declaration), $.defer_statement, $.yield_statement, $.assignment, $._expression),
    _block_import: $ => seq('import', $._import_spec),
    binding: $ => seq(
      choice('let', 'var'), field('pattern', $._pattern), optional(seq(':', field('type', $._type))), '=', field('value', $._expression),
      optional(seq(optional($._else_line), 'else', field('alternative', $.block))),
    ),
    defer_statement: $ => seq('defer', field('value', $._expression)),
    yield_statement: $ => prec.dynamic(-1, seq('yield', field('value', $._expression))),
    assignment: $ => seq(field('left', $._expression), field('operator', choice('=', '+=', '-=', '*=', '/=', '%=', '<<=', '>>=', '&=', '^=', '|=')), field('right', $._expression)),

    _pattern: $ => choice($._range_pattern, $.or_pattern),
    _range_pattern: $ => choice($._pattern_atom, $.range_pattern),
    _pattern_atom: $ => choice($.binding_pattern, $.wildcard_pattern, $.rest_pattern, $.tuple_pattern, $.negative_pattern, $._literal,
      $.variant_pattern, $.constructor_pattern, $.record_pattern, $.access_pattern),
    binding_pattern: $ => choice($.identifier, alias('read', $.identifier), alias('view', $.identifier)),
    wildcard_pattern: _ => '_',
    rest_pattern: _ => '..',
    tuple_pattern: $ => seq('(', commaList($._pattern), ')'),
    negative_pattern: $ => seq('-', choice($.integer_literal, $.float_literal)),
    variant_pattern: $ => choice(seq('.', $.identifier, repeat(seq('.', $.identifier))),
      seq(choice($.identifier, $.primitive_type, 'Self'), repeat1(seq('.', $.identifier)))),
    _pattern_constructor: $ => choice($.variant_pattern, $.identifier, $.primitive_type, 'Self'),
    constructor_pattern: $ => seq(field('constructor', $._pattern_constructor), '(', commaList($._pattern), ')'),
    _record_head: $ => seq(field('constructor', $._pattern_constructor), '{', commaList(choice($.field_pattern, $.rest_pattern))),
    record_pattern: $ => seq($._record_head, '}'),
    _open_record: $ => seq($._record_head, $._record_end, '}'),
    field_pattern: $ => choice(field('name', $.identifier), seq(field('field', $.identifier), ':', field('pattern', $._pattern))),
    access_pattern: $ => seq($.intent, $._pattern_atom),
    range_pattern: $ => seq(field('start', $._pattern_atom), field('operator', choice('..', '..=')), field('end', $._pattern_atom)),
    or_pattern: $ => seq($._range_pattern, repeat1(seq('|', $._range_pattern))),

    ...expressionRules(false),
    ...expressionRules(true),

    // Recovery tokens select productions, not repairs: keep the missing
    // delimiter mandatory and leave disputed ownership out of value fields.
    parenthesized_expression: $ => choice(seq('(', $._expression, ')'), seq(
      alias($._broken_group, '('), alias($._open_catch, $.catch_expression), $._group_end, alias($._group_close, ')'),
    )),
    _open_catch: $ => seq($._expression, 'catch', field('pattern', $._pattern), '=>', field('handler', $.uncertain_handler)),
    _missing_arrow: $ => seq($._arrow_gap, '=>'),
    uncertain_handler: $ => $._expression,
    uncertain_propagation: $ => alias($._propagate_incomplete, $.propagation_expression),
    _propagate_incomplete: $ => seq(field('value', $.uncertain_call), '?'),
    uncertain_call: $ => prec.left(PREC.postfix, seq(field('function', $._expression), '(', $._broken_call,
      commaList1($._expression), optional($._call_end), ')')),
    _opening_bar: $ => seq($._bar_gap, '|'),
    _partial_parameters: $ => seq($._opening_bar, commaList1($.closure_parameter), '|'),
    incomplete_closure: $ => seq($.closure_captures, field('parameters', alias($._partial_parameters, $.closure_parameters)), '->',
      field('result', choice($.intent_type, $.result_type, $._type)), field('body', $.uncertain_body)),
    uncertain_body: $ => $.block,
    tuple_expression: $ => seq('(', optional(seq($._expression, ',', commaList($._expression))), ')'),
    array_expression: $ => seq('[', commaList($._expression), ']'),
    repeat_expression: $ => seq('[', field('value', $._expression), ';', field('count', $._expression), ']'),
    case_expression: $ => seq('.', field('name', $.identifier)),
    arguments: $ => seq('(', choice($.uncertain_arguments, commaList($._argument)), ')'),
    _argument: $ => choice($.named_argument, seq(optional(choice('mut', 'take', 'ref')), $._expression)),
    uncertain_arguments: $ => seq($._open_arguments, commaList1($._argument)),
    named_argument: $ => seq(field('name', $.identifier), ':', field('value', $._expression)),
    bracket_arguments: $ => seq('[', commaList1($._expression), ']'),
    record_expression: $ => prec.left(PREC.postfix, seq(
      field('constructor', choice($._expression_name, $.primitive_type, 'Self', 'self', $.case_expression, $.field_expression, $.specialization_expression)),
      field('fields', $.record_fields),
    )),
    record_fields: $ => seq('{', commaList($.record_field), '}'),
    record_field: $ => seq(field('name', $.identifier), optional(seq(':', field('value', $._expression)))),
    closure_parameters: $ => choice('||', seq('|', commaList($.closure_parameter), '|')),
    closure_captures: $ => seq(alias($._capture_take, 'take'), '(', commaList(field('name', $.identifier)), ')'),
    closure_parameter: $ => seq(optional($.intent), field('name', choice($.identifier, alias('read', $.identifier))), optional(seq(':', field('type', choice($.intent_type, $._type))))),
    _missing_equals: $ => seq($._equals_gap, '='),
    _missing_in: $ => seq($._in_gap, 'in'),
    let_condition: $ => seq('let', field('pattern', $._pattern), choice('=', $._missing_equals), optional('ref'), field('value', $._head_expression)),
    _condition: $ => choice($.let_condition, $._head_expression),
    with_expression: $ => seq('with', optional('mut'), field('pattern', $.binding_pattern), '=', field('value', $._head_expression), field('body', $.block)),
    if_expression: $ => prec.right(seq(
      'if', field('condition', $._condition), field('consequence', $.block),
      optional(seq(optional($._else_line), 'else', field('alternative', choice($.block, $.if_expression, alias($._comptime_if, $.comptime_expression))))),
    )),
    for_expression: $ => seq('for', optional(choice(field('condition', $._condition), seq(choice(
      seq(field('pattern', $._pattern), choice('in', $._missing_in)),
      seq('mut', field('pattern', $._pattern), 'in'),
      seq(field('pattern', alias($._open_record, $.record_pattern)), choice('in', alias($.identifier, 'in'))),
    ), field('iterable', $._head_expression)))), field('body', $.block)),
    labeled_loop: $ => seq(field('label', $.label), ':', $.for_expression),
    match_expression: $ => seq('match', optional('move'), field('value', $._head_expression), field('body', $.match_body)),
    match_body: $ => seq('{', separated($.match_arm, choice(',', $._line_break, $._newline)), '}'),
    match_arm: $ => seq(field('pattern', $._pattern), optional(seq('if', field('guard', $._head_expression))), '=>', field('value', $._expression)),
    scope_expression: $ => seq('scope', choice(seq(field('name', $.identifier), optional($.arguments)), seq('.', 'cleanup', $.arguments)), field('body', $.block)),
    unsafe_expression: $ => seq('unsafe', field('body', $.block)),
    comptime_expression: $ => choice($._comptime_if, seq('comptime', $.for_expression)),
    _comptime_if: $ => seq('comptime', $.if_expression),

    // In statement position, `yield` may still be an ordinary expression name.
    _expression_name: $ => choice($.identifier, alias('yield', $.identifier), alias('with', $.identifier), alias('view', $.identifier)),
    identifier: _ => /[A-Za-z_][A-Za-z_0-9]*/,
    label: _ => /'[A-Za-z_][A-Za-z_0-9]*/,
    comment: _ => token(seq('#', /[^\r\n]*/)),
    _literal: $ => choice($.integer_literal, $.float_literal, $.boolean_literal, $.string_literal, $.byte_string_literal, $.byte_literal),
    integer_literal: _ => token(new RegExp(`(?:0x[0-9a-fA-F](?:_?[0-9a-fA-F])*|0b[01](?:_?[01])*|0o[0-7](?:_?[0-7])*|${digits})${integerSuffix}`)),
    float_literal: _ => token(new RegExp(`${digits}(?:\\.${digits}(?:${exponent})?|${exponent})(?:f32|f64)?`)),
    tuple_index: _ => new RegExp(digits),
    boolean_literal: _ => choice('true', 'false'),
    string_literal: $ => seq('"', repeat(choice($.string_content, $.escape_sequence)), token.immediate('"')),
    byte_string_literal: $ => seq('b"', repeat(choice($.byte_string_content, alias($.byte_escape, $.escape_sequence))), token.immediate('"')),
    byte_literal: $ => seq("b'", choice($.byte_content, alias($.byte_escape, $.escape_sequence)), token.immediate("'")),
    interpolated_string: $ => seq('f"', repeat(choice($.interpolated_content, $.escape_sequence, $.interpolation)), token.immediate('"')),
    interpolation: $ => seq(token.immediate('{'), $._expression, '}'),
    // Literal contents beginning with # must take precedence over comment extras.
    string_content: _ => token.immediate(prec(1, /[^"\\\r\n]+/)),
    byte_string_content: _ => token.immediate(prec(1, /[\x00-\x09\x0B\x0C\x0E-\x21\x23-\x5B\x5D-\x7F]+/)),
    byte_content: _ => token.immediate(prec(1, /[\x00-\x09\x0B\x0C\x0E-\x26\x28-\x5B\x5D-\x7F]/)),
    interpolated_content: _ => token.immediate(prec(1, /(?:[^{}"\\\r\n]|\{\{|\}\})+/)),
    escape_sequence: _ => token.immediate(choice(byteEscape, /\\u\{[0-9a-fA-F]{1,6}\}/)),
    byte_escape: _ => token.immediate(byteEscape),
  },
});
