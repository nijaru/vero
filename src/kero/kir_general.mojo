from kero.diagnostics import Diagnostic, DiagnosticBag
from kero.kir import (
    KirBlock,
    KirFunction,
    KirModule,
    KirOperation,
    kir_normalize_block_order,
    kir_add_diagnostic,
    kir_array_element_type,
    kir_integer_literal_is_valid,
    kir_operation,
    kir_type_name_is_float_array,
    kir_type_name_is_float_list,
    kir_type_name_is_float_span,
    kir_type_name_is_i32_array,
    kir_type_name_is_i32_span,
    kir_type_name_is_int_list,
)
from kero.resolver import ModuleSource, normalized_module_path, resolve_modules
from kero.parser import parse_source
from kero.source import SourceFile, SourceId, SourceSpan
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
    var callee_targets: List[String]
    var callee_results: List[String]
    var callee_params: List[List[String]]
    var alloc_values: List[Int]
    var owned_collections: List[String]
    var defers: List[String]
    var struct_names: List[String]
    var struct_fields: List[List[String]]
    var struct_field_types: List[List[String]]
    var value_structs: List[Int]
    var enum_names: List[String]
    var enum_variants: List[List[String]]
    var value_types: List[String]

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
        self.callee_targets = []
        self.callee_results = []
        self.callee_params = []
        self.alloc_values = []
        self.owned_collections = []
        self.defers = []
        self.struct_names = []
        self.struct_fields = []
        self.struct_field_types = []
        self.value_structs = []
        self.enum_names = []
        self.value_types = []
        self.enum_variants = []

    def is_alloc_value(self, value: Int) -> Bool:
        for index in range(len(self.alloc_values)):
            if self.alloc_values[index] == value:
                return True
        return False

    def emit_cleanup(mut self, var action: String, var span: SourceSpan):
        self.emit(
            KirOperation(
                String("cleanup"),
                self.next_result,
                -1,
                -1,
                String("Unit"),
                action^,
                String(""),
                False,
                span^,
            )
        )

    def emit_drop(
        mut self,
        handle: Int,
        var span: SourceSpan,
    ):
        self.emit(
            KirOperation(
                String("drop"),
                self.next_result,
                handle,
                -1,
                String("Unit"),
                String(""),
                String(""),
                False,
                span^,
            )
        )

    # Scope exit: explicit defers run last-registered-first (LIFO), then
    # implicit drops for owned collections without an explicit drop defer.
    def emit_scope_exit(mut self, var span: SourceSpan):
        var defer_index = len(self.defers) - 1
        while defer_index >= 0:
            var entry = self.defers[defer_index]
            if entry.startswith(String("cleanup:")):
                self.emit_cleanup(
                    String(entry[byte=8 : entry.byte_length()]),
                    span.copy(),
                )
            elif entry.startswith(String("drop:")):
                var name = String(entry[byte=5 : entry.byte_length()])
                var handle = self.lookup(name)
                if handle >= 0:
                    self.emit_drop(handle, span.copy())
                    self.remove_owned_collection(name)
            defer_index -= 1
        var owned_index = len(self.owned_collections) - 1
        while owned_index >= 0:
            var name = self.owned_collections[owned_index]
            var handle = self.lookup(name)
            if handle >= 0:
                self.emit_drop(handle, span.copy())
            owned_index -= 1

    def remove_owned_collection(mut self, var name: String):
        var write_index = 0
        for index in range(len(self.owned_collections)):
            if self.owned_collections[index] != name:
                self.owned_collections[write_index] = self.owned_collections[index].copy()
                write_index += 1
        while len(self.owned_collections) > write_index:
            _ = self.owned_collections.pop()

    def add_block(mut self, var span: SourceSpan) -> Int:
        var block = KirBlock(len(self.blocks), span^)
        self.blocks.append(block^)
        return len(self.blocks) - 1

    def emit(mut self, var operation: KirOperation) -> Int:
        var result = operation.result
        if operation.opcode == "struct_new":
            self.value_structs.append(0)
        else:
            self.value_structs.append(-1)
        self.value_types.append(operation.type_name.copy())
        self.blocks[self.current].operations.append(operation^)
        self.next_result += 1
        return result

    def value_type_of(self, value: Int) -> String:
        if value < 0 or value >= len(self.value_types):
            return String("I32")
        return self.value_types[value].copy()

    def is_float_type(self, var type_name: String) -> Bool:
        return type_name == "F32" or type_name == "F64"

    def struct_index_of(self, var name: String) -> Int:
        for index in range(len(self.struct_names)):
            if self.struct_names[index] == name:
                return index
        return -1

    def enum_index_of(self, var name: String) -> Int:
        for index in range(len(self.enum_names)):
            if self.enum_names[index] == name:
                return index
        return -1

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
        # Float operands promote the operation to the float domain.
        var opcode_text = opcode.copy()
        var resolved = opcode^
        var resolved_type = type_name^
        var left_type = self.value_type_of(left)
        var right_type = self.value_type_of(right)
        if self.is_float_type(left_type) or self.is_float_type(right_type):
            var left_is_float = self.is_float_type(left_type)
            var right_is_float = self.is_float_type(right_type)
            if left_is_float != right_is_float:
                # v0 has no implicit widening; mixed domains are an error.
                self.add_error(
                    String("KIR1016"),
                    span.copy(),
                    String("mixed numeric domains require an explicit conversion"),
                )
                return -1
            var float_type = left_type if self.is_float_type(left_type) else right_type
            if opcode_text == "add":
                resolved = String("fadd")
            elif opcode_text == "sub":
                resolved = String("fsub")
            elif opcode_text == "mul":
                resolved = String("fmul")
            elif opcode_text == "div":
                resolved = String("fdiv")
            elif opcode_text == "cmp_gt":
                resolved = String("fcmp_gt")
            elif opcode_text == "cmp_lt":
                resolved = String("fcmp_lt")
            elif opcode_text == "cmp_eq":
                resolved = String("fcmp_eq")
            elif opcode_text == "cmp_ne":
                resolved = String("fcmp_ne")
            if opcode_text.startswith("cmp_"):
                resolved_type = String("Bool")
            else:
                resolved_type = float_type.copy()
        return self.emit(
            KirOperation(
                resolved^,
                self.next_result,
                left,
                right,
                resolved_type^,
                String(""),
                String(""),
                False,
                span^,
            )
        )

    def emit_typed_block_arg(
        mut self,
        var type_name: String,
        var span: SourceSpan,
    ) -> Int:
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
                type_name^,
                String(ordinal),
                String(""),
                False,
                span^,
            )
        )

    def emit_block_arg(mut self, var span: SourceSpan) -> Int:
        return self.emit_typed_block_arg(String("I32"), span.copy())

    def emit_block_arg_old(mut self, var span: SourceSpan) -> Int:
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

    def emit_param_typed(mut self, var type_name: String, var span: SourceSpan) -> Int:
        return self.emit(
            KirOperation(
                String("param"),
                self.next_result,
                -1,
                -1,
                type_name^,
                String("0"),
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
    var open_text = tokens[open_index].text
    var close_text = String(")")
    if open_text == "[":
        close_text = String("]")
    elif open_text == "{":
        close_text = String("}")
    var current = open_index
    while current <= end:
        var text = tokens[current].text
        if text == open_text:
            depth += 1
        elif text == close_text:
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


def gen_is_float(text: String) -> Bool:
    var seen_dot = False
    var seen_digit = False
    for index in range(text.byte_length()):
        var ch = text.unsafe_ptr()[unsafe_offset=index]
        if ch == 46:
            if seen_dot:
                return False
            seen_dot = True
        elif ch >= 48 and ch <= 57:
            seen_digit = True
        else:
            return False
    return seen_dot and seen_digit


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
        if text == ")" or text == "]" or text == "}":
            depth += 1
        elif text == "(" or text == "[" or text == "{":
            depth -= 1
        elif depth == 0 and (text == op_a or text == op_b or text == op_c):
            var previous = gen_prev_significant(tokens, current - 1, start)
            if previous >= start:
                var previous_text = tokens[previous].text
                if (
                    gen_is_number(previous_text)
                    or gen_is_float(previous_text)
                    or (
                        gen_is_identifier(previous_text)
                        and previous_text != "return"
                    )
                    or previous_text == ")"
                    or previous_text == "]"
                ):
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
        if text == ")" or text == "]" or text == "}":
            depth += 1
        elif text == "(" or text == "[" or text == "{":
            depth -= 1
        elif depth == 0 and (text == op_a or text == op_b):
            var previous = gen_prev_significant(tokens, current - 1, start)
            if previous >= start:
                var previous_text = tokens[previous].text
                if (
                    gen_is_number(previous_text)
                    or gen_is_float(previous_text)
                    or (
                        gen_is_identifier(previous_text)
                        and previous_text != "return"
                    )
                    or previous_text == ")"
                    or previous_text == "]"
                ):
                    return current
        current -= 1
    return -1


def gen_matching_bracket(
    tokens: List[SyntaxToken],
    open_index: Int,
    end: Int,
) -> Int:
    var depth = 0
    var current = open_index
    while current <= end:
        var text = tokens[current].text
        if text == "[":
            depth += 1
        elif text == "]":
            depth -= 1
            if depth == 0:
                return current
        current += 1
    return -1


def gen_propagate_through(
    mut builder: GeneralBuilder,
    value: Int,
    var span: SourceSpan,
) -> Int:
    # `expr?`: discriminant test, early Err return on failure, unwrapped
    # value on the merge edge. The payload type comes from the value's
    # Result label so struct payloads keep their identity across the merge.
    var base_type = builder.value_type_of(value)
    var payload_type = String("I32")
    if base_type.startswith("Result[") and base_type.byte_length() > 8:
        var payload_end = -1
        for scan_index in range(7, base_type.byte_length()):
            if String(base_type[byte=scan_index]) == ",":
                payload_end = scan_index
                break
        if payload_end > 7:
            payload_type = String(base_type[byte=7 : payload_end])
    var tag = builder.emit(
        KirOperation(
            String("result_tag"),
            builder.next_result,
            value,
            -1,
            String("Bool"),
            String(""),
            String(""),
            False,
            span.copy(),
        )
    )
    _ = tag
    var ok_block = builder.add_block(span.copy())
    var err_block = builder.add_block(span.copy())
    var merge_block = builder.add_block(span.copy())
    builder.blocks[builder.current].terminator = String("branch")
    builder.blocks[builder.current].condition = tag
    builder.blocks[builder.current].true_block = ok_block
    builder.blocks[builder.current].false_block = err_block

    builder.current = ok_block
    builder.ended = False
    var unwrapped = builder.emit(
        KirOperation(
            String("result_value"),
            builder.next_result,
            value,
            -1,
            payload_type.copy(),
            String(""),
            String(""),
            False,
            span.copy(),
        )
    )
    builder.blocks[ok_block].terminator = String("jump")
    builder.blocks[ok_block].target_block = merge_block
    builder.blocks[ok_block].target_values.append(unwrapped)

    # Emitted after the ok path so operation ids follow block order.
    builder.current = err_block
    builder.ended = False
    var error_value = builder.emit(
        KirOperation(
            String("result_error"),
            builder.next_result,
            value,
            -1,
            String("I32"),
            String(""),
            String(""),
            False,
            span.copy(),
        )
    )
    # Propagation re-wraps the error tag with the ENCLOSING function's
    # result label: the tag rides I32 across payload boundaries.
    var propagated_label = String("Result[") + payload_type.copy() + String(",I32]")
    if builder.result_type.startswith("Result["):
        propagated_label = builder.result_type.copy()
    var propagated = builder.emit(
        KirOperation(
            String("result_err"),
            builder.next_result,
            error_value,
            -1,
            propagated_label^,
            String(""),
            String(""),
            False,
            span.copy(),
        )
    )
    # Typed-error paths run the same unconditional cleanup as normal returns.
    builder.emit_scope_exit(span.copy())
    builder.blocks[err_block].terminator = String("return")
    builder.blocks[err_block].return_value = propagated
    builder.ended = True

    builder.current = merge_block
    builder.ended = False
    var merged = builder.emit_typed_block_arg(payload_type.copy(), span.copy())
    var merge_struct_index = builder.struct_index_of(payload_type.copy())
    if merge_struct_index >= 0:
        builder.value_structs[merged] = merge_struct_index
    return merged


def gen_result_payload_type(builder: GeneralBuilder) -> String:
    # Payload label of the enclosing function's Result result; "" when the
    # function does not return a result or the label is malformed.
    if not builder.result_type.startswith("Result["):
        return String("")
    var payload_end = -1
    for scan_index in range(7, builder.result_type.byte_length()):
        if String(builder.result_type[byte=scan_index]) == ",":
            payload_end = scan_index
            break
    if payload_end <= 7:
        return String("")
    return String(builder.result_type[byte=7 : payload_end])


def gen_wrap_result(mut builder: GeneralBuilder, value: Int, var span: SourceSpan) -> Int:
    # A bare trailing value or plain return on a Result-typed function is
    # the Ok payload; emit the discriminant wrapper when it is not already
    # a result constructor.
    var payload = gen_result_payload_type(builder)
    if payload.byte_length() == 0:
        return value
    var value_type = builder.value_type_of(value)
    if builder.value_structs[value] >= 0:
        value_type = builder.struct_names[builder.value_structs[value]].copy()
    if value_type != payload:
        return value
    return builder.emit(
        KirOperation(
            String("result_ok"),
            builder.next_result,
            value,
            -1,
            builder.result_type.copy(),
            String(""),
            String(""),
            False,
            span.copy(),
        )
    )


def gen_split_call_arguments(
    mut builder: GeneralBuilder,
    tokens: List[SyntaxToken],
    open_index: Int,
    close_index: Int,
    mut out: List[Int],
) -> Bool:
    # Splits a call argument list on depth-zero commas and compiles each
    # argument into `out`; returns False when any argument fails to lower.
    var argument_depth = 0
    var argument_start = open_index + 1
    var scan_index = open_index + 1
    while scan_index <= close_index - 1:
        var scan_text = tokens[scan_index].text
        if scan_text == "(" or scan_text == "[":
            argument_depth += 1
        elif scan_text == ")" or scan_text == "]":
            argument_depth -= 1
        elif scan_text == "," and argument_depth == 0:
            var part_value = gen_compile_expression(
                builder,
                tokens,
                argument_start,
                scan_index - 1,
            )
            if part_value < 0:
                return False
            out.append(part_value)
            argument_start = scan_index + 1
        scan_index += 1
    var has_significant_tail = False
    var tail_scan = argument_start
    while tail_scan <= close_index - 1:
        var tail_kind = tokens[tail_scan].kind
        if (
            tail_kind != "WHITESPACE"
            and tail_kind != "COMMENT"
            and tail_kind != "NEWLINE"
        ):
            has_significant_tail = True
            break
        tail_scan += 1
    if has_significant_tail:
        var tail_value = gen_compile_expression(
            builder,
            tokens,
            argument_start,
            close_index - 1,
        )
        if tail_value < 0:
            return False
        out.append(tail_value)
    return True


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

    # Result propagation suffix.
    if tokens[last].text == "?":
        var base = gen_compile_expression(builder, tokens, first, last - 1)
        if base < 0:
            return -1
        return gen_propagate_through(builder, base, tokens[last].span.copy())

    # Array literal: alloc + element stores; the handle is the value.
    if tokens[first].text == "[" and first < last:
        var bracket_close = gen_matching_bracket(tokens, first, last)
        if bracket_close == last:
            var elements: List[Int] = []
            var element_start = first + 1
            var element_depth = 0
            var scan = first + 1
            while scan <= last - 1:
                var text = tokens[scan].text
                if text == "(" or text == "[":
                    element_depth += 1
                elif text == ")" or text == "]":
                    element_depth -= 1
                elif text == "," and element_depth == 0:
                    var element = gen_compile_expression(builder, tokens, element_start, scan - 1)
                    if element < 0:
                        return -1
                    elements.append(element)
                    element_start = scan + 1
                scan += 1
            var final_element = gen_compile_expression(builder, tokens, element_start, last - 1)
            if final_element < 0:
                return -1
            elements.append(final_element)
            if len(elements) == 0:
                builder.add_error(
                    String("KIR1016"),
                    tokens[first].span.copy(),
                    String("empty array literals are not supported in scalar KIR"),
                )
                return -1
            var length_literal = String(len(elements))
            var element_kind = String("i")
            if builder.is_float_type(builder.value_type_of(elements[0])):
                element_kind = String("f")
            var element_type = String("I32")
            if element_kind == "f":
                element_type = builder.value_type_of(elements[0])
            var type_label = String("[") + element_type + String("; ") + length_literal + String("]")
            var handle = builder.emit(
                KirOperation(
                    String("alloc"),
                    builder.next_result,
                    -1,
                    -1,
                    type_label^,
                    length_literal^,
                    String(""),
                    False,
                    tokens[first].span.copy(),
                )
            )
            builder.alloc_values.append(handle)
            for element_index in range(len(elements)):
                var store_opcode = String("store")
                if element_kind == "f":
                    store_opcode = String("fstore")
                builder.emit(
                    KirOperation(
                        store_opcode^,
                        builder.next_result,
                        handle,
                        elements[element_index],
                        String("Unit"),
                        String(element_index),
                        String(""),
                        False,
                        tokens[first].span.copy(),
                    )
                )
            return handle

    # Equality (single, non-chained; '=' '>' lexes as two tokens).
    var equality = -1
    var eq_depth = 0
    var eq_scan = first
    while eq_scan <= last:
        var text = tokens[eq_scan].text
        if text == "(" or text == "[" or text == "{":
            eq_depth += 1
        elif text == ")" or text == "]" or text == "}":
            eq_depth -= 1
        elif (
            eq_depth == 0
            and (
                (
                    text == "="
                    and eq_scan + 1 <= last
                    and tokens[eq_scan + 1].text == "="
                )
                or (
                    text == "!"
                    and eq_scan + 1 <= last
                    and tokens[eq_scan + 1].text == "="
                )
            )
        ):
            equality = eq_scan
            break
        eq_scan += 1
    if equality >= 0:
        var eq_left = gen_compile_expression(builder, tokens, first, equality - 1)
        if eq_left < 0:
            return -1
        var eq_right = gen_compile_expression(builder, tokens, equality + 2, last)
        if eq_right < 0:
            return -1
        # '!=' lexes as two tokens ('!' '='), '==' as ('=' '=').
        var eq_opcode = String("cmp_eq")
        if tokens[equality].text == "!":
            eq_opcode = String("cmp_ne")
        return builder.emit_binary(
            eq_opcode^,
            eq_left,
            eq_right,
            String("Bool"),
            tokens[equality].span.copy(),
        )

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

    # Parenthesized range and the unit value. Unit is erased to the zero
    # value in the current scalar KIR result domain; it carries no source
    # data and therefore cannot be observed by a caller.
    if tokens[first].text == "(":
        var close = gen_matching_close(tokens, first, last)
        if close == last:
            var inner = gen_next_significant(tokens, first + 1, last - 1)
            if inner < 0:
                return builder.emit_const(String("0"), tokens[first].span.copy())
            return gen_compile_expression(builder, tokens, first + 1, last - 1)
        builder.add_error(
            String("KIR1016"),
            tokens[first].span.copy(),
            String("postfix operations after a parenthesized group are not supported in scalar KIR"),
        )
        return -1

    # Explicit F32 literal. The lexer splits "2.0F32" into number, dot,
    # number, and the width suffix.
    var f32_fraction = tokens[first + 2].text if first + 2 <= last else String("")
    var f32_suffix = String("F32")
    var f32_has_suffix = (
        f32_fraction.byte_length() > f32_suffix.byte_length()
        and f32_fraction[byte=f32_fraction.byte_length() - f32_suffix.byte_length() :]
            == f32_suffix
    )
    if (
        first + 2 <= last
        and gen_is_number(tokens[first].text)
        and tokens[first + 1].text == "."
        and f32_has_suffix
        and gen_is_number(
            String(f32_fraction[byte=0 : f32_fraction.byte_length() - f32_suffix.byte_length()])
        )
        and first + 2 == last
    ):
        var f32_digits = String(
            f32_fraction[byte=0 : f32_fraction.byte_length() - f32_suffix.byte_length()]
        )
        var f32_text = tokens[first].text + String(".") + f32_digits
        return builder.emit(
            KirOperation(
                String("fconst"),
                builder.next_result,
                -1,
                -1,
                String("F32"),
                f32_text^,
                String(""),
                False,
                tokens[first].span.copy(),
            )
        )

    # Float literal over the F64 domain; the lexer splits "2.5" into
    # number, dot, number.
    if (
        first + 2 <= last
        and gen_is_number(tokens[first].text)
        and tokens[first + 1].text == "."
        and first + 2 == last
        and gen_is_number(tokens[first + 2].text)
    ):
        var float_text = tokens[first].text + String(".") + tokens[first + 2].text
        return builder.emit(
            KirOperation(
                String("fconst"),
                builder.next_result,
                -1,
                -1,
                String("F64"),
                float_text^,
                String(""),
                False,
                tokens[first].span.copy(),
            )
        )

    # Float literal (decimal point) over the F64 domain.
    if gen_is_float(tokens[first].text) and first == last:
        return builder.emit(
            KirOperation(
                String("fconst"),
                builder.next_result,
                -1,
                -1,
                String("F64"),
                tokens[first].text.copy(),
                String(""),
                False,
                tokens[first].span.copy(),
            )
        )

    # Boolean literals map onto the integer domain.
    if tokens[first].text == "true" and first == last:
        return builder.emit_const(String("1"), tokens[first].span.copy())
    if tokens[first].text == "false" and first == last:
        return builder.emit_const(String("0"), tokens[first].span.copy())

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

    # Identifier: binding, indexing, or single-argument call.
    if gen_is_identifier(tokens[first].text):
        var name = tokens[first].text.copy()
        var next = gen_next_significant(tokens, first + 1, last)
        if next >= 0 and tokens[next].text == "[" and next <= last:
            var bracket_close = gen_matching_bracket(tokens, next, last)
            if bracket_close == last:
                var handle = builder.lookup(name)
                if handle < 0:
                    builder.add_error(
                        String("KIR1017"),
                        tokens[first].span.copy(),
                        String("unknown binding '") + name + String("'"),
                    )
                    return -1
                var index_first = gen_next_significant(tokens, next + 1, bracket_close - 1)
                if index_first < 0:
                    builder.add_error(
                        String("KIR1016"),
                        tokens[next].span.copy(),
                        String("indexing requires an index expression"),
                    )
                    return -1
                var index_value = gen_compile_expression(
                    builder,
                    tokens,
                    index_first,
                    bracket_close - 1,
                )
                if index_value < 0:
                    return -1
                # Literal indices stay in the literal slot; dynamic ones ride aux.
                var index_is_literal = (
                    index_first == bracket_close - 1
                    and gen_is_number(tokens[index_first].text)
                )
                var load_opcode = String("load")
                var load_result_type = String("I32")
                var handle_type = builder.value_type_of(handle)
                if (
                    handle_type.startswith("[F")
                    or handle_type == "Span[F32]"
                    or handle_type == "Span[F64]"
                    or handle_type == "List[F32]"
                    or handle_type == "List[F64]"
                ):
                    load_opcode = String("fload")
                    load_result_type = String("F64")
                    if (
                        handle_type.startswith("[F32")
                        or handle_type == "Span[F32]"
                        or handle_type == "List[F32]"
                    ):
                        load_result_type = String("F32")
                var load = KirOperation(
                    load_opcode^,
                    builder.next_result,
                    handle,
                    -1,
                    load_result_type^,
                    tokens[index_first].text.copy() if index_is_literal else String(""),
                    String(""),
                    False,
                    tokens[first].span.copy(),
                )
                if not index_is_literal:
                    load.aux = index_value
                return builder.emit(load^)

        if (
            next >= 0
            and tokens[next].text == "{"
            and builder.struct_index_of(name) >= 0
        ):
            # Struct expression: Name { field: value, ... }
            var struct_index = builder.struct_index_of(name)
            var fields = builder.struct_fields[struct_index].copy()
            var handle = builder.emit(
                KirOperation(
                    String("struct_new"),
                    builder.next_result,
                    -1,
                    len(fields),
                    String("Unit"),
                    name^,
                    String(""),
                    False,
                    tokens[first].span.copy(),
                )
            )
            builder.value_structs[handle] = struct_index
            var brace_close = gen_matching_close(tokens, next, last)
            if brace_close < 0 or brace_close != last:
                builder.add_error(
                    String("KIR1016"),
                    tokens[next].span.copy(),
                    String("struct expression braces must close at the end"),
                )
                return -1
            var written_fields: List[Bool] = []
            for field_scan in range(len(fields)):
                written_fields.append(False)
            var field_start = next + 1
            var field_depth = 0
            var field_scan = next + 1
            while field_scan <= last:
                var scan_text = tokens[field_scan].text
                if scan_text == "{" or scan_text == "[":
                    field_depth += 1
                elif scan_text == "}" or scan_text == "]":
                    field_depth -= 1
                elif scan_text == "," and field_depth == 0:
                    if not gen_emit_struct_field(
                        builder,
                        tokens,
                        field_start,
                        field_scan - 1,
                        handle,
                        fields,
                        written_fields,
                    ):
                        return -1
                    field_start = field_scan + 1
                field_scan += 1
            if not gen_emit_struct_field(
                builder,
                tokens,
                field_start,
                last - 1,
                handle,
                fields,
                written_fields,
            ):
                return -1
            for written_scan in range(len(written_fields)):
                if not written_fields[written_scan]:
                    builder.add_error(
                        String("KIR1016"),
                        tokens[next].span.copy(),
                        String("struct expression is missing field '")
                        + fields[written_scan]
                        + String("'"),
                    )
                    return -1
            return handle
        # Growable list constructor: List[T].new() with an explicit element
        # type; element types ride I32/F32/F64 like other v0 collections.
        if (
            next >= 0
            and tokens[next].text == "["
            and name == "List"
        ):
            var list_bracket_close = gen_matching_bracket(tokens, next, last)
            var elem_index = gen_next_significant(tokens, next + 1, last)
            var dot_index = gen_next_significant(tokens, list_bracket_close + 1, last)
            var new_index = gen_next_significant(tokens, dot_index + 1, last)
            var open_index = gen_next_significant(tokens, new_index + 1, last)
            var close_index = gen_next_significant(tokens, open_index + 1, last)
            if (
                list_bracket_close < 0
                or list_bracket_close >= last
                or elem_index < 0
                or elem_index > list_bracket_close - 1
                or not gen_is_identifier(tokens[elem_index].text)
                or dot_index != list_bracket_close + 1
                or tokens[dot_index].text != "."
                or new_index != dot_index + 1
                or tokens[new_index].text != "new"
                or open_index != new_index + 1
                or tokens[open_index].text != "("
                or close_index != open_index + 1
                or tokens[close_index].text != ")"
            ):
                builder.add_error(
                    String("KIR1016"),
                    tokens[first].span.copy(),
                    String("list construction requires List[T].new()"),
                )
                return -1
            var list_element_type = gen_normalize_value_type(tokens[elem_index].text)
            if list_element_type.byte_length() == 0:
                builder.add_error(
                    String("KIR1016"),
                    tokens[elem_index].span.copy(),
                    String("list element types must be I32, F32, or F64"),
                )
                return -1
            return builder.emit(
                KirOperation(
                    String("list_new"),
                    builder.next_result,
                    -1,
                    -1,
                    String("List[") + list_element_type + String("]"),
                    String(""),
                    String(""),
                    False,
                    tokens[first].span.copy(),
                )
            )
        # Method call: receiver.method(args) lowers to a call whose first
        # argument is the receiver (implicit self).
        if (
            next >= 0
            and tokens[next].text == "."
            and next + 1 <= last
            and gen_is_identifier(tokens[gen_next_significant(tokens, next + 1, last)].text)
        ):
            var method_field = gen_next_significant(tokens, next + 1, last)
            var call_open = gen_next_significant(tokens, method_field + 1, last)
            if (
                call_open == method_field + 1
                and call_open <= last
                and tokens[call_open].text == "("
            ):
                var receiver = builder.lookup(name)
                if (
                    receiver < 0
                    and builder.struct_index_of(name) >= 0
                ):
                    # Associated call: Type.name(args) where Type is a
                    # declared struct and the qualified signature takes no
                    # receiver. Arguments compile once; a matching qualified
                    # signature must take exactly this many parameters.
                    var assoc_args: List[Int] = []
                    var assoc_close = gen_matching_close(tokens, call_open, last)
                    if (
                        assoc_close != last
                        or not gen_split_call_arguments(
                            builder,
                            tokens,
                            call_open,
                            assoc_close,
                            assoc_args,
                        )
                    ):
                        return -1
                    var assoc_key = name + String("::") + tokens[method_field].text
                    var assoc_index = -1
                    for signature_scan in range(len(builder.callee_names)):
                        if builder.callee_names[signature_scan] == assoc_key:
                            if (
                                signature_scan < len(builder.callee_params)
                                and len(builder.callee_params[signature_scan]) == len(
                                    assoc_args,
                                )
                            ):
                                assoc_index = signature_scan
                            break
                    if assoc_index < 0:
                        builder.add_error(
                            String("KIR1017"),
                            tokens[method_field].span.copy(),
                            String("unknown function '")
                            + name
                            + String(".")
                            + tokens[method_field].text
                            + String("'"),
                        )
                        return -1
                    for assoc_emit_scan in range(len(assoc_args)):
                        var assoc_kind = String("i")
                        if self_is_float(builder, assoc_args[assoc_emit_scan]):
                            assoc_kind = String("f")
                        _ = builder.emit(
                            KirOperation(
                                String("arg"),
                                builder.next_result,
                                assoc_args[assoc_emit_scan],
                                -1,
                                String("Unit"),
                                assoc_kind^,
                                String(""),
                                False,
                                tokens[first].span.copy(),
                            )
                        )
                    var assoc_call = builder.emit(
                        KirOperation(
                            String("call"),
                            builder.next_result,
                            -1,
                            len(assoc_args),
                            builder.callee_results[assoc_index].copy(),
                            assoc_key^,
                            String(""),
                            False,
                            tokens[first].span.copy(),
                        )
                    )
                    var assoc_result_struct = builder.struct_index_of(
                        builder.callee_results[assoc_index],
                    )
                    if assoc_result_struct >= 0:
                        builder.value_structs[assoc_call] = assoc_result_struct
                    return assoc_call
                if receiver < 0:
                    builder.add_error(
                        String("KIR1017"),
                        tokens[first].span.copy(),
                        String("unknown binding '") + name + String("'"),
                    )
                    return -1
                var receiver_owner = builder.value_structs[receiver]
                if (
                    receiver_owner < 0
                    and builder.value_type_of(receiver).startswith("List[")
                    and tokens[method_field].text == "push"
                ):
                    # List.push(value): the list rides the integer domain as
                    # a heap handle; the element picks its numeric domain.
                    var push_close = gen_matching_close(tokens, call_open, last)
                    if push_close != last:
                        builder.add_error(
                            String("KIR1016"),
                            tokens[next].span.copy(),
                            String("list push parentheses must close at the end"),
                        )
                        return -1
                    var push_args: List[Int] = []
                    if not gen_split_call_arguments(
                        builder,
                        tokens,
                        call_open,
                        push_close,
                        push_args,
                    ):
                        return -1
                    if len(push_args) != 1:
                        builder.add_error(
                            String("KIR1016"),
                            tokens[next].span.copy(),
                            String("list push takes exactly one element"),
                        )
                        return -1
                    var push_domain = String("i")
                    if builder.is_float_type(builder.value_type_of(push_args[0])):
                        push_domain = String("f")
                    return builder.emit(
                        KirOperation(
                            String("list_push"),
                            builder.next_result,
                            receiver,
                            push_args[0],
                            String("Unit"),
                            push_domain^,
                            String(""),
                            False,
                            tokens[first].span.copy(),
                        )
                    )
                if receiver_owner < 0:
                    builder.add_error(
                        String("KIR1016"),
                        tokens[next].span.copy(),
                        String("method calls require a struct value"),
                    )
                    return -1
                var method_key = (
                    builder.struct_names[receiver_owner]
                    + String("::")
                    + tokens[method_field].text
                )
                var method_index = -1
                for signature_index in range(len(builder.callee_names)):
                    if builder.callee_names[signature_index] == method_key:
                        method_index = signature_index
                        break
                if method_index < 0:
                    builder.add_error(
                        String("KIR1016"),
                        tokens[method_field].span.copy(),
                        String("unknown method '")
                        + tokens[method_field].text
                        + String("' on '")
                        + builder.struct_names[receiver_owner]
                        + String("'"),
                    )
                    return -1
                var method_close = gen_matching_close(tokens, call_open, last)
                if method_close != last:
                    builder.add_error(
                        String("KIR1016"),
                        tokens[call_open].span.copy(),
                        String("method call parentheses must close at the end"),
                    )
                    return -1
                var method_args: List[Int] = []
                if not gen_split_call_arguments(
                    builder,
                    tokens,
                    call_open,
                    method_close,
                    method_args,
                ):
                    return -1
                _ = builder.emit(
                    KirOperation(
                        String("arg"),
                        builder.next_result,
                        receiver,
                        -1,
                        String("Unit"),
                        String("i"),
                        String(""),
                        False,
                        tokens[first].span.copy(),
                    )
                )
                var method_call_args: List[Int] = []
                for call_argument_index in range(len(method_args)):
                    var method_argument = method_args[call_argument_index]
                    if method_index < len(builder.callee_params):
                        var method_param_types = builder.callee_params[
                            method_index
                        ].copy()
                        # Method parameter lists include self at index 0.
                        if call_argument_index + 1 < len(method_param_types):
                            method_argument = gen_span_argument_view(
                                builder,
                                method_param_types[call_argument_index + 1],
                                method_argument,
                                tokens[first].span.copy(),
                            )
                            if method_argument < 0:
                                return -1
                    method_call_args.append(method_argument)
                for call_argument_index in range(len(method_call_args)):
                    var argument_kind = String("i")
                    if self_is_float(builder, method_call_args[call_argument_index]):
                        argument_kind = String("f")
                    _ = builder.emit(
                        KirOperation(
                            String("arg"),
                            builder.next_result,
                            method_call_args[call_argument_index],
                            -1,
                            String("Unit"),
                            argument_kind^,
                            String(""),
                            False,
                            tokens[first].span.copy(),
                        )
                    )
                var method_call = builder.emit(
                    KirOperation(
                        String("call"),
                        builder.next_result,
                        -1,
                        len(method_args) + 1,
                        builder.callee_results[method_index].copy(),
                        method_key^,
                        String(""),
                        False,
                        tokens[first].span.copy(),
                    )
                )
                var method_result_struct = builder.struct_index_of(
                    builder.callee_results[method_index],
                )
                if method_result_struct >= 0:
                    builder.value_structs[method_call] = method_result_struct
                return method_call
        if next >= 0 and tokens[next].text == "(" and next <= last:
            if name == "Ok" or name == "Err":
                var close = gen_matching_close(tokens, next, last)
                if close != last:
                    builder.add_error(
                        String("KIR1016"),
                        tokens[next].span.copy(),
                        String("result constructors take exactly one operand"),
                    )
                    return -1
                var operand = gen_compile_expression(builder, tokens, next + 1, close - 1)
                if operand < 0:
                    return -1
                var opcode = String("result_ok")
                if name == "Err":
                    opcode = String("result_err")
                # Ok/Err wrap with the enclosing function's result label so
                # struct payloads keep their identity.
                var result_label = String("Result[I32,I32]")
                if builder.result_type.startswith("Result["):
                    result_label = builder.result_type.copy()
                return builder.emit(
                    KirOperation(
                        opcode^,
                        builder.next_result,
                        operand,
                        -1,
                        result_label^,
                        String(""),
                        String(""),
                        False,
                        tokens[first].span.copy(),
                    )
                )
            var close = gen_matching_close(tokens, next, last)
            if close < 0 or close != last:
                builder.add_error(
                    String("KIR1016"),
                    tokens[next].span.copy(),
                    String("call parentheses must close at the end of the expression"),
                )
                return -1
            # Split the argument list on depth-zero commas.
            var argument_values: List[Int] = []
            var argument_start = next + 1
            var argument_depth = 0
            var scan_index = next + 1
            while scan_index <= close - 1:
                var scan_text = tokens[scan_index].text
                if (
                    scan_text == "("
                    or scan_text == "["
                ):
                    argument_depth += 1
                elif (
                    scan_text == ")"
                    or scan_text == "]"
                ):
                    argument_depth -= 1
                elif scan_text == "," and argument_depth == 0:
                    var part_value = gen_compile_expression(
                        builder,
                        tokens,
                        argument_start,
                        scan_index - 1,
                    )
                    if part_value < 0:
                        return -1
                    argument_values.append(part_value)
                    argument_start = scan_index + 1
                scan_index += 1
            var has_significant_tail = False
            var tail_scan = argument_start
            while tail_scan <= close - 1:
                var tail_kind = tokens[tail_scan].kind
                if (
                    tail_kind != "WHITESPACE"
                    and tail_kind != "COMMENT"
                    and tail_kind != "NEWLINE"
                ):
                    has_significant_tail = True
                    break
                tail_scan += 1
            if has_significant_tail:
                var tail_value = gen_compile_expression(
                    builder,
                    tokens,
                    argument_start,
                    close - 1,
                )
                if tail_value < 0:
                    return -1
                argument_values.append(tail_value)
            for signature_index in range(len(builder.callee_names)):
                if builder.callee_names[signature_index] == name:
                    var call_arguments: List[Int] = []
                    for call_argument_index in range(len(argument_values)):
                        var call_argument = argument_values[call_argument_index]
                        if signature_index < len(builder.callee_params):
                            var param_types = builder.callee_params[
                                signature_index
                            ].copy()
                            if call_argument_index < len(param_types):
                                call_argument = gen_span_argument_view(
                                    builder,
                                    param_types[call_argument_index],
                                    call_argument,
                                    tokens[first].span.copy(),
                                )
                                if call_argument < 0:
                                    return -1
                        call_arguments.append(call_argument)
                    for call_argument_index in range(len(call_arguments)):
                        var argument_kind = String("i")
                        if self_is_float(builder, call_arguments[call_argument_index]):
                            argument_kind = String("f")
                        _ = builder.emit(
                            KirOperation(
                                String("arg"),
                                builder.next_result,
                                call_arguments[call_argument_index],
                                -1,
                                String("Unit"),
                                argument_kind^,
                                String(""),
                                False,
                                tokens[first].span.copy(),
                            )
                        )
                    var plain_call = builder.emit(
                        KirOperation(
                            String("call"),
                            builder.next_result,
                            -1,
                            len(argument_values),
                            builder.callee_results[signature_index].copy(),
                            builder.callee_targets[signature_index].copy(),
                            String(""),
                            False,
                            tokens[first].span.copy(),
                        )
                    )
                    var plain_result_struct = builder.struct_index_of(
                        builder.callee_results[signature_index],
                    )
                    if plain_result_struct >= 0:
                        builder.value_structs[plain_call] = plain_result_struct
                    return plain_call
            builder.add_error(
                String("KIR1016"),
                tokens[first].span.copy(),
                String("call target is not a known function"),
            )
            return -1
        if (
            next >= 0
            and tokens[next].text == "."
            and next + 1 <= last
            and next + 2 > last
            and tokens[gen_next_significant(tokens, next + 1, last)].text == "len"
        ):
            # Array length: name.len
            var len_handle = builder.lookup(name)
            if len_handle < 0:
                builder.add_error(
                    String("KIR1017"),
                    tokens[first].span.copy(),
                    String("unknown binding '") + name + String("'"),
                )
                return -1
            return builder.emit(
                KirOperation(
                    String("len_load"),
                    builder.next_result,
                    len_handle,
                    -1,
                    String("I32"),
                    String(""),
                    String(""),
                    False,
                    tokens[first].span.copy(),
                )
            )
        if (
            next >= 0
            and tokens[next].text == "."
            and next + 1 <= last
            and next + 2 > last
            and builder.enum_index_of(name) >= 0
        ):
            var variant_token = gen_next_significant(tokens, next + 1, last)
            if (
                variant_token < 0
                or not gen_is_identifier(tokens[variant_token].text)
            ):
                builder.add_error(
                    String("KIR1016"),
                    tokens[next].span.copy(),
                    String("enum references require a variant name"),
                )
                return -1
            var variants = builder.enum_variants[builder.enum_index_of(name)].copy()
            var tag_index = -1
            for variant_scan in range(len(variants)):
                if variants[variant_scan] == tokens[variant_token].text:
                    tag_index = variant_scan
                    break
            if tag_index < 0:
                builder.add_error(
                    String("KIR1016"),
                    tokens[variant_token].span.copy(),
                    String("unknown variant '") + tokens[variant_token].text + String("'"),
                )
                return -1
            return builder.emit_const(String(tag_index), tokens[first].span.copy())
        if (
            next >= 0
            and tokens[next].text == "."
            and next + 1 <= last
        ):
            var field_token = gen_next_significant(tokens, next + 1, last)
            if (
                field_token < 0
                or not gen_is_identifier(tokens[field_token].text)
            ):
                builder.add_error(
                    String("KIR1016"),
                    tokens[next].span.copy(),
                    String("member access requires a field name"),
                )
                return -1
            var lookup_value = builder.lookup(name)
            if lookup_value < 0:
                builder.add_error(
                    String("KIR1017"),
                    tokens[first].span.copy(),
                    String("unknown binding '") + name + String("'"),
                )
                return -1
            if (
                tokens[field_token].text == "len"
                and gen_value_supports_len(builder, lookup_value)
            ):
                return builder.emit(
                    KirOperation(
                        String("len_load"),
                        builder.next_result,
                        lookup_value,
                        -1,
                        String("I32"),
                        String(""),
                        String(""),
                        False,
                        tokens[first].span.copy(),
                    )
                )
            var owner_index = builder.value_structs[lookup_value]
            if owner_index < 0:
                builder.add_error(
                    String("KIR1016"),
                    tokens[next].span.copy(),
                    String("member access requires a struct value"),
                )
                return -1
            var member_fields = builder.struct_fields[owner_index].copy()
            var member_field_types = builder.struct_field_types[owner_index].copy()
            var field_index = -1
            for field_scan in range(len(member_fields)):
                if member_fields[field_scan] == tokens[field_token].text:
                    field_index = field_scan
                    break
            if field_index < 0:
                builder.add_error(
                    String("KIR1016"),
                    tokens[field_token].span.copy(),
                    String("unknown field '")
                    + tokens[field_token].text
                    + String("'"),
                )
                return -1
            var load_field_type = String("I32")
            if (
                field_index < len(member_field_types)
                and member_field_types[field_index].byte_length() > 0
            ):
                load_field_type = member_field_types[field_index].copy()
            var member_handle = builder.emit(
                KirOperation(
                    String("member_load"),
                    builder.next_result,
                    lookup_value,
                    -1,
                    load_field_type.copy()^,
                    String(field_index),
                    String(""),
                    False,
                    tokens[first].span.copy(),
                )
            )
            var field_is_array = kir_array_element_type(load_field_type).byte_length() > 0
            var field_is_list = (
                load_field_type == "List[I32]"
                or load_field_type == "List[F32]"
                or load_field_type == "List[F64]"
            )
            var suffix_token = gen_next_significant(tokens, field_token + 1, last)
            if suffix_token < 0:
                return member_handle
            if (
                field_is_list
                and tokens[suffix_token].text == "."
                and gen_next_significant(tokens, suffix_token + 1, last) > 0
                and tokens[
                    gen_next_significant(tokens, suffix_token + 1, last)
                ].text == "push"
            ):
                # List field push: m.data.push(value).
                var push_open = gen_next_significant(
                    tokens,
                    gen_next_significant(tokens, suffix_token + 1, last) + 1,
                    last,
                )
                if push_open < 0 or tokens[push_open].text != "(":
                    builder.add_error(
                        String("KIR1016"),
                        tokens[suffix_token].span.copy(),
                        String("list push requires call parentheses"),
                    )
                    return -1
                var push_close = gen_matching_close(tokens, push_open, last)
                if push_close != last:
                    builder.add_error(
                        String("KIR1016"),
                        tokens[push_open].span.copy(),
                        String("list push must close at the end of the expression"),
                    )
                    return -1
                var push_args: List[Int] = []
                if not gen_split_call_arguments(
                    builder,
                    tokens,
                    push_open,
                    push_close,
                    push_args,
                ):
                    return -1
                if len(push_args) != 1:
                    builder.add_error(
                        String("KIR1016"),
                        tokens[suffix_token].span.copy(),
                        String("list push takes exactly one element"),
                    )
                    return -1
                var lpush_domain = String("i")
                if builder.is_float_type(builder.value_type_of(push_args[0])):
                    lpush_domain = String("f")
                return builder.emit(
                    KirOperation(
                        String("list_push"),
                        builder.next_result,
                        member_handle,
                        push_args[0],
                        String("Unit"),
                        lpush_domain^,
                        String(""),
                        False,
                        tokens[suffix_token].span.copy(),
                    )
                )
            if (
                field_is_list
                and tokens[suffix_token].text == "["
            ):
                # Element access through a list field: m.data[index].
                var list_bracket_close = gen_matching_bracket(tokens, suffix_token, last)
                if list_bracket_close != last:
                    builder.add_error(
                        String("KIR1016"),
                        tokens[suffix_token].span.copy(),
                        String("field indexing must close at the end of the expression"),
                    )
                    return -1
                var list_index_first = gen_next_significant(
                    tokens,
                    suffix_token + 1,
                    list_bracket_close - 1,
                )
                if list_index_first < 0:
                    builder.add_error(
                        String("KIR1016"),
                        tokens[suffix_token].span.copy(),
                        String("field indexing requires an index expression"),
                    )
                    return -1
                var list_index_value = gen_compile_expression(
                    builder,
                    tokens,
                    list_index_first,
                    list_bracket_close - 1,
                )
                if list_index_value < 0:
                    return -1
                var list_index_is_literal = (
                    list_index_first == list_bracket_close - 1
                    and gen_is_number(tokens[list_index_first].text)
                )
                var list_element_load = KirOperation(
                    String("load") if load_field_type == "List[I32]" else String("fload"),
                    builder.next_result,
                    member_handle,
                    -1,
                    String("I32") if load_field_type == "List[I32]" else String(
                        "F32" if load_field_type == "List[F32]" else "F64",
                    ),
                    tokens[list_index_first].text.copy() if list_index_is_literal else String(""),
                    String(""),
                    False,
                    tokens[suffix_token].span.copy(),
                )
                if not list_index_is_literal:
                    list_element_load.aux = list_index_value
                return builder.emit(list_element_load^)
            if (
                field_is_list
                and tokens[suffix_token].text == "."
                and gen_next_significant(tokens, suffix_token + 1, last) > 0
                and tokens[
                    gen_next_significant(tokens, suffix_token + 1, last)
                ].text == "len"
                and gen_next_significant(tokens, suffix_token + 1, last)
                    == gen_prev_significant(tokens, last, 0)
            ):
                return builder.emit(
                    KirOperation(
                        String("len_load"),
                        builder.next_result,
                        member_handle,
                        -1,
                        String("I32"),
                        String(""),
                        String(""),
                        False,
                        tokens[suffix_token].span.copy(),
                    )
                )
            if (
                field_is_array
                and tokens[suffix_token].text == "["
            ):
                var bracket_close = gen_matching_bracket(tokens, suffix_token, last)
                if bracket_close != last:
                    builder.add_error(
                        String("KIR1016"),
                        tokens[suffix_token].span.copy(),
                        String("field indexing must close at the end of the expression"),
                    )
                    return -1
                var index_first = gen_next_significant(
                    tokens,
                    suffix_token + 1,
                    bracket_close - 1,
                )
                if index_first < 0:
                    builder.add_error(
                        String("KIR1016"),
                        tokens[suffix_token].span.copy(),
                        String("field indexing requires an index expression"),
                    )
                    return -1
                var index_value = gen_compile_expression(
                    builder,
                    tokens,
                    index_first,
                    bracket_close - 1,
                )
                if index_value < 0:
                    return -1
                var element_kind = kir_array_element_type(load_field_type)
                var index_is_literal = (
                    index_first == bracket_close - 1
                    and gen_is_number(tokens[index_first].text)
                )
                var element_load = KirOperation(
                    String("load") if element_kind == "I32" else String("fload"),
                    builder.next_result,
                    member_handle,
                    -1,
                    element_kind^,
                    tokens[index_first].text.copy() if index_is_literal else String(""),
                    String(""),
                    False,
                    tokens[suffix_token].span.copy(),
                )
                if not index_is_literal:
                    element_load.aux = index_value
                return builder.emit(element_load^)
            if (
                field_is_array
                and tokens[suffix_token].text == "."
                and gen_next_significant(tokens, suffix_token + 1, last) > 0
                and tokens[
                    gen_next_significant(tokens, suffix_token + 1, last)
                ].text == "len"
                and gen_next_significant(tokens, suffix_token + 1, last)
                    == gen_prev_significant(tokens, last, 0)
            ):
                return builder.emit(
                    KirOperation(
                        String("len_load"),
                        builder.next_result,
                        member_handle,
                        -1,
                        String("I32"),
                        String(""),
                        String(""),
                        False,
                        tokens[suffix_token].span.copy(),
                    )
                )
            builder.add_error(
                String("KIR1016"),
                tokens[suffix_token].span.copy(),
                String("unsupported postfix operation after a field access"),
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
                var owned_name = name.copy()
                builder.bind(name^, value)
                if kind == "var_stmt" and builder.is_alloc_value(value):
                    builder.owned_collections.append(owned_name^)
            final_value = -1
        elif kind == "assignment":
            var place_next = gen_next_significant(tokens, node_start + 1, node_end)
            if (
                place_next >= 0
                and place_next <= node_end
                and tokens[place_next].text == "."
            ):
                # Member store: name.field = expression.
                var field_token = gen_next_significant(
                    tokens,
                    place_next + 1,
                    node_end,
                )
                var member_assign = -1
                for index in range(place_next + 1, node_end + 1):
                    if tokens[index].text == "=":
                        member_assign = index
                        break
                if (
                    field_token < 0
                    or field_token != place_next + 1
                    or not gen_is_identifier(tokens[field_token].text)
                    or member_assign < 0
                ):
                    builder.add_error(
                        String("KIR1016"),
                        tokens[node_start].span.copy(),
                        String("member stores take `name.field = expression`"),
                    )
                    final_value = -1
                    continue
                var member_handle = builder.lookup(tokens[node_start].text.copy())
                if member_handle < 0:
                    builder.add_error(
                        String("KIR1017"),
                        tokens[node_start].span.copy(),
                        String("unknown binding '") + tokens[node_start].text + String("'"),
                    )
                    final_value = -1
                    continue
                var member_owner = builder.value_structs[member_handle]
                if member_owner < 0:
                    builder.add_error(
                        String("KIR1016"),
                        tokens[place_next].span.copy(),
                        String("member stores require a struct value"),
                    )
                    final_value = -1
                    continue
                var member_fields = builder.struct_fields[member_owner].copy()
                var member_field_types = builder.struct_field_types[
                    member_owner
                ].copy()
                var member_index = -1
                for field_scan in range(len(member_fields)):
                    if member_fields[field_scan] == tokens[field_token].text:
                        member_index = field_scan
                        break
                if member_index < 0:
                    builder.add_error(
                        String("KIR1016"),
                        tokens[field_token].span.copy(),
                        String("unknown field '") + tokens[field_token].text + String("'"),
                    )
                    final_value = -1
                    continue
                var field_type_text = String("I32")
                if (
                    member_index < len(member_field_types)
                    and member_field_types[member_index].byte_length() > 0
                ):
                    field_type_text = member_field_types[member_index].copy()
                var field_element_kind = kir_array_element_type(field_type_text)
                var field_is_list = (
                    field_type_text == "List[I32]"
                    or field_type_text == "List[F32]"
                    or field_type_text == "List[F64]"
                )
                var element_bracket = gen_next_significant(
                    tokens,
                    field_token + 1,
                    node_end,
                )
                if (
                    field_element_kind.byte_length() > 0
                    and element_bracket > 0
                    and element_bracket < member_assign
                    and tokens[element_bracket].text == "["
                ):
                    # Element store through an array-typed field:
                    # name.field[index] = expression.
                    var field_bracket_close = gen_matching_bracket(
                        tokens,
                        element_bracket,
                        node_end,
                    )
                    var element_assign = -1
                    if field_bracket_close > 0:
                        for index in range(field_bracket_close + 1, node_end + 1):
                            if tokens[index].text == "=":
                                element_assign = index
                                break
                    if (
                        field_bracket_close < 0
                        or element_assign != member_assign
                    ):
                        builder.add_error(
                            String("KIR1016"),
                            tokens[element_bracket].span.copy(),
                            String("field element stores take name.field[index] = expression"),
                        )
                        final_value = -1
                        continue
                    var element_index_first = gen_next_significant(
                        tokens,
                        element_bracket + 1,
                        field_bracket_close - 1,
                    )
                    if element_index_first < 0:
                        builder.add_error(
                            String("KIR1016"),
                            tokens[element_bracket].span.copy(),
                            String("field element stores require an index"),
                        )
                        final_value = -1
                        continue
                    var element_index_value = gen_compile_expression(
                        builder,
                        tokens,
                        element_index_first,
                        field_bracket_close - 1,
                    )
                    if element_index_value < 0:
                        final_value = -1
                        continue
                    var element_value = gen_compile_expression(
                        builder,
                        tokens,
                        member_assign + 1,
                        node_end,
                    )
                    if element_value < 0:
                        final_value = -1
                        continue
                    var field_view = builder.emit(
                        KirOperation(
                            String("member_load"),
                            builder.next_result,
                            member_handle,
                            -1,
                            field_type_text^,
                            String(member_index),
                            String(""),
                            False,
                            tokens[field_token].span.copy(),
                        )
                    )
                    var index_is_literal = (
                        element_index_first == field_bracket_close - 1
                        and gen_is_number(tokens[element_index_first].text)
                    )
                    var element_store = KirOperation(
                        String("store") if field_element_kind == "I32" else String("fstore"),
                        builder.next_result,
                        field_view,
                        element_value,
                        String("Unit"),
                        tokens[element_index_first].text.copy() if index_is_literal else String(""),
                        String(""),
                        False,
                        tokens[element_bracket].span.copy(),
                    )
                    if not index_is_literal:
                        element_store.aux = element_index_value
                    _ = builder.emit(element_store^)
                    final_value = -1
                    continue
                if (
                    field_is_list
                    and element_bracket > 0
                    and element_bracket < member_assign
                    and tokens[element_bracket].text == "["
                ):
                    # Element store through a list-typed field:
                    # name.field[index] = expression.
                    var lfield_bracket_close = gen_matching_bracket(
                        tokens,
                        element_bracket,
                        node_end,
                    )
                    var lfield_assign = -1
                    if lfield_bracket_close > 0:
                        for index in range(lfield_bracket_close + 1, node_end + 1):
                            if tokens[index].text == "=":
                                lfield_assign = index
                                break
                    if (
                        lfield_bracket_close < 0
                        or lfield_assign != member_assign
                    ):
                        builder.add_error(
                            String("KIR1016"),
                            tokens[element_bracket].span.copy(),
                            String("field element stores take name.field[index] = expression"),
                        )
                        final_value = -1
                        continue
                    var lindex_first = gen_next_significant(
                        tokens,
                        element_bracket + 1,
                        lfield_bracket_close - 1,
                    )
                    if lindex_first < 0:
                        builder.add_error(
                            String("KIR1016"),
                            tokens[element_bracket].span.copy(),
                            String("field element stores require an index"),
                        )
                        final_value = -1
                        continue
                    var lindex_value = gen_compile_expression(
                        builder,
                        tokens,
                        lindex_first,
                        lfield_bracket_close - 1,
                    )
                    if lindex_value < 0:
                        final_value = -1
                        continue
                    var lstored = gen_compile_expression(
                        builder,
                        tokens,
                        member_assign + 1,
                        node_end,
                    )
                    if lstored < 0:
                        final_value = -1
                        continue
                    var lview = builder.emit(
                        KirOperation(
                            String("member_load"),
                            builder.next_result,
                            member_handle,
                            -1,
                            field_type_text.copy(),
                            String(member_index),
                            String(""),
                            False,
                            tokens[field_token].span.copy(),
                        )
                    )
                    var lindex_is_literal = (
                        lindex_first == lfield_bracket_close - 1
                        and gen_is_number(tokens[lindex_first].text)
                    )
                    var lstore_op = KirOperation(
                        String("store") if field_type_text == "List[I32]" else String("fstore"),
                        builder.next_result,
                        lview,
                        lstored,
                        String("Unit"),
                        tokens[lindex_first].text.copy() if lindex_is_literal else String(""),
                        String(""),
                        False,
                        tokens[element_bracket].span.copy(),
                    )
                    if not lindex_is_literal:
                        lstore_op.aux = lindex_value
                    _ = builder.emit(lstore_op^)
                    final_value = -1
                    continue
                var member_value = gen_compile_expression(
                    builder,
                    tokens,
                    member_assign + 1,
                    node_end,
                )
                if member_value < 0:
                    final_value = -1
                    continue
                var assign_aux = gen_member_store_aux(
                    builder,
                    member_owner,
                    member_index,
                    member_value,
                )
                if assign_aux == -2:
                    builder.add_error(
                        String("KIR1016"),
                        tokens[field_token].span.copy(),
                        String("field '")
                        + tokens[field_token].text
                        + String("' requires a value of its declared type"),
                    )
                    final_value = -1
                    continue
                gen_emit_member_store(
                    builder,
                    member_handle,
                    member_value,
                    member_index,
                    assign_aux,
                    tokens[place_next].span.copy(),
                )
                final_value = -1
                continue
            if (
                place_next >= 0
                and place_next <= node_end
                and tokens[place_next].text == "["
            ):
                # Indexed store: name[index] = expression.
                var bracket_close = gen_matching_bracket(tokens, place_next, node_end)
                var assign_at = -1
                for index in range(bracket_close + 1, node_end + 1):
                    if tokens[index].text == "=":
                        assign_at = index
                        break
                if bracket_close < 0 or assign_at < 0:
                    builder.add_error(
                        String("KIR1016"),
                        tokens[node_start].span.copy(),
                        String("indexed stores take an index and a value"),
                    )
                    continue
                var index_first = gen_next_significant(
                    tokens,
                    place_next + 1,
                    bracket_close - 1,
                )
                if index_first < 0:
                    builder.add_error(
                        String("KIR1016"),
                        tokens[place_next].span.copy(),
                        String("indexed stores require an index expression"),
                    )
                    continue
                var stored = gen_compile_expression(builder, tokens, assign_at + 1, node_end)
                if stored < 0:
                    continue
                var handle_name = tokens[node_start].text.copy()
                var handle = builder.lookup(handle_name)
                if handle < 0:
                    builder.add_error(
                        String("KIR1017"),
                        tokens[node_start].span.copy(),
                        String("unknown binding '") + handle_name + String("'"),
                    )
                    continue
                var store_index_value = gen_compile_expression(
                    builder,
                    tokens,
                    index_first,
                    bracket_close - 1,
                )
                if store_index_value < 0:
                    continue
                var store_index_is_literal = (
                    index_first == bracket_close - 1
                    and gen_is_number(tokens[index_first].text)
                )
                var store_opcode = String("store")
                var store_handle_type = builder.value_type_of(handle)
                if (
                    store_handle_type.startswith("[F")
                    or store_handle_type == "Span[F32]"
                    or store_handle_type == "Span[F64]"
                    or store_handle_type.startswith("List[F")
                ):
                    store_opcode = String("fstore")
                var store_op = KirOperation(
                    store_opcode^,
                    builder.next_result,
                    handle,
                    stored,
                    String("Unit"),
                    tokens[index_first].text.copy() if store_index_is_literal else String(""),
                    String(""),
                    False,
                        tokens[place_next].span.copy(),
                    )
                if not store_index_is_literal:
                    store_op.aux = store_index_value
                builder.emit(store_op^)
                final_value = -1
                continue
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
                value = gen_wrap_result(
                    builder,
                    value,
                    tokens[node_start].span.copy(),
                )
                builder.emit_scope_exit(tokens[node_start].span.copy())
                builder.blocks[builder.current].terminator = String("return")
                builder.blocks[builder.current].return_value = value
                builder.ended = True
            final_value = -1
        elif kind == "defer_stmt":
            var action_first = gen_next_significant(tokens, node_start + 1, node_end)
            if action_first >= 0 and gen_is_identifier(tokens[action_first].text):
                var target = tokens[action_first].text.copy()
                var dot = gen_next_significant(tokens, action_first + 1, node_end)
                if (
                    dot >= 0
                    and tokens[dot].text == "."
                    and dot + 2 <= node_end
                    and tokens[gen_next_significant(tokens, dot + 1, node_end)].text == "drop"
                ):
                    builder.defers.append(String("drop:") + target)
                else:
                    builder.defers.append(String("cleanup:") + target)
            final_value = -1
        elif kind == "while_stmt":
            gen_compile_while(builder, tree, node, tokens)
            final_value = -1
        elif kind == "for_stmt":
            gen_compile_for_range(builder, tree, node, tokens)
            final_value = -1
        elif kind == "match_expression":
            final_value = gen_compile_match(builder, tree, node, tokens)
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


def self_is_float(builder: GeneralBuilder, value: Int) -> Bool:
    var value_type = builder.value_type_of(value)
    return value_type == "F64" or value_type == "F32"


def gen_span_argument_view(
    mut builder: GeneralBuilder,
    param_type: String,
    argument_value: Int,
    span: SourceSpan,
) -> Int:
    # A fixed-array argument bound to a Span[T] parameter borrows as a
    # call-scoped view. No source creation syntax exists; the compiler
    # proves the borrow from the argument expression.
    if (
        param_type != "Span[I32]"
        and param_type != "Span[F32]"
        and param_type != "Span[F64]"
    ):
        return argument_value
    var value_type = builder.value_type_of(argument_value)
    var element = kir_array_element_type(value_type)
    if element != "I32" and element != "F32" and element != "F64":
        builder.add_error(
            String("KIR1016"),
            span.copy(),
            String("call argument is not a fixed array of the Span element type"),
        )
        return -1
    return builder.emit(
        KirOperation(
            String("span_view"),
            builder.next_result,
            argument_value,
            -1,
            param_type.copy(),
            String(""),
            String(""),
            False,
            span.copy(),
        ),
    )


def gen_value_supports_len(builder: GeneralBuilder, value: Int) -> Bool:
    var value_type = builder.value_type_of(value)
    return (
        kir_type_name_is_i32_array(value_type)
        or kir_type_name_is_float_array(value_type)
        or kir_type_name_is_i32_span(value_type)
        or kir_type_name_is_float_span(value_type)
        or kir_type_name_is_int_list(value_type)
        or kir_type_name_is_float_list(value_type)
    )


def gen_member_store_aux(
    mut builder: GeneralBuilder,
    owner_index: Int,
    field_index: Int,
    value: Int,
) -> Int:
    # Returns 1 when the stored value rides the float registers; -1 for
    # the integer domain. Type mismatches against the declared field type
    # are lowering diagnostics.
    var value_is_float = self_is_float(builder, value)
    var expected_type = String("I32")
    if (
        owner_index >= 0
        and owner_index < len(builder.struct_field_types)
        and field_index < len(builder.struct_field_types[owner_index])
        and builder.struct_field_types[owner_index][field_index].byte_length() > 0
    ):
        expected_type = builder.struct_field_types[owner_index][field_index].copy()
    var value_type_text = builder.value_type_of(value)
    var value_is_list = kir_type_name_is_int_list(value_type_text) or kir_type_name_is_float_list(value_type_text)
    var expected_is_list = (
        expected_type == "List[I32]"
        or expected_type == "List[F32]"
        or expected_type == "List[F64]"
    )
    if value_is_list or expected_is_list:
        # Whole-list stores move the handle: int domain, exact label.
        if value_is_list and expected_is_list and value_type_text == expected_type:
            return -1
        return -2
    var value_is_array = kir_array_element_type(value_type_text).byte_length() > 0
    var expected_is_array = kir_array_element_type(expected_type).byte_length() > 0
    if value_is_array or expected_is_array:
        # Whole-array copies: exact label match required; aux 0 marks a
        # copy store (the executor routes by the value's handle kind).
        if value_is_array and expected_is_array and value_type_text == expected_type:
            return 0
        return -2
    var expected_is_float = expected_type == "F32" or expected_type == "F64"
    if value_is_float != expected_is_float:
        return -2
    return 1 if value_is_float else -1


def gen_emit_member_store(
    mut builder: GeneralBuilder,
    handle: Int,
    value: Int,
    field_index: Int,
    aux: Int,
    var span: SourceSpan,
):
    _ = builder.emit(
        KirOperation(
            String("member_store"),
            builder.next_result,
            handle,
            value,
            String("Unit"),
            String(field_index),
            String(""),
            False,
            span.copy(),
            aux,
        )
    )
    # Array values are copied into the field; the temporary allocation is
    # consumed by the copy and must be released exactly once.
    if kir_array_element_type(builder.value_type_of(value)).byte_length() > 0:
        builder.emit_drop(value, span.copy())


def gen_emit_struct_field(
    mut builder: GeneralBuilder,
    tokens: List[SyntaxToken],
    start: Int,
    end: Int,
    handle: Int,
    fields: List[String],
    mut written_fields: List[Bool],
) -> Bool:
    # Skip empty groups (trailing commas).
    var significant = gen_next_significant(tokens, start, end)
    if significant < 0:
        return True
    var name_token = significant
    if not gen_is_identifier(tokens[name_token].text):
        builder.add_error(
            String("KIR1016"),
            tokens[name_token].span.copy(),
            String("struct fields must be `name: value`"),
        )
        return False
    var colon = gen_next_significant(tokens, name_token + 1, end)
    if colon < 0 or tokens[colon].text != ":":
        builder.add_error(
            String("KIR1016"),
            tokens[name_token].span.copy(),
            String("struct fields must be `name: value`"),
        )
        return False
    var field_index = -1
    for field_scan in range(len(fields)):
        if fields[field_scan] == tokens[name_token].text:
            field_index = field_scan
            break
    if field_index < 0 or written_fields[field_index]:
        builder.add_error(
            String("KIR1016"),
            tokens[name_token].span.copy(),
            String("unknown or duplicate field '") + tokens[name_token].text + String("'"),
        )
        return False
    written_fields[field_index] = True
    var value = gen_compile_expression(builder, tokens, colon + 1, end)
    if value < 0:
        return False
    var store_aux = gen_member_store_aux(
        builder,
        builder.value_structs[handle],
        field_index,
        value,
    )
    if store_aux == -2:
        builder.add_error(
            String("KIR1016"),
            tokens[name_token].span.copy(),
            String("field '")
            + fields[field_index]
            + String("' requires a value of its declared type"),
        )
        return False
    gen_emit_member_store(
        builder,
        handle,
        value,
        field_index,
        store_aux,
        tokens[name_token].span.copy(),
    )
    return True


def gen_compile_match(
    mut builder: GeneralBuilder,
    tree: SyntaxTree,
    node: Int,
    tokens: List[SyntaxToken],
) -> Int:
    var suite_index = gen_find_child_of_kind(tree, node, String("suite"))
    if suite_index < 0:
        builder.add_error(
            String("KIR1016"),
            tokens[tree.nodes[node].first_token].span.copy(),
            String("match requires arms"),
        )
        return -1
    var node_first = gen_node_range(tree, node)
    var subject_end = tree.nodes[suite_index].first_token - 1
    while subject_end >= node_first and (
        tokens[subject_end].kind == "WHITESPACE"
        or tokens[subject_end].kind == "COMMENT"
        or tokens[subject_end].kind == "NEWLINE"
        or tokens[subject_end].kind == "INDENT"
        or tokens[subject_end].kind == "DEDENT"
        or tokens[subject_end].text == ":"
    ):
        subject_end -= 1
    var subject_start = gen_next_significant(tokens, node_first + 1, subject_end)
    if subject_start < 0:
        builder.add_error(
            String("KIR1016"),
            tokens[node_first].span.copy(),
            String("match requires a subject expression"),
        )
        return -1
    var subject = gen_compile_expression(builder, tokens, subject_start, subject_end)
    if subject < 0:
        return -1

    # Collect (pattern tag const value, arm result) per arm.
    var arm_nodes: List[Int] = []
    for child_index in range(1, len(tree.nodes)):
        if (
            tree.nodes[child_index].parent == suite_index
            and tree.nodes[child_index].kind == "match_arm"
        ):
            arm_nodes.append(child_index)
    if len(arm_nodes) == 0:
        builder.add_error(
            String("KIR1016"),
            tokens[node_first].span.copy(),
            String("match requires at least one arm"),
        )
        return -1

    var arm_body_blocks: List[Int] = []
    var arm_values: List[Int] = []
    for arm_order in range(len(arm_nodes)):
        var arm_node = arm_nodes[arm_order]
        var arm_first = gen_node_range(tree, arm_node)
        var arrow_index = -1
        for token_index in range(arm_first, tree.nodes[arm_node].last_token + 1):
            if (
                tokens[token_index].text == "=>"
                or (
                    tokens[token_index].text == "="
                    and token_index + 1 <= tree.nodes[arm_node].last_token
                    and tokens[token_index + 1].text == ">"
                )
            ):
                arrow_index = token_index
                break
        if arrow_index < 0:
            builder.add_error(
                String("KIR1016"),
                tokens[arm_first].span.copy(),
                String("match arms require `pattern => expression`"),
            )
            return -1
        var pattern_first = gen_next_significant(tokens, arm_first, arrow_index - 1)
        if (
            pattern_first < 0
            or not gen_is_identifier(tokens[pattern_first].text)
            or pattern_first + 2 > arrow_index - 1
            or tokens[pattern_first + 1].text != "."
        ):
            builder.add_error(
                String("KIR1016"),
                tokens[arm_first].span.copy(),
                String("match patterns must be qualified variants `Name.Variant`"),
            )
            return -1
        var pattern_enum = tokens[pattern_first].text
        var enum_index = builder.enum_index_of(pattern_enum.copy())
        if enum_index < 0:
            builder.add_error(
                String("KIR1016"),
                tokens[pattern_first].span.copy(),
                String("unknown enum '") + pattern_enum + String("'"),
            )
            return -1
        var variant_name = tokens[pattern_first + 2].text
        var variants = builder.enum_variants[enum_index].copy()
        var tag_index = -1
        for variant_scan in range(len(variants)):
            if variants[variant_scan] == variant_name:
                tag_index = variant_scan
                break
        if tag_index < 0:
            builder.add_error(
                String("KIR1016"),
                tokens[pattern_first + 2].span.copy(),
                String("unknown variant '") + variant_name + String("'"),
            )
            return -1

        var check_block = builder.current
        var tag_constant = builder.emit_const(
            String(tag_index),
            tokens[pattern_first].span.copy(),
        )
        var condition = builder.emit(
            KirOperation(
                String("cmp_eq"),
                builder.next_result,
                subject,
                tag_constant,
                String("Bool"),
                String(""),
                String(""),
                False,
                tokens[pattern_first].span.copy(),
            )
        )
        var body = builder.add_block(tokens[pattern_first].span.copy())
        var otherwise = builder.add_block(tokens[pattern_first].span.copy())
        builder.blocks[check_block].terminator = String("branch")
        builder.blocks[check_block].condition = condition
        builder.blocks[check_block].true_block = body
        builder.blocks[check_block].false_block = otherwise

        builder.current = body
        builder.ended = False
        var arm_expr_start = arrow_index + 1
        if tokens[arrow_index].text == "=":
            arm_expr_start = arrow_index + 2
        var body_start = gen_next_significant(tokens, arm_expr_start, tree.nodes[arm_node].last_token)
        var arm_value = -1
        if body_start >= 0:
            arm_value = gen_compile_expression(
                builder,
                tokens,
                body_start,
                tree.nodes[arm_node].last_token,
            )
        if arm_value < 0:
            return -1
        # Fallthrough preserves ownership; scope exit happens at return edges.
        arm_body_blocks.append(body)
        arm_values.append(arm_value)

        builder.current = otherwise
        builder.ended = False

    # Exhaustiveness: all arms on one enum, every variant exactly once.
    var subject_enum = -1
    var subject_variants: List[String] = []
    for arm_order in range(len(arm_nodes)):
        var arm_node = arm_nodes[arm_order]
        var arm_first = gen_node_range(tree, arm_node)
        var arm_enum = tokens[arm_first].text.copy()
        var arm_enum_index = builder.enum_index_of(arm_enum)
        if arm_enum_index < 0:
            builder.add_error(
                String("KIR1016"),
                tokens[arm_first].span.copy(),
                String("match patterns must name a declared enum"),
            )
            return -1
        if subject_enum < 0:
            subject_enum = arm_enum_index
            subject_variants = builder.enum_variants[arm_enum_index].copy()
        elif arm_enum_index != subject_enum:
            builder.add_error(
                String("KIR1016"),
                tokens[arm_first].span.copy(),
                String("match arms must use one enum"),
            )
            return -1
        var variant_name = tokens[arm_first + 2].text
        var matched_at = -1
        for covered_scan in range(len(subject_variants)):
            if (
                subject_variants[covered_scan] == variant_name
                and subject_variants[covered_scan].byte_length() > 0
            ):
                matched_at = covered_scan
                break
        if matched_at < 0:
            builder.add_error(
                String("KIR1016"),
                tokens[arm_first + 2].span.copy(),
                String("unknown or duplicate variant '") + variant_name + String("' in match"),
            )
            return -1
        else:
            subject_variants[matched_at] = String("")
    for remaining_scan in range(len(subject_variants)):
        if subject_variants[remaining_scan].byte_length() > 0:
            builder.add_error(
                String("KIR1016"),
                tokens[node_first].span.copy(),
                String("match must cover variant '")
                + subject_variants[remaining_scan]
                + String("'"),
            )
            return -1

    # Merge last so result ids stay sequential in block order.
    var merge = builder.add_block(tokens[node_first].span.copy())
    for arm_order in range(len(arm_nodes)):
        var body_block = arm_body_blocks[arm_order]
        builder.blocks[body_block].terminator = String("jump")
        builder.blocks[body_block].target_block = merge
        builder.blocks[body_block].target_values.append(arm_values[arm_order])
    # Dead default edge keeps the IR shape valid when all arms match.
    var unreachable_value = builder.emit_const(String("0"), tokens[node_first].span.copy())
    builder.blocks[builder.current].terminator = String("jump")
    builder.blocks[builder.current].target_block = merge
    builder.blocks[builder.current].target_values.append(unreachable_value)

    builder.current = merge
    builder.ended = False
    return builder.emit_typed_block_arg(
        builder.value_type_of(arm_values[0]),
        tokens[node_first].span.copy(),
    )


def gen_parameter_types(
    tokens: List[SyntaxToken],
    start: Int,
    end: Int,
) -> List[String]:
    var types = List[String]()
    var open = -1
    for index in range(start, end + 1):
        if tokens[index].text == "(":
            open = index
            break
    if open < 0:
        return types^
    var close = gen_matching_close(tokens, open, end)
    if close < 0:
        return types^
    var depth = 0
    var group_start = open + 1
    var scan = open + 1
    while scan <= close:
        var text = tokens[scan].text
        if text == "(" or text == "[":
            depth += 1
        elif text == ")" or text == "]":
            depth -= 1
        elif text == "," and depth == 0:
            var group_type = gen_parameter_group_type(tokens, group_start, scan - 1)
            if group_type.byte_length() > 0 or gen_next_significant(tokens, group_start, scan - 1) >= 0:
                types.append(group_type)
            group_start = scan + 1
        scan += 1
    if gen_next_significant(tokens, group_start, close - 1) >= 0:
        types.append(gen_parameter_group_type(tokens, group_start, close - 1))
    return types^


def gen_parameter_group_type(
    tokens: List[SyntaxToken],
    start: Int,
    end: Int,
) -> String:
    # Empty parameter lists contribute nothing.
    if gen_next_significant(tokens, start, end) < 0:
        return String("")
    var colon = -1
    var depth = 0
    for index in range(start, end + 1):
        var text = tokens[index].text
        if text == "(" or text == "[":
            depth += 1
        elif text == ")" or text == "]":
            depth -= 1
        elif text == ":" and depth == 0:
            colon = index
            break
    if colon < 0:
        return String("")
    var type_text = String("")
    for index in range(colon + 1, end + 1):
        var kind = tokens[index].kind
        if (
            kind == "WHITESPACE"
            or kind == "COMMENT"
            or kind == "NEWLINE"
            or kind == "INDENT"
            or kind == "DEDENT"
        ):
            continue
        type_text += tokens[index].text
    var normalized = gen_normalize_value_type(type_text)
    if normalized.byte_length() > 0:
        return normalized
    # Span views ride the integer domain as borrowed parameters.
    if (
        type_text == "Span[I32]"
        or type_text == "Span[F32]"
        or type_text == "Span[F64]"
    ):
        return type_text.copy()
    # Growable lists ride the integer domain as heap handles.
    if (
        type_text == "List[I32]"
        or type_text == "List[F32]"
        or type_text == "List[F64]"
    ):
        return type_text.copy()
    # Struct labels pass through verbatim; the per-function semantic pass
    # rejects spellings that name no declared struct.
    var label_is_identifier = type_text.byte_length() > 0
    var label_scan = 0
    while label_scan < type_text.byte_length():
        var ch = type_text.unsafe_ptr()[unsafe_offset=label_scan]
        var is_alpha = (ch >= 65 and ch <= 90) or (ch >= 97 and ch <= 122)
        var is_digit = ch >= 48 and ch <= 57
        if not (is_alpha or is_digit or ch == 95):
            label_is_identifier = False
            break
        label_scan += 1
    if label_is_identifier:
        return type_text.copy()
    return String("")


def gen_compile_for_range(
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
            String("for requires a suite"),
        )
        return
    var node_first = gen_node_range(tree, node)
    var header_start = node_first + 1
    var header_end = tree.nodes[suite_index].first_token - 1
    while header_end >= header_start and (
        tokens[header_end].kind == "WHITESPACE"
        or tokens[header_end].kind == "COMMENT"
        or tokens[header_end].kind == "NEWLINE"
        or tokens[header_end].kind == "INDENT"
        or tokens[header_end].kind == "DEDENT"
        or tokens[header_end].text == ":"
    ):
        header_end -= 1

    var in_index = -1
    for token_index in range(header_start, header_end + 1):
        if tokens[token_index].text == "in":
            in_index = token_index
            break
    if in_index < 0:
        builder.add_error(
            String("KIR1016"),
            tokens[node_first].span.copy(),
            String("for requires `name in start..end`"),
        )
        return
    var name_index = gen_next_significant(tokens, header_start, in_index - 1)
    if (
        name_index < 0
        or not gen_is_identifier(tokens[name_index].text)
    ):
        builder.add_error(
            String("KIR1016"),
            tokens[node_first].span.copy(),
            String("for requires a named loop variable"),
        )
        return
    var loop_name = tokens[name_index].text.copy()

    var dotdot = -1
    var range_depth = 0
    for token_index in range(in_index + 1, header_end + 1):
        var text = tokens[token_index].text
        if text == "(" or text == "[":
            range_depth += 1
        elif text == ")" or text == "]":
            range_depth -= 1
        elif (
            range_depth == 0
            and text == "."
            and token_index + 1 <= header_end
            and tokens[token_index + 1].text == "."
        ):
            dotdot = token_index
            break
    if dotdot < 0:
        builder.add_error(
            String("KIR1016"),
            tokens[in_index].span.copy(),
            String("for supports integer `start..end` ranges"),
        )
        return
    # Bounds evaluate once, in the preheader context.
    var start_value = gen_compile_expression(
        builder,
        tokens,
        in_index + 1,
        dotdot - 1,
    )
    if start_value < 0:
        return
    var end_value = gen_compile_expression(
        builder,
        tokens,
        dotdot + 2,
        header_end,
    )
    if end_value < 0:
        return

    # Other bindings assigned in the body ride the loop like while-carried
    # values; the loop variable itself is fed explicitly each iteration.
    var snapshot_names = builder.names.copy()
    var snapshot_values = gen_copy_values(builder.values)
    var assigned = gen_scan_carried_bindings(
        tokens,
        tree.nodes[suite_index].first_token,
        tree.nodes[suite_index].last_token,
    )
    var carried_names: List[String] = []
    for assigned_index in range(len(assigned)):
        var assigned_name = assigned[assigned_index]
        if assigned_name == loop_name:
            continue
        if builder.lookup(assigned_name) >= 0:
            carried_names.append(assigned_name.copy())

    var preheader = builder.current
    var header = builder.add_block(tokens[node_first].span.copy())
    builder.current = header
    var header_carried_values: List[Int] = []
    builder.blocks[preheader].target_values.append(start_value)
    var index_argument = builder.emit_block_arg(tokens[node_first].span.copy())
    builder.bind(loop_name.copy(), index_argument)
    for carried_index in range(len(carried_names)):
        var pre_value = gen_state_lookup(
            snapshot_names,
            snapshot_values,
            carried_names[carried_index],
        )
        builder.blocks[preheader].target_values.append(pre_value)
        var argument = builder.emit_typed_block_arg(
            builder.value_type_of(pre_value),
            tokens[node_first].span.copy(),
        )
        builder.bind(carried_names[carried_index], argument)
        header_carried_values.append(argument)
    builder.blocks[preheader].terminator = String("jump")
    builder.blocks[preheader].target_block = header

    var one_constant = builder.emit(
        KirOperation(
            String("const"),
            builder.next_result,
            -1,
            -1,
            String("I32"),
            String("1"),
            String(""),
            True,
            tokens[node_first].span.copy(),
        )
    )
    var condition = builder.emit(
        KirOperation(
            String("cmp_lt"),
            builder.next_result,
            index_argument,
            end_value,
            String("Bool"),
            String(""),
            String(""),
            False,
            tokens[node_first].span.copy(),
        )
    )

    var body = builder.add_block(tokens[node_first].span.copy())
    var after = builder.add_block(tokens[node_first].span.copy())

    builder.blocks[header].terminator = String("branch")
    builder.blocks[header].condition = condition
    builder.blocks[header].true_block = body
    builder.blocks[header].false_block = after

    builder.current = body
    builder.ended = False
    _ = gen_compile_suite(builder, tree, suite_index, tokens)
    var body_exit = builder.current
    if not builder.ended:
        var stepped_value = builder.emit_binary(
            String("add"),
            index_argument,
            one_constant,
            String("I32"),
            tokens[node_first].span.copy(),
        )
        builder.blocks[body_exit].terminator = String("jump")
        builder.blocks[body_exit].target_block = header
        # The latch values ride the block that actually jumps: when the
        # body ends with a nested loop, body_exit is that loop's exit block,
        # not the original body.
        builder.blocks[body_exit].target_values.append(stepped_value)
        for carried_index in range(len(carried_names)):
            builder.blocks[body_exit].target_values.append(
                builder.lookup(carried_names[carried_index])
            )

    # The header dominates the exit edge, so its block-arg ids stay valid.
    builder.current = after
    builder.ended = False
    builder.bind(loop_name.copy(), index_argument)
    for carried_index in range(len(carried_names)):
        builder.bind(
            carried_names[carried_index],
            header_carried_values[carried_index],
        )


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
        var argument = builder.emit_typed_block_arg(
            builder.value_type_of(pre_value),
            tokens[node_first].span.copy(),
        )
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
    var body_exit = builder.current
    if not builder.ended:
        builder.blocks[body_exit].terminator = String("jump")
        builder.blocks[body_exit].target_block = header
        for carried_index in range(len(carried_names)):
            builder.blocks[body_exit].target_values.append(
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
    var true_value = gen_compile_suite(builder, tree, true_suite, tokens)
    if builder.ended:
        true_value = -1
    var true_ended = builder.ended
    # Nested control flow moves current; fallthrough wires from the exit.
    var true_exit = builder.current
    var true_names = builder.names.copy()
    var true_values = gen_copy_values(builder.values)

    # False block is created after the true branch so operation result ids
    # stay in block order when the true branch contains nested blocks.
    var false_block = builder.add_block(tokens[node_first].span.copy())

    # False branch: nested elif or an else suite; absence is an empty path.
    var false_ended = False
    var false_value = -1
    builder.names = snapshot_names.copy()
    builder.values = gen_copy_values(snapshot_values)
    builder.ended = False
    builder.current = false_block
    var else_clause = gen_find_child_of_kind(tree, node, String("else_clause"))
    if else_clause >= 0:
        var nested_if = gen_find_child_of_kind(tree, else_clause, String("if_expression"))
        if nested_if >= 0:
            false_value = gen_compile_if(builder, tree, nested_if, tokens)
            if builder.ended:
                false_value = -1
        else:
            var false_suite = gen_find_child_of_kind(tree, else_clause, String("suite"))
            if false_suite >= 0:
                false_value = gen_compile_suite(builder, tree, false_suite, tokens)
                if builder.ended:
                    false_value = -1
    false_ended = builder.ended
    var false_exit = builder.current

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

    # An if-expression yields a value when both fallthrough paths produce one.
    var merges_value = (
        (not true_ended)
        and (not false_ended)
        and true_value >= 0
        and false_value >= 0
    )

    # Wire each fallthrough branch to the merge before rebinding.
    if not true_ended:
        builder.blocks[true_exit].terminator = String("jump")
        builder.blocks[true_exit].target_block = merge_block
        for position in range(len(changed)):
            var index = changed[position]
            var value = gen_state_lookup(true_names, true_values, snapshot_names[index])
            builder.blocks[true_exit].target_values.append(value)
    if not false_ended:
        builder.blocks[false_exit].terminator = String("jump")
        builder.blocks[false_exit].target_block = merge_block
        for position in range(len(changed)):
            var index = changed[position]
            var value = gen_state_lookup(builder.names, builder.values, snapshot_names[index])
            builder.blocks[false_exit].target_values.append(value)
    if merges_value:
        builder.blocks[true_exit].target_values.append(true_value)
        builder.blocks[false_exit].target_values.append(false_value)

    builder.current = merge_block
    builder.ended = False
    for position in range(len(changed)):
        var index = changed[position]
        var argument = builder.emit_typed_block_arg(
            builder.value_type_of(snapshot_values[index]),
            tokens[node_first].span.copy(),
        )
        builder.bind(snapshot_names[index], argument)
    var merged_value = -1
    if merges_value:
        merged_value = builder.emit_typed_block_arg(
            builder.value_type_of(true_value),
            tokens[node_first].span.copy(),
        )
    return merged_value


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
        return String("I32")
    var bang = -1
    for index in range(arrow + 1, end + 1):
        if tokens[index].text == "!":
            bang = index
            break
    if bang >= 0:
        # T!E: the payload rides the value slot; errors ride I32.
        var payload = String("")
        var payload_scan = arrow + 1
        while payload_scan < bang:
            var payload_kind = tokens[payload_scan].kind
            if (
                payload_kind != "WHITESPACE"
                and payload_kind != "COMMENT"
                and payload_kind != "NEWLINE"
                and payload_kind != "INDENT"
                and payload_kind != "DEDENT"
            ):
                payload += tokens[payload_scan].text
            payload_scan += 1
        if payload == "()" or payload == "Int" or payload == "I32":
            payload = String("I32")
        return String("Result[") + payload + String(",I32]")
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
    # Int and enum types are spelled over the KIR integer domain.
    if result == "Int":
        return String("I32")
    var normalized = String("")
    var normalize_scan = 0
    while normalize_scan < result.byte_length():
        var ch = result.unsafe_ptr()[unsafe_offset=normalize_scan]
        if ch != 32:
            normalized += String(result[byte=normalize_scan : normalize_scan + 1])
        normalize_scan += 1
    if normalized == "Int" or normalized == "()":
        return String("I32")
    return normalized^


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


def gen_parameter_names(
    tokens: List[SyntaxToken],
    start: Int,
    end: Int,
) -> List[String]:
    var names = List[String]()
    var open = -1
    for index in range(start, end + 1):
        if tokens[index].text == "(":
            open = index
            break
    if open < 0:
        return names^
    var close = gen_matching_close(tokens, open, end)
    if close < 0:
        return names^
    # Split at depth-zero commas; the parameter name is the first identifier
    # of each group after skipping ownership markers.
    var depth = 0
    var group_start = open + 1
    var scan = open + 1
    while scan <= close:
        var text = tokens[scan].text
        if text == "(" or text == "[":
            depth += 1
        elif text == ")" or text == "]":
            depth -= 1
        elif text == "," and depth == 0:
            gen_append_parameter_name(tokens, group_start, scan - 1, names)
            group_start = scan + 1
        scan += 1
    gen_append_parameter_name(tokens, group_start, close - 1, names)
    return names^


def gen_normalize_value_type(var text: String) -> String:
    if text == "Int" or text == "I32":
        return String("I32")
    if text == "Bool":
        # Bools ride the integer domain; conditions accept nonzero ints.
        return String("I32")
    if text == "F64" or text == "F32":
        return text.copy()
    if text == "()":
        return String("I32")
    return String("")


def gen_normalize_field_type(var text: String) -> String:
    var scalar = gen_normalize_value_type(text)
    if scalar.byte_length() > 0:
        return scalar
    # Growable-list labels: List[T] with a scalar element.
    if (
        text == "List[I32]"
        or text == "List[F32]"
        or text == "List[F64]"
    ):
        return text.copy()
    # Fixed-array labels: [T; N] with a normalized scalar element.
    if (
        text.byte_length() < 5
        or String(text[byte=0]) != "["
        or String(text[byte=text.byte_length() - 1]) != "]"
    ):
        return String("")
    var semicolon = -1
    for index in range(text.byte_length()):
        if String(text[byte=index]) == ";":
            semicolon = index
            break
    if semicolon < 0:
        return String("")
    var element = String(text[byte=1 : semicolon])
    if (
        element.byte_length() > 0
        and String(element[byte=element.byte_length() - 1]) == " "
    ):
        var element_source = element.copy()
        element = String(element_source[byte=0 : element_source.byte_length() - 1])
    var length_source = text.copy()
    var length_text = String(length_source[byte=semicolon + 1 : length_source.byte_length() - 1])
    if (
        length_text.byte_length() > 0
        and String(length_text[byte=0]) == " "
    ):
        var trimmed_source = length_text.copy()
        length_text = String(trimmed_source[byte=1 :])
    var normalized_element = gen_normalize_value_type(element)
    if (
        normalized_element.byte_length() == 0
        or not kir_integer_literal_is_valid(length_text)
    ):
        return String("")
    return "[" + normalized_element + "; " + length_text + "]"


def gen_struct_field_type(
    tokens: List[SyntaxToken],
    name_token: Int,
    last_token: Int,
) -> String:
    # Field declarations are `name: Type`; take the significant tokens
    # after the colon as one type spelling and normalize it.
    var colon = -1
    for index in range(name_token + 1, last_token + 1):
        if tokens[index].text == ":":
            colon = index
            break
    if colon < 0:
        return String("")
    var type_text = String("")
    for index in range(colon + 1, last_token + 1):
        var kind = tokens[index].kind
        if (
            kind == "WHITESPACE"
            or kind == "COMMENT"
            or kind == "NEWLINE"
            or kind == "INDENT"
            or kind == "DEDENT"
        ):
            continue
        type_text += tokens[index].text
    return gen_normalize_field_type(type_text)


def gen_append_parameter_name(
    tokens: List[SyntaxToken],
    start: Int,
    end: Int,
    mut names: List[String],
):
    var index = start
    while index <= end:
        var text = tokens[index].text
        var kind = tokens[index].kind
        if (
            kind != "WHITESPACE"
            and kind != "COMMENT"
            and kind != "NEWLINE"
            and kind != "INDENT"
            and kind != "DEDENT"
        ):
            if text == "mut" or text == "owned" or text == "borrowed":
                index += 1
                continue
            if gen_is_identifier(text):
                names.append(text.copy())
                return
            return
        index += 1


def build_general_kir_with_context(
    tree: SyntaxTree,
    var entry_name: String,
    var function_prefix: String,
    external_names: List[String],
    external_targets: List[String],
    external_results: List[String],
) -> KirModule:
    var source = tree.nodes[0].span.source.copy()
    var module = KirModule(source.copy(), entry_name^)

    # Signature pass.
    var function_nodes: List[Int] = []
    var function_owners: List[String] = []
    for index in range(1, len(tree.nodes)):
        if tree.nodes[index].parent != 0:
            continue
        if tree.nodes[index].kind == "function_decl":
            function_nodes.append(index)
            function_owners.append(String(""))
        elif tree.nodes[index].kind == "extension_decl":
            # extend Type: suites hold methods; they register as
            # Type::method with an implicit leading self parameter.
            var extend_first = gen_node_range(tree, index)
            var extend_header_end = gen_header_range(tree, index)
            var owner_token = gen_next_significant(
                tree.lexed.tokens,
                extend_first + 1,
                extend_header_end,
            )
            if owner_token < 0:
                continue
            var owner = tree.lexed.tokens[owner_token].text.copy()
            var extend_suite = gen_find_child_of_kind(tree, index, String("suite"))
            if extend_suite < 0:
                continue
            for child_index in range(1, len(tree.nodes)):
                if (
                    tree.nodes[child_index].parent != extend_suite
                    or tree.nodes[child_index].kind != "expression"
                ):
                    continue
                # Method declarations appear as expression nodes whose
                # first significant token is `fn` (optionally after pub).
                var member_first = gen_next_significant(
                    tree.lexed.tokens,
                    tree.nodes[child_index].first_token,
                    tree.nodes[child_index].last_token,
                )
                if member_first < 0:
                    continue
                if tree.lexed.tokens[member_first].text == "pub":
                    member_first = gen_next_significant(
                        tree.lexed.tokens,
                        member_first + 1,
                        tree.nodes[child_index].last_token,
                    )
                if (
                    member_first < 0
                    or tree.lexed.tokens[member_first].text != "fn"
                ):
                    continue
                function_nodes.append(child_index)
                function_owners.append(owner.copy())
    if len(function_nodes) == 0:
        kir_add_diagnostic(
            module.diagnostics,
            String("KIR1018"),
            tree.nodes[0].span.copy(),
            String("general KIR requires at least one function"),
        )
        return module^

    # Struct signature pass: name + ordered field names per top-level decl.
    var struct_names: List[String] = []
    var struct_fields: List[List[String]] = []
    var struct_field_types: List[List[String]] = []
    for node_index in range(1, len(tree.nodes)):
        if (
            tree.nodes[node_index].parent != 0
            or tree.nodes[node_index].kind != "struct_decl"
        ):
            continue
        var struct_node = node_index
        var struct_first = gen_node_range(tree, struct_node)
        var struct_header_end = gen_header_range(tree, struct_node)
        # The decl header is `struct Name ...`; take the first identifier.
        var struct_name = String("")
        var name_scan = gen_next_significant(
            tree.lexed.tokens,
            struct_first + 1,
            struct_header_end,
        )
        while (
            name_scan >= 0
            and name_scan <= struct_header_end
            and not gen_is_identifier(tree.lexed.tokens[name_scan].text)
        ):
            name_scan = gen_next_significant(
                tree.lexed.tokens,
                name_scan + 1,
                struct_header_end,
            )
        if name_scan >= 0 and name_scan <= struct_header_end:
            struct_name = tree.lexed.tokens[name_scan].text.copy()
        if struct_name.byte_length() == 0:
            continue
        var struct_suite = gen_find_child_of_kind(tree, struct_node, String("suite"))
        if struct_suite < 0:
            continue
        var fields: List[String] = []
        var field_types: List[String] = []
        for child_index in range(1, len(tree.nodes)):
            if (
                tree.nodes[child_index].parent != struct_suite
                or tree.nodes[child_index].kind != "expression"
            ):
                continue
                continue
            var member_first = gen_next_significant(
                tree.lexed.tokens,
                tree.nodes[child_index].first_token,
                tree.nodes[child_index].last_token,
            )
            if (
                member_first >= 0
                and gen_is_identifier(tree.lexed.tokens[member_first].text)
            ):
                fields.append(tree.lexed.tokens[member_first].text.copy())
                field_types.append(
                    gen_struct_field_type(
                        tree.lexed.tokens,
                        member_first,
                        tree.nodes[child_index].last_token,
                    )
                )
        struct_names.append(struct_name.copy())
        struct_fields.append(fields^)
        struct_field_types.append(field_types^)

    # Enum signature pass: name + ordered variant names per top-level decl.
    var enum_names: List[String] = []
    var enum_variants: List[List[String]] = []
    for node_index in range(1, len(tree.nodes)):
        if (
            tree.nodes[node_index].parent != 0
            or tree.nodes[node_index].kind != "enum_decl"
        ):
            continue
        var enum_node = node_index
        var enum_first = gen_node_range(tree, enum_node)
        var enum_header_end = gen_header_range(tree, enum_node)
        var enum_name = String("")
        var enum_scan = gen_next_significant(
            tree.lexed.tokens,
            enum_first + 1,
            enum_header_end,
        )
        while (
            enum_scan >= 0
            and enum_scan <= enum_header_end
            and not gen_is_identifier(tree.lexed.tokens[enum_scan].text)
        ):
            enum_scan = gen_next_significant(
                tree.lexed.tokens,
                enum_scan + 1,
                enum_header_end,
            )
        if enum_scan >= 0 and enum_scan <= enum_header_end:
            enum_name = tree.lexed.tokens[enum_scan].text.copy()
        if enum_name.byte_length() == 0:
            continue
        var enum_suite = gen_find_child_of_kind(tree, enum_node, String("suite"))
        if enum_suite < 0:
            continue
        var variants: List[String] = []
        for child_index in range(1, len(tree.nodes)):
            if (
                tree.nodes[child_index].parent != enum_suite
                or tree.nodes[child_index].kind != "expression"
            ):
                continue
            var variant_first = gen_next_significant(
                tree.lexed.tokens,
                tree.nodes[child_index].first_token,
                tree.nodes[child_index].last_token,
            )
            if (
                variant_first >= 0
                and gen_is_identifier(tree.lexed.tokens[variant_first].text)
            ):
                variants.append(tree.lexed.tokens[variant_first].text.copy())
        enum_names.append(enum_name.copy())
        enum_variants.append(variants^)

    var names: List[String] = []
    var param_counts: List[Int] = []
    var result_types: List[String] = []
    var param_type_lists: List[List[String]] = []
    for node_index in range(len(function_nodes)):
        var node = function_nodes[node_index]
        var header_end = gen_header_range(tree, node)
        var first = gen_node_range(tree, node)
        var name = gen_function_name(tree.lexed.tokens, first, header_end)
        names.append(name^)
        param_counts.append(gen_parameter_count(tree.lexed.tokens, first, header_end))
        param_type_lists.append(
            gen_parameter_types(tree.lexed.tokens, first, header_end)
        )
        var declared_result = gen_result_type(tree.lexed.tokens, first, header_end)
        # Enum-typed results ride the KIR integer domain.
        for enum_scan in range(len(enum_names)):
            if declared_result == enum_names[enum_scan]:
                declared_result = String("I32")
                break
        result_types.append(declared_result^)

    var function_names: List[String] = []
    for name_index in range(len(names)):
        var function_name = names[name_index].copy()
        if function_owners[name_index].byte_length() > 0:
            function_name = (
                function_owners[name_index]
                + String("::")
                + function_name
            )
        elif function_prefix.byte_length() > 0:
            function_name = function_prefix + String("::") + function_name
        function_names.append(function_name^)

    # Body pass.
    for node_index in range(len(function_nodes)):
        var node = function_nodes[node_index]
        var header_end = gen_header_range(tree, node)
        var first = gen_node_range(tree, node)
        var source_name = names[node_index].copy()
        var function_name = function_names[node_index].copy()
        var is_method = function_owners[node_index].byte_length() > 0
        var parameter_count = param_counts[node_index]
        var result_type = result_types[node_index].copy()
        var result_is_struct = False
        for struct_scan in range(len(struct_names)):
            if (
                struct_names[struct_scan] == result_type
                or result_type == String("Result[") + struct_names[struct_scan] + String(",I32]")
            ):
                result_is_struct = True
        if (
            result_type != "I32"
            and result_type != "F32"
            and result_type != "F64"
            and result_type != "Result[I32,I32]"
            and not result_is_struct
        ):
            kir_add_diagnostic(
                module.diagnostics,
                String("KIR1016"),
                tree.lexed.tokens[first].span.copy(),
                String("function result type is not supported in scalar KIR"),
            )
            continue

        var builder_name = source_name.copy()
        var builder = GeneralBuilder(source.copy(), builder_name^)
        builder.struct_names = struct_names.copy()
        builder.struct_fields = struct_fields.copy()
        builder.struct_field_types = struct_field_types.copy()
        builder.enum_names = enum_names.copy()
        builder.enum_variants = enum_variants.copy()
        var function_result_type = result_type.copy()
        builder.result_type = result_type^
        for signature_index in range(len(names)):
            # Methods are keyed by their qualified name so same-named
            # methods on different structs never shadow each other.
            if function_owners[signature_index].byte_length() > 0:
                builder.callee_names.append(function_names[signature_index].copy())
            else:
                builder.callee_names.append(names[signature_index].copy())
            builder.callee_targets.append(function_names[signature_index].copy())
            builder.callee_results.append(result_types[signature_index].copy())
            builder.callee_params.append(param_type_lists[signature_index].copy())
        if len(external_names) != len(external_targets) or len(external_names) != len(external_results):
            kir_add_diagnostic(
                module.diagnostics,
                String("KIR1019"),
                tree.nodes[0].span.copy(),
                String("external KIR call signature tables must have equal lengths"),
            )
        else:
            for external_index in range(len(external_names)):
                builder.callee_names.append(external_names[external_index].copy())
                builder.callee_targets.append(external_targets[external_index].copy())
                builder.callee_results.append(external_results[external_index].copy())
                builder.callee_params.append(List[String]())

        var entry_block = builder.add_block(tree.lexed.tokens[first].span.copy())
        builder.current = entry_block
        var parameter_names = gen_parameter_names(tree.lexed.tokens, first, header_end)
        var parameter_types = gen_parameter_types(
            tree.lexed.tokens,
            first,
            header_end,
        )
        if is_method:
            # An untyped `self` parameter takes the owning struct's type.
            for self_scan in range(len(parameter_names)):
                if (
                    parameter_names[self_scan] == "self"
                    and parameter_types[self_scan].byte_length() == 0
                ):
                    parameter_types[self_scan] = function_owners[
                        node_index
                    ].copy()
        if len(parameter_names) != parameter_count:
            kir_add_diagnostic(
                module.diagnostics,
                String("KIR1016"),
                tree.lexed.tokens[first].span.copy(),
                String("function parameters could not be read from the header"),
            )
            continue
        if len(parameter_types) != parameter_count:
            kir_add_diagnostic(
                module.diagnostics,
                String("KIR1016"),
                tree.lexed.tokens[first].span.copy(),
                String("function parameter types are not scalar KIR types"),
            )
            continue
        var int_params_seen = 0
        var float_params_seen = 0
        for parameter_index in range(len(parameter_names)):
            var parameter_type = parameter_types[parameter_index].copy()
            if (
                parameter_type.byte_length() == 0
                or (
                    parameter_type != "I32"
                    and parameter_type != "F32"
                    and parameter_type != "F64"
                    and parameter_type != "Result[I32,I32]"
                    and not (
                        parameter_type == "Span[I32]"
                        or parameter_type == "Span[F32]"
                        or parameter_type == "Span[F64]"
                    )
                    and not (
                        parameter_type == "List[I32]"
                        or parameter_type == "List[F32]"
                        or parameter_type == "List[F64]"
                    )
                    and builder.struct_index_of(parameter_type) < 0
                )
            ):
                kir_add_diagnostic(
                    module.diagnostics,
                    String("KIR1016"),
                    tree.lexed.tokens[first].span.copy(),
                    String("function parameter types are not scalar KIR types"),
                )
                break
            var parameter_op = builder.emit_param_typed(
                parameter_type.copy(),
                tree.lexed.tokens[first].span.copy(),
            )
            # The param op's literal carries its per-kind ordinal: calls
            # partition arguments into separate int/float lists positionally.
            var kind_ordinal = int_params_seen
            if parameter_type == "F64" or parameter_type == "F32":
                kind_ordinal = float_params_seen
                float_params_seen += 1
            else:
                int_params_seen += 1
            var last_operation_index = (
                len(builder.blocks[builder.current].operations) - 1
            )
            builder.blocks[builder.current].operations[last_operation_index]
                .literal = String(kind_ordinal)
            builder.value_types[parameter_op] = parameter_type
            var owner_struct_index = builder.struct_index_of(parameter_type)
            if owner_struct_index >= 0:
                builder.value_structs[parameter_op] = owner_struct_index
            builder.bind(parameter_names[parameter_index].copy(), parameter_op)

        var suite = gen_find_child_of_kind(tree, node, String("suite"))
        var final_value = -1
        if suite >= 0:
            final_value = gen_compile_suite(builder, tree, suite, tree.lexed.tokens)
        if not builder.ended:
            if final_value >= 0:
                # A bare trailing value on a Result-typed function is the
                # Ok payload; wrap it so the discriminant slot is defined.
                final_value = gen_wrap_result(
                    builder,
                    final_value,
                    tree.lexed.tokens[first].span.copy(),
                )
                builder.emit_scope_exit(tree.lexed.tokens[first].span.copy())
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
            function_name^,
            parameter_count,
            function_result_type^,
            tree.lexed.tokens[first].span.copy(),
        )
        for block_index in range(len(builder.blocks)):
            function.blocks.append(builder.blocks[block_index].copy())
        module.functions.append(kir_normalize_block_order(function^).copy())
        for diagnostic_index in range(len(builder.diagnostics.records)):
            module.diagnostics.add(
                Diagnostic(
                    builder.diagnostics.records[diagnostic_index].code.copy(),
                    builder.diagnostics.records[diagnostic_index].span.copy(),
                    builder.diagnostics.records[diagnostic_index].message.copy(),
                )
            )

    return module^


def build_general_kir(tree: SyntaxTree, var entry_name: String) -> KirModule:
    var empty_names: List[String] = []
    return build_general_kir_with_context(
        tree,
        entry_name^,
        String(""),
        empty_names.copy(),
        empty_names.copy(),
        empty_names.copy(),
    )


def gen_program_source_index(
    sources: List[ModuleSource],
    path: String,
) -> Int:
    for index in range(len(sources)):
        if normalized_module_path(sources[index].path.copy()) == path:
            return index
    return -1


def gen_program_signature_index(
    module_paths: List[String],
    names: List[String],
    path: String,
    name: String,
) -> Int:
    for index in range(len(module_paths)):
        if module_paths[index] == path and names[index] == name:
            return index
    return -1


def build_general_kir_program(
    sources: List[ModuleSource],
    var entry_module: String,
    var entry_name: String,
) -> KirModule:
    var source_id = SourceId(0)
    if len(sources) > 0:
        source_id = sources[0].id.copy()
    var program_entry = entry_module + String("::") + entry_name
    var module = KirModule(source_id.copy(), program_entry^)
    if len(sources) == 0:
        kir_add_diagnostic(
            module.diagnostics,
            String("KIR1021"),
            SourceSpan(source_id.copy(), 0, 0),
            String("general KIR requires at least one source module"),
        )
        return module^

    var resolution = resolve_modules(copy_module_sources(sources))
    for diagnostic_index in range(len(resolution.diagnostics.records)):
        module.diagnostics.add(
            Diagnostic(
                resolution.diagnostics.records[diagnostic_index].code.copy(),
                resolution.diagnostics.records[diagnostic_index].span.copy(),
                resolution.diagnostics.records[diagnostic_index].message.copy(),
            )
        )
    if len(resolution.diagnostics.records) != 0:
        return module^

    # Collect every function signature before lowering bodies so imported
    # calls can target a qualified KIR function without a second semantic
    # authority or source-shape lookup at execution time.
    var signature_modules: List[String] = []
    var signature_names: List[String] = []
    var signature_results: List[String] = []
    for module_index in range(len(resolution.modules)):
        var path = resolution.modules[module_index].path.copy()
        var source_index = gen_program_source_index(sources, path.copy())
        if source_index < 0:
            continue
        var tree = parse_source(
            SourceFile(
                sources[source_index].id.copy(),
                sources[source_index].text.copy(),
            )
        )
        var enum_names: List[String] = []
        for node_index in range(1, len(tree.nodes)):
            if (
                tree.nodes[node_index].parent == 0
                and tree.nodes[node_index].kind == "enum_decl"
            ):
                var enum_first = gen_node_range(tree, node_index)
                var enum_end = gen_header_range(tree, node_index)
                var enum_name = gen_next_significant(
                    tree.lexed.tokens,
                    enum_first + 1,
                    enum_end,
                )
                if enum_name >= 0:
                    enum_names.append(tree.lexed.tokens[enum_name].text.copy())
        for node_index in range(1, len(tree.nodes)):
            if (
                tree.nodes[node_index].parent != 0
                or tree.nodes[node_index].kind != "function_decl"
            ):
                continue
            var first = gen_node_range(tree, node_index)
            var header_end = gen_header_range(tree, node_index)
            var function_name = gen_function_name(
                tree.lexed.tokens,
                first,
                header_end,
            )
            var result_type = gen_result_type(
                tree.lexed.tokens,
                first,
                header_end,
            )
            for enum_index in range(len(enum_names)):
                if result_type == enum_names[enum_index]:
                    result_type = String("I32")
                    break
            signature_modules.append(path.copy())
            signature_names.append(function_name^)
            signature_results.append(result_type^)

    for module_index in range(len(resolution.modules)):
        var path = resolution.modules[module_index].path.copy()
        var source_index = gen_program_source_index(sources, path.copy())
        if source_index < 0:
            continue
        var tree = parse_source(
            SourceFile(
                sources[source_index].id.copy(),
                sources[source_index].text.copy(),
            )
        )
        var external_names: List[String] = []
        var external_targets: List[String] = []
        var external_results: List[String] = []
        for definition_index in range(len(resolution.definitions)):
            if (
                resolution.definitions[definition_index].module.raw != module_index
                or resolution.definitions[definition_index].kind != "import"
                or resolution.definitions[definition_index].target.raw < 0
            ):
                continue
            var target_index = resolution.definitions[definition_index].target.raw
            if resolution.definitions[target_index].kind != "function_decl":
                continue
            var target_module_path = resolution.modules[
                resolution.definitions[target_index].module.raw
            ].path.copy()
            var target_signature = gen_program_signature_index(
                signature_modules,
                signature_names,
                target_module_path.copy(),
                resolution.definitions[target_index].name.copy(),
            )
            if target_signature < 0:
                continue
            external_names.append(resolution.definitions[definition_index].name.copy())
            external_targets.append(
                target_module_path
                + String("::")
                + resolution.definitions[target_index].name
            )
            external_results.append(signature_results[target_signature].copy())

        var lowered = build_general_kir_with_context(
            tree,
            path + String("::") + entry_name,
            path.copy(),
            external_names^,
            external_targets^,
            external_results^,
        )
        for function_index in range(len(lowered.functions)):
            module.functions.append(lowered.functions[function_index].copy())
        for diagnostic_index in range(len(lowered.diagnostics.records)):
            module.diagnostics.add(
                Diagnostic(
                    lowered.diagnostics.records[diagnostic_index].code.copy(),
                    lowered.diagnostics.records[diagnostic_index].span.copy(),
                    lowered.diagnostics.records[diagnostic_index].message.copy(),
                )
            )
    return module^


def copy_module_sources(sources: List[ModuleSource]) -> List[ModuleSource]:
    var result: List[ModuleSource] = []
    for index in range(len(sources)):
        result.append(
            ModuleSource(
                sources[index].path.copy(),
                sources[index].id.copy(),
                sources[index].text.copy(),
            )
        )
    return result^
