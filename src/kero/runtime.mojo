from kero.diagnostics import Diagnostic, DiagnosticBag
from kero.parser import parse_source
from kero.resolver import ModuleSource
from kero.source import SourceFile, SourceId, SourceSpan
from kero.syntax import SyntaxNode, SyntaxToken, SyntaxTree


struct RuntimeValue(Movable):
    var kind: String
    var int_value: Int
    var bool_value: Bool
    var text: String
    var items: List[String]
    var int_items: List[Int]
    var item_kind: String
    var result_ok: Bool
    var result_value: Int
    var result_error: Int

    def __init__(
        out self,
        var kind: String,
        int_value: Int,
        bool_value: Bool,
        var text: String,
        var items: List[String],
        var int_items: List[Int],
        var item_kind: String,
        result_ok: Bool = True,
        result_value: Int = 0,
        result_error: Int = 0,
    ):
        self.kind = kind^
        self.int_value = int_value
        self.bool_value = bool_value
        self.text = text^
        self.items = items^
        self.int_items = int_items^
        self.item_kind = item_kind^
        self.result_ok = result_ok
        self.result_value = result_value
        self.result_error = result_error

    def copy(self) -> RuntimeValue:
        var copied: List[String] = []
        for index in range(len(self.items)):
            copied.append(self.items[index].copy())
        var copied_ints: List[Int] = []
        for index in range(len(self.int_items)):
            copied_ints.append(self.int_items[index])
        return RuntimeValue(
            self.kind.copy(),
            self.int_value,
            self.bool_value,
            self.text.copy(),
            copied^,
            copied_ints^,
            self.item_kind.copy(),
            self.result_ok,
            self.result_value,
            self.result_error,
        )


def runtime_unit() -> RuntimeValue:
    return RuntimeValue(String("unit"), 0, False, String(""), [], [], String(""))


def runtime_result_ok(value: Int) -> RuntimeValue:
    return RuntimeValue(
        String("result"),
        0,
        False,
        String(""),
        [],
        [],
        String(""),
        True,
        value,
        0,
    )


def runtime_result_error(error: Int) -> RuntimeValue:
    return RuntimeValue(
        String("result"),
        0,
        False,
        String(""),
        [],
        [],
        String(""),
        False,
        0,
        error,
    )


def runtime_int(value: Int) -> RuntimeValue:
    return RuntimeValue(String("int"), value, False, String(""), [], [], String(""))


def runtime_bool(value: Bool) -> RuntimeValue:
    return RuntimeValue(String("bool"), 0, value, String(""), [], [], String(""))


def runtime_string(var value: String) -> RuntimeValue:
    return RuntimeValue(String("string"), 0, False, value^, [], [], String(""))


def runtime_list(var values: List[String]) -> RuntimeValue:
    return RuntimeValue(String("list"), 0, False, String(""), values^, [], String("string"))


def runtime_list_int(var values: List[Int]) -> RuntimeValue:
    return RuntimeValue(String("list"), 0, False, String(""), [], values^, String("int"))


def runtime_array(var values: List[String]) -> RuntimeValue:
    return RuntimeValue(String("array"), 0, False, String(""), values^, [], String("string"))


def runtime_array_int(var values: List[Int]) -> RuntimeValue:
    return RuntimeValue(String("array"), 0, False, String(""), [], values^, String("int"))


def runtime_is_sequence(value: RuntimeValue) -> Bool:
    return value.kind == "list" or value.kind == "array"


struct RuntimeBinding(Movable):
    var name: String
    var value: RuntimeValue

    def __init__(out self, var name: String, var value: RuntimeValue):
        self.name = name^
        self.value = value^


struct RuntimeFrame(Movable):
    var bindings: List[RuntimeBinding]

    def __init__(out self):
        self.bindings = []


struct RuntimeFunction(Movable):
    var name: String
    var parameters: List[String]
    var body: List[SyntaxToken]
    var span: SourceSpan

    def __init__(
        out self,
        var name: String,
        var parameters: List[String],
        var body: List[SyntaxToken],
        var span: SourceSpan,
    ):
        self.name = name^
        self.parameters = parameters^
        self.body = body^
        self.span = span^


struct RuntimeControl(Movable):
    var kind: String
    var value: RuntimeValue

    def __init__(out self, var kind: String, var value: RuntimeValue):
        self.kind = kind^
        self.value = value^

    def copy(self) -> RuntimeControl:
        return RuntimeControl(self.kind.copy(), self.value.copy())


def runtime_normal(var value: RuntimeValue) -> RuntimeControl:
    return RuntimeControl(String("normal"), value^)


def runtime_return(var value: RuntimeValue) -> RuntimeControl:
    return RuntimeControl(String("return"), value^)


def runtime_continue() -> RuntimeControl:
    return RuntimeControl(String("continue"), runtime_unit())


def runtime_break() -> RuntimeControl:
    return RuntimeControl(String("break"), runtime_unit())


def runtime_error() -> RuntimeControl:
    return RuntimeControl(String("error"), runtime_unit())


struct RuntimeLine(Movable):
    var start: Int
    var end: Int
    var next: Int
    var nested_start: Int
    var nested_end: Int

    def __init__(
        out self,
        start: Int,
        end: Int,
        next: Int,
        nested_start: Int,
        nested_end: Int,
    ):
        self.start = start
        self.end = end
        self.next = next
        self.nested_start = nested_start
        self.nested_end = nested_end


struct RuntimeStep(Movable):
    var control: RuntimeControl
    var next: Int

    def __init__(out self, var control: RuntimeControl, next: Int):
        self.control = control^
        self.next = next


struct RuntimeExecutionReport(Movable):
    var entry: String
    var value: RuntimeValue
    var functions: Int
    var diagnostics: DiagnosticBag

    def __init__(out self, var entry: String):
        self.entry = entry^
        self.value = runtime_unit()
        self.functions = 0
        self.diagnostics = DiagnosticBag()

    def is_valid(self) -> Bool:
        return len(self.diagnostics.records) == 0

    def explain(self) -> String:
        var result = "entry=" + self.entry + "\n"
        result += "functions=" + String(self.functions) + "\n"
        result += "result-status="
        if self.value.kind == "result" and self.value.result_ok:
            result += "ok\n"
        elif self.value.kind == "result":
            result += "error\n"
        else:
            result += "value\n"
        result += "result=" + runtime_to_string(self.value) + "\n"
        result += "diagnostics=" + String(len(self.diagnostics.records)) + "\n"
        for index in range(len(self.diagnostics.records)):
            result += "diagnostic=" + self.diagnostics.records[index].code
            result += "@" + String(self.diagnostics.records[index].span.source.raw)
            result += ":" + String(self.diagnostics.records[index].span.start)
            result += ":" + String(self.diagnostics.records[index].span.end)
            result += " " + self.diagnostics.records[index].message + "\n"
        return result

    def canonical(self) -> String:
        var result = String("schema=kero.selfhost.runtime.v0\n")
        result += "entry=" + self.entry + "\n"
        result += "functions=" + String(self.functions) + "\n"
        result += "result-kind=" + self.value.kind + "\n"
        result += "result-status="
        if self.value.kind == "result" and self.value.result_ok:
            result += "ok\n"
        elif self.value.kind == "result":
            result += "error\n"
        else:
            result += "value\n"
        result += "result=" + runtime_escape(runtime_to_string(self.value)) + "\n"
        for index in range(len(self.diagnostics.records)):
            result += "diagnostic=" + self.diagnostics.records[index].code
            result += "@" + String(self.diagnostics.records[index].span.source.raw)
            result += ":" + String(self.diagnostics.records[index].span.start)
            result += ":" + String(self.diagnostics.records[index].span.end) + "\n"
        return result


