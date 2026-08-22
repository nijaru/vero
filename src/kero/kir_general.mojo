from kero.diagnostics import Diagnostic, DiagnosticBag
from kero.kir import (
    KirBlock,
    KirFunction,
    KirModule,
    KirOperation,
    kir_add_diagnostic,
    kir_operation,
)
from kero.source import SourceId, SourceSpan
from kero.syntax import SyntaxToken, SyntaxTree


# General tree-to-KIR lowering for the scalar v0 family: integer literals,
# bindings, arithmetic with precedence, comparisons as branch conditions,
# single-argument calls, if/else with merges or divergence, and while loops
# with loop-carried bindings. Replaces the shape-matched builders' callers
# with one deterministic lowering over the lossless tree.


struct GeneralBuilder(Movable):
    var source: SourceId
    var function_name: String
    var result_type: String
    var blocks: List[KirBlock]
    var current: Int
    var next_result: Int
    var names: List[String]
    var values: List[Int]
    var ended: Bool
    var diagnostics: DiagnosticBag
    var callee_names: List[String]
    var callee_results: List[String]

    def __init__(out self, var source: SourceId, var function_name: String):
        self.source = source^
        self.function_name = function_name^
        self.result_type = String("I32")
        self.blocks = []
        self.current = -1
        self.next_result = 0
        self.names = []
        self.values = []
        self.ended = False
        self.diagnostics = DiagnosticBag()
        self.callee_names = []
        self.callee_results = []

    def add_block(mut self, var span: SourceSpan) -> Int:
        var block = KirBlock(len(self.blocks), span^)
        self.blocks.append(block^)
        return len(self.blocks) - 1

    def emit(mut self, var operation: KirOperation) -> Int:
        var result = operation.result
        self.blocks[self.current].operations.append(operation^)
        self.next_result += 1
        return result

    def emit_const(
        mut self,
        var literal: String,
        var span: SourceSpan,
    ) -> Int:
        var known_zero = literal == "0" or literal == "-0"
        var known_text = literal.copy()
        return self.emit(
            KirOperation(
                String("const"),
                self.next_result,
                -1,
                -1,
                String("I32"),
                literal^,
                known_text^,
                known_zero,
                span^,
            )
        )

    def emit_binary(
        mut self,
        var opcode: String,
        left: Int,
        right: Int,
        var type_name: String,
        var span: SourceSpan,
    ) -> Int:
        return self.emit(
            KirOperation(
                opcode^,
                self.next_result,
                left,
                right,
                type_name^,
                String(""),
                String(""),
                False,
                span^,
            )
        )

    def emit_block_arg(mut self, var span: SourceSpan) -> Int:
        var ordinal = 0
        for operation_index in range(len(self.blocks[self.current].operations)):
            if (
                self.blocks[self.current].operations[operation_index].opcode
                != "block_arg"
            ):
                break
            ordinal += 1
        return self.emit(
            KirOperation(
                String("block_arg"),
                self.next_result,
                -1,
                -1,
                String("I32"),
                String(ordinal),
                String(""),
                False,
                span^,
            )
        )

    def emit_param(mut self, var span: SourceSpan) -> Int:
        return self.emit(
            KirOperation(
                String("param"),
                self.next_result,
                -1,
                -1,
                String("I32"),
                String("0"),
                String(""),
                False,
                span^,
            )
        )

    def bind(mut self, var name: String, value: Int):
        for index in range(len(self.names)):
            if self.names[index] == name:
                self.values[index] = value
                return
        self.names.append(name^)
        self.values.append(value)

    def lookup(self, var name: String) -> Int:
        for index in range(len(self.names)):
            if self.names[index] == name:
                return self.values[index]
        return -1

    def add_error(mut self, code: String, var span: SourceSpan, message: String):
        self.diagnostics.add(Diagnostic(code.copy(), span^, message.copy()))
        self.ended = True


def gen_next_significant(
    tokens: List[SyntaxToken],
    index: Int,
    end: Int,
) -> Int:
    var current = index
    while current <= end:
        var kind = tokens[current].kind
        if (
            kind != "WHITESPACE"
            and kind != "COMMENT"
            and kind != "NEWLINE"
            and kind != "INDENT"
            and kind != "DEDENT"
        ):
            return current
        current += 1
    return -1


