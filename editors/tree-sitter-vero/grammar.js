// Editor grammar for the Vero frontend in src/syntax/.
const PREC = { catch: 1, coalesce: 2, range: 3, or: 4, and: 5, compare: 7, unary: 15, postfix: 16 };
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
    $.case_expression, $.if_expression, $.with_expression, $.for_expression, $.while_expression, $.loop_expression,
    $.labeled_loop, $.match_expression, $.scope_expression, $.unsafe_expression, $.comptime_expression,
    $.block, ...(context ? [] : [$.record_expression]),
    ...['call_expression', 'field_expression', 'bracket_expression', 'propagation_expression',
      'binary_expression', 'comparison_expression', 'range_expression', 'catch_expression', 'pipe_expression',
      'unary_expression', 'spread_expression', 'closure_expression', 'transfer_expression'].map(ref),
  );
}

function expressionRules(context) {
  const ruleName = name => context ? `_head_${name}` : name;
  const expr = $ => context ? $._head_expression : $._expression;
  const exprRule = (name, rule) => [ruleName(name), $ => rule($, expr($))];
  const optionalOperand = ($, name, e) => optional(context
    ? choice($._head_operand_end, field(name, e))
    : field(name, e));
  return Object.fromEntries([
    [context ? '_head_expression' : '_expression', $ => expression(context, $)],
    exprRule('call_expression', ($, e) => prec.left(PREC.postfix, seq(field('function', e), field('arguments', $.arguments)))),
    exprRule('field_expression', ($, e) => prec.left(PREC.postfix, seq(
      field('object', e), '.', field('member', choice($.identifier, $.tuple_index, 'view')),
    ))),
    exprRule('bracket_expression', ($, e) => prec.left(PREC.postfix, seq(field('value', e), field('arguments', $.bracket_arguments)))),
    exprRule('propagation_expression', ($, e) => prec.left(PREC.postfix, seq(field('value', e), '?'))),
    exprRule('pipe_expression', ($, e) => prec.left(1, seq(
      field('left', e), field('operator', '|>'), field('right', e),
    ))),
    exprRule('binary_expression', ($, e) => choice(...binary.map(([level, ...ops]) => prec.left(level, seq(
      field('left', e), field('operator', ops.length === 1 ? ops[0] : choice(...ops)), field('right', e),
    ))))),
    exprRule('comparison_expression', ($, e) => prec.left(PREC.compare, seq(
      field('left', e), field('operator', choice(...comparison)), field('right', e),
    ))),
    exprRule('range_expression', ($, e) => prec.left(PREC.range, seq(
      optional(field('start', e)),
      choice(seq('..', optionalOperand($, 'end', e)), seq('..=', field('end', e))),
    ))),
    exprRule('catch_expression', ($, e) => prec.right(PREC.catch, seq(
      field('value', e), 'catch', field('pattern', $._pattern), '=>', field('handler', e),
    ))),
    exprRule('unary_expression', ($, e) => choice(
      prec.right(PREC.compare - 1, seq(field('operator', 'not'), field('operand', e))),
      prec.right(PREC.unary, seq(field('operator', choice('-', '~', 'mut', 'take', 'deref', 'ref', 'move')), field('operand', e))),
    )),
    exprRule('spread_expression', ($, e) => prec.right(PREC.unary, seq('...', field('value', e)))),
    exprRule('closure_expression', ($, e) => prec.right(seq(
      choice(
        seq(optional(field('mode', alias($._closure_mode, $.callable_mode))), field('parameters', $.closure_parameters)),
        seq('fn', optional($.closure_captures), field('parameters', $.fn_closure_parameters)),
      ),
      optional(seq('->', field('result', choice($.intent_type, $.result_type, $._type)))), field('body', e),
    ))),
    exprRule('transfer_expression', ($, e) => prec.right(seq(
      choice(
        seq('return', optionalOperand($, 'value', e)),
        seq('fail', field('value', e)),
        seq('break', optional(field('label', $.label)), optionalOperand($, 'value', e)),
        seq('continue', optional(field('label', $.label))),
      ),
    ))),
  ]);
}