def runtime_add_diagnostic(
    mut diagnostics: DiagnosticBag,
    code: String,
    span: SourceSpan,
    message: String,
):
    diagnostics.add(Diagnostic(code.copy(), span.copy(), message.copy()))


def runtime_zero_span() -> SourceSpan:
    return SourceSpan(SourceId(0), 0, 0)


def runtime_is_trivia(token: SyntaxToken) -> Bool:
    return token.kind == "WHITESPACE" or token.kind == "COMMENT"


def runtime_token_copy(token: SyntaxToken) -> SyntaxToken:
    return SyntaxToken(token.kind.copy(), token.text.copy(), token.span.copy())


def runtime_token_list_copy(tokens: List[SyntaxToken]) -> List[SyntaxToken]:
    var result: List[SyntaxToken] = []
    for index in range(len(tokens)):
        result.append(runtime_token_copy(tokens[index]))
    return result^


def runtime_skip_expression(
    tokens: List[SyntaxToken],
    var index: Int,
    end: Int,
) -> Int:
    var current = index
    while current < end:
        if (
            tokens[current].kind == "WHITESPACE"
            or tokens[current].kind == "COMMENT"
            or tokens[current].kind == "NEWLINE"
        ):
            current += 1
        else:
            break
    return current


def runtime_function_name(tree: SyntaxTree, node: SyntaxNode) -> String:
    var saw_fn = False
    for index in range(node.first_token, node.last_token + 1):
        if tree.lexed.tokens[index].text == "fn":
            saw_fn = True
        elif saw_fn and tree.lexed.tokens[index].kind == "WORD":
            return tree.lexed.tokens[index].text.copy()
    return String("")


def runtime_function_parameters(
    tree: SyntaxTree,
    node: SyntaxNode,
) -> List[String]:
    var result: List[String] = []
    var open = -1
    for index in range(node.first_token, node.last_token + 1):
        if tree.lexed.tokens[index].text == "(":
            open = index
            break
    if open < 0:
        return result^
    var depth = 1
    var expect_name = True
    var current = open + 1
    while current <= node.last_token and depth > 0:
        var token = runtime_token_copy(tree.lexed.tokens[current])
        if token.text == "(":
            depth += 1
        elif token.text == ")":
            depth -= 1
            if depth == 0:
                break
        elif depth == 1 and token.text == ",":
            expect_name = True
        elif depth == 1 and expect_name and token.kind == "WORD":
            result.append(token.text.copy())
            expect_name = False
        current += 1
    return result^


def runtime_function_body(
    tree: SyntaxTree,
    node: SyntaxNode,
) -> List[SyntaxToken]:
    var result: List[SyntaxToken] = []
    var header_end = node.first_token
    while (
        header_end <= node.last_token
        and tree.lexed.tokens[header_end].kind != "NEWLINE"
    ):
        header_end += 1
    if header_end > node.last_token:
        return result^
    for index in range(header_end + 1, node.last_token + 1):
        var token = runtime_token_copy(tree.lexed.tokens[index])
        if token.kind == "EOF" or runtime_is_trivia(token):
            continue
        result.append(
            SyntaxToken(token.kind.copy(), token.text.copy(), token.span.copy())
        )
    return result^


def runtime_find_function(
    functions: List[RuntimeFunction],
    name: String,
) -> Int:
    for index in range(len(functions)):
        if functions[index].name == name:
            return index
    return -1


def collect_runtime_functions(
    sources: List[ModuleSource],
    mut diagnostics: DiagnosticBag,
) -> List[RuntimeFunction]:
    var result: List[RuntimeFunction] = []
    for source_index in range(len(sources)):
        var source = SourceFile(
            sources[source_index].id.copy(),
            sources[source_index].text.copy(),
        )
        var tree = parse_source(source)
        for node_index in range(1, len(tree.nodes)):
            if tree.nodes[node_index].kind != "function_decl":
                continue
            var name = runtime_function_name(tree, tree.nodes[node_index])
            if name.byte_length() == 0:
                runtime_add_diagnostic(
                    diagnostics,
                    String("B8110"),
                    tree.nodes[node_index].span.copy(),
                    String("runtime requires named functions"),
                )
                continue
            if runtime_find_function(result, name) >= 0:
                runtime_add_diagnostic(
                    diagnostics,
                    String("B8111"),
                    tree.nodes[node_index].span.copy(),
                    String("duplicate function in runtime source set"),
                )
                continue
            result.append(
                RuntimeFunction(
                    name^,
                    runtime_function_parameters(tree, tree.nodes[node_index]),
                    runtime_function_body(tree, tree.nodes[node_index]),
                    tree.nodes[node_index].span.copy(),
                )
            )
    return result^


def runtime_frame_contains(frame: RuntimeFrame, name: String) -> Bool:
    for index in range(len(frame.bindings)):
        if frame.bindings[index].name == name:
            return True
    return False


def runtime_frame_get(frame: RuntimeFrame, name: String) -> RuntimeValue:
    for index in range(len(frame.bindings)):
        if frame.bindings[index].name == name:
            return frame.bindings[index].value.copy()
    return runtime_unit()


def runtime_frame_set(
    mut frame: RuntimeFrame,
    name: String,
    var value: RuntimeValue,
):
    for index in range(len(frame.bindings)):
        if frame.bindings[index].name == name:
            frame.bindings[index].value = value^
            return
    frame.bindings.append(RuntimeBinding(name.copy(), value^))


def runtime_is_result(value: RuntimeValue) -> Bool:
    return value.kind == "result" or value.kind == "propagate"


def runtime_list_length(value: RuntimeValue) -> Int:
    if value.item_kind == "int":
        return len(value.int_items)
    return len(value.items)


def runtime_to_string(value: RuntimeValue) -> String:
    if value.kind == "string":
        return value.text.copy()
    if value.kind == "int":
        return String(value.int_value)
    if value.kind == "result":
        if value.result_ok:
            return String(value.result_value)
        return String(value.result_error)
    if value.kind == "bool":
        if value.bool_value:
            return String("true")
        return String("false")
    if value.kind == "list" or value.kind == "array":
        return String("[" + String(runtime_list_length(value)) + "]")
    return String("")


def runtime_truthy(value: RuntimeValue) -> Bool:
    if value.kind == "bool":
        return value.bool_value
    if value.kind == "int":
        return value.int_value != 0
    if value.kind == "string":
        return value.text.byte_length() > 0
    if value.kind == "list" or value.kind == "array":
        return runtime_list_length(value) > 0
    return False


def runtime_escape(text: String) -> String:
    var result = String("")
    for item in text.codepoint_slices():
        var value = String(item)
        if value == "\\":
            result += "\\\\"
        elif value == "\n":
            result += "\\n"
        elif value == "\r":
            result += "\\r"
        elif value == "\t":
            result += "\\t"
        else:
            result += value
    return result


def runtime_decode_string(token: String) -> String:
    if token.byte_length() < 2:
        return token.copy()
    var result = String("")
    var index = 1
    var limit = token.byte_length() - 1
    while index < limit:
        var value = String(token[byte=index])
        if value == "\\" and index + 1 < limit:
            index += 1
            var escaped = String(token[byte=index])
            if escaped == "n":
                result += "\n"
            elif escaped == "r":
                result += "\r"
            elif escaped == "t":
                result += "\t"
            else:
                result += escaped
        else:
            result += value
        index += 1
    return result


def runtime_starts_with_text(value: String, prefix: String) -> Bool:
    var prefix_length = prefix.byte_length()
    if prefix_length == 0 or prefix_length > value.byte_length():
        return False
    for index in range(prefix_length):
        if String(value[byte=index]) != String(prefix[byte=index]):
            return False
    return True