def gen_prev_significant(
    tokens: List[SyntaxToken],
    index: Int,
    start: Int,
) -> Int:
    var current = index
    while current >= start:
        var kind = tokens[current].kind
        if (
            kind != "WHITESPACE"
            and kind != "COMMENT"
            and kind != "NEWLINE"
            and kind != "INDENT"
            and kind != "DEDENT"
        ):
            return current
        current -= 1
    return -1


def gen_matching_close(
    tokens: List[SyntaxToken],
    open_index: Int,
    end: Int,
) -> Int:
    var depth = 0
    var current = open_index
    while current <= end:
        var text = tokens[current].text
        if text == "(":
            depth += 1
        elif text == ")":
            depth -= 1
            if depth == 0:
                return current
        current += 1
    return -1


def gen_is_identifier(text: String) -> Bool:
    if text.byte_length() == 0:
        return False
    var first = text.unsafe_ptr()[unsafe_offset=0]
    if not (
        (first >= 65 and first <= 90)
        or (first >= 97 and first <= 122)
        or first == 95
    ):
        return False
    for index in range(1, text.byte_length()):
        var ch = text.unsafe_ptr()[unsafe_offset=index]
        if not (
            (ch >= 65 and ch <= 90)
            or (ch >= 97 and ch <= 122)
            or (ch >= 48 and ch <= 57)
            or ch == 95
        ):
            return False
    return True


def gen_is_number(text: String) -> Bool:
    if text.byte_length() == 0:
        return False
    for index in range(text.byte_length()):
        var ch = text.unsafe_ptr()[unsafe_offset=index]
        if ch < 48 or ch > 57:
            return False
    return True


def gen_split_binary3(
    tokens: List[SyntaxToken],
    start: Int,
    end: Int,
    var op_a: String,
    var op_b: String,
    var op_c: String,
) -> Int:
    var depth = 0
    var current = end
    while current >= start:
        var text = tokens[current].text
        if text == ")":
            depth += 1
        elif text == "(":
            depth -= 1
        elif depth == 0 and (text == op_a or text == op_b or text == op_c):
            var previous = gen_prev_significant(tokens, current - 1, start)
            if previous >= start:
                var previous_text = tokens[previous].text
                if gen_is_number(previous_text) or (
                    gen_is_identifier(previous_text)
                    and previous_text != "return"
                ) or previous_text == ")":
                    return current
        current -= 1
    return -1


def gen_split_binary(
    tokens: List[SyntaxToken],
    start: Int,
    end: Int,
    var op_a: String,
    var op_b: String,
) -> Int:
    # Rightmost top-level binary operator; a leading +/- is unary, so a
    # binary operator requires a primary-ending token before it.
    var depth = 0
    var current = end
    while current >= start:
        var text = tokens[current].text
        if text == ")":
            depth += 1
        elif text == "(":
            depth -= 1
        elif depth == 0 and (text == op_a or text == op_b):
            var previous = gen_prev_significant(tokens, current - 1, start)
            if previous >= start:
                var previous_text = tokens[previous].text
                if gen_is_number(previous_text) or (
                    gen_is_identifier(previous_text)
                    and previous_text != "return"
                ) or previous_text == ")":
                    return current
        current -= 1
    return -1