function signature($, kind) {
  const acrossLines = rule => seq(optional($._signature_line), rule);
  return seq(
    field('name', choice($.identifier, alias('view', $.identifier), alias('always', $.identifier))), optional(field('generics', $.generic_parameters)), field('parameters', $.parameters),
    optional(acrossLines(seq('->', ...(kind === 'accessor' ? [optional($.intent), field('result', $._type)] : [field('result', choice($.intent_type, $.result_type, $._type, $.callable_result))])))),
    optional(acrossLines($.from_clause)), optional(acrossLines($.where_clause)),
    ...(kind === 'kernel' ? [optional(acrossLines($.requires_clause))] : []),
  );
}

function functionDeclaration($, bodyRequired) {
  const body = seq(optional($._signature_line), field('body', $.block));
  const optionalBody = optional(body);
  const methodBody = bodyRequired ? body : optionalBody;
  return seq(repeat($.attribute), optional($._visibility), choice(
    seq(optional(choice('const', 'unsafe', 'portable', 'pure')), 'fn', signature($),
      optional(seq(optional($._signature_line), 'via', field('action', $.identifier))), methodBody),
    seq('accessor', optional('always'), signature($, 'accessor'), methodBody),
    seq('kernel', '[', field('profile', $.identifier), ']', 'fn', signature($, 'kernel'), methodBody),
    seq('extern', field('abi', $.string_literal), 'fn', signature($), optionalBody),
  ));
}