def runtime_ends_with_text(value: String, suffix: String) -> Bool:
    var value_length = value.byte_length()
    var suffix_length = suffix.byte_length()
    if suffix_length == 0 or suffix_length > value_length:
        return False
    for index in range(suffix_length):
        if (
            String(value[byte=value_length - suffix_length + index])
            != String(suffix[byte=index])
        ):
            return False
    return True


def runtime_is_decimal(text: String) -> Bool:
    if text.byte_length() == 0:
        return False
    for item in text.codepoint_slices():
        var value = String(item)
        if (
            value != "0"
            and value != "1"
            and value != "2"
            and value != "3"
            and value != "4"
            and value != "5"
            and value != "6"
            and value != "7"
            and value != "8"
            and value != "9"
        ):
            return False
    return True


def runtime_parse_decimal(text: String) -> Int:
    var result = 0
    for item in text.codepoint_slices():
        var value = String(item)
        result *= 10
        if value == "1":
            result += 1
        elif value == "2":
            result += 2
        elif value == "3":
            result += 3
        elif value == "4":
            result += 4
        elif value == "5":
            result += 5
        elif value == "6":
            result += 6
        elif value == "7":
            result += 7
        elif value == "8":
            result += 8
        elif value == "9":
            result += 9
    return result


def runtime_operator_at(
    tokens: List[SyntaxToken],
    index: Int,
    end: Int,
) -> String:
    if index >= end:
        return String("")
    var current = tokens[index].text.copy()
    if index + 1 < end:
        var next = tokens[index + 1].text.copy()
        if (
            (current == "=" and next == "=")
            or (current == "!" and next == "=")
            or (current == "<" and next == "=")
            or (current == ">" and next == "=")
        ):
            return current + next
    return current


def runtime_consume_operator(
    tokens: List[SyntaxToken],
    mut index: Int,
    end: Int,
    operator: String,
) -> Bool:
    var current = runtime_skip_expression(tokens, index, end)
    if runtime_operator_at(tokens, current, end) != operator:
        return False
    index = current + 1
    if operator.byte_length() == 2:
        index += 1
    return True


def runtime_equal(left: RuntimeValue, right: RuntimeValue) -> Bool:
    if left.kind != right.kind:
        return False
    if left.kind == "int":
        return left.int_value == right.int_value
    if left.kind == "bool":
        return left.bool_value == right.bool_value
    if left.kind == "string":
        return left.text == right.text
    if left.kind == "list" or left.kind == "array":
        if left.item_kind != right.item_kind:
            return False
        if left.item_kind == "int":
            if len(left.int_items) != len(right.int_items):
                return False
            for index in range(len(left.int_items)):
                if left.int_items[index] != right.int_items[index]:
                    return False
            return True
        if len(left.items) != len(right.items):
            return False
        for index in range(len(left.items)):
            if left.items[index] != right.items[index]:
                return False
        return True
    return True


def runtime_compare(left: RuntimeValue, right: RuntimeValue, operator: String) -> Bool:
    if operator == "==":
        return runtime_equal(left, right)
    if operator == "!=":
        return not runtime_equal(left, right)
    if left.kind == "int" and right.kind == "int":
        if operator == "<":
            return left.int_value < right.int_value
        if operator == "<=":
            return left.int_value <= right.int_value
        if operator == ">":
            return left.int_value > right.int_value
        if operator == ">=":
            return left.int_value >= right.int_value
    if left.kind == "string" and right.kind == "string":
        if operator == "<":
            return left.text < right.text
        if operator == "<=":
            return left.text <= right.text
        if operator == ">":
            return left.text > right.text
        if operator == ">=":
            return left.text >= right.text
    return False


def runtime_add(left: RuntimeValue, right: RuntimeValue) -> RuntimeValue:
    if left.kind == "string" or right.kind == "string":
        return runtime_string(runtime_to_string(left) + runtime_to_string(right))
    return runtime_int(left.int_value + right.int_value)


def runtime_sub(left: RuntimeValue, right: RuntimeValue) -> RuntimeValue:
    return runtime_int(left.int_value - right.int_value)


def runtime_mul(left: RuntimeValue, right: RuntimeValue) -> RuntimeValue:
    return runtime_int(left.int_value * right.int_value)


def runtime_div(
    left: RuntimeValue,
    right: RuntimeValue,
    mut diagnostics: DiagnosticBag,
) -> RuntimeValue:
    if left.kind != "int" or right.kind != "int":
        runtime_add_diagnostic(
            diagnostics,
            String("B8116"),
            runtime_zero_span(),
            String("runtime integer division requires integer operands"),
        )
        return runtime_unit()
    if right.int_value == 0:
        runtime_add_diagnostic(
            diagnostics,
            String("B8116"),
            runtime_zero_span(),
            String("runtime division by zero"),
        )
        return runtime_unit()
    return runtime_int(left.int_value / right.int_value)


def runtime_rem(
    left: RuntimeValue,
    right: RuntimeValue,
    mut diagnostics: DiagnosticBag,
) -> RuntimeValue:
    if left.kind != "int" or right.kind != "int":
        runtime_add_diagnostic(
            diagnostics,
            String("B8116"),
            runtime_zero_span(),
            String("runtime integer remainder requires integer operands"),
        )
        return runtime_unit()
    if right.int_value == 0:
        runtime_add_diagnostic(
            diagnostics,
            String("B8116"),
            runtime_zero_span(),
            String("runtime remainder by zero"),
        )
        return runtime_unit()
    return runtime_int(left.int_value % right.int_value)


def runtime_method(
    var receiver: RuntimeValue,
    name: String,
    args: List[RuntimeValue],
    mut diagnostics: DiagnosticBag,
) -> RuntimeValue:
    if name == "copy":
        return receiver.copy()
    if name == "byte_length" and receiver.kind == "string":
        return runtime_int(receiver.text.byte_length())
    if name == "codepoint_slices" and receiver.kind == "string":
        var result: List[String] = []
        for item in receiver.text.codepoint_slices():
            result.append(String(item))
        return runtime_list(result^)
    if name == "split" and receiver.kind == "string" and len(args) == 1:
        var result: List[String] = []
        var separator = runtime_to_string(args[0])
        for item in receiver.text.split(separator):
            result.append(String(item))
        return runtime_list(result^)
    if name == "find" and receiver.kind == "string" and len(args) == 1:
        return runtime_int(receiver.text.find(runtime_to_string(args[0])))
    if (
        name == "append"
        and receiver.kind == "list"
        and receiver.item_kind == "string"
        and len(args) == 1
        and args[0].kind == "string"
    ):
        var result = receiver.copy()
        result.items.append(runtime_to_string(args[0]))
        return result^
    if (
        name == "append"
        and receiver.kind == "list"
        and len(args) == 1
        and args[0].kind == "int"
        and (
            receiver.item_kind == "int"
            or (receiver.item_kind == "string" and len(receiver.items) == 0)
        )
    ):
        var result = receiver.copy()
        result.item_kind = String("int")
        result.int_items.append(args[0].int_value)
        return result^
    if name == "append" and receiver.kind == "array":
        runtime_add_diagnostic(
            diagnostics,
            String("B8116"),
            runtime_zero_span(),
            String("fixed arrays do not grow; use List.from(array) for growable storage"),
        )
        return runtime_unit()
    if (
        name == "pop"
        and receiver.kind == "list"
        and receiver.item_kind == "string"
        and len(args) == 0
    ):
        if len(receiver.items) == 0:
            runtime_add_diagnostic(
                diagnostics,
                String("B8116"),
                runtime_zero_span(),
                String("runtime list pop is empty"),
            )
            return runtime_unit()
        var result: List[String] = []
        for index in range(len(receiver.items) - 1):
            result.append(receiver.items[index].copy())
        return runtime_list(result^)
    if (
        name == "pop"
        and receiver.kind == "list"
        and receiver.item_kind == "int"
        and len(args) == 0
    ):
        if len(receiver.int_items) == 0:
            runtime_add_diagnostic(
                diagnostics,
                String("B8116"),
                runtime_zero_span(),
                String("runtime list pop is empty"),
            )
            return runtime_unit()
        var result: List[Int] = []
        for index in range(len(receiver.int_items) - 1):
            result.append(receiver.int_items[index])
        return runtime_list_int(result^)
    runtime_add_diagnostic(
        diagnostics,
        String("B8116"),
        runtime_zero_span(),
        String("runtime method is unsupported or has the wrong receiver"),
    )
    return runtime_unit()