def gen_compile_expression(
    mut builder: GeneralBuilder,
    tokens: List[SyntaxToken],
    start: Int,
    end: Int,
) -> Int:
    var first = gen_next_significant(tokens, start, end)
    if first < 0:
        builder.add_error(
            String("KIR1016"),
            tokens[start].span.copy(),
            String("expected an expression"),
        )
        return -1
    var last = end
    while last >= start and (
        tokens[last].kind == "WHITESPACE"
        or tokens[last].kind == "COMMENT"
        or tokens[last].kind == "NEWLINE"
        or tokens[last].kind == "INDENT"
        or tokens[last].kind == "DEDENT"
    ):
        last -= 1

    # Comparison (single, non-chained).
    var comparison = gen_split_binary(tokens, first, last, String("<"), String(">"))
    if comparison >= 0:
        var left = gen_compile_expression(builder, tokens, first, comparison - 1)
        if left < 0:
            return -1
        var right = gen_compile_expression(builder, tokens, comparison + 1, last)
        if right < 0:
            return -1
        var opcode = String("cmp_lt")
        if tokens[comparison].text == ">":
            opcode = String("cmp_gt")
        return builder.emit_binary(opcode^, left, right, String("Bool"), tokens[comparison].span.copy())

    # Additive.
    var additive = gen_split_binary(tokens, first, last, String("+"), String("-"))
    if additive >= 0:
        var left = gen_compile_expression(builder, tokens, first, additive - 1)
        if left < 0:
            return -1
        var right = gen_compile_expression(builder, tokens, additive + 1, last)
        if right < 0:
            return -1
        var opcode = String("add")
        if tokens[additive].text == "-":
            opcode = String("sub")
        return builder.emit_binary(opcode^, left, right, String("I32"), tokens[additive].span.copy())

    # Multiplicative (* / % share one precedence level).
    var multiplicative = gen_split_binary3(
        tokens,
        first,
        last,
        String("*"),
        String("/"),
        String("%"),
    )
    if multiplicative >= 0:
        var left = gen_compile_expression(builder, tokens, first, multiplicative - 1)
        if left < 0:
            return -1
        var right = gen_compile_expression(builder, tokens, multiplicative + 1, last)
        if right < 0:
            return -1
        var text = tokens[multiplicative].text
        var opcode = String("mul")
        if text == "/":
            opcode = String("div")
        elif text == "%":
            opcode = String("rem")
        return builder.emit_binary(opcode^, left, right, String("I32"), tokens[multiplicative].span.copy())

    # Unary minus.
    if tokens[first].text == "-" and first < last:
        var operand_first = gen_next_significant(tokens, first + 1, last)
        if (
            operand_first == last
            and gen_is_number(tokens[operand_first].text)
        ):
            var negative_literal = String("-") + tokens[operand_first].text
            return builder.emit_const(negative_literal^, tokens[first].span.copy())
        var zero = builder.emit_const(String("0"), tokens[first].span.copy())
        var operand = gen_compile_expression(builder, tokens, first + 1, last)
        if operand < 0:
            return -1
        return builder.emit_binary(String("sub"), zero, operand, String("I32"), tokens[first].span.copy())

    # Parenthesized range.
    if tokens[first].text == "(":
        var close = gen_matching_close(tokens, first, last)
        if close == last:
            return gen_compile_expression(builder, tokens, first + 1, last - 1)
        builder.add_error(
            String("KIR1016"),
            tokens[first].span.copy(),
            String("postfix operations after a parenthesized group are not supported in scalar KIR"),
        )
        return -1

    # Numeric literal.
    if gen_is_number(tokens[first].text):
        if first != last:
            builder.add_error(
                String("KIR1016"),
                tokens[first].span.copy(),
                String("unexpected trailing tokens after a literal"),
            )
            return -1
        return builder.emit_const(tokens[first].text.copy(), tokens[first].span.copy())

    # Identifier: binding or single-argument call.
    if gen_is_identifier(tokens[first].text):
        var name = tokens[first].text.copy()
        var next = gen_next_significant(tokens, first + 1, last)
        if next >= 0 and tokens[next].text == "(" and next <= last:
            var close = gen_matching_close(tokens, next, last)
            if close < 0 or close != last:
                builder.add_error(
                    String("KIR1016"),
                    tokens[next].span.copy(),
                    String("scalar KIR calls take exactly one argument expression"),
                )
                return -1
            var argument = gen_compile_expression(builder, tokens, next + 1, close - 1)
            if argument < 0:
                return -1
            for signature_index in range(len(builder.callee_names)):
                if builder.callee_names[signature_index] == name:
                    return builder.emit(
                        KirOperation(
                            String("call"),
                            builder.next_result,
                            argument,
                            -1,
                            builder.callee_results[signature_index].copy(),
                            name^,
                            String(""),
                            False,
                            tokens[first].span.copy(),
                        )
                    )
            builder.add_error(
                String("KIR1016"),
                tokens[first].span.copy(),
                String("call target is not a known one-argument function"),
            )
            return -1
        if next >= 0 and next <= last:
            builder.add_error(
                String("KIR1016"),
                tokens[next].span.copy(),
                String("unsupported postfix operation in scalar KIR"),
            )
            return -1
        var lookup_name = name.copy()
        var value = builder.lookup(lookup_name)
        if value < 0:
            builder.add_error(
                String("KIR1017"),
                tokens[first].span.copy(),
                String("unknown binding '") + lookup_name + String("'"),
            )
            return -1
        return value

    builder.add_error(
        String("KIR1016"),
        tokens[first].span.copy(),
        String("unsupported expression in scalar KIR"),
    )
    return -1


