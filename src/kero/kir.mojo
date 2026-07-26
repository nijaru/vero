from kero.diagnostics import Diagnostic, DiagnosticBag
from kero.source import SourceId, SourceSpan


struct KirOperation(Movable):
    var opcode: String
    var result: Int
    var left: Int
    var right: Int
    var type_name: String
    var literal: String
    var known: String
    var known_zero: Bool
    var span: SourceSpan

    def __init__(
        out self,
        var opcode: String,
        result: Int,
        left: Int,
        right: Int,
        var type_name: String,
        var literal: String,
        var known: String,
        known_zero: Bool,
        var span: SourceSpan,
    ):
        self.opcode = opcode^
        self.result = result
        self.left = left
        self.right = right
        self.type_name = type_name^
        self.literal = literal^
        self.known = known^
        self.known_zero = known_zero
        self.span = span^

    def copy(self) -> KirOperation:
        return KirOperation(
            self.opcode.copy(),
            self.result,
            self.left,
            self.right,
            self.type_name.copy(),
            self.literal.copy(),
            self.known.copy(),
            self.known_zero,
            self.span.copy(),
        )


struct KirBlock(Movable):
    var id: Int
    var operations: List[KirOperation]
    var terminator: String
    var return_value: Int
    var span: SourceSpan

    def __init__(out self, id: Int, var span: SourceSpan):
        self.id = id
        self.operations = []
        self.terminator = String("")
        self.return_value = -1
        self.span = span^

    def copy(self) -> KirBlock:
        var copied = KirBlock(self.id, self.span.copy())
        copied.terminator = self.terminator.copy()
        copied.return_value = self.return_value
        for index in range(len(self.operations)):
            copied.operations.append(self.operations[index].copy())
        return copied^


struct KirModule(Movable):
    var schema: String
    var source: SourceId
    var function_name: String
    var blocks: List[KirBlock]
    var diagnostics: DiagnosticBag

    def __init__(out self, source: SourceId, var function_name: String):
        self.schema = String("kero.kir.v0")
        self.source = source.copy()
        self.function_name = function_name^
        self.blocks = []
        self.diagnostics = DiagnosticBag()

    def is_valid(self) -> Bool:
        if len(self.diagnostics.records) != 0 or len(self.blocks) != 1:
            return False
        var block = self.blocks[0].copy()
        if block.terminator != "return":
            return False
        if block.return_value < 0 or block.return_value >= len(block.operations):
            return False
        for index in range(len(block.operations)):
            var operation = block.operations[index].copy()
            if operation.result != index:
                return False
            if operation.opcode == "const":
                if operation.left != -1 or operation.right != -1:
                    return False
            elif (
                operation.opcode == "add"
                or operation.opcode == "sub"
                or operation.opcode == "mul"
                or operation.opcode == "div"
                or operation.opcode == "rem"
            ):
                if (
                    operation.left < 0
                    or operation.left >= index
                    or operation.right < 0
                    or operation.right >= index
                ):
                    return False
            else:
                return False
        return True

    def canonical(self) -> String:
        var result = "schema=" + self.schema + "\n"
        result += "source=" + String(self.source.raw) + "\n"
        result += "function=" + self.function_name + "\n"
        for block_index in range(len(self.blocks)):
            result += "block=" + String(self.blocks[block_index].id) + "\n"
            for operation_index in range(len(self.blocks[block_index].operations)):
                var operation = self.blocks[block_index].operations[operation_index].copy()
                result += "op=" + operation.opcode
                result += " result=" + String(operation.result)
                result += " left=" + String(operation.left)
                result += " right=" + String(operation.right)
                result += " type=" + operation.type_name
                result += " literal=" + operation.literal
                result += " origin=" + String(operation.span.start)
                result += ":" + String(operation.span.end) + "\n"
            result += "terminator=" + self.blocks[block_index].terminator
            result += " value=" + String(self.blocks[block_index].return_value)
            result += "\n"
        for index in range(len(self.diagnostics.records)):
            result += "diagnostic=" + self.diagnostics.records[index].code
            result += "\n"
        return result


struct KirExecutionResult(Movable):
    var value: Int
    var diagnostics: DiagnosticBag

    def __init__(out self):
        self.value = 0
        self.diagnostics = DiagnosticBag()

    def is_valid(self) -> Bool:
        return len(self.diagnostics.records) == 0


def kir_add_diagnostic(
    mut diagnostics: DiagnosticBag,
    code: String,
    span: SourceSpan,
    message: String,
):
    diagnostics.add(Diagnostic(code.copy(), span.copy(), message.copy()))


def kir_operation(
    opcode: String,
    result: Int,
    left: Int,
    right: Int,
    literal: String,
    known: String,
    known_zero: Bool,
    span: SourceSpan,
) -> KirOperation:
    return KirOperation(
        opcode,
        result,
        left,
        right,
        String("I32"),
        literal,
        known,
        known_zero,
        span.copy(),
    )


def scalar_kir_opcode(operator: String) -> String:
    if operator == "+":
        return String("add")
    if operator == "-":
        return String("sub")
    if operator == "*":
        return String("mul")
    if operator == "/":
        return String("div")
    return String("rem")