def runtime_builtin_or_call(
    functions: List[RuntimeFunction],
    name: String,
    args: List[RuntimeValue],
    depth: Int,
    mut diagnostics: DiagnosticBag,
) -> RuntimeValue:
    if name == "Ok" and len(args) == 1 and args[0].kind == "int":
        return runtime_result_ok(args[0].int_value)
    if name == "Err" and len(args) == 1 and args[0].kind == "int":
        return runtime_result_error(args[0].int_value)
    if name == "String" and len(args) == 1:
        return runtime_string(runtime_to_string(args[0]))
    if name == "len" and len(args) == 1:
        if args[0].kind == "string":
            return runtime_int(args[0].text.byte_length())
        if runtime_is_sequence(args[0]):
            return runtime_int(runtime_list_length(args[0]))
    if name == "range" and len(args) == 1 and args[0].kind == "int":
        var values: List[String] = []
        if args[0].int_value >= 0:
            for index in range(args[0].int_value):
                values.append(String(index))
        return runtime_list(values^)
    if (
        name == "List.from"
        or (
            runtime_starts_with_text(name, "List[")
            and runtime_ends_with_text(name, ".from")
        )
    ) and len(args) == 1 and runtime_is_sequence(args[0]):
        if args[0].item_kind == "int":
            var copied_ints: List[Int] = []
            for index in range(len(args[0].int_items)):
                copied_ints.append(args[0].int_items[index])
            return runtime_list_int(copied_ints^)
        var copied: List[String] = []
        for index in range(len(args[0].items)):
            copied.append(args[0].items[index].copy())
        return runtime_list(copied^)
    if (name == "List.new" or (runtime_starts_with_text(name, "List[") and runtime_ends_with_text(name, ".new"))) and len(args) == 0:
        return runtime_list(List[String]())
    var target = runtime_find_function(functions, name)
    if target < 0:
        runtime_add_diagnostic(
            diagnostics,
            String("B8115"),
            runtime_zero_span(),
            String("runtime call target is missing"),
        )
        return runtime_unit()
    if depth > 128:
        runtime_add_diagnostic(
            diagnostics,
            String("B8114"),
            functions[target].span.copy(),
            String("runtime function calls are cyclic or too deep"),
        )
        return runtime_unit()
    if len(args) != len(functions[target].parameters):
        runtime_add_diagnostic(
            diagnostics,
            String("B8117"),
            functions[target].span.copy(),
            String("runtime call argument count does not match the function"),
        )
        return runtime_unit()
    var frame = RuntimeFrame()
    for index in range(len(args)):
        runtime_frame_set(
            frame,
            functions[target].parameters[index].copy(),
            args[index].copy(),
        )
    var control = runtime_eval_function(
        functions,
        target,
        frame,
        depth + 1,
        diagnostics,
    )
    var result = control.value.copy()
    return result^


def runtime_parse_list_literal(
    tokens: List[SyntaxToken],
    mut index: Int,
    end: Int,
    functions: List[RuntimeFunction],
    frame: RuntimeFrame,
    depth: Int,
    mut diagnostics: DiagnosticBag,
) -> RuntimeValue:
    var values: List[String] = []
    var int_values: List[Int] = []
    var item_kind = String("")
    index += 1
    while index < end:
        index = runtime_skip_expression(tokens, index, end)
        if index >= end:
            break
        if tokens[index].text == "]":
            index += 1
            break
        var value = runtime_parse_expression(
            tokens,
            index,
            end,
            functions,
            frame,
            depth,
            diagnostics,
        )
        if value.kind == "string":
            if item_kind.byte_length() > 0 and item_kind != "string":
                runtime_add_diagnostic(
                    diagnostics,
                    String("B8116"),
                    runtime_zero_span(),
                    String("runtime list literals cannot mix integer and string elements"),
                )
                break
            item_kind = String("string")
            values.append(value.text.copy())
        elif value.kind == "int":
            if item_kind.byte_length() > 0 and item_kind != "int":
                runtime_add_diagnostic(
                    diagnostics,
                    String("B8116"),
                    runtime_zero_span(),
                    String("runtime list literals cannot mix integer and string elements"),
                )
                break
            item_kind = String("int")
            int_values.append(value.int_value)
        else:
            runtime_add_diagnostic(
                diagnostics,
                String("B8116"),
                runtime_zero_span(),
                String("runtime list literals require integer or string elements"),
            )
            break
        index = runtime_skip_expression(tokens, index, end)
        if index < end and tokens[index].text == ",":
            index += 1
            continue
        if index < end and tokens[index].text == "]":
            index += 1
            break
        runtime_add_diagnostic(
            diagnostics,
            String("B8116"),
            runtime_zero_span(),
            String("runtime list literal is missing a separator"),
        )
        break
    if item_kind == "int":
        return runtime_array_int(int_values^)
    return runtime_array(values^)


def runtime_find_colon(
    tokens: List[SyntaxToken],
    start: Int,
    end: Int,
) -> Int:
    var depth = 0
    for index in range(start, end):
        if tokens[index].text == "(" or tokens[index].text == "[":
            depth += 1
        elif tokens[index].text == ")" or tokens[index].text == "]":
            if depth > 0:
                depth -= 1
        elif tokens[index].text == ":" and depth == 0:
            return index
    return -1


def runtime_parse_args(
    tokens: List[SyntaxToken],
    mut index: Int,
    end: Int,
    functions: List[RuntimeFunction],
    frame: RuntimeFrame,
    depth: Int,
    mut diagnostics: DiagnosticBag,
) -> List[RuntimeValue]:
    var result: List[RuntimeValue] = []
    index = runtime_skip_expression(tokens, index, end)
    if index >= end or tokens[index].text != "(":
        return result^
    index += 1
    while index < end:
        index = runtime_skip_expression(tokens, index, end)
        if index < end and tokens[index].text == ")":
            index += 1
            break
        var value = runtime_parse_or(
            tokens,
            index,
            end,
            functions,
            frame,
            depth,
            diagnostics,
        )
        result.append(value^)
        index = runtime_skip_expression(tokens, index, end)
        if index < end and tokens[index].text == ",":
            index += 1
            continue
        if index < end and tokens[index].text == ")":
            index += 1
            break
        break
    return result^