def gen_find_child_of_kind(
    tree: SyntaxTree,
    parent: Int,
    kind: String,
) -> Int:
    for index in range(1, len(tree.nodes)):
        if tree.nodes[index].parent == parent and tree.nodes[index].kind == kind:
            return index
    return -1


def gen_node_range(
    tree: SyntaxTree,
    node: Int,
) -> Int:
    var first = tree.nodes[node].first_token
    var last = tree.nodes[node].last_token
    while first <= last and (
        tree.lexed.tokens[first].kind == "NEWLINE"
        or tree.lexed.tokens[first].kind == "INDENT"
        or tree.lexed.tokens[first].kind == "DEDENT"
        or tree.lexed.tokens[first].kind == "WHITESPACE"
    ):
        first += 1
    while last >= first and (
        tree.lexed.tokens[last].kind == "WHITESPACE"
        or tree.lexed.tokens[last].kind == "COMMENT"
        or tree.lexed.tokens[last].kind == "NEWLINE"
    ):
        last -= 1
    if first > last:
        return -1
    return first


def gen_compile_suite(
    mut builder: GeneralBuilder,
    tree: SyntaxTree,
    suite_index: Int,
    tokens: List[SyntaxToken],
) -> Int:
    # Returns the final expression's value id, or -1 when none applies.
    var final_value = -1
    for node in range(1, len(tree.nodes)):
        if tree.nodes[node].parent != suite_index:
            continue
        if builder.ended:
            break
        var kind = tree.nodes[node].kind.copy()
        var node_start = gen_node_range(tree, node)
        if node_start < 0:
            continue
        var node_end = tree.nodes[node].last_token

        if kind == "let_stmt" or kind == "var_stmt":
            var name_index = gen_next_significant(tokens, node_start + 1, node_end)
            if name_index < 0:
                continue
            var name = tokens[name_index].text.copy()
            var equals = -1
            var depth = 0
            for index in range(name_index + 1, node_end + 1):
                var text = tokens[index].text
                if text == "(":
                    depth += 1
                elif text == ")":
                    depth -= 1
                elif depth == 0 and text == "=" and (
                    index + 1 > node_end
                    or tokens[index + 1].text != "="
                ):
                    equals = index
                    break
            if equals < 0:
                builder.add_error(
                    String("KIR1016"),
                    tokens[node_start].span.copy(),
                    String("binding requires an initializer"),
                )
                continue
            var value = gen_compile_expression(builder, tokens, equals + 1, node_end)
            if value >= 0:
                builder.bind(name^, value)
            final_value = -1
        elif kind == "assignment":
            var name = tokens[node_start].text.copy()
            var operator_index = -1
            for index in range(node_start + 1, node_end + 1):
                var text = tokens[index].text
                if (
                    text == "="
                    or text == "+="
                    or text == "-="
                    or text == "*="
                    or text == "/="
                    or text == "%="
                ):
                    operator_index = index
                    break
            if operator_index < 0:
                builder.add_error(
                    String("KIR1016"),
                    tokens[node_start].span.copy(),
                    String("assignment requires an operator"),
                )
                continue
            var value = gen_compile_expression(builder, tokens, operator_index + 1, node_end)
            if value < 0:
                continue
            var lookup_name = name.copy()
            var previous = builder.lookup(lookup_name)
            if previous < 0:
                builder.add_error(
                    String("KIR1017"),
                    tokens[node_start].span.copy(),
                    String("unknown binding '") + lookup_name + String("'"),
                )
                continue
            var operator_text = tokens[operator_index].text
            if operator_text == "=":
                builder.bind(lookup_name^, value)
            else:
                var opcode = String("add")
                if operator_text == "-=":
                    opcode = String("sub")
                elif operator_text == "*=":
                    opcode = String("mul")
                elif operator_text == "/=":
                    opcode = String("div")
                elif operator_text == "%=":
                    opcode = String("rem")
                var updated = builder.emit_binary(opcode^, previous, value, String("I32"), tokens[operator_index].span.copy())
                builder.bind(lookup_name^, updated)
            final_value = -1
        elif kind == "return_stmt":
            var value = -1
            var expr_first = gen_next_significant(tokens, node_start + 1, node_end)
            if expr_first >= 0:
                value = gen_compile_expression(builder, tokens, expr_first, node_end)
            else:
                value = builder.emit_const(String("0"), tokens[node_start].span.copy())
            if value >= 0:
                builder.blocks[builder.current].terminator = String("return")
                builder.blocks[builder.current].return_value = value
                builder.ended = True
            final_value = -1
        elif kind == "while_stmt":
            gen_compile_while(builder, tree, node, tokens)
            final_value = -1
        elif kind == "if_expression":
            var merged = gen_compile_if(builder, tree, node, tokens)
            final_value = merged
        elif kind == "expression":
            var value = gen_compile_expression(builder, tokens, node_start, node_end)
            final_value = value
        else:
            builder.add_error(
                String("KIR1016"),
                tokens[node_start].span.copy(),
                String("'") + kind + String("' is not supported in scalar KIR"),
            )
            final_value = -1
    return final_value