def build_scalar_kir(
    source: SourceId,
    function_name: String,
    postfix_text: List[String],
    postfix_kind: List[String],
    postfix_spans: List[SourceSpan],
) -> KirModule:
    var module = KirModule(source, function_name)
    var block = KirBlock(0, SourceSpan(source.copy(), 0, 0))
    var values: List[Int] = []
    var known_values: List[String] = []
    var values_are_zero: List[Bool] = []
    var next_result = 0

    for index in range(len(postfix_text)):
        if postfix_kind[index] == "literal":
            var literal = postfix_text[index].copy()
            block.operations.append(
                kir_operation(
                    String("const"),
                    next_result,
                    -1,
                    -1,
                    literal.copy(),
                    literal.copy(),
                    literal == "0" or literal == "-0",
                    postfix_spans[index].copy(),
                )
            )
            values.append(next_result)
            known_values.append(literal^)
            values_are_zero.append(postfix_text[index] == "0" or postfix_text[index] == "-0")
            next_result += 1
            continue

        if len(values) < 2:
            kir_add_diagnostic(
                module.diagnostics,
                String("KIR1001"),
                postfix_spans[index].copy(),
                String("KIR scalar operation is missing an operand"),
            )
            return module^

        var right = values[len(values) - 1]
        _ = values.pop()
        var right_known = known_values[len(known_values) - 1].copy()
        _ = known_values.pop()
        var right_is_zero = values_are_zero[len(values_are_zero) - 1]
        _ = values_are_zero.pop()
        var left = values[len(values) - 1]
        _ = values.pop()
        var left_known = known_values[len(known_values) - 1].copy()
        _ = known_values.pop()
        var left_is_zero = values_are_zero[len(values_are_zero) - 1]
        _ = values_are_zero.pop()

        if (
            (postfix_text[index] == "/" or postfix_text[index] == "%")
            and right_is_zero
        ):
            kir_add_diagnostic(
                module.diagnostics,
                String("M9011"),
                postfix_spans[index].copy(),
                String("scalar KIR rejects a statically known zero divisor"),
            )
            return module^

        var known = String("")
        if postfix_text[index] == "-" and left_known.byte_length() > 0 and left_known == right_known:
            known = String("0")
        elif postfix_text[index] == "+" and left_is_zero:
            known = right_known.copy()
        elif postfix_text[index] == "+" and right_is_zero:
            known = left_known.copy()
        elif postfix_text[index] == "-" and right_is_zero:
            known = left_known.copy()
        elif postfix_text[index] == "*" and (left_is_zero or right_is_zero):
            known = String("0")
        elif (postfix_text[index] == "/" or postfix_text[index] == "%") and left_is_zero:
            known = String("0")

        block.operations.append(
            kir_operation(
                scalar_kir_opcode(postfix_text[index]),
                next_result,
                left,
                right,
                String(""),
                known.copy(),
                known == "0",
                postfix_spans[index].copy(),
            )
        )
        values.append(next_result)
        var operation_is_zero = known == "0"
        known_values.append(known^)
        values_are_zero.append(operation_is_zero)
        next_result += 1

    if len(values) != 1:
        kir_add_diagnostic(
            module.diagnostics,
            String("KIR1002"),
            SourceSpan(source.copy(), 0, 0),
            String("KIR scalar block must produce exactly one value"),
        )
        return module^

    block.terminator = String("return")
    block.return_value = values[0]
    module.blocks.append(block^)
    return module^


def kir_parse_integer(text: String) -> Int:
    var negative = False
    var digits = text.copy()
    if digits.byte_length() > 0 and digits[byte=0] == "-":
        negative = True
        digits = String(digits[byte=1 : digits.byte_length()])
    var result = 0
    for item in digits.codepoint_slices():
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
    if negative:
        return -result
    return result


def execute_scalar_kir(module: KirModule) -> KirExecutionResult:
    var result = KirExecutionResult()
    if not module.is_valid() or len(module.blocks) != 1:
        kir_add_diagnostic(
            result.diagnostics,
            String("KIR1003"),
            SourceSpan(module.source.copy(), 0, 0),
            String("cannot execute invalid scalar KIR"),
        )
        return result^

    var block = module.blocks[0].copy()
    var values: List[Int] = []
    for index in range(len(block.operations)):
        var operation = block.operations[index].copy()
        if operation.opcode == "const":
            values.append(kir_parse_integer(operation.literal))
            continue
        if operation.left < 0 or operation.right < 0:
            kir_add_diagnostic(
                result.diagnostics,
                String("KIR1004"),
                operation.span.copy(),
                String("scalar KIR operation has invalid operands"),
            )
            return result^
        var left = values[operation.left]
        var right = values[operation.right]
        var computed: Int
        if operation.opcode == "add":
            computed = left + right
        elif operation.opcode == "sub":
            computed = left - right
        elif operation.opcode == "mul":
            computed = left * right
        elif operation.opcode == "div":
            if right == 0:
                kir_add_diagnostic(
                    result.diagnostics,
                    String("KIR1005"),
                    operation.span.copy(),
                    String("scalar KIR division by zero"),
                )
                return result^
            computed = left / right
        elif operation.opcode == "rem":
            if right == 0:
                kir_add_diagnostic(
                    result.diagnostics,
                    String("KIR1005"),
                    operation.span.copy(),
                    String("scalar KIR remainder by zero"),
                )
                return result^
            computed = left % right
        else:
            kir_add_diagnostic(
                result.diagnostics,
                String("KIR1006"),
                operation.span.copy(),
                String("unknown scalar KIR operation"),
            )
            return result^
        values.append(computed)

    if block.terminator != "return" or block.return_value < 0 or block.return_value >= len(values):
        kir_add_diagnostic(
            result.diagnostics,
            String("KIR1007"),
            block.span.copy(),
            String("scalar KIR block has an invalid return terminator"),
        )
        return result^
    result.value = values[block.return_value]
    return result^