def runtime_parse_primary(
    tokens: List[SyntaxToken],
    mut index: Int,
    end: Int,
    functions: List[RuntimeFunction],
    frame: RuntimeFrame,
    depth: Int,
    mut diagnostics: DiagnosticBag,
) -> RuntimeValue:
    index = runtime_skip_expression(tokens, index, end)
    if index >= end:
        runtime_add_diagnostic(
            diagnostics,
            String("B8116"),
            runtime_zero_span(),
            String("runtime expression is empty"),
        )
        return runtime_unit()
    var token = runtime_token_copy(tokens[index])
    var value = runtime_unit()
    if token.kind == "STRING":
        value = runtime_string(runtime_decode_string(token.text.copy()))
        index += 1
    elif token.kind == "WORD":
        var name = token.text.copy()
        index += 1
        if name == "true":
            value = runtime_bool(True)
        elif name == "false":
            value = runtime_bool(False)
        elif runtime_is_decimal(name):
            value = runtime_int(runtime_parse_decimal(name))
        else:
            var next = runtime_skip_expression(tokens, index, end)
            var constructor = String("")
            var constructor_call = -1
            if (
                name == "List"
                and next < end
                and (tokens[next].text == "." or tokens[next].text == "[")
            ):
                # Qualified constructor callee: List.from(...), List.new(),
                # and the List[T].new() spelling. Bracket groups become part
                # of the callee name. Other dotted chains stay method calls.
                var scan = next
                var candidate = name.copy()
                while scan < end:
                    if tokens[scan].text == ".":
                        var member = runtime_skip_expression(tokens, scan + 1, end)
                        if member >= end or tokens[member].kind != "WORD":
                            break
                        candidate += "." + tokens[member].text
                        scan = member + 1
                        var after = runtime_skip_expression(tokens, scan, end)
                        if after < end and tokens[after].text == "(":
                            constructor_call = after
                            break
                    elif tokens[scan].text == "[":
                        var depth = 1
                        var group = scan + 1
                        while group < end and depth > 0:
                            if tokens[group].text == "[":
                                depth += 1
                            elif tokens[group].text == "]":
                                depth -= 1
                            group += 1
                        if depth != 0:
                            break
                        candidate += "[" + tokens[scan + 1].text + "]"
                        scan = group
                    else:
                        break
                if constructor_call >= 0 and (
                    candidate == "List.from"
                    or candidate == "List.new"
                    or (
                        runtime_starts_with_text(candidate, "List[")
                        and (
                            runtime_ends_with_text(candidate, ".new")
                            or runtime_ends_with_text(candidate, ".from")
                        )
                    )
                ):
                    constructor = candidate.copy()
                    index = constructor_call
            if constructor.byte_length() > 0:
                var dotted_args = runtime_parse_args(
                    tokens,
                    index,
                    end,
                    functions,
                    frame,
                    depth,
                    diagnostics,
                )
                value = runtime_builtin_or_call(
                    functions,
                    constructor^,
                    dotted_args^,
                    depth,
                    diagnostics,
                )
                index = runtime_skip_expression(tokens, index, end)
            elif next < end and tokens[next].text == "(":
                index = next
                var args = runtime_parse_args(
                    tokens,
                    index,
                    end,
                    functions,
                    frame,
                    depth,
                    diagnostics,
                )
                value = runtime_builtin_or_call(
                    functions,
                    name^,
                    args^,
                    depth,
                    diagnostics,
                )
                index = runtime_skip_expression(tokens, index, end)
            elif runtime_frame_contains(frame, name):
                value = runtime_frame_get(frame, name^)
                index = runtime_skip_expression(tokens, index, end)
            else:
                runtime_add_diagnostic(
                    diagnostics,
                    String("B8118"),
                    token.span.copy(),
                    String("runtime binding is missing: ") + name,
                )
                index = runtime_skip_expression(tokens, index, end)
    elif token.text == "(":
        index += 1
        value = runtime_parse_or(
            tokens,
            index,
            end,
            functions,
            frame,
            depth,
            diagnostics,
        )
        index = runtime_skip_expression(tokens, index, end)
        if index < end and tokens[index].text == ")":
            index += 1
    elif token.text == "[":
        value = runtime_parse_list_literal(
            tokens,
            index,
            end,
            functions,
            frame,
            depth,
            diagnostics,
        )
    else:
        runtime_add_diagnostic(
            diagnostics,
            String("B8116"),
            token.span.copy(),
            String("runtime expression token is unsupported"),
        )
        index += 1

    while True:
        index = runtime_skip_expression(tokens, index, end)
        if index >= end:
            break
        if tokens[index].text == "?":
            index += 1
            if not runtime_is_result(value):
                runtime_add_diagnostic(
                    diagnostics,
                    String("B8116"),
                    runtime_zero_span(),
                    String("runtime `?` requires a Result value"),
                )
                value = runtime_unit()
            elif value.result_ok:
                value = runtime_int(value.result_value)
            else:
                value.kind = String("propagate")
            continue
        if tokens[index].text == "[":
            index += 1
            var position = runtime_parse_expression(
                tokens,
                index,
                end,
                functions,
                frame,
                depth,
                diagnostics,
            )
            index = runtime_skip_expression(tokens, index, end)
            if index < end and tokens[index].text == "]":
                index += 1
            if (
                not runtime_is_sequence(value)
                or position.kind != "int"
                or position.int_value < 0
                or position.int_value >= runtime_list_length(value)
            ):
                runtime_add_diagnostic(
                    diagnostics,
                    String("B8116"),
                    runtime_zero_span(),
                    String("runtime list index is invalid"),
                )
                value = runtime_unit()
            elif value.item_kind == "int":
                value = runtime_int(value.int_items[position.int_value])
            else:
                value = runtime_string(value.items[position.int_value].copy())
            continue
        if tokens[index].text != ".":
            break
        index += 1
        index = runtime_skip_expression(tokens, index, end)
        if index >= end or tokens[index].kind != "WORD":
            runtime_add_diagnostic(
                diagnostics,
                String("B8116"),
                runtime_zero_span(),
                String("runtime method name is missing"),
            )
            break
        var method = tokens[index].text.copy()
        index += 1
        index = runtime_skip_expression(tokens, index, end)
        var args: List[RuntimeValue] = []
        if index < end and tokens[index].text == "(":
            args = runtime_parse_args(
                tokens,
                index,
                end,
                functions,
                frame,
                depth,
                diagnostics,
            )
        value = runtime_method(value^, method^, args^, diagnostics)
    return value^


def runtime_parse_unary(
    tokens: List[SyntaxToken],
    mut index: Int,
    end: Int,
    functions: List[RuntimeFunction],
    frame: RuntimeFrame,
    depth: Int,
    mut diagnostics: DiagnosticBag,
) -> RuntimeValue:
    index = runtime_skip_expression(tokens, index, end)
    if index < end and tokens[index].text == "not":
        index += 1
        return runtime_bool(
            not runtime_truthy(
                runtime_parse_unary(
                    tokens,
                    index,
                    end,
                    functions,
                    frame,
                    depth,
                    diagnostics,
                )
            )
        )
    if index < end and tokens[index].text == "-":
        index += 1
        var value = runtime_parse_unary(
            tokens,
            index,
            end,
            functions,
            frame,
            depth,
            diagnostics,
        )
        return runtime_int(-value.int_value)
    return runtime_parse_primary(
        tokens,
        index,
        end,
        functions,
        frame,
        depth,
        diagnostics,
    )


def runtime_parse_mul(
    tokens: List[SyntaxToken],
    mut index: Int,
    end: Int,
    functions: List[RuntimeFunction],
    frame: RuntimeFrame,
    depth: Int,
    mut diagnostics: DiagnosticBag,
) -> RuntimeValue:
    var left = runtime_parse_unary(
        tokens,
        index,
        end,
        functions,
        frame,
        depth,
        diagnostics,
    )
    while True:
        var current = runtime_skip_expression(tokens, index, end)
        var operator = runtime_operator_at(tokens, current, end)
        if operator != "*" and operator != "/" and operator != "%":
            break
        index = current + 1
        var right = runtime_parse_unary(
            tokens,
            index,
            end,
            functions,
            frame,
            depth,
            diagnostics,
        )
        if operator == "*":
            left = runtime_mul(left, right)
        elif operator == "/":
            left = runtime_div(left, right, diagnostics)
        else:
            left = runtime_rem(left, right, diagnostics)
    return left^