def gen_copy_values(values: List[Int]) -> List[Int]:
    var copy = List[Int]()
    for index in range(len(values)):
        copy.append(values[index])
    return copy^


def gen_state_lookup(
    names: List[String],
    values: List[Int],
    name: String,
) -> Int:
    for index in range(len(names)):
        if names[index] == name:
            return values[index]
    return -1


def gen_scan_carried_bindings(
    tokens: List[SyntaxToken],
    start: Int,
    end: Int,
) -> List[String]:
    var assigned: List[String] = []
    var depth = 0
    var index = start
    while index <= end:
        var text = tokens[index].text
        if text == "(":
            depth += 1
        elif text == ")":
            depth -= 1
        elif (
            depth == 0
            and tokens[index].kind == "WORD"
            and gen_is_identifier(text)
        ):
            var next = gen_next_significant(tokens, index + 1, end)
            if next >= 0 and next <= end:
                var operator_text = tokens[next].text
                if (
                    operator_text == "="
                    or operator_text == "+="
                    or operator_text == "-="
                    or operator_text == "*="
                    or operator_text == "/="
                    or operator_text == "%="
                ):
                    var known = False
                    for known_index in range(len(assigned)):
                        if assigned[known_index] == text:
                            known = True
                    if not known:
                        assigned.append(text.copy())
        index += 1
    return assigned^


def gen_compile_while(
    mut builder: GeneralBuilder,
    tree: SyntaxTree,
    node: Int,
    tokens: List[SyntaxToken],
):
    var suite_index = gen_find_child_of_kind(tree, node, String("suite"))
    if suite_index < 0:
        builder.add_error(
            String("KIR1016"),
            tokens[tree.nodes[node].first_token].span.copy(),
            String("while requires a suite"),
        )
        return
    var node_first = gen_node_range(tree, node)
    var cond_start = gen_next_significant(
        tokens,
        node_first + 1,
        tree.nodes[node].last_token,
    )
    var cond_end = tree.nodes[suite_index].first_token - 1
    while cond_end >= cond_start and (
        tokens[cond_end].kind == "WHITESPACE"
        or tokens[cond_end].kind == "COMMENT"
        or tokens[cond_end].kind == "NEWLINE"
        or tokens[cond_end].kind == "INDENT"
        or tokens[cond_end].kind == "DEDENT"
        or tokens[cond_end].text == ":"
    ):
        cond_end -= 1

    var snapshot_names = builder.names.copy()
    var snapshot_values = gen_copy_values(builder.values)
    var assigned = gen_scan_carried_bindings(
        tokens,
        tree.nodes[suite_index].first_token,
        tree.nodes[suite_index].last_token,
    )
    var carried_names: List[String] = []
    for assigned_index in range(len(assigned)):
        if builder.lookup(assigned[assigned_index]) >= 0:
            carried_names.append(assigned[assigned_index].copy())

    # Loop shape: header (block args + condition) branches to the body or an
    # exit stub; the stub re-feeds the header-scope carried values into the
    # after block, whose own block args are the only post-loop binding view.
    var preheader = builder.current
    var header = builder.add_block(tokens[node_first].span.copy())
    builder.current = header
    var header_carried_values: List[Int] = []
    for carried_index in range(len(carried_names)):
        var pre_value = gen_state_lookup(
            snapshot_names,
            snapshot_values,
            carried_names[carried_index],
        )
        builder.blocks[preheader].target_values.append(pre_value)
        var argument = builder.emit_block_arg(tokens[node_first].span.copy())
        builder.bind(carried_names[carried_index], argument)
        header_carried_values.append(argument)
    builder.blocks[preheader].terminator = String("jump")
    builder.blocks[preheader].target_block = header
    var condition = -1
    if cond_start >= 0 and cond_end >= cond_start:
        condition = gen_compile_expression(builder, tokens, cond_start, cond_end)
    if condition < 0:
        builder.current = header
        return

    var body = builder.add_block(tokens[node_first].span.copy())
    var after = builder.add_block(tokens[node_first].span.copy())

    builder.blocks[header].terminator = String("branch")
    builder.blocks[header].condition = condition
    builder.blocks[header].true_block = body
    builder.blocks[header].false_block = after

    builder.current = body
    builder.ended = False
    _ = gen_compile_suite(builder, tree, suite_index, tokens)
    if not builder.ended:
        builder.blocks[body].terminator = String("jump")
        builder.blocks[body].target_block = header
        for carried_index in range(len(carried_names)):
            builder.blocks[body].target_values.append(
                builder.lookup(carried_names[carried_index])
            )

    # After the loop, each carried binding holds its header-entry value; the
    # header dominates the exit edge, so those block-arg ids remain valid.
    builder.current = after
    builder.ended = False
    for carried_index in range(len(carried_names)):
        builder.bind(
            carried_names[carried_index],
            header_carried_values[carried_index],
        )