module.exports = grammar({
  name: 'vero',
  word: $ => $.identifier,
  extras: $ => [/[ \t\r\n]+/, $.comment],
  externals: $ => [$._line_break, $._else_line, $._signature_line, $._field_comma_line, $._head_operand_end],
  reserved: {
    // `read`, `test`, `accessor`, `yield`, `from`, and `requires` are contextual.
    global: _ => [
      'and', 'as', 'break', 'catch', 'comptime', 'const', 'continue', 'defer', 'dyn', 'else',
      'enum', 'extern', 'fail', 'false', 'fn', 'for', 'if', 'impl', 'implements', 'import', 'in',
      'kernel', 'let', 'loop', 'match', 'mut', 'not', 'once', 'opaque', 'or', 'own', 'portable',
      'pub', 'region', 'return', 'scope', 'self', 'Self', 'some', 'struct', 'take',
      'trait', 'true', 'type', 'unsafe', 'var', 'view', 'while', 'bool', 'void', 'never',
      'int', 'uint', 'i8', 'i16', 'i32', 'i64', 'u8', 'u16', 'u32', 'u64', 'f32', 'f64',
    ],
  },
  conflicts: $ => [
    // A dot can continue the path or introduce a group/wildcard.
    [$.import_path],
    // `mut fn(...)` is a callable mode; `mut T` an intent type.
    [$.intent, $.callable_mode],
    [$.intent, $.binding_pattern],
    // A `fn` opening a type argument is a callable mode; only a body
    // makes it a closure expression.
    [$.callable_mode, $.closure_expression],
    // Type paths can have arguments on each segment and share tokens with
    // field and bracket expressions inside type/index argument lists.
    [$.type_segment],
    [$._origin],
    [$.named_type],
    [$.field_sourced_type, $._type_atom],
    [$.field_sourced_type, $._expression],
    [$._type_atom, $.named_type],
    [$.named_type, $._expression],
    [$._type_identifier, $._expression_name],
    [$._type_atom, $._expression],
    // Empty parentheses, and callable parameters before the arrow, overlap.
    [$.tuple_type, $.tuple_expression],
    [$.tuple_type, $.callable_parameters],
    [$._expression_name, $.yield_statement],
  ],
  supertypes: $ => [$._expression, $._head_expression, $._type, $._pattern, $._declaration, $._statement],

  rules: {
    source_file: $ => separated($._declaration, $._separator),
    _separator: $ => choice($._line_break, ';'),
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
    from_attribute: _ => seq('@', 'from'),
    const_declaration: $ => seq(
      optional($._visibility), 'const', field('name', $.identifier), optional(seq(':', field('type', $._type))),
      '=', field('value', $._expression),
    ),
    function_declaration: $ => functionDeclaration($, true),
    _trait_method: $ => functionDeclaration($, false),
    parameters: $ => seq('(', commaList($.parameter), ')'),
    parameter: $ => seq(
      repeat($.parameter_access), field('name', choice($.identifier, alias('read', $.identifier), 'self', 'view')), optional(seq(':', field('type', choice($.intent_type, $._type, $.marked_callable_type)))),
      optional($.writeback_clause), optional(seq('=', field('default', $._expression))),
    ),
    intent: _ => choice('read', 'mut', 'take', 'ref', 'var'),
    parameter_access: $ => seq($.intent, optional(seq('(', choice(
      commaList1(choice($.identifier, alias('region', $.identifier))),
      seq(choice($.identifier, alias('region', $.identifier)), $.writeback_clause, optional(',')),
    ), ')'))),
    // A parameter named `value` is still a bare source when no name follows.
    _origin: $ => choice(
      field('origin', choice($.identifier, 'self', alias('value', $.identifier))),
      seq('value', field('origin', choice($.identifier, 'self')), repeat($.dependency_selector)),
    ),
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
    enum_body: $ => seq('{', separated($.enum_variant, choice($._separator, ',')), '}'),
    enum_variant: $ => seq(optional($.from_attribute), field('name', $.identifier), optional(choice($.tuple_payload, $.record_payload))),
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
    impl_body: $ => seq('{', separated($._declaration, $._separator), '}'),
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
    _type_atom: $ => choice($.field_sourced_type, $.named_type, $.primitive_type, 'Self', $.tuple_type, $.parenthesized_type,
      $.callable_type, $.projection_type, $.pack_type, $.bound_type, $.origin_type, $.origin_ref),
    named_type: $ => choice(
      field('name', $._type_identifier),
      prec.left(seq(field('name', choice($._type_identifier, $.primitive_type, 'Self')), optional($.type_arguments), '.', $.type_segment, repeat(seq('.', $.type_segment)))),
      seq(field('name', choice($._type_identifier, $.primitive_type, 'Self')), $.type_arguments),
    ),
    type_segment: $ => seq(field('name', choice($._type_identifier, $.primitive_type, 'Self')), optional($.type_arguments)),
    _type_identifier: $ => alias($.identifier, $.type_identifier),
    primitive_type: _ => choice('int', 'uint', 'i8', 'i16', 'i32', 'i64', 'u8', 'u16', 'u32', 'u64', 'f32', 'f64', 'bool', 'void', 'never'),
    origin_type: $ => prec(2, seq(choice('mut', 'ref'), '[', field('origin', $.identifier), ']', field('type', $._type_atom))),
    type_arguments: $ => seq('[', commaList($._type_argument), ']'),
    _type_argument: $ => choice($.named_type_argument, $.origin_type_argument, $.sourced_type, $.marked_callable_type, prec.dynamic(1, $._type), prec.dynamic(-1, $._expression)),
    origin_type_argument: $ => seq('origin', field('origin', $.identifier)),
    origin_ref: $ => prec(2, seq('origin', field('origin', $.identifier))),
    named_type_argument: $ => seq(field('name', $.identifier), '=', field('value', $._type_argument)),
    option_type: $ => prec.left(2, seq(field('value', $._type_atom), '?')),
    result_type: $ => prec.right(1, seq(optional(field('success', choice($._type_atom, $.option_type))), '!', field('error', $._type))),
    parenthesized_type: $ => seq('(', choice($._type, $.sourced_type), ')'),
    tuple_type: $ => seq('(', optional(seq(choice($._type, $.sourced_type), ',', commaList(choice($._type, $.sourced_type)))), ')'),
    callable_type: $ => prec.right(seq(
      optional(field('mode', $.callable_mode)), choice(
        seq($.callable_parameters, '->', field('result', choice($.intent_type, $._type))),
        seq($.named_callable_parameters, '->', field('result', $._type), optional($.component_clause)),
      ),
    )),
    named_callable_parameters: $ => seq('(', commaList1($.callable_parameter), ')'),
    callable_parameter: $ => seq(optional($.intent), field('name', choice($.identifier, alias('read', $.identifier))), ':', field('type', $._type), optional($.writeback_clause)),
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

    block: $ => seq('{', separated($._statement, $._separator), '}'),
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
    record_pattern: $ => seq(field('constructor', $._pattern_constructor), '{', commaList(choice($.field_pattern, $.rest_pattern)), '}'),
    field_pattern: $ => choice(field('name', $.identifier), seq(field('field', $.identifier), ':', field('pattern', $._pattern))),
    access_pattern: $ => seq($.intent, $._pattern_atom),
    range_pattern: $ => seq(field('start', $._pattern_atom), field('operator', choice('..', '..=')), field('end', $._pattern_atom)),
    or_pattern: $ => seq($._range_pattern, repeat1(seq('|', $._range_pattern))),

    ...expressionRules(false),
    ...expressionRules(true),

    parenthesized_expression: $ => seq('(', $._expression, ')'),
    tuple_expression: $ => seq('(', optional(seq($._expression, ',', commaList($._expression))), ')'),
    array_expression: $ => seq('[', commaList($._expression), ']'),
    repeat_expression: $ => seq('[', field('value', $._expression), ';', field('count', $._expression), ']'),
    case_expression: $ => seq('.', field('name', $.identifier)),
    arguments: $ => seq('(', commaList(choice($.named_argument, seq(optional(choice('mut', 'take', 'ref')), $._expression))), ')'),
    named_argument: $ => seq(field('name', $.identifier), ':', field('value', $._expression)),
    bracket_arguments: $ => seq('[', commaList1(choice($._expression, prec.dynamic(-1, $._type), $.named_type_argument)), ']'),
    record_expression: $ => prec.left(PREC.postfix, seq(
      field('constructor', choice($._expression_name, $.primitive_type, 'Self', 'self', $.case_expression, $.field_expression, $.bracket_expression)),
      field('fields', $.record_fields),
    )),
    record_fields: $ => seq('{', commaList($.record_field), '}'),
    record_field: $ => seq(field('name', $.identifier), optional(seq(':', field('value', $._expression)))),
    closure_parameters: $ => choice('||', seq('|', commaList($.closure_parameter), '|')),
    fn_closure_parameters: $ => seq('(', commaList($.closure_parameter), ')'),
    closure_captures: $ => seq('[', commaList(seq(optional($.intent), field('name', choice($.identifier, alias('read', $.identifier), 'self')))), ']'),
    closure_parameter: $ => seq(optional($.intent), field('name', choice($.identifier, alias('read', $.identifier))), optional(seq(':', field('type', choice($.intent_type, $._type))))),
    let_condition: $ => seq('let', field('pattern', $._pattern), '=', optional('ref'), field('value', $._head_expression)),
    _condition: $ => choice($.let_condition, $._head_expression),
    with_expression: $ => seq('with', optional('mut'), field('pattern', $.binding_pattern), '=', field('value', $._head_expression), field('body', $.block)),
    if_expression: $ => prec.right(seq(
      'if', field('condition', $._condition), field('consequence', $.block),
      optional(seq(optional($._else_line), 'else', field('alternative', choice($.block, $.if_expression, alias($._comptime_if, $.comptime_expression))))),
    )),
    for_expression: $ => seq('for', field('pattern', $._pattern), optional('?'), 'in', field('iterable', $._head_expression), field('body', $.block)),
    while_expression: $ => seq('while', field('condition', $._condition), field('body', $.block)),
    loop_expression: $ => seq('loop', field('body', $.block)),
    labeled_loop: $ => seq(field('label', $.label), ':', choice($.loop_expression, $.for_expression, $.while_expression)),
    match_expression: $ => seq('match', optional('move'), field('value', $._head_expression), field('body', $.match_body)),
    match_body: $ => seq('{', commaList($.match_arm), '}'),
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