def runtime_parse_add(
    tokens: List[SyntaxToken],
    mut index: Int,
    end: Int,
    functions: List[RuntimeFunction],
    frame: RuntimeFrame,
    depth: Int,
    mut diagnostics: DiagnosticBag,
) -> RuntimeValue:
    var left = runtime_parse_mul(
        tokens,
        index,
        end,
        functions,
        frame,
        depth,
        diagnostics,
    )
    while True:
        var current = runtime_skip_expression(tokens, index, end)
        var operator = runtime_operator_at(tokens, current, end)
        if operator != "+" and operator != "-":
            break
        index = current + 1
        var right = runtime_parse_mul(
            tokens,
            index,
            end,
            functions,
            frame,
            depth,
            diagnostics,
        )
        if operator == "+":
            left = runtime_add(left, right)
        else:
            left = runtime_sub(left, right)
    return left^


def runtime_parse_compare(
    tokens: List[SyntaxToken],
    mut index: Int,
    end: Int,
    functions: List[RuntimeFunction],
    frame: RuntimeFrame,
    depth: Int,
    mut diagnostics: DiagnosticBag,
) -> RuntimeValue:
    var left = runtime_parse_add(
        tokens,
        index,
        end,
        functions,
        frame,
        depth,
        diagnostics,
    )
    while True:
        var current = runtime_skip_expression(tokens, index, end)
        var operator = runtime_operator_at(tokens, current, end)
        if (
            operator != "=="
            and operator != "!="
            and operator != "<"
            and operator != "<="
            and operator != ">"
            and operator != ">="
        ):
            break
        index = current + 1
        if operator.byte_length() == 2:
            index += 1
        var right = runtime_parse_add(
            tokens,
            index,
            end,
            functions,
            frame,
            depth,
            diagnostics,
        )
        left = runtime_bool(runtime_compare(left, right, operator))
    return left^


def runtime_parse_and(
    tokens: List[SyntaxToken],
    mut index: Int,
    end: Int,
    functions: List[RuntimeFunction],
    frame: RuntimeFrame,
    depth: Int,
    mut diagnostics: DiagnosticBag,
) -> RuntimeValue:
    var left = runtime_parse_compare(
        tokens,
        index,
        end,
        functions,
        frame,
        depth,
        diagnostics,
    )
    while True:
        var current = runtime_skip_expression(tokens, index, end)
        if current >= end or tokens[current].text != "and":
            break
        index = current + 1
        var right = runtime_parse_compare(
            tokens,
            index,
            end,
            functions,
            frame,
            depth,
            diagnostics,
        )
        left = runtime_bool(runtime_truthy(left) and runtime_truthy(right))
    return left^


def runtime_parse_or(
    tokens: List[SyntaxToken],
    mut index: Int,
    end: Int,
    functions: List[RuntimeFunction],
    frame: RuntimeFrame,
    depth: Int,
    mut diagnostics: DiagnosticBag,
) -> RuntimeValue:
    var left = runtime_parse_and(
        tokens,
        index,
        end,
        functions,
        frame,
        depth,
        diagnostics,
    )
    while True:
        var current = runtime_skip_expression(tokens, index, end)
        if current >= end or tokens[current].text != "or":
            break
        index = current + 1
        var right = runtime_parse_and(
            tokens,
            index,
            end,
            functions,
            frame,
            depth,
            diagnostics,
        )
        left = runtime_bool(runtime_truthy(left) or runtime_truthy(right))
    return left^


def runtime_parse_expression(
    tokens: List[SyntaxToken],
    mut index: Int,
    end: Int,
    functions: List[RuntimeFunction],
    frame: RuntimeFrame,
    depth: Int,
    mut diagnostics: DiagnosticBag,
) -> RuntimeValue:
    return runtime_parse_or(
        tokens,
        index,
        end,
        functions,
        frame,
        depth,
        diagnostics,
    )


def runtime_next_line(
    tokens: List[SyntaxToken],
    start: Int,
    limit: Int,
) -> RuntimeLine:
    var current = start
    while current < limit and tokens[current].kind == "NEWLINE":
        current += 1
    if current >= limit:
        return RuntimeLine(current, current - 1, current, -1, -1)
    var line_start = current
    var delimiter_depth = 0
    while current < limit:
        var token = runtime_token_copy(tokens[current])
        if token.text == "(" or token.text == "[":
            delimiter_depth += 1
        elif token.text == ")" or token.text == "]":
            if delimiter_depth > 0:
                delimiter_depth -= 1
        if token.kind == "NEWLINE" and delimiter_depth == 0:
            break
        if token.kind == "DEDENT" and delimiter_depth == 0:
            break
        current += 1
    var line_end = current - 1
    var after = current
    if after < limit and tokens[after].kind == "NEWLINE":
        after += 1
    var nested_start = -1
    var nested_end = -1
    if after < limit and tokens[after].kind == "INDENT":
        nested_start = after + 1
        var nested_depth = 1
        var scan = nested_start
        while scan < limit:
            if tokens[scan].kind == "INDENT":
                nested_depth += 1
            elif tokens[scan].kind == "DEDENT":
                nested_depth -= 1
                if nested_depth == 0:
                    nested_end = scan
                    after = scan + 1
                    break
            scan += 1
        if nested_end < 0:
            nested_end = limit
            after = limit
    return RuntimeLine(line_start, line_end, after, nested_start, nested_end)


def runtime_find_assignment(
    tokens: List[SyntaxToken],
    start: Int,
    end: Int,
) -> Int:
    var depth = 0
    for index in range(start, end):
        if tokens[index].text == "(" or tokens[index].text == "[":
            depth += 1
        elif tokens[index].text == ")" or tokens[index].text == "]":
            if depth > 0:
                depth -= 1
        elif tokens[index].text == "=" and depth == 0:
            var previous = String("")
            if index > start:
                previous = tokens[index - 1].text.copy()
            var next = String("")
            if index + 1 < end:
                next = tokens[index + 1].text.copy()
            if previous != "=" and previous != "!" and previous != "<" and previous != ">" and next != "=":
                return index
    return -1


def runtime_assignment_additive(
    tokens: List[SyntaxToken],
    assignment: Int,
    start: Int,
) -> Bool:
    return assignment > start and tokens[assignment - 1].text == "+"


def runtime_assignment_subtractive(
    tokens: List[SyntaxToken],
    assignment: Int,
    start: Int,
) -> Bool:
    return assignment > start and tokens[assignment - 1].text == "-"