def gen_compile_if(
    mut builder: GeneralBuilder,
    tree: SyntaxTree,
    node: Int,
    tokens: List[SyntaxToken],
) -> Int:
    var true_suite = gen_find_child_of_kind(tree, node, String("suite"))
    if true_suite < 0:
        builder.add_error(
            String("KIR1016"),
            tokens[tree.nodes[node].first_token].span.copy(),
            String("if requires a suite"),
        )
        return -1
    var node_first = gen_node_range(tree, node)
    var cond_start = gen_next_significant(
        tokens,
        node_first + 1,
        tree.nodes[node].last_token,
    )
    var cond_end = tree.nodes[true_suite].first_token - 1
    while cond_end >= cond_start and (
        tokens[cond_end].kind == "WHITESPACE"
        or tokens[cond_end].kind == "COMMENT"
        or tokens[cond_end].kind == "NEWLINE"
        or tokens[cond_end].kind == "INDENT"
        or tokens[cond_end].kind == "DEDENT"
        or tokens[cond_end].text == ":"
    ):
        cond_end -= 1
    var condition = -1
    if cond_start >= 0 and cond_end >= cond_start:
        condition = gen_compile_expression(builder, tokens, cond_start, cond_end)
    if condition < 0:
        return -1

    var header_block = builder.current
    var snapshot_names = builder.names.copy()
    var snapshot_values = gen_copy_values(builder.values)

    var true_block = builder.add_block(tokens[node_first].span.copy())

    # True branch.
    builder.current = true_block
    builder.ended = False
    _ = gen_compile_suite(builder, tree, true_suite, tokens)
    var true_ended = builder.ended
    var true_names = builder.names.copy()
    var true_values = gen_copy_values(builder.values)

    # False block is created after the true branch so operation result ids
    # stay in block order when the true branch contains nested blocks.
    var false_block = builder.add_block(tokens[node_first].span.copy())

    # False branch: nested elif or an else suite; absence is an empty path.
    var false_ended = False
    builder.names = snapshot_names.copy()
    builder.values = gen_copy_values(snapshot_values)
    builder.ended = False
    builder.current = false_block
    var else_clause = gen_find_child_of_kind(tree, node, String("else_clause"))
    if else_clause >= 0:
        var nested_if = gen_find_child_of_kind(tree, else_clause, String("if_expression"))
        if nested_if >= 0:
            _ = gen_compile_if(builder, tree, nested_if, tokens)
        else:
            var false_suite = gen_find_child_of_kind(tree, else_clause, String("suite"))
            if false_suite >= 0:
                _ = gen_compile_suite(builder, tree, false_suite, tokens)
    false_ended = builder.ended

    builder.blocks[header_block].terminator = String("branch")
    builder.blocks[header_block].condition = condition
    builder.blocks[header_block].true_block = true_block
    builder.blocks[header_block].false_block = false_block

    # Both branches diverge: no merge, execution never continues here.
    if true_ended and false_ended:
        builder.ended = True
        return -1

    # Collect bindings whose value differs across any fallthrough branch.
    var changed: List[Int] = []
    for position in range(len(snapshot_names)):
        var true_diff = (
            (not true_ended)
            and true_values[position] != snapshot_values[position]
        )
        var false_diff = (
            (not false_ended)
            and builder.values[position] != snapshot_values[position]
        )
        if true_diff or false_diff:
            changed.append(position)

    var merge_block = builder.add_block(tokens[node_first].span.copy())

    # Wire each fallthrough branch to the merge before rebinding.
    if not true_ended:
        builder.blocks[true_block].terminator = String("jump")
        builder.blocks[true_block].target_block = merge_block
        for position in range(len(changed)):
            var index = changed[position]
            var value = gen_state_lookup(true_names, true_values, snapshot_names[index])
            builder.blocks[true_block].target_values.append(value)
    if not false_ended:
        builder.blocks[false_block].terminator = String("jump")
        builder.blocks[false_block].target_block = merge_block
        for position in range(len(changed)):
            var index = changed[position]
            var value = gen_state_lookup(builder.names, builder.values, snapshot_names[index])
            builder.blocks[false_block].target_values.append(value)

    for position in range(len(changed)):
        var index = changed[position]
        var argument = builder.emit_block_arg(tokens[node_first].span.copy())
        builder.bind(snapshot_names[index], argument)

    builder.current = merge_block
    builder.ended = False
    return -1


def gen_header_range(tree: SyntaxTree, node: Int) -> Int:
    var suite = gen_find_child_of_kind(tree, node, String("suite"))
    if suite >= 0:
        return tree.nodes[suite].first_token - 1
    return tree.nodes[node].last_token


def gen_function_name(
    tokens: List[SyntaxToken],
    start: Int,
    end: Int,
) -> String:
    var fn_keyword = -1
    for index in range(start, end + 1):
        if tokens[index].kind == "WORD" and tokens[index].text == "fn":
            fn_keyword = index
            break
    if fn_keyword < 0:
        return String("")
    var name = gen_next_significant(tokens, fn_keyword + 1, end)
    if name < 0:
        return String("")
    return tokens[name].text.copy()


def gen_parameter_count(
    tokens: List[SyntaxToken],
    start: Int,
    end: Int,
) -> Int:
    var open = -1
    for index in range(start, end + 1):
        if tokens[index].text == "(":
            open = index
            break
    if open < 0:
        return 0
    var close = gen_matching_close(tokens, open, end)
    if close < 0:
        return 0
    var depth = 0
    var commas = 0
    var seen_something = False
    for index in range(open + 1, close):
        var text = tokens[index].text
        if text == "," and depth == 0:
            commas += 1
        elif (
            tokens[index].kind != "WHITESPACE"
            and tokens[index].kind != "COMMENT"
            and tokens[index].kind != "NEWLINE"
        ):
            seen_something = True
    return commas + (1 if seen_something else 0)


def gen_result_type(
    tokens: List[SyntaxToken],
    start: Int,
    end: Int,
) -> String:
    var arrow = -1
    for index in range(start, end + 1):
        if tokens[index].text == "-" and index + 1 <= end and tokens[index + 1].text == ">":
            arrow = index + 1
            break
    if arrow < 0 or arrow > end:
        return String("()")
    var result = String("")
    var current = arrow + 1
    while current <= end:
        # The suite-introducing colon ends the header.
        if tokens[current].text == ":":
            break
        var kind = tokens[current].kind
        if (
            kind != "WHITESPACE"
            and kind != "COMMENT"
            and kind != "NEWLINE"
            and kind != "INDENT"
            and kind != "DEDENT"
        ):
            result += tokens[current].text
        current += 1
    return result^