def runtime_eval_if_chain(
    tokens: List[SyntaxToken],
    first: RuntimeLine,
    limit: Int,
    functions: List[RuntimeFunction],
    mut frame: RuntimeFrame,
    depth: Int,
    mut diagnostics: DiagnosticBag,
) -> RuntimeStep:
    var current = RuntimeLine(
        first.start,
        first.end,
        first.next,
        first.nested_start,
        first.nested_end,
    )
    var taken = False
    var selected = runtime_normal(runtime_unit())
    var next = current.next
    while True:
        var keyword = tokens[current.start].text.copy()
        var condition = True
        if keyword != "else":
            var colon = runtime_find_colon(tokens, current.start + 1, current.end + 1)
            if colon < 0:
                runtime_add_diagnostic(
                    diagnostics,
                    String("B8116"),
                    tokens[current.start].span.copy(),
                    String("conditional suite is missing its colon"),
                )
                selected = runtime_error()
                break
            if taken:
                condition = False
            else:
                var expression_index = current.start + 1
                var value = runtime_parse_expression(
                    tokens,
                    expression_index,
                    colon,
                    functions,
                    frame,
                    depth,
                    diagnostics,
                )
                condition = runtime_truthy(value)
        if condition and not taken:
            taken = True
            if current.nested_start < 0:
                runtime_add_diagnostic(
                    diagnostics,
                    String("B8116"),
                    tokens[current.start].span.copy(),
                    String("conditional suite is missing its body"),
                )
                selected = runtime_error()
                break
            var nested = runtime_eval_block(
                tokens,
                current.nested_start,
                current.nested_end,
                functions,
                frame,
                depth,
                diagnostics,
            )
            var nested_kind = nested.control.kind.copy()
            selected = nested.control.copy()
            if (
                nested_kind == "return"
                or nested_kind == "error"
                or nested_kind == "break"
            ):
                return RuntimeStep(selected^, current.next)
        next = current.next
        if next >= limit:
            break
        var candidate = runtime_next_line(tokens, next, limit)
        if candidate.start >= limit or candidate.start > candidate.end:
            next = limit
            break
        var candidate_keyword = tokens[candidate.start].text
        if candidate_keyword != "elif" and candidate_keyword != "else":
            next = candidate.start
            break
        current = candidate^
    return RuntimeStep(selected^, next)


def runtime_eval_for(
    tokens: List[SyntaxToken],
    line: RuntimeLine,
    functions: List[RuntimeFunction],
    mut frame: RuntimeFrame,
    depth: Int,
    mut diagnostics: DiagnosticBag,
) -> RuntimeControl:
    var in_index = -1
    var colon = runtime_find_colon(tokens, line.start + 1, line.end + 1)
    for index in range(line.start + 1, line.end + 1):
        if tokens[index].text == "in":
            in_index = index
            break
    if in_index < 0 or colon < 0 or in_index >= colon:
        runtime_add_diagnostic(
            diagnostics,
            String("B8116"),
            tokens[line.start].span.copy(),
            String("for statement has invalid syntax"),
        )
        return runtime_error()
    var item_index = line.start + 1
    if item_index >= in_index or tokens[item_index].kind != "WORD":
        return runtime_error()
    var expression_index = in_index + 1
    var iterable = runtime_parse_expression(
        tokens,
        expression_index,
        colon,
        functions,
        frame,
        depth,
        diagnostics,
    )
    if not runtime_is_sequence(iterable) or line.nested_start < 0:
        runtime_add_diagnostic(
            diagnostics,
            String("B8116"),
            tokens[line.start].span.copy(),
            String("runtime for iterable or body is unsupported"),
        )
        return runtime_error()
    var last = runtime_unit()
    for index in range(len(iterable.items)):
        runtime_frame_set(
            frame,
            tokens[item_index].text.copy(),
            runtime_string(iterable.items[index].copy()),
        )
        var nested = runtime_eval_block(
            tokens,
            line.nested_start,
            line.nested_end,
            functions,
            frame,
            depth,
            diagnostics,
        )
        var nested_kind = nested.control.kind.copy()
        if nested_kind == "return" or nested_kind == "error":
            var escaped = nested.control.copy()
            return escaped^
        if nested_kind == "continue":
            continue
        if nested_kind == "break":
            break
        last = nested.control.value.copy()
    return runtime_normal(last^)


def runtime_eval_while(
    tokens: List[SyntaxToken],
    line: RuntimeLine,
    functions: List[RuntimeFunction],
    mut frame: RuntimeFrame,
    depth: Int,
    mut diagnostics: DiagnosticBag,
) -> RuntimeControl:
    var colon = runtime_find_colon(tokens, line.start + 1, line.end + 1)
    if colon < 0 or line.nested_start < 0:
        runtime_add_diagnostic(
            diagnostics,
            String("B8116"),
            tokens[line.start].span.copy(),
            String("while statement has invalid syntax"),
        )
        return runtime_error()
    var last = runtime_unit()
    var iterations = 0
    while iterations < 100000:
        var expression_index = line.start + 1
        var condition = runtime_parse_expression(
            tokens,
            expression_index,
            colon,
            functions,
            frame,
            depth,
            diagnostics,
        )
        if not runtime_truthy(condition):
            break
        var nested = runtime_eval_block(
            tokens,
            line.nested_start,
            line.nested_end,
            functions,
            frame,
            depth,
            diagnostics,
        )
        var nested_kind = nested.control.kind.copy()
        if nested_kind == "return" or nested_kind == "error":
            return nested.control.copy()
        if nested_kind == "break":
            break
        if nested_kind != "continue":
            last = nested.control.value.copy()
        iterations += 1
    if iterations >= 100000:
        runtime_add_diagnostic(
            diagnostics,
            String("B8114"),
            tokens[line.start].span.copy(),
            String("runtime while loop exceeded its execution limit"),
        )
        return runtime_error()
    return runtime_normal(last^)