def gen_first_parameter_name(
    tokens: List[SyntaxToken],
    start: Int,
    end: Int,
) -> String:
    var open = -1
    for index in range(start, end + 1):
        if tokens[index].text == "(":
            open = index
            break
    if open < 0:
        return String("")
    var first = gen_next_significant(tokens, open + 1, end)
    if first < 0 or first > end or not gen_is_identifier(tokens[first].text):
        return String("")
    return tokens[first].text.copy()


def build_general_kir(tree: SyntaxTree, var entry_name: String) -> KirModule:
    var source = tree.nodes[0].span.source.copy()
    var module = KirModule(source.copy(), entry_name^)

    # Signature pass.
    var function_nodes: List[Int] = []
    for index in range(1, len(tree.nodes)):
        if (
            tree.nodes[index].parent == 0
            and tree.nodes[index].kind == "function_decl"
        ):
            function_nodes.append(index)
    if len(function_nodes) == 0:
        kir_add_diagnostic(
            module.diagnostics,
            String("KIR1018"),
            tree.nodes[0].span.copy(),
            String("general KIR requires at least one function"),
        )
        return module^

    var names: List[String] = []
    var param_counts: List[Int] = []
    var result_types: List[String] = []
    for node_index in range(len(function_nodes)):
        var node = function_nodes[node_index]
        var header_end = gen_header_range(tree, node)
        var first = gen_node_range(tree, node)
        var name = gen_function_name(tree.lexed.tokens, first, header_end)
        names.append(name^)
        param_counts.append(gen_parameter_count(tree.lexed.tokens, first, header_end))
        result_types.append(gen_result_type(tree.lexed.tokens, first, header_end))

    # Body pass.
    for node_index in range(len(function_nodes)):
        var node = function_nodes[node_index]
        var header_end = gen_header_range(tree, node)
        var first = gen_node_range(tree, node)
        var name = names[node_index].copy()
        var parameter_count = param_counts[node_index]
        var result_type = result_types[node_index].copy()
        if parameter_count > 1:
            kir_add_diagnostic(
                module.diagnostics,
                String("KIR1019"),
                tree.lexed.tokens[first].span.copy(),
                String("scalar KIR supports zero- or one-parameter functions"),
            )
            continue

        var builder_name = name.copy()
        var builder = GeneralBuilder(source.copy(), builder_name^)
        var function_result_type = result_type.copy()
        builder.result_type = result_type^
        for signature_index in range(len(names)):
            builder.callee_names.append(names[signature_index].copy())
            builder.callee_results.append(result_types[signature_index].copy())

        var entry_block = builder.add_block(tree.lexed.tokens[first].span.copy())
        builder.current = entry_block
        if parameter_count == 1:
            var parameter_name = gen_first_parameter_name(tree.lexed.tokens, first, header_end)
            if parameter_name.byte_length() == 0:
                kir_add_diagnostic(
                    module.diagnostics,
                    String("KIR1016"),
                    tree.lexed.tokens[first].span.copy(),
                    String("one-parameter functions require a named parameter"),
                )
                continue
            var parameter_value = builder.emit_param(tree.lexed.tokens[first].span.copy())
            builder.bind(parameter_name^, parameter_value)

        var suite = gen_find_child_of_kind(tree, node, String("suite"))
        var final_value = -1
        if suite >= 0:
            final_value = gen_compile_suite(builder, tree, suite, tree.lexed.tokens)
        if not builder.ended:
            if final_value >= 0:
                builder.blocks[builder.current].terminator = String("return")
                builder.blocks[builder.current].return_value = final_value
                builder.ended = True
            else:
                kir_add_diagnostic(
                    module.diagnostics,
                    String("KIR1016"),
                    tree.lexed.tokens[first].span.copy(),
                    String("function requires a final expression or return"),
                )
                continue

        var function = KirFunction(
            name^,
            parameter_count,
            function_result_type^,
            tree.lexed.tokens[first].span.copy(),
        )
        for block_index in range(len(builder.blocks)):
            function.blocks.append(builder.blocks[block_index].copy())
        module.functions.append(function^)
        for diagnostic_index in range(len(builder.diagnostics.records)):
            module.diagnostics.add(
                Diagnostic(
                    builder.diagnostics.records[diagnostic_index].code.copy(),
                    builder.diagnostics.records[diagnostic_index].span.copy(),
                    builder.diagnostics.records[diagnostic_index].message.copy(),
                )
            )

    return module^