def runtime_eval_line(
    tokens: List[SyntaxToken],
    line: RuntimeLine,
    functions: List[RuntimeFunction],
    mut frame: RuntimeFrame,
    depth: Int,
    mut diagnostics: DiagnosticBag,
) -> RuntimeStep:
    if line.start > line.end:
        return RuntimeStep(runtime_normal(runtime_unit()), line.next)
    var keyword = tokens[line.start].text.copy()
    if keyword == "for":
        return RuntimeStep(
            runtime_eval_for(tokens, line, functions, frame, depth, diagnostics),
            line.next,
        )
    if keyword == "continue":
        return RuntimeStep(runtime_continue(), line.next)
    if keyword == "break":
        return RuntimeStep(runtime_break(), line.next)
    if keyword == "defer" or keyword == "errdefer":
        # Cleanup scheduling is validated and lowered through KIR. The seed
        # runtime keeps this bounded action form effect-neutral until its
        # resource-call ABI is implemented.
        return RuntimeStep(runtime_normal(runtime_unit()), line.next)
    if keyword == "assert" or keyword == "debug_assert":
        var expression_index = line.start + 1
        var value = runtime_parse_expression(
            tokens,
            expression_index,
            line.end + 1,
            functions,
            frame,
            depth,
            diagnostics,
        )
        if not runtime_truthy(value):
            runtime_add_diagnostic(
                diagnostics,
                String("B8120"),
                tokens[line.start].span.copy(),
                String("runtime assertion failed"),
            )
            return RuntimeStep(runtime_error(), line.next)
        return RuntimeStep(runtime_normal(runtime_unit()), line.next)
    if keyword == "return":
        var expression_index = line.start + 1
        var value = runtime_unit()
        if expression_index <= line.end:
            value = runtime_parse_expression(
                tokens,
                expression_index,
                line.end + 1,
                functions,
                frame,
                depth,
                diagnostics,
            )
        if value.kind == "propagate":
            return RuntimeStep(
                runtime_return(runtime_result_error(value.result_error)),
                line.next,
            )
        return RuntimeStep(runtime_return(value^), line.next)

    var assignment = runtime_find_assignment(tokens, line.start, line.end + 1)
    var statement_start = line.start
    var name = String("")
    if keyword == "let" or keyword == "var":
        if line.start + 1 <= line.end and tokens[line.start + 1].kind == "WORD":
            name = tokens[line.start + 1].text.copy()
            statement_start = line.start + 2
        else:
            runtime_add_diagnostic(
                diagnostics,
                String("B8116"),
                tokens[line.start].span.copy(),
                String("binding statement is missing its name"),
            )
            return RuntimeStep(runtime_error(), line.next)
    else:
        if (
            assignment >= 0
            and (
                tokens[line.start].kind == "WORD"
                or tokens[line.start].text == "_"
            )
        ):
            name = tokens[line.start].text.copy()
            statement_start = line.start
    if assignment >= 0 and name.byte_length() > 0:
        var receiver_index = assignment + 1
        var expression_index = assignment + 1
        var value = runtime_parse_expression(
            tokens,
            expression_index,
            line.end + 1,
            functions,
            frame,
            depth,
            diagnostics,
        )
        if value.kind == "propagate":
            return RuntimeStep(
                runtime_return(runtime_result_error(value.result_error)),
                line.next,
            )
        var is_indexed_assignment = (
            assignment - statement_start == 4
            and tokens[statement_start + 1].text == "["
            and tokens[statement_start + 3].text == "]"
        )
        if is_indexed_assignment:
            var receiver = runtime_frame_get(frame, name.copy())
            var position_token = tokens[statement_start + 2].text.copy()
            if (
                not runtime_is_sequence(receiver)
                or receiver.item_kind != "int"
                or not runtime_is_decimal(position_token)
            ):
                runtime_add_diagnostic(
                    diagnostics,
                    String("B8116"),
                    tokens[statement_start].span.copy(),
                    String("runtime indexed assignment requires an integer sequence and index"),
                )
                return RuntimeStep(runtime_error(), line.next)
            var position = runtime_parse_decimal(position_token)
            if position < 0 or position >= len(receiver.int_items) or value.kind != "int":
                runtime_add_diagnostic(
                    diagnostics,
                    String("B8116"),
                    tokens[statement_start].span.copy(),
                    String("runtime indexed assignment is out of bounds or not an integer"),
                )
                return RuntimeStep(runtime_error(), line.next)
            var updated = receiver.copy()
            updated.int_items[position] = value.int_value
            runtime_frame_set(frame, name^, updated^)
            return RuntimeStep(runtime_normal(runtime_unit()), line.next)
        if runtime_assignment_additive(tokens, assignment, statement_start):
            var previous = runtime_frame_get(frame, name.copy())
            value = runtime_add(previous, value)
        elif runtime_assignment_subtractive(tokens, assignment, statement_start):
            var previous = runtime_frame_get(frame, name.copy())
            value = runtime_sub(previous, value)
        if (
            receiver_index + 2 <= line.end
            and tokens[receiver_index].kind == "WORD"
            and tokens[receiver_index + 1].text == "."
            and (
                tokens[receiver_index + 2].text == "append"
                or tokens[receiver_index + 2].text == "pop"
            )
        ):
            runtime_frame_set(
                frame,
                tokens[receiver_index].text.copy(),
                value.copy(),
            )
        runtime_frame_set(frame, name^, value^)
        return RuntimeStep(runtime_normal(runtime_unit()), line.next)

    var expression_index = line.start
    var value = runtime_parse_expression(
        tokens,
        expression_index,
        line.end + 1,
        functions,
        frame,
        depth,
        diagnostics,
    )
    if value.kind == "propagate":
        return RuntimeStep(
            runtime_return(runtime_result_error(value.result_error)),
            line.next,
        )
    if runtime_is_sequence(value) and line.start + 2 <= line.end:
        if tokens[line.start].kind == "WORD" and tokens[line.start + 1].text == ".":
            var method = tokens[line.start + 2].text.copy()
            if method == "append" or method == "pop":
                if value.kind == "array":
                    runtime_add_diagnostic(
                        diagnostics,
                        String("B8116"),
                        runtime_zero_span(),
                        String("fixed arrays do not grow; use List.from(array) for growable storage"),
                    )
                    return RuntimeStep(runtime_error(), line.next)
                runtime_frame_set(frame, tokens[line.start].text.copy(), value^)
                return RuntimeStep(runtime_normal(runtime_unit()), line.next)
    return RuntimeStep(runtime_normal(value^), line.next)


def runtime_eval_block(
    tokens: List[SyntaxToken],
    start: Int,
    end: Int,
    functions: List[RuntimeFunction],
    mut frame: RuntimeFrame,
    depth: Int,
    mut diagnostics: DiagnosticBag,
) -> RuntimeStep:
    var current = start
    var last = runtime_unit()
    while current < end:
        var line = runtime_next_line(tokens, current, end)
        if line.start >= end or line.start > line.end:
            break
        var step: RuntimeStep
        if tokens[line.start].text == "if":
            step = runtime_eval_if_chain(
                tokens,
                line^,
                end,
                functions,
                frame,
                depth,
                diagnostics,
            )
        elif tokens[line.start].text == "while":
            step = RuntimeStep(
                runtime_eval_while(
                    tokens,
                    line^,
                    functions,
                    frame,
                    depth,
                    diagnostics,
                ),
                line.next,
            )
        else:
            step = runtime_eval_line(
                tokens,
                line^,
                functions,
                frame,
                depth,
                diagnostics,
            )
        if (
            step.control.kind == "return"
            or step.control.kind == "error"
            or step.control.kind == "break"
        ):
            return step^
        if step.control.kind == "continue":
            return step^
        last = step.control.value.copy()
        if step.next <= current:
            runtime_add_diagnostic(
                diagnostics,
                String("B8116"),
                runtime_zero_span(),
                String("runtime statement did not advance"),
            )
            return RuntimeStep(runtime_error(), end)
        current = step.next
    return RuntimeStep(runtime_normal(last^), end)


def runtime_eval_function(
    functions: List[RuntimeFunction],
    index: Int,
    mut frame: RuntimeFrame,
    depth: Int,
    mut diagnostics: DiagnosticBag,
) -> RuntimeControl:
    var body = runtime_token_list_copy(functions[index].body)
    var start = 0
    while start < len(body) and body[start].kind != "INDENT":
        start += 1
    if start >= len(body):
        runtime_add_diagnostic(
            diagnostics,
            String("B8112"),
            functions[index].span.copy(),
            String("runtime function body is missing"),
        )
        return runtime_error()
    var end = len(body)
    var layout_depth = 1
    for cursor in range(start + 1, len(body)):
        if body[cursor].kind == "INDENT":
            layout_depth += 1
        elif body[cursor].kind == "DEDENT":
            layout_depth -= 1
            if layout_depth == 0:
                end = cursor
                break
    var evaluated = runtime_eval_block(
        body,
        start + 1,
        end,
        functions,
        frame,
        depth,
        diagnostics,
    )
    var result = evaluated.control.copy()
    return result^


def execute_runtime(
    sources: List[ModuleSource],
    entry: String,
    args: List[RuntimeValue],
) -> RuntimeExecutionReport:
    var report = RuntimeExecutionReport(entry.copy())
    var functions = collect_runtime_functions(sources, report.diagnostics)
    report.functions = len(functions)
    var target = runtime_find_function(functions, entry)
    if target < 0:
        runtime_add_diagnostic(
            report.diagnostics,
            String("B8113"),
            runtime_zero_span(),
            String("runtime entry function is missing"),
        )
        return report^
    if len(args) != len(functions[target].parameters):
        runtime_add_diagnostic(
            report.diagnostics,
            String("B8117"),
            functions[target].span.copy(),
            String("runtime entry argument count does not match the function"),
        )
        return report^
    var frame = RuntimeFrame()
    for index in range(len(args)):
        runtime_frame_set(
            frame,
            functions[target].parameters[index].copy(),
            args[index].copy(),
        )
    if len(report.diagnostics.records) == 0:
        var control = runtime_eval_function(
            functions,
            target,
            frame,
            0,
            report.diagnostics,
        )
        report.value = control.value.copy()
        if control.kind == "continue" or control.kind == "break":
            runtime_add_diagnostic(
                report.diagnostics,
                String("B8119"),
                functions[target].span.copy(),
                String("loop control escaped the runtime entry function"),
            )
    return report^
