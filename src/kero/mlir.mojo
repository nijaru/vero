from kero.cleanup import analyze_cleanup
from kero.compiler_host import ProcessResponse
from kero.diagnostics import Diagnostic, DiagnosticBag
from kero.kir import (
    KirScalarBinding,
    KirModule,
    build_call_kir,
    build_conditional_kir,
    build_nested_conditional_kir,
    build_loop_kir,
    build_accumulator_loop_kir,
    build_owned_collection_kir,
    build_owned_collection_branch_kir,
    build_cleanup_result_kir,
    build_cleanup_result_kir_with_actions,
    build_result_propagation_kir,
    build_result_call_propagation_kir,
    build_scalar_kir,
    kir_integer_literal_is_valid,
    build_scalar_kir_with_bindings,
    kir_parse_integer,
)
from kero.source import SourceId, SourceSpan
from kero.syntax import SyntaxNode, SyntaxToken, SyntaxTree


struct MlirToolchain(Movable):
    var optimizer: String
    var translator: String
    var linker: String
    var target: String
    var cwd: String

    def __init__(
        out self,
        var optimizer: String,
        var translator: String,
        var linker: String,
        var target: String,
        var cwd: String,
    ):
        self.optimizer = optimizer^
        self.translator = translator^
        self.linker = linker^
        self.target = target^
        self.cwd = cwd^


struct MlirOperation(Movable):
    var opcode: String
    var result: String
    var operands: String
    var span: SourceSpan

    def __init__(
        out self,
        var opcode: String,
        var result: String,
        var operands: String,
        var span: SourceSpan,
    ):
        self.opcode = opcode^
        self.result = result^
        self.operands = operands^
        self.span = span^


struct MlirModule(Movable):
    var target: String
    var source: SourceId
    var kir: KirModule
    var text: String
    var operations: List[MlirOperation]
    var diagnostics: DiagnosticBag

    def __init__(out self, var target: String, source: SourceId):
        self.target = target^
        self.source = source.copy()
        self.kir = KirModule(source.copy(), String(""))
        self.text = String("")
        self.operations = []
        self.diagnostics = DiagnosticBag()

    def is_valid(self) -> Bool:
        return len(self.diagnostics.records) == 0


struct MlirPlan(Movable):
    var module: String
    var commands: List[String]
    var target: String
    var cwd: String
    var invokes_mojo: Bool
    var diagnostics: DiagnosticBag

    def __init__(out self, var module: String, var target: String, var cwd: String):
        self.module = module^
        self.commands = []
        self.target = target^
        self.cwd = cwd^
        self.invokes_mojo = False
        self.diagnostics = DiagnosticBag()

    def is_valid(self) -> Bool:
        return len(self.diagnostics.records) == 0 and not self.invokes_mojo

    def explain(self) -> String:
        var result = "target=" + self.target + "\n"
        result += "cwd=" + self.cwd + "\n"
        for index in range(len(self.commands)):
            result += "command=" + self.commands[index] + "\n"
        return result


struct MlirRunResult(Movable):
    var exit_code: Int
    var stdout: String
    var stderr: String
    var complete: Bool
    var invoked_mojo: Bool

    def __init__(
        out self,
        exit_code: Int,
        var stdout: String,
        var stderr: String,
        complete: Bool,
        invoked_mojo: Bool,
    ):
        self.exit_code = exit_code
        self.stdout = stdout^
        self.stderr = stderr^
        self.complete = complete
        self.invoked_mojo = invoked_mojo


struct ScalarPostfix(Movable):
    var text: List[String]
    var kind: List[String]
    var spans: List[SourceSpan]
    var diagnostics: DiagnosticBag

    def __init__(out self):
        self.text = []
        self.kind = []
        self.spans = []
        self.diagnostics = DiagnosticBag()

    def is_valid(self) -> Bool:
        return len(self.diagnostics.records) == 0

    def into_binding(mut self, name: String) -> KirScalarBinding:
        var text = self.text^
        var kind = self.kind^
        var spans = self.spans^
        self.text = []
        self.kind = []
        self.spans = []
        return KirScalarBinding(name, text^, kind^, spans^)


def lower_kir_module(var kir: KirModule, target: MlirToolchain) -> MlirModule:
    var module = MlirModule(target.target.copy(), kir.source.copy())
    module.kir = kir^
    # Direct MLIR v0 covers the integer scalar subset only; reject struct
    # operations cleanly instead of emitting malformed text.
    for function_index in range(len(module.kir.functions)):
        var guarded_function = module.kir.functions[function_index].copy()
        for block_index in range(len(guarded_function.blocks)):
            var guarded_block = guarded_function.blocks[block_index].copy()
            for operation_index in range(len(guarded_block.operations)):
                var guarded_opcode = guarded_block.operations[operation_index].opcode
                if (
                    guarded_opcode == "struct_new"
                    or guarded_opcode == "member_load"
                    or guarded_opcode == "member_store"
                ):
                    add_mlir_diagnostic(
                        module.diagnostics,
                        "M9060",
                        "direct MLIR v0 does not lower struct operations",
                    )
                    return module^
    if not module.kir.is_valid():
        for index in range(len(module.kir.diagnostics.records)):
            var message = module.kir.diagnostics.records[index].message.copy()
            if module.kir.diagnostics.records[index].code == "M9011":
                message = String("scalar MLIR v0 rejects a statically known zero divisor")
            add_mlir_diagnostic(
                module.diagnostics,
                module.kir.diagnostics.records[index].code.copy(),
                message^,
            )
        if len(module.diagnostics.records) == 0:
            add_mlir_diagnostic(
                module.diagnostics,
                "M9012",
                "cannot lower invalid KIR",
            )
        return module^

    var text = "module attributes {llvm.target_triple = \""
    text += target.target + "\"} {\n"
    for function_index in range(len(module.kir.functions)):
        var function = module.kir.functions[function_index].copy()
        text += "  func.func @" + function.name + "("
        for parameter_index in range(function.parameter_count):
            if parameter_index > 0:
                text += ", "
            text += "%arg" + String(parameter_index) + ": i32"
        if function.result_type == "Result[I32,I32]":
            text += ") -> (i32, i1) {\n"
        else:
            text += ") -> i32 {\n"
        var value_names: List[String] = []
        var value_result_tags: List[String] = []
        var value_memref_types: List[String] = []
        var pending_call_operands: List[String] = []
        var call_operand_count = 0
        for block_index in range(len(function.blocks)):
            var block = function.blocks[block_index].copy()
            var block_argument_count = 0
            for block_operation_index in range(len(block.operations)):
                if block.operations[block_operation_index].opcode != "block_arg":
                    break
                block_argument_count += 1
            if not (function.parameter_count > 0 and block.id == 0):
                text += "    ^bb" + String(block.id)
                if block_argument_count > 0:
                    text += " ("
                    for argument_index in range(block_argument_count):
                        if argument_index > 0:
                            text += ", "
                        text += "%bb" + String(block.id) + "_arg" + String(argument_index) + ": i32"
                    text += ")"
                text += ":\n"
            for operation_index in range(len(block.operations)):
                var kir_op = block.operations[operation_index].copy()
                var result_name = "%v" + String(kir_op.result)
                var operation_name: String
                var operands: String
                var operand_type = String("i32")
                if kir_op.opcode == "param":
                    result_name = "%arg" + kir_op.literal
                    value_names.append(result_name^)
                    value_result_tags.append(String(""))
                    value_memref_types.append(String(""))
                    continue
                if kir_op.opcode == "block_arg":
                    result_name = "%bb" + String(block.id) + "_arg" + kir_op.literal
                    value_names.append(result_name^)
                    value_result_tags.append(String(""))
                    value_memref_types.append(String(""))
                    continue
                var memref_type = String("")
                if kir_op.opcode == "const":
                    result_name = "%k" + String(kir_op.result)
                    operation_name = String("arith.constant")
                    operands = kir_op.literal.copy()
                elif kir_op.opcode == "alloc":
                    result_name = "%m" + String(kir_op.result)
                    operation_name = String("memref.alloc")
                    memref_type = String("memref<") + kir_op.literal + "xi32>"
                    operands = String("")
                elif kir_op.opcode == "load":
                    result_name = "%v" + String(kir_op.result)
                    operation_name = String("affine.load")
                    memref_type = value_memref_types[kir_op.left].copy()
                    operands = value_names[kir_op.left] + "[" + kir_op.literal + "]"
                elif kir_op.opcode == "store":
                    result_name = String("")
                    operation_name = String("affine.store")
                    memref_type = value_memref_types[kir_op.left].copy()
                    operands = (
                        value_names[kir_op.right]
                        + ", "
                        + value_names[kir_op.left]
                        + "["
                        + kir_op.literal
                        + "]"
                    )
                elif kir_op.opcode == "drop":
                    result_name = String("")
                    operation_name = String("memref.dealloc")
                    memref_type = value_memref_types[kir_op.left].copy()
                    operands = value_names[kir_op.left].copy()
                elif kir_op.opcode == "cleanup":
                    result_name = String("")
                    operation_name = String("func.call")
                    operands = String("")
                elif (
                    kir_op.opcode == "cmp_gt"
                    or kir_op.opcode == "cmp_lt"
                ):
                    operation_name = String("arith.cmpi")
                    var comparison = String("sgt, ")
                    if kir_op.opcode == "cmp_lt":
                        comparison = String("slt, ")
                    operands = (
                        comparison
                        + value_names[kir_op.left]
                        + ", "
                        + value_names[kir_op.right]
                    )
                elif kir_op.opcode == "arg":
                    pending_call_operands.append(value_names[kir_op.left].copy())
                    # Keep value_names positionally aligned with result ids.
                    value_names.append(String(""))
                    value_result_tags.append(String(""))
                    value_memref_types.append(String(""))
                    continue
                elif kir_op.opcode == "call":
                    operation_name = String("func.call")
                    operands = String("")
                    for operand_index in range(len(pending_call_operands)):
                        if operand_index > 0:
                            operands += ", "
                        operands += pending_call_operands[operand_index]
                    call_operand_count = len(pending_call_operands)
                    pending_call_operands.clear()
                elif kir_op.opcode == "result_ok" or kir_op.opcode == "result_err":
                    result_name = value_names[kir_op.left].copy()
                    operands = String("1")
                    if kir_op.opcode == "result_err":
                        operands = String("0")
                    value_result_tags.append("%r" + String(kir_op.result) + "_tag")
                    value_names.append(result_name.copy())
                    value_memref_types.append(String(""))
                    text += "      %r" + String(kir_op.result) + "_tag = arith.constant " + operands + " : i1"
                    text += " " + location(kir_op.span) + "\n"
                    continue
                elif kir_op.opcode == "result_tag":
                    result_name = value_result_tags[kir_op.left].copy()
                    value_names.append(result_name.copy())
                    value_result_tags.append(String(""))
                    value_memref_types.append(String(""))
                    continue
                elif kir_op.opcode == "result_value" or kir_op.opcode == "result_error":
                    result_name = value_names[kir_op.left].copy()
                    value_names.append(result_name.copy())
                    value_result_tags.append(String(""))
                    value_memref_types.append(String(""))
                    continue
                else:
                    operation_name = kir_mlir_operation(kir_op.opcode)
                    operands = (
                        value_names[kir_op.left]
                        + ", "
                        + value_names[kir_op.right]
                    )
                if kir_op.opcode == "alloc":
                    text += "      " + result_name + " = memref.alloc() : " + memref_type
                elif kir_op.opcode == "load":
                    text += "      " + result_name + " = affine.load " + operands + " : " + memref_type
                elif kir_op.opcode == "store":
                    text += "      affine.store " + operands + " : " + memref_type
                elif kir_op.opcode == "drop":
                    text += "      memref.dealloc " + operands + " : " + memref_type
                elif kir_op.opcode == "cleanup":
                    text += "      func.call @kero_cleanup_" + function.name + "_" + String(kir_op.result) + "() : () -> ()"
                else:
                    if kir_op.opcode == "call" and kir_op.type_name == "Result[I32,I32]":
                        text += "      " + result_name + ", %r" + String(kir_op.result) + "_tag = " + operation_name
                    else:
                        text += "      " + result_name + " = " + operation_name
                    if kir_op.opcode == "call":
                        text += " @" + kir_op.literal + "(" + operands + ")"
                        var call_signature = String("")
                        for signature_index in range(call_operand_count):
                            if signature_index > 0:
                                call_signature += ", "
                            call_signature += "i32"
                        if kir_op.type_name == "Result[I32,I32]":
                            text += " : (" + call_signature + ") -> (i32, i1)"
                        else:
                            text += " : (" + call_signature + ") -> i32"
                    else:
                        text += " " + operands + " : " + operand_type
                text += " " + location(kir_op.span) + "\n"
                module.operations.append(
                    MlirOperation(
                        operation_name.copy(),
                        result_name.copy(),
                        operands.copy(),
                        kir_op.span.copy(),
                    )
                )
                value_names.append(result_name^)
                if kir_op.opcode == "call" and kir_op.type_name == "Result[I32,I32]":
                    value_result_tags.append("%r" + String(kir_op.result) + "_tag")
                else:
                    value_result_tags.append(String(""))
                value_memref_types.append(memref_type^)

            if block.terminator == "return":
                text += "      return "
                text += value_names[block.return_value]
                if function.result_type == "Result[I32,I32]":
                    text += ", " + value_result_tags[block.return_value] + " : i32, i1 "
                else:
                    text += " : i32 "
                text += location(block.span) + "\n"
            elif block.terminator == "jump":
                text += "      cf.br ^bb" + String(block.target_block)
                if len(block.target_values) > 0:
                    text += "("
                    for argument_index in range(len(block.target_values)):
                        if argument_index > 0:
                            text += ", "
                        text += value_names[block.target_values[argument_index]]
                    text += " : "
                    for argument_index in range(len(block.target_values)):
                        if argument_index > 0:
                            text += ", "
                        text += "i32"
                    text += ")"
                text += " " + location(block.span) + "\n"
            else:
                text += "      cf.cond_br "
                text += value_names[block.condition]
                text += ", ^bb" + String(block.true_block)
                text += ", ^bb" + String(block.false_block)
                text += " " + location(block.span) + "\n"
        text += "  }\n"
    for function_index in range(len(module.kir.functions)):
        var function = module.kir.functions[function_index].copy()
        for block_index in range(len(function.blocks)):
            var block = function.blocks[block_index].copy()
            for operation_index in range(len(block.operations)):
                var kir_op = block.operations[operation_index].copy()
                if kir_op.opcode == "cleanup":
                    text += "  func.func private @kero_cleanup_" + function.name + "_" + String(kir_op.result) + "() {\n"
                    text += "    return\n"
                    text += "  }\n"
    text += "}\n"
    module.text = text^
    return module^


def lower_nested_conditional_module(
    tree: SyntaxTree,
    target: MlirToolchain,
) -> MlirModule:
    var module = MlirModule(target.target.copy(), tree.nodes[0].span.source.copy())
    var function_index = -1
    var function_count = 0
    for index in range(1, len(tree.nodes)):
        if tree.nodes[index].kind == "function_decl":
            function_index = index
            function_count += 1
    if function_count != 1:
        add_mlir_diagnostic(
            module.diagnostics,
            "M9017",
            "nested conditional MLIR v0 requires exactly one function",
        )
        return module^
    var function = SyntaxNode(
        tree.nodes[function_index].kind.copy(),
        tree.nodes[function_index].span.copy(),
        tree.nodes[function_index].parent,
        tree.nodes[function_index].first_token,
        tree.nodes[function_index].last_token,
    )
    if (
        mlir_function_name(tree, function) != "main"
        or scalar_parameter_count(tree, function) != 0
        or scalar_return_type(tree, function) != "I32"
    ):
        add_mlir_diagnostic(
            module.diagnostics,
            "M9017",
            "nested conditional MLIR v0 requires `main() -> I32`",
        )
        return module^

    var function_suite = -1
    for index in range(1, len(tree.nodes)):
        if (
            tree.nodes[index].kind == "suite"
            and tree.nodes[index].parent == function_index
        ):
            function_suite = index
            break
    var outer_if = -1
    for index in range(1, len(tree.nodes)):
        if (
            tree.nodes[index].kind == "if_expression"
            and tree.nodes[index].parent == function_suite
        ):
            outer_if = index
            break
    if function_suite < 0 or outer_if < 0:
        add_mlir_diagnostic(
            module.diagnostics,
            "M9017",
            "nested conditional MLIR v0 requires a top-level if expression",
        )
        return module^

    var outer_then_suite = -1
    var outer_else_clause = -1
    for index in range(1, len(tree.nodes)):
        if tree.nodes[index].parent != outer_if:
            continue
        if tree.nodes[index].kind == "suite" and outer_then_suite < 0:
            outer_then_suite = index
        elif tree.nodes[index].kind == "else_clause":
            outer_else_clause = index
    var outer_else_suite = -1
    if outer_else_clause >= 0:
        for index in range(1, len(tree.nodes)):
            if (
                tree.nodes[index].kind == "suite"
                and tree.nodes[index].parent == outer_else_clause
            ):
                outer_else_suite = index
                break
    var inner_if = -1
    for index in range(1, len(tree.nodes)):
        if (
            tree.nodes[index].kind == "if_expression"
            and tree.nodes[index].parent == outer_then_suite
        ):
            inner_if = index
            break
    if outer_then_suite < 0 or outer_else_suite < 0 or inner_if < 0:
        add_mlir_diagnostic(
            module.diagnostics,
            "M9017",
            "nested conditional MLIR v0 requires an inner if and outer else",
        )
        return module^

    var inner_then_suite = -1
    var inner_else_clause = -1
    for index in range(1, len(tree.nodes)):
        if tree.nodes[index].parent != inner_if:
            continue
        if tree.nodes[index].kind == "suite" and inner_then_suite < 0:
            inner_then_suite = index
        elif tree.nodes[index].kind == "else_clause":
            inner_else_clause = index
    var inner_else_suite = -1
    if inner_else_clause >= 0:
        for index in range(1, len(tree.nodes)):
            if (
                tree.nodes[index].kind == "suite"
                and tree.nodes[index].parent == inner_else_clause
            ):
                inner_else_suite = index
                break
    if inner_then_suite < 0 or inner_else_suite < 0:
        add_mlir_diagnostic(
            module.diagnostics,
            "M9017",
            "nested conditional MLIR v0 requires direct inner then and else returns",
        )
        return module^

    var outer_values = nested_conditional_values(tree, outer_if)
    var inner_values = nested_conditional_values(tree, inner_if)
    if len(outer_values) != 2 or len(inner_values) != 2:
        add_mlir_diagnostic(
            module.diagnostics,
            "M9018",
            "nested conditional MLIR v0 supports only integer `>` conditions",
        )
        return module^
    var inner_then_value = conditional_return_value(tree, inner_then_suite)
    var inner_else_value = conditional_return_value(tree, inner_else_suite)
    var outer_else_value = conditional_return_value(tree, outer_else_suite)
    if inner_then_value < 0 or inner_else_value < 0 or outer_else_value < 0:
        add_mlir_diagnostic(
            module.diagnostics,
            "M9019",
            "nested conditional MLIR v0 suites require one integer return",
        )
        return module^

    var kir = build_nested_conditional_kir(
        tree.nodes[0].span.source.copy(),
        mlir_function_name(tree, function),
        outer_values[0],
        outer_values[1],
        inner_values[0],
        inner_values[1],
        inner_then_value,
        inner_else_value,
        outer_else_value,
        tree.nodes[outer_if].span.copy(),
        tree.nodes[inner_if].span.copy(),
        tree.nodes[inner_then_suite].span.copy(),
        tree.nodes[inner_else_suite].span.copy(),
        tree.nodes[outer_else_suite].span.copy(),
    )
    return lower_kir_module(kir^, target)


def lower_conditional_module(tree: SyntaxTree, target: MlirToolchain) -> MlirModule:
    var function_index = -1
    var function_count = 0
    for index in range(1, len(tree.nodes)):
        if tree.nodes[index].kind == "function_decl":
            function_index = index
            function_count += 1
    if function_count != 1:
        var invalid = MlirModule(target.target.copy(), tree.nodes[0].span.source.copy())
        add_mlir_diagnostic(
            invalid.diagnostics,
            "M9004",
            "conditional MLIR v0 requires exactly one function",
        )
        return invalid^

    var function = SyntaxNode(
        tree.nodes[function_index].kind.copy(),
        tree.nodes[function_index].span.copy(),
        tree.nodes[function_index].parent,
        tree.nodes[function_index].first_token,
        tree.nodes[function_index].last_token,
    )
    var function_name = mlir_function_name(tree, function)
    var function_suite = -1
    for index in range(1, len(tree.nodes)):
        if (
            tree.nodes[index].kind == "suite"
            and tree.nodes[index].parent == function_index
        ):
            function_suite = index
            break
    if function_suite < 0:
        var missing_function_suite = MlirModule(
            target.target.copy(),
            tree.nodes[0].span.source.copy(),
        )
        add_mlir_diagnostic(
            missing_function_suite.diagnostics,
            "M9014",
            "conditional MLIR v0 requires a function suite",
        )
        return missing_function_suite^
    var if_index = -1
    var else_index = -1
    var then_suite = -1
    var else_suite = -1
    for index in range(1, len(tree.nodes)):
        if tree.nodes[index].kind == "if_expression":
            if tree.nodes[index].span.start >= function.span.start and tree.nodes[index].span.end <= function.span.end:
                if_index = index
                break
    if if_index < 0:
        var missing = MlirModule(target.target.copy(), tree.nodes[0].span.source.copy())
        add_mlir_diagnostic(missing.diagnostics, "M9013", "conditional MLIR v0 requires an if expression")
        return missing^
    for index in range(1, len(tree.nodes)):
        if tree.nodes[index].parent != if_index:
            continue
        if tree.nodes[index].kind == "suite" and then_suite < 0:
            then_suite = index
        elif tree.nodes[index].kind == "else_clause":
            else_index = index
    if else_index >= 0:
        for index in range(1, len(tree.nodes)):
            if tree.nodes[index].parent == else_index and tree.nodes[index].kind == "suite":
                else_suite = index
                break
    if then_suite < 0 or else_suite < 0:
        var incomplete = MlirModule(target.target.copy(), tree.nodes[0].span.source.copy())
        add_mlir_diagnostic(incomplete.diagnostics, "M9014", "conditional MLIR v0 requires direct then and else return suites")
        return incomplete^

    var condition_left = 0
    var condition_right = 0
    var condition_operator = String("")
    var colon = -1
    for index in range(tree.nodes[if_index].first_token, tree.nodes[if_index].last_token + 1):
        if tree.lexed.tokens[index].text == ":":
            colon = index
            break
    var condition_tokens = 0
    if colon > tree.nodes[if_index].first_token:
        var values: List[Int] = []
        for index in range(tree.nodes[if_index].first_token + 1, colon):
            var token = SyntaxToken(
                tree.lexed.tokens[index].kind.copy(),
                tree.lexed.tokens[index].text.copy(),
                tree.lexed.tokens[index].span.copy(),
            )
            if token.kind == "WORD" and kir_integer_literal_is_valid(token.text):
                values.append(kir_parse_integer(token.text))
            elif token.kind == "WORD":
                var binding_value = conditional_binding_value(
                    tree,
                    function_suite,
                    tree.nodes[if_index].span.start,
                    token.text,
                )
                if (
                    binding_value.byte_length() > 0
                    and kir_integer_literal_is_valid(binding_value)
                ):
                    values.append(kir_parse_integer(binding_value))
                else:
                    condition_tokens += 1
            elif token.kind == "PUNCT" and (
                token.text == ">" or token.text == "<" or token.text == "=="
            ):
                condition_operator = token.text.copy()
            elif token.kind != "WHITESPACE" and token.kind != "COMMENT":
                condition_tokens += 1
        if len(values) == 2:
            condition_left = values[0]
            condition_right = values[1]
        else:
            condition_tokens += 1
    if condition_tokens != 0 or condition_operator != ">":
        var unsupported = MlirModule(target.target.copy(), tree.nodes[0].span.source.copy())
        add_mlir_diagnostic(unsupported.diagnostics, "M9015", "conditional MLIR v0 supports only `if integer > integer`")
        return unsupported^

    var then_value = conditional_return_value(tree, then_suite)
    var else_value = conditional_return_value(tree, else_suite)
    if then_value < 0 or else_value < 0:
        var missing_return = MlirModule(target.target.copy(), tree.nodes[0].span.source.copy())
        add_mlir_diagnostic(missing_return.diagnostics, "M9016", "conditional MLIR v0 suites require one integer return")
        return missing_return^
    var function_source = tree.nodes[0].span.source.copy()
    var kir = build_conditional_kir(
        function_source.copy(),
        function_name.copy(),
        condition_left,
        condition_right,
        then_value,
        else_value,
        tree.nodes[if_index].span.copy(),
        tree.nodes[then_suite].span.copy(),
        tree.nodes[else_suite].span.copy(),
    )
    return lower_kir_module(kir^, target)


def lower_loop_module(tree: SyntaxTree, target: MlirToolchain) -> MlirModule:
    var function_index = -1
    var function_count = 0
    for index in range(1, len(tree.nodes)):
        if tree.nodes[index].kind == "function_decl":
            function_index = index
            function_count += 1
    if function_count != 1:
        var invalid = MlirModule(
            target.target.copy(),
            tree.nodes[0].span.source.copy(),
        )
        add_mlir_diagnostic(
            invalid.diagnostics,
            "M9030",
            "loop MLIR v0 requires exactly one function",
        )
        return invalid^

    var function = SyntaxNode(
        tree.nodes[function_index].kind.copy(),
        tree.nodes[function_index].span.copy(),
        tree.nodes[function_index].parent,
        tree.nodes[function_index].first_token,
        tree.nodes[function_index].last_token,
    )
    if (
        mlir_function_name(tree, function) != "main"
        or scalar_parameter_count(tree, function) != 0
        or scalar_return_type(tree, function) != "I32"
    ):
        var invalid_signature = MlirModule(
            target.target.copy(),
            tree.nodes[0].span.source.copy(),
        )
        add_mlir_diagnostic(
            invalid_signature.diagnostics,
            "M9031",
            "loop MLIR v0 requires `main() -> I32`",
        )
        return invalid_signature^

    var function_suite = -1
    for index in range(1, len(tree.nodes)):
        if (
            tree.nodes[index].kind == "suite"
            and tree.nodes[index].parent == function_index
        ):
            function_suite = index
            break
    if function_suite < 0:
        var missing_suite = MlirModule(
            target.target.copy(),
            tree.nodes[0].span.source.copy(),
        )
        add_mlir_diagnostic(
            missing_suite.diagnostics,
            "M9032",
            "loop MLIR v0 requires a function suite",
        )
        return missing_suite^

    var binding_indices: List[Int] = []
    var while_index = -1
    var result_index = -1
    for index in range(1, len(tree.nodes)):
        if tree.nodes[index].parent != function_suite:
            continue
        if tree.nodes[index].kind == "var_stmt":
            if len(binding_indices) >= 2:
                var duplicate_binding = MlirModule(
                    target.target.copy(),
                    tree.nodes[0].span.source.copy(),
                )
                add_mlir_diagnostic(
                    duplicate_binding.diagnostics,
                    "M9032",
                    "loop MLIR v0 supports at most two mutable bindings",
                )
                return duplicate_binding^
            binding_indices.append(index)
        elif tree.nodes[index].kind == "while_stmt":
            if while_index >= 0:
                var duplicate_loop = MlirModule(
                    target.target.copy(),
                    tree.nodes[0].span.source.copy(),
                )
                add_mlir_diagnostic(
                    duplicate_loop.diagnostics,
                    "M9032",
                    "loop MLIR v0 requires one `while` statement",
                )
                return duplicate_loop^
            while_index = index
        elif (
            tree.nodes[index].kind == "expression"
            or tree.nodes[index].kind == "return_stmt"
        ):
            if result_index >= 0:
                var duplicate_result = MlirModule(
                    target.target.copy(),
                    tree.nodes[0].span.source.copy(),
                )
                add_mlir_diagnostic(
                    duplicate_result.diagnostics,
                    "M9032",
                    "loop MLIR v0 requires one final integer result",
                )
                return duplicate_result^
            result_index = index
        else:
            var unsupported_statement = MlirModule(
                target.target.copy(),
                tree.nodes[0].span.source.copy(),
            )
            add_mlir_diagnostic(
                unsupported_statement.diagnostics,
                "M9032",
                "loop MLIR v0 supports one binding, one while, and one final result",
            )
            return unsupported_statement^

    if len(binding_indices) == 0 or while_index < 0 or result_index < 0:
        var incomplete = MlirModule(
            target.target.copy(),
            tree.nodes[0].span.source.copy(),
        )
        add_mlir_diagnostic(
            incomplete.diagnostics,
            "M9032",
            "loop MLIR v0 requires mutable bindings, one while, and one final result",
        )
        return incomplete^

    var binding_index = binding_indices[0]
    var binding_tokens = scalar_node_tokens(tree, binding_index)
    if (
        len(binding_tokens) != 4
        or binding_tokens[0].text != "var"
        or binding_tokens[1].kind != "WORD"
        or binding_tokens[2].text != "="
        or not kir_integer_literal_is_valid(binding_tokens[3].text)
    ):
        var invalid_binding = MlirModule(
            target.target.copy(),
            tree.nodes[0].span.source.copy(),
        )
        add_mlir_diagnostic(
            invalid_binding.diagnostics,
            "M9033",
            "loop MLIR v0 requires `var name = non-negative_integer`",
        )
        return invalid_binding^
    var binding_name = binding_tokens[1].text.copy()
    var initial_value = kir_parse_integer(binding_tokens[3].text)

    var while_tokens = scalar_node_tokens(tree, while_index)
    if (
        len(while_tokens) != 5
        or while_tokens[0].text != "while"
        or while_tokens[1].kind != "WORD"
        or while_tokens[2].text != "<"
        or not kir_integer_literal_is_valid(while_tokens[3].text)
        or while_tokens[4].text != ":"
        or while_tokens[1].text != binding_name
    ):
        var invalid_condition = MlirModule(
            target.target.copy(),
            tree.nodes[0].span.source.copy(),
        )
        add_mlir_diagnostic(
            invalid_condition.diagnostics,
            "M9033",
            "loop MLIR v0 supports only `while name < non-negative_integer:`",
        )
        return invalid_condition^
    var limit_value = kir_parse_integer(while_tokens[3].text)

    var loop_suite = -1
    for index in range(1, len(tree.nodes)):
        if (
            tree.nodes[index].kind == "suite"
            and tree.nodes[index].parent == while_index
        ):
            loop_suite = index
            break
    if loop_suite < 0:
        var missing_loop_suite = MlirModule(
            target.target.copy(),
            tree.nodes[0].span.source.copy(),
        )
        add_mlir_diagnostic(
            missing_loop_suite.diagnostics,
            "M9032",
            "loop MLIR v0 requires a while suite",
        )
        return missing_loop_suite^

    var assignment_indices: List[Int] = []
    var body_statement_count = 0
    for index in range(1, len(tree.nodes)):
        if tree.nodes[index].parent != loop_suite:
            continue
        body_statement_count += 1
        if tree.nodes[index].kind != "assignment":
            var unsupported_body = MlirModule(
                target.target.copy(),
                tree.nodes[0].span.source.copy(),
            )
            add_mlir_diagnostic(
                unsupported_body.diagnostics,
                "M9032",
                "loop MLIR v0 supports only assignments in the while body",
            )
            return unsupported_body^
        if len(assignment_indices) >= 2:
            var duplicate_assignment = MlirModule(
                target.target.copy(),
                tree.nodes[0].span.source.copy(),
            )
            add_mlir_diagnostic(
                duplicate_assignment.diagnostics,
                "M9032",
                "loop MLIR v0 supports at most two loop assignments",
            )
            return duplicate_assignment^
        assignment_indices.append(index)
    if len(assignment_indices) != len(binding_indices):
        var missing_assignment = MlirModule(
            target.target.copy(),
            tree.nodes[0].span.source.copy(),
        )
        add_mlir_diagnostic(
            missing_assignment.diagnostics,
            "M9032",
            "loop MLIR v0 requires one assignment per mutable binding",
        )
        return missing_assignment^
    var assignment_index = assignment_indices[0]
    var assignment_tokens = scalar_node_tokens(tree, assignment_index)
    if (
        len(assignment_tokens) != 5
        or assignment_tokens[0].text != binding_name
        or assignment_tokens[1].text != "="
        or assignment_tokens[2].text != binding_name
        or assignment_tokens[3].text != "+"
        or not kir_integer_literal_is_valid(assignment_tokens[4].text)
    ):
        var invalid_assignment = MlirModule(
            target.target.copy(),
            tree.nodes[0].span.source.copy(),
        )
        add_mlir_diagnostic(
            invalid_assignment.diagnostics,
            "M9033",
            "loop MLIR v0 supports only `name = name + positive_integer`",
        )
        return invalid_assignment^
    var increment_value = kir_parse_integer(assignment_tokens[4].text)
    if increment_value <= 0:
        var non_progressing = MlirModule(
            target.target.copy(),
            tree.nodes[0].span.source.copy(),
        )
        add_mlir_diagnostic(
            non_progressing.diagnostics,
            "M9033",
            "loop MLIR v0 requires a positive loop increment",
        )
        return non_progressing^

    if len(binding_indices) == 2:
        var second_binding_tokens = scalar_node_tokens(tree, binding_indices[1])
        if (
            len(second_binding_tokens) != 4
            or second_binding_tokens[0].text != "var"
            or second_binding_tokens[1].kind != "WORD"
            or second_binding_tokens[2].text != "="
            or not kir_integer_literal_is_valid(second_binding_tokens[3].text)
        ):
            var invalid_second_binding = MlirModule(
                target.target.copy(),
                tree.nodes[0].span.source.copy(),
            )
            add_mlir_diagnostic(
                invalid_second_binding.diagnostics,
                "M9033",
                "loop MLIR v0 requires the second mutable binding to be an integer literal",
            )
            return invalid_second_binding^
        var second_binding_name = second_binding_tokens[1].text.copy()
        var second_initial_value = kir_parse_integer(second_binding_tokens[3].text)
        var second_assignment_tokens = scalar_node_tokens(tree, assignment_indices[1])
        if (
            len(second_assignment_tokens) != 5
            or second_assignment_tokens[0].text != second_binding_name
            or second_assignment_tokens[1].text != "="
            or second_assignment_tokens[2].text != second_binding_name
            or second_assignment_tokens[3].text != "+"
            or not kir_integer_literal_is_valid(second_assignment_tokens[4].text)
        ):
            var invalid_second_assignment = MlirModule(
                target.target.copy(),
                tree.nodes[0].span.source.copy(),
            )
            add_mlir_diagnostic(
                invalid_second_assignment.diagnostics,
                "M9033",
                "loop MLIR v0 supports a second assignment of `name = name + positive_integer`",
            )
            return invalid_second_assignment^
        var second_increment_value = kir_parse_integer(second_assignment_tokens[4].text)
        if second_increment_value <= 0:
            var non_progressing_second = MlirModule(
                target.target.copy(),
                tree.nodes[0].span.source.copy(),
            )
            add_mlir_diagnostic(
                non_progressing_second.diagnostics,
                "M9033",
                "loop MLIR v0 requires a positive second loop increment",
            )
            return non_progressing_second^
        var accumulator_result_tokens = scalar_node_tokens(tree, result_index)
        var accumulator_result_name = String("")
        if len(accumulator_result_tokens) == 1 and accumulator_result_tokens[0].kind == "WORD":
            accumulator_result_name = accumulator_result_tokens[0].text.copy()
        elif (
            len(accumulator_result_tokens) == 2
            and accumulator_result_tokens[0].text == "return"
            and accumulator_result_tokens[1].kind == "WORD"
        ):
            accumulator_result_name = accumulator_result_tokens[1].text.copy()
        if accumulator_result_name != second_binding_name:
            var invalid_accumulator_result = MlirModule(
                target.target.copy(),
                tree.nodes[0].span.source.copy(),
            )
            add_mlir_diagnostic(
                invalid_accumulator_result.diagnostics,
                "M9033",
                "loop MLIR v0 accumulator result must name the second mutable binding",
            )
            return invalid_accumulator_result^
        var accumulator_kir = build_accumulator_loop_kir(
            tree.nodes[0].span.source.copy(),
            mlir_function_name(tree, function),
            initial_value,
            second_initial_value,
            limit_value,
            increment_value,
            second_increment_value,
            tree.nodes[while_index].span.copy(),
            tree.nodes[assignment_indices[1]].span.copy(),
            tree.nodes[result_index].span.copy(),
        )
        return lower_kir_module(accumulator_kir^, target)

    var result_tokens = scalar_node_tokens(tree, result_index)
    var result_name = String("")
    if len(result_tokens) == 1 and result_tokens[0].kind == "WORD":
        result_name = result_tokens[0].text.copy()
    elif (
        len(result_tokens) == 2
        and result_tokens[0].text == "return"
        and result_tokens[1].kind == "WORD"
    ):
        result_name = result_tokens[1].text.copy()
    if result_name != binding_name:
        var invalid_result = MlirModule(
            target.target.copy(),
            tree.nodes[0].span.source.copy(),
        )
        add_mlir_diagnostic(
            invalid_result.diagnostics,
            "M9033",
            "loop MLIR v0 final result must name the mutable loop binding",
        )
        return invalid_result^

    var kir = build_loop_kir(
        tree.nodes[0].span.source.copy(),
        mlir_function_name(tree, function),
        initial_value,
        limit_value,
        increment_value,
        tree.nodes[while_index].span.copy(),
        tree.nodes[assignment_index].span.copy(),
        tree.nodes[result_index].span.copy(),
    )
    return lower_kir_module(kir^, target)


def build_scalar_kir_from_postfixes(
    source: SourceId,
    function_name: String,
    bindings: List[KirScalarBinding],
    var final_postfix: ScalarPostfix,
) -> KirModule:
    return build_scalar_kir_with_bindings(
        source,
        function_name,
        bindings,
        final_postfix.text^,
        final_postfix.kind^,
        final_postfix.spans^,
    )


def lower_owned_collection_branch_module(
    tree: SyntaxTree,
    function: SyntaxNode,
    target: MlirToolchain,
) -> MlirModule:
    var module = MlirModule(target.target.copy(), tree.nodes[0].span.source.copy())
    if (
        mlir_function_name(tree, function) != "main"
        or scalar_parameter_count(tree, function) != 0
        or scalar_return_type(tree, function) != "I32"
    ):
        add_mlir_diagnostic(
            module.diagnostics,
            "M9044",
            "owned collection branch MLIR v0 requires `main() -> I32`",
        )
        return module^

    var function_index = -1
    for index in range(1, len(tree.nodes)):
        if tree.nodes[index].span.start == function.span.start and tree.nodes[index].kind == "function_decl":
            function_index = index
            break
    var function_suite = -1
    for index in range(1, len(tree.nodes)):
        if (
            tree.nodes[index].kind == "suite"
            and tree.nodes[index].parent == function_index
        ):
            function_suite = index
            break
    var binding_index = -1
    var if_index = -1
    var direct_children = 0
    for index in range(1, len(tree.nodes)):
        if tree.nodes[index].parent != function_suite:
            continue
        direct_children += 1
        if tree.nodes[index].kind == "var_stmt" and binding_index < 0:
            binding_index = index
        elif tree.nodes[index].kind == "if_expression" and if_index < 0:
            if_index = index
    if function_suite < 0 or binding_index < 0 or if_index < 0 or direct_children != 2:
        add_mlir_diagnostic(
            module.diagnostics,
            "M9044",
            "owned collection branch MLIR v0 requires one list binding and one if",
        )
        return module^

    var binding_tokens = scalar_node_tokens(tree, binding_index)
    if (
        len(binding_tokens) < 6
        or binding_tokens[0].text != "var"
        or binding_tokens[1].kind != "WORD"
        or binding_tokens[2].text != "="
        or binding_tokens[3].text != "["
        or binding_tokens[len(binding_tokens) - 1].text != "]"
    ):
        add_mlir_diagnostic(
            module.diagnostics,
            "M9045",
            "owned collection branch MLIR v0 binding must be `var name = [integer, ...]`",
        )
        return module^
    var elements: List[Int] = []
    var cursor = 4
    var binding_last = len(binding_tokens) - 1
    var expecting_value = True
    while cursor < binding_last:
        if expecting_value:
            if not kir_integer_literal_is_valid(binding_tokens[cursor].text):
                add_mlir_diagnostic(
                    module.diagnostics,
                    "M9045",
                    "owned collection branch MLIR v0 elements must be I32 integer literals",
                )
                return module^
            elements.append(kir_parse_integer(binding_tokens[cursor].text))
            expecting_value = False
        else:
            if binding_tokens[cursor].text != ",":
                add_mlir_diagnostic(
                    module.diagnostics,
                    "M9045",
                    "owned collection branch MLIR v0 list elements require comma separators",
                )
                return module^
            expecting_value = True
        cursor += 1
    if expecting_value or len(elements) == 0:
        add_mlir_diagnostic(
            module.diagnostics,
            "M9045",
            "owned collection branch MLIR v0 requires at least one list element",
        )
        return module^

    var outer_then_suite = -1
    var outer_else_clause = -1
    for index in range(1, len(tree.nodes)):
        if tree.nodes[index].parent != if_index:
            continue
        if tree.nodes[index].kind == "suite" and outer_then_suite < 0:
            outer_then_suite = index
        elif tree.nodes[index].kind == "else_clause":
            outer_else_clause = index
    var outer_else_suite = -1
    if outer_else_clause >= 0:
        for index in range(1, len(tree.nodes)):
            if (
                tree.nodes[index].kind == "suite"
                and tree.nodes[index].parent == outer_else_clause
            ):
                outer_else_suite = index
                break
    if outer_then_suite < 0 or outer_else_suite < 0:
        add_mlir_diagnostic(
            module.diagnostics,
            "M9046",
            "owned collection branch MLIR v0 requires then and else suites",
        )
        return module^

    var true_assignment = -1
    var true_return = -1
    var true_children = 0
    for index in range(1, len(tree.nodes)):
        if tree.nodes[index].parent != outer_then_suite:
            continue
        true_children += 1
        if tree.nodes[index].kind == "assignment" and true_assignment < 0:
            true_assignment = index
        elif tree.nodes[index].kind == "return_stmt" and true_return < 0:
            true_return = index
    var false_assignment = -1
    var false_return = -1
    var false_children = 0
    for index in range(1, len(tree.nodes)):
        if tree.nodes[index].parent != outer_else_suite:
            continue
        false_children += 1
        if tree.nodes[index].kind == "assignment" and false_assignment < 0:
            false_assignment = index
        elif tree.nodes[index].kind == "return_stmt" and false_return < 0:
            false_return = index
    if (
        true_children != 2
        or false_children != 2
        or true_assignment < 0
        or true_return < 0
        or false_assignment < 0
        or false_return < 0
    ):
        add_mlir_diagnostic(
            module.diagnostics,
            "M9046",
            "owned collection branch MLIR v0 requires one mutation and one return per path",
        )
        return module^

    var mutation_names: List[String] = [String(""), String("")]
    var mutation_indices: List[Int] = [-1, -1]
    var mutation_values: List[Int] = [-1, -1]
    var mutation_nodes: List[Int] = [true_assignment, false_assignment]
    for path in range(2):
        var tokens = scalar_node_tokens(tree, mutation_nodes[path])
        if (
            len(tokens) != 6
            or tokens[0].kind != "WORD"
            or tokens[1].text != "["
            or not kir_integer_literal_is_valid(tokens[2].text)
            or tokens[3].text != "]"
            or tokens[4].text != "="
            or not kir_integer_literal_is_valid(tokens[5].text)
        ):
            add_mlir_diagnostic(
                module.diagnostics,
                "M9047",
                "owned collection branch MLIR v0 mutation must be `name[index] = integer`",
            )
            return module^
        mutation_names[path] = tokens[0].text.copy()
        mutation_indices[path] = kir_parse_integer(tokens[2].text)
        mutation_values[path] = kir_parse_integer(tokens[5].text)
        if mutation_names[path] != binding_tokens[1].text:
            add_mlir_diagnostic(
                module.diagnostics,
                "M9047",
                "owned collection branch MLIR v0 mutation must target the bound list",
            )
            return module^

    var access_indices: List[Int] = [-1, -1, -1, -1]
    var return_nodes: List[Int] = [true_return, false_return]
    for path in range(2):
        var tokens = scalar_node_tokens(tree, return_nodes[path])
        if (
            len(tokens) != 10
            or tokens[0].text != "return"
            or tokens[1].text != binding_tokens[1].text
            or tokens[2].text != "["
            or not kir_integer_literal_is_valid(tokens[3].text)
            or tokens[4].text != "]"
            or tokens[5].text != "+"
            or tokens[6].text != binding_tokens[1].text
            or tokens[7].text != "["
            or not kir_integer_literal_is_valid(tokens[8].text)
            or tokens[9].text != "]"
        ):
            add_mlir_diagnostic(
                module.diagnostics,
                "M9048",
                "owned collection branch MLIR v0 return must be `return name[index] + name[index]`",
            )
            return module^
        access_indices[path * 2] = kir_parse_integer(tokens[3].text)
        access_indices[path * 2 + 1] = kir_parse_integer(tokens[8].text)
    var condition_values = nested_conditional_values(tree, if_index)
    if len(condition_values) != 2:
        add_mlir_diagnostic(
            module.diagnostics,
            "M9049",
            "owned collection branch MLIR v0 supports only an integer `>` condition",
        )
        return module^

    var kir = build_owned_collection_branch_kir(
        tree.nodes[0].span.source.copy(),
        mlir_function_name(tree, function),
        elements^,
        condition_values[0],
        condition_values[1],
        mutation_indices[0],
        mutation_values[0],
        mutation_indices[1],
        mutation_values[1],
        access_indices[0],
        access_indices[1],
        access_indices[2],
        access_indices[3],
        tree.nodes[binding_index].span.copy(),
        tree.nodes[if_index].span.copy(),
        tree.nodes[outer_then_suite].span.copy(),
        tree.nodes[outer_else_suite].span.copy(),
    )
    return lower_kir_module(kir^, target)


def lower_owned_collection_module(
    tree: SyntaxTree,
    function: SyntaxNode,
    body: List[SyntaxToken],
    target: MlirToolchain,
) -> MlirModule:
    var module = MlirModule(target.target.copy(), tree.nodes[0].span.source.copy())
    var binding_tokens: List[SyntaxToken] = []
    var mutation_tokens: List[SyntaxToken] = []
    var final_tokens: List[SyntaxToken] = []
    var saw_binding = False
    var saw_mutation = False
    var saw_final = False
    var body_index = 0
    while body_index < len(body):
        while body_index < len(body) and body[body_index].kind == "NEWLINE":
            body_index += 1
        if body_index >= len(body):
            break
        var line_start = body_index
        while body_index < len(body) and body[body_index].kind != "NEWLINE":
            body_index += 1
        var line_end = body_index
        if line_end <= line_start:
            continue
        var first = body[line_start].text.copy()
        if first == "var" or first == "let":
            if saw_binding or saw_final:
                add_mlir_diagnostic(
                    module.diagnostics,
                    "M9040",
                    "owned collection MLIR v0 requires one list binding before one final indexed expression",
                )
                return module^
            if first != "var":
                add_mlir_diagnostic(
                    module.diagnostics,
                    "M9040",
                    "owned collection MLIR v0 requires a mutable `var name = [integer, ...]` binding",
                )
                return module^
            saw_binding = True
            for index in range(line_start, line_end):
                binding_tokens.append(
                    SyntaxToken(
                        body[index].kind.copy(),
                        body[index].text.copy(),
                        body[index].span.copy(),
                    )
                )
            continue
        if (
            saw_binding
            and not saw_mutation
            and not saw_final
            and line_end - line_start == 6
            and body[line_start].kind == "WORD"
            and body[line_start + 1].text == "["
            and body[line_start + 3].text == "]"
            and body[line_start + 4].text == "="
            and body[line_start + 5].kind == "WORD"
        ):
            saw_mutation = True
            for index in range(line_start, line_end):
                mutation_tokens.append(
                    SyntaxToken(
                        body[index].kind.copy(),
                        body[index].text.copy(),
                        body[index].span.copy(),
                    )
                )
            continue
        if saw_final:
            add_mlir_diagnostic(
                module.diagnostics,
                "M9040",
                "owned collection MLIR v0 supports one indexed mutation before one final expression",
            )
            return module^
        saw_final = True
        var start = line_start
        if first == "return":
            start += 1
        for index in range(start, line_end):
            final_tokens.append(
                SyntaxToken(
                    body[index].kind.copy(),
                    body[index].text.copy(),
                    body[index].span.copy(),
                )
            )

    if not saw_binding or not saw_final:
        add_mlir_diagnostic(
            module.diagnostics,
            "M9040",
            "owned collection MLIR v0 requires `var name = [integer, ...]` and one final indexed expression",
        )
        return module^
    if (
        len(binding_tokens) < 6
        or binding_tokens[0].text != "var"
        or binding_tokens[1].kind != "WORD"
        or binding_tokens[2].text != "="
        or binding_tokens[3].text != "["
        or binding_tokens[len(binding_tokens) - 1].text != "]"
    ):
        add_mlir_diagnostic(
            module.diagnostics,
            "M9041",
            "owned collection MLIR v0 binding must be `var name = [integer, ...]`",
        )
        return module^

    var elements: List[Int] = []
    var binding_index = 4
    var binding_last = len(binding_tokens) - 1
    var expecting_value = True
    while binding_index < binding_last:
        if expecting_value:
            if not kir_integer_literal_is_valid(binding_tokens[binding_index].text):
                add_mlir_diagnostic(
                    module.diagnostics,
                    "M9041",
                    "owned collection MLIR v0 elements must be I32 integer literals",
                )
                return module^
            elements.append(kir_parse_integer(binding_tokens[binding_index].text))
            expecting_value = False
        else:
            if binding_tokens[binding_index].text != ",":
                add_mlir_diagnostic(
                    module.diagnostics,
                    "M9041",
                    "owned collection MLIR v0 list elements require comma separators",
                )
                return module^
            expecting_value = True
        binding_index += 1
    if expecting_value or len(elements) == 0:
        add_mlir_diagnostic(
            module.diagnostics,
            "M9041",
            "owned collection MLIR v0 requires at least one list element",
        )
        return module^

    if len(final_tokens) != 9:
        add_mlir_diagnostic(
            module.diagnostics,
            "M9042",
            "owned collection MLIR v0 final expression must be `name[index] + name[index]`",
        )
        return module^
    if (
        final_tokens[0].kind != "WORD"
        or final_tokens[1].text != "["
        or not kir_integer_literal_is_valid(final_tokens[2].text)
        or final_tokens[3].text != "]"
        or final_tokens[4].text != "+"
        or final_tokens[5].kind != "WORD"
        or final_tokens[6].text != "["
        or not kir_integer_literal_is_valid(final_tokens[7].text)
        or final_tokens[8].text != "]"
        or final_tokens[0].text != binding_tokens[1].text
        or final_tokens[5].text != binding_tokens[1].text
    ):
        add_mlir_diagnostic(
            module.diagnostics,
            "M9042",
            "owned collection MLIR v0 final expression must index the bound list on both sides of `+`",
        )
        return module^
    var first_index = kir_parse_integer(final_tokens[2].text)
    var second_index = kir_parse_integer(final_tokens[7].text)
    var binding_span = SourceSpan(
        binding_tokens[0].span.source.copy(),
        binding_tokens[0].span.start,
        binding_tokens[len(binding_tokens) - 1].span.end,
    )
    var mutation_index = -1
    var mutation_value = 0
    var mutation_span = binding_span.copy()
    if saw_mutation:
        if (
            len(mutation_tokens) != 6
            or mutation_tokens[0].text != binding_tokens[1].text
            or mutation_tokens[1].text != "["
            or not kir_integer_literal_is_valid(mutation_tokens[2].text)
            or mutation_tokens[3].text != "]"
            or mutation_tokens[4].text != "="
            or not kir_integer_literal_is_valid(mutation_tokens[5].text)
        ):
            add_mlir_diagnostic(
                module.diagnostics,
                "M9043",
                "owned collection MLIR v0 mutation must be `name[index] = integer`",
            )
            return module^
        mutation_index = kir_parse_integer(mutation_tokens[2].text)
        mutation_value = kir_parse_integer(mutation_tokens[5].text)
        mutation_span = SourceSpan(
            mutation_tokens[0].span.source.copy(),
            mutation_tokens[0].span.start,
            mutation_tokens[len(mutation_tokens) - 1].span.end,
        )
    var access_span = SourceSpan(
        final_tokens[0].span.source.copy(),
        final_tokens[0].span.start,
        final_tokens[len(final_tokens) - 1].span.end,
    )
    var kir = build_owned_collection_kir(
        tree.nodes[0].span.source.copy(),
        mlir_function_name(tree, function),
        elements^,
        first_index,
        second_index,
        binding_span^,
        access_span^,
        mutation_index,
        mutation_value,
        mutation_span^,
    )
    return lower_kir_module(kir^, target)


def result_return_type(tree: SyntaxTree, node: SyntaxNode) -> String:
    var saw_arrow = False
    var saw_value = False
    var result = String("")
    for index in range(node.first_token, node.last_token + 1):
        var token = SyntaxToken(
            tree.lexed.tokens[index].kind.copy(),
            tree.lexed.tokens[index].text.copy(),
            tree.lexed.tokens[index].span.copy(),
        )
        if token.kind == "NEWLINE":
            break
        if token.text == "-" and index + 1 <= node.last_token and tree.lexed.tokens[index + 1].text == ">":
            saw_arrow = True
            continue
        if not saw_arrow or token.kind != "WORD":
            continue
        if not saw_value:
            result = token.text.copy()
            saw_value = True
        elif result == "I32" and token.text == "I32":
            return String("Result[I32,I32]")
    return result


def lower_cleanup_result_module(
    tree: SyntaxTree,
    function: SyntaxNode,
    target: MlirToolchain,
) -> MlirModule:
    var module = MlirModule(target.target.copy(), tree.nodes[0].span.source.copy())
    if (
        mlir_function_name(tree, function) != "main"
        or scalar_parameter_count(tree, function) != 0
        or result_return_type(tree, function) != "Result[I32,I32]"
    ):
        add_mlir_diagnostic(module.diagnostics, "M9060", "cleanup result MLIR v0 requires `main() -> I32!I32`")
        return module^

    var cleanup_report = analyze_cleanup(tree)
    if not cleanup_report.is_valid():
        append_mlir_diagnostics(module.diagnostics, cleanup_report.diagnostics)
        return module^
    var action_kinds: List[String] = []
    var action_expressions: List[String] = []
    var action_spans: List[SourceSpan] = []
    for action_index in range(len(cleanup_report.actions)):
        if (
            cleanup_report.actions[action_index].function != mlir_function_name(tree, function)
            or cleanup_report.actions[action_index].depth != 0
        ):
            add_mlir_diagnostic(module.diagnostics, "M9063", "cleanup result MLIR v0 supports only top-level main cleanup actions")
            return module^
        action_kinds.append(cleanup_report.actions[action_index].kind.copy())
        action_expressions.append(cleanup_report.actions[action_index].expression.copy())
        action_spans.append(cleanup_report.actions[action_index].span.copy())
    if len(action_kinds) > 8:
        add_mlir_diagnostic(module.diagnostics, "M9063", "cleanup result MLIR v0 supports at most eight cleanup actions")
        return module^

    var body = scalar_body_tokens(tree, function)
    var elements: List[Int] = []
    var list_name = String("")
    var binding: List[SyntaxToken] = []
    var final: List[SyntaxToken] = []
    var saw_list = False
    var saw_binding = False
    var saw_final = False
    var line: List[SyntaxToken] = []
    for index in range(len(body) + 1):
        var at_end = index == len(body)
        if not at_end and body[index].kind != "NEWLINE":
            line.append(
                SyntaxToken(
                    body[index].kind.copy(),
                    body[index].text.copy(),
                    body[index].span.copy(),
                )
            )
            continue
        if len(line) == 0:
            continue
        if line[0].text == "defer" or line[0].text == "errdefer":
            if saw_final:
                add_mlir_diagnostic(module.diagnostics, "M9062", "cleanup result MLIR v0 requires cleanup actions before the final result")
                return module^
        elif line[0].text == "var" and not saw_list:
            if (
                len(line) < 6
                or line[1].kind != "WORD"
                or line[2].text != "="
                or line[3].text != "["
                or line[len(line) - 1].text != "]"
            ):
                add_mlir_diagnostic(module.diagnostics, "M9061", "cleanup result MLIR v0 requires `var name = [integer, ...]`")
                return module^
            list_name = line[1].text.copy()
            var cursor = 4
            var expecting_value = True
            while cursor < len(line) - 1:
                if expecting_value:
                    if not kir_integer_literal_is_valid(line[cursor].text):
                        add_mlir_diagnostic(module.diagnostics, "M9061", "cleanup result MLIR v0 collection elements must be I32 integer literals")
                        return module^
                    elements.append(kir_parse_integer(line[cursor].text))
                    expecting_value = False
                else:
                    if line[cursor].text != ",":
                        add_mlir_diagnostic(module.diagnostics, "M9061", "cleanup result MLIR v0 collection elements require comma separators")
                        return module^
                    expecting_value = True
                cursor += 1
            if expecting_value or len(elements) == 0:
                add_mlir_diagnostic(module.diagnostics, "M9061", "cleanup result MLIR v0 requires at least one collection element")
                return module^
            saw_list = True
        elif line[0].text == "let":
            var valid_binding = (
                saw_list
                and not saw_binding
                and len(line) == 8
                and line[1].kind == "WORD"
                and line[2].text == "="
                and (line[3].text == "Ok" or line[3].text == "Err")
                and line[4].text == "("
                and kir_integer_literal_is_valid(line[5].text)
                and line[6].text == ")"
                and line[7].text == "?"
            )
            if not valid_binding:
                add_mlir_diagnostic(module.diagnostics, "M9062", "cleanup result MLIR v0 binding must be `let name = Ok(integer)?` or `Err(integer)?`")
                return module^
            for token_index in range(len(line)):
                binding.append(
                    SyntaxToken(
                        line[token_index].kind.copy(),
                        line[token_index].text.copy(),
                        line[token_index].span.copy(),
                    )
                )
            saw_binding = True
        else:
            if saw_final or not saw_binding:
                add_mlir_diagnostic(module.diagnostics, "M9062", "cleanup result MLIR v0 requires one collection, one propagated result, and one final `Ok(name)`")
                return module^
            for token_index in range(len(line)):
                final.append(
                    SyntaxToken(
                        line[token_index].kind.copy(),
                        line[token_index].text.copy(),
                        line[token_index].span.copy(),
                    )
                )
            saw_final = True
        line = []

    var collection_drop_expression = list_name + ".drop()"
    var collection_drop_actions = 0
    for action_index in range(len(action_kinds)):
        if action_kinds[action_index] == "defer" and action_expressions[action_index] == collection_drop_expression:
            collection_drop_actions += 1
        elif action_kinds[action_index] == "errdefer" and action_expressions[action_index] == collection_drop_expression:
            add_mlir_diagnostic(module.diagnostics, "M9063", "cleanup result MLIR v0 requires the owned collection drop to run on normal and error exits")
            return module^
        elif action_expressions[action_index] != "rollback()" or (
            action_kinds[action_index] != "errdefer"
            and action_kinds[action_index] != "defer"
        ):
            add_mlir_diagnostic(module.diagnostics, "M9063", "cleanup result MLIR v0 supports only `defer rollback()` besides the collection drop")
            return module^
    if len(action_kinds) > 0 and collection_drop_actions != 1:
        add_mlir_diagnostic(module.diagnostics, "M9063", "cleanup result MLIR v0 requires exactly one `defer collection.drop()` action")
        return module^

    if (
        not saw_list
        or list_name.byte_length() == 0
        or not saw_binding
        or not saw_final
        or len(final) != 4
        or final[0].text != "Ok"
        or final[1].text != "("
        or final[2].kind != "WORD"
        or final[2].text != binding[1].text
        or final[3].text != ")"
    ):
        add_mlir_diagnostic(module.diagnostics, "M9062", "cleanup result MLIR v0 requires final `Ok(name)` after one propagated result")
        return module^

    var binding_span = SourceSpan(
        binding[0].span.source.copy(),
        binding[0].span.start,
        binding[len(binding) - 1].span.end,
    )
    var final_span = SourceSpan(
        final[0].span.source.copy(),
        final[0].span.start,
        final[len(final) - 1].span.end,
    )
    var kir = build_cleanup_result_kir_with_actions(
        tree.nodes[0].span.source.copy(),
        mlir_function_name(tree, function),
        elements^,
        kir_parse_integer(binding[5].text),
        binding[3].text == "Ok",
        action_kinds^,
        action_expressions^,
        action_spans^,
        binding_span.copy(),
        final_span.copy(),
        binding_span.copy(),
    )
    return lower_kir_module(kir^, target)


def lower_result_module(
    tree: SyntaxTree,
    function: SyntaxNode,
    target: MlirToolchain,
) -> MlirModule:
    var module = MlirModule(target.target.copy(), tree.nodes[0].span.source.copy())
    if (
        mlir_function_name(tree, function) != "main"
        or scalar_parameter_count(tree, function) != 0
        or result_return_type(tree, function) != "Result[I32,I32]"
    ):
        add_mlir_diagnostic(module.diagnostics, "M9050", "result MLIR v0 requires `main() -> I32!I32`")
        return module^
    var helper_index = -1
    var function_count = 0
    for index in range(1, len(tree.nodes)):
        if tree.nodes[index].kind == "function_decl":
            function_count += 1
            if tree.nodes[index].span.start != function.span.start:
                helper_index = index
    if function_count > 2 or helper_index >= 0 and (
        scalar_parameter_count(tree, SyntaxNode(
            tree.nodes[helper_index].kind.copy(),
            tree.nodes[helper_index].span.copy(),
            tree.nodes[helper_index].parent,
            tree.nodes[helper_index].first_token,
            tree.nodes[helper_index].last_token,
        )) != 1
    ):
        add_mlir_diagnostic(module.diagnostics, "M9050", "result MLIR v0 allows at most one I32 -> Result helper")
        return module^
    var callee_name = String("")
    var parameter_name = String("")
    var callee_success = True
    if helper_index >= 0:
        var helper_node = SyntaxNode(
            tree.nodes[helper_index].kind.copy(),
            tree.nodes[helper_index].span.copy(),
            tree.nodes[helper_index].parent,
            tree.nodes[helper_index].first_token,
            tree.nodes[helper_index].last_token,
        )
        callee_name = mlir_function_name(tree, helper_node)
        parameter_name = scalar_parameter_name(tree, helper_node)
        if (
            callee_name == "main"
            or parameter_name.byte_length() == 0
            or scalar_parameter_type(tree, helper_node) != "I32"
            or result_return_type(tree, helper_node) != "Result[I32,I32]"
        ):
            add_mlir_diagnostic(module.diagnostics, "M9050", "result MLIR v0 helper requires `fn name(value: I32) -> I32!I32`")
            return module^
        var helper_body = scalar_body_tokens(tree, helper_node)
        var helper_tokens: List[SyntaxToken] = []
        for index in range(len(helper_body)):
            if helper_body[index].kind == "NEWLINE":
                continue
            if len(helper_tokens) == 0 and helper_body[index].text == "return":
                continue
            helper_tokens.append(
                SyntaxToken(
                    helper_body[index].kind.copy(),
                    helper_body[index].text.copy(),
                    helper_body[index].span.copy(),
                )
            )
        if (
            len(helper_tokens) != 4
            or (helper_tokens[0].text != "Ok" and helper_tokens[0].text != "Err")
            or helper_tokens[1].text != "("
            or helper_tokens[2].text != parameter_name
            or helper_tokens[3].text != ")"
        ):
            add_mlir_diagnostic(module.diagnostics, "M9051", "result MLIR v0 helper must return `Ok(name)` or `Err(name)`")
            return module^
        callee_success = helper_tokens[0].text == "Ok"
    var body = scalar_body_tokens(tree, function)
    var binding: List[SyntaxToken] = []
    var final: List[SyntaxToken] = []
    var line: List[SyntaxToken] = []
    var saw_binding = False
    var saw_final = False
    for index in range(len(body) + 1):
        var at_end = index == len(body)
        if not at_end and body[index].kind != "NEWLINE":
            line.append(
                SyntaxToken(
                    body[index].kind.copy(),
                    body[index].text.copy(),
                    body[index].span.copy(),
                )
            )
            continue
        if len(line) == 0:
            continue
        if saw_final:
            add_mlir_diagnostic(module.diagnostics, "M9051", "result MLIR v0 supports one propagation binding and one final Ok expression")
            return module^
        if line[0].text == "let":
            var valid_direct_binding = (
                len(line) == 8
                and line[1].kind == "WORD"
                and line[2].text == "="
                and (line[3].text == "Ok" or line[3].text == "Err")
                and line[4].text == "("
                and kir_integer_literal_is_valid(line[5].text)
                and line[6].text == ")"
                and line[7].text == "?"
            )
            var valid_call_binding = (
                helper_index >= 0
                and len(line) == 8
                and line[1].kind == "WORD"
                and line[2].text == "="
                and line[3].text == callee_name
                and line[4].text == "("
                and kir_integer_literal_is_valid(line[5].text)
                and line[6].text == ")"
                and line[7].text == "?"
            )
            if saw_binding or (not valid_direct_binding and not valid_call_binding):
                add_mlir_diagnostic(module.diagnostics, "M9051", "result MLIR v0 binding must be `let name = Ok(integer)?`, `Err(integer)?`, or one Result call")
                return module^
            binding = []
            for token_index in range(len(line)):
                binding.append(
                    SyntaxToken(
                        line[token_index].kind.copy(),
                        line[token_index].text.copy(),
                        line[token_index].span.copy(),
                    )
                )
            saw_binding = True
        else:
            saw_final = True
            var start = 0
            if line[0].text == "return":
                start = 1
            for token_index in range(start, len(line)):
                final.append(
                    SyntaxToken(
                        line[token_index].kind.copy(),
                        line[token_index].text.copy(),
                        line[token_index].span.copy(),
                    )
                )
        line = []
    if not saw_binding or len(final) != 4 or final[0].text != "Ok" or final[1].text != "(" or final[2].kind != "WORD" or final[2].text != binding[1].text or final[3].text != ")":
        add_mlir_diagnostic(module.diagnostics, "M9052", "result MLIR v0 requires final `Ok(name)` after one propagated result")
        return module^
    var binding_span = SourceSpan(binding[0].span.source.copy(), binding[0].span.start, binding[len(binding) - 1].span.end)
    var final_span = SourceSpan(final[0].span.source.copy(), final[0].span.start, final[len(final) - 1].span.end)
    var kir: KirModule
    if helper_index >= 0:
        kir = build_result_call_propagation_kir(
            tree.nodes[0].span.source.copy(),
            mlir_function_name(tree, function),
            callee_name.copy(),
            parameter_name.copy(),
            kir_parse_integer(binding[5].text),
            callee_success,
            binding_span.copy(),
            final_span.copy(),
            binding_span.copy(),
        )
    else:
        var initial_success = binding[3].text == "Ok"
        kir = build_result_propagation_kir(
            tree.nodes[0].span.source.copy(),
            mlir_function_name(tree, function),
            kir_parse_integer(binding[5].text),
            initial_success,
            binding_span.copy(),
            final_span.copy(),
            binding_span.copy(),
        )
    return lower_kir_module(kir^, target)


def lower_computed_scalar_module(
    tree: SyntaxTree,
    function: SyntaxNode,
    body: List[SyntaxToken],
    target: MlirToolchain,
) -> MlirModule:
    var module = MlirModule(target.target.copy(), tree.nodes[0].span.source.copy())
    var function_name = mlir_function_name(tree, function)
    var bindings: List[KirScalarBinding] = []
    var final_tokens: List[SyntaxToken] = []
    var saw_final = False
    var body_index = 0
    while body_index < len(body):
        while body_index < len(body) and body[body_index].kind == "NEWLINE":
            body_index += 1
        if body_index >= len(body):
            break
        var line_start = body_index
        while body_index < len(body) and body[body_index].kind != "NEWLINE":
            body_index += 1
        var line_end = body_index
        if line_end <= line_start:
            continue
        var first = body[line_start].text.copy()
        if first == "let" or first == "var":
            if saw_final:
                add_mlir_diagnostic(
                    module.diagnostics,
                    "M9003",
                    "scalar MLIR v0 requires bindings before the final expression",
                )
                return module^
            if (
                line_end - line_start < 4
                or body[line_start + 1].kind != "WORD"
                or body[line_start + 2].text != "="
            ):
                add_mlir_diagnostic(
                    module.diagnostics,
                    "M9003",
                    "computed scalar bindings require `let name = expression` or `var name = expression`",
                )
                return module^
            var expression_tokens: List[SyntaxToken] = []
            for index in range(line_start + 3, line_end):
                expression_tokens.append(
                    SyntaxToken(
                        body[index].kind.copy(),
                        body[index].text.copy(),
                        body[index].span.copy(),
                    )
                )
            var postfix = parse_scalar_postfix(expression_tokens^)
            if not postfix.is_valid():
                append_mlir_diagnostics(module.diagnostics, postfix.diagnostics)
                return module^
            var binding = postfix.into_binding(body[line_start + 1].text.copy())
            bindings.append(binding^)
            continue
        if (
            line_end - line_start >= 2
            and body[line_start].kind == "WORD"
            and body[line_start + 1].text == "="
        ):
            add_mlir_diagnostic(
                module.diagnostics,
                "M9003",
                "computed scalar MLIR v0 does not yet support assignment statements",
            )
            return module^
        if saw_final:
            add_mlir_diagnostic(
                module.diagnostics,
                "M9003",
                "computed scalar MLIR v0 supports one final expression",
            )
            return module^
        saw_final = True
        var start = line_start
        if first == "return":
            start += 1
        for index in range(start, line_end):
            final_tokens.append(
                SyntaxToken(
                    body[index].kind.copy(),
                    body[index].text.copy(),
                    body[index].span.copy(),
                )
            )

    if not saw_final:
        add_mlir_diagnostic(
            module.diagnostics,
            "M9003",
            "computed scalar MLIR v0 requires one final expression or return",
        )
        return module^
    var final_postfix = parse_scalar_postfix(final_tokens^)
    if not final_postfix.is_valid():
        append_mlir_diagnostics(module.diagnostics, final_postfix.diagnostics)
        return module^
    var kir = build_scalar_kir_from_postfixes(
        tree.nodes[0].span.source.copy(),
        function_name.copy(),
        bindings^,
        final_postfix^,
    )
    return lower_kir_module(kir^, target)


def lower_call_module(tree: SyntaxTree, target: MlirToolchain) -> MlirModule:
    var function_indices: List[Int] = []
    for index in range(1, len(tree.nodes)):
        if tree.nodes[index].kind == "function_decl":
            function_indices.append(index)
    if len(function_indices) != 2:
        var invalid = MlirModule(
            target.target.copy(),
            tree.nodes[0].span.source.copy(),
        )
        add_mlir_diagnostic(
            invalid.diagnostics,
            "M9020",
            "KIR call v0 requires exactly two functions",
        )
        return invalid^

    var main_index = -1
    var callee_index = -1
    for index in range(len(function_indices)):
        var candidate = function_indices[index]
        var candidate_name = mlir_function_name(tree, tree.nodes[candidate])
        if candidate_name == "main":
            main_index = candidate
        else:
            callee_index = candidate
    if main_index < 0 or callee_index < 0:
        var missing = MlirModule(
            target.target.copy(),
            tree.nodes[0].span.source.copy(),
        )
        add_mlir_diagnostic(
            missing.diagnostics,
            "M9020",
            "KIR call v0 requires one `main` and one direct callee",
        )
        return missing^

    var callee_node = SyntaxNode(
        tree.nodes[callee_index].kind.copy(),
        tree.nodes[callee_index].span.copy(),
        tree.nodes[callee_index].parent,
        tree.nodes[callee_index].first_token,
        tree.nodes[callee_index].last_token,
    )
    var main_node = SyntaxNode(
        tree.nodes[main_index].kind.copy(),
        tree.nodes[main_index].span.copy(),
        tree.nodes[main_index].parent,
        tree.nodes[main_index].first_token,
        tree.nodes[main_index].last_token,
    )
    var main_parameter_count = scalar_parameter_count(tree, main_node)
    var main_result_type = scalar_return_type(tree, main_node)
    var callee_parameter_count = scalar_parameter_count(tree, callee_node)
    var callee_parameter_type = scalar_parameter_type(tree, callee_node)
    var callee_result_type = scalar_return_type(tree, callee_node)
    if (
        main_parameter_count != 0
        or main_result_type != "I32"
        or callee_parameter_count != 1
        or callee_parameter_type != "I32"
        or callee_result_type != "I32"
    ):
        var invalid_signature = MlirModule(
            target.target.copy(),
            tree.nodes[0].span.source.copy(),
        )
        add_mlir_diagnostic(
            invalid_signature.diagnostics,
            "M9021",
            "KIR call v0 requires `main() -> I32` and one `I32` -> `I32` callee",
        )
        return invalid_signature^
    var parameter_name = scalar_parameter_name(tree, callee_node)
    if parameter_name.byte_length() == 0:
        var missing_parameter = MlirModule(
            target.target.copy(),
            tree.nodes[0].span.source.copy(),
        )
        add_mlir_diagnostic(
            missing_parameter.diagnostics,
            "M9021",
            "KIR call v0 requires one integer callee parameter",
        )
        return missing_parameter^
    var callee_body = scalar_body_tokens(tree, callee_node)
    var callee_expression: List[SyntaxToken] = []
    for index in range(len(callee_body)):
        if callee_body[index].kind != "NEWLINE":
            if len(callee_expression) == 0 and callee_body[index].text == "return":
                continue
            callee_expression.append(
                SyntaxToken(
                    callee_body[index].kind.copy(),
                    callee_body[index].text.copy(),
                    callee_body[index].span.copy(),
                )
            )
    var callee_postfix = parse_scalar_postfix(callee_expression^)
    if not callee_postfix.is_valid():
        var invalid_callee = MlirModule(
            target.target.copy(),
            tree.nodes[0].span.source.copy(),
        )
        append_mlir_diagnostics(invalid_callee.diagnostics, callee_postfix.diagnostics)
        return invalid_callee^

    var main_body = scalar_body_tokens(tree, main_node)
    var call_tokens: List[SyntaxToken] = []
    for index in range(len(main_body)):
        if main_body[index].kind != "NEWLINE":
            if len(call_tokens) == 0 and main_body[index].text == "return":
                continue
            call_tokens.append(
                SyntaxToken(
                    main_body[index].kind.copy(),
                    main_body[index].text.copy(),
                    main_body[index].span.copy(),
                )
            )
    if (
        len(call_tokens) != 4
        or call_tokens[0].kind != "WORD"
        or call_tokens[1].text != "("
        or not kir_integer_literal_is_valid(call_tokens[2].text)
        or call_tokens[3].text != ")"
    ):
        var invalid_call = MlirModule(
            target.target.copy(),
            tree.nodes[0].span.source.copy(),
        )
        add_mlir_diagnostic(
            invalid_call.diagnostics,
            "M9022",
            "KIR call v0 requires one direct call with one integer argument",
        )
        return invalid_call^
    var callee_name = mlir_function_name(tree, callee_node)
    if call_tokens[0].text != callee_name:
        var wrong_callee = MlirModule(
            target.target.copy(),
            tree.nodes[0].span.source.copy(),
        )
        add_mlir_diagnostic(
            wrong_callee.diagnostics,
            "M9023",
            "KIR call v0 call target does not match the declared callee",
        )
        return wrong_callee^
    var call_span = SourceSpan(
        call_tokens[0].span.source.copy(),
        call_tokens[0].span.start,
        call_tokens[3].span.end,
    )
    var kir = build_call_kir(
        tree.nodes[0].span.source.copy(),
        String("main"),
        callee_name.copy(),
        parameter_name.copy(),
        kir_parse_integer(call_tokens[2].text),
        callee_postfix.text^,
        callee_postfix.kind^,
        callee_postfix.spans^,
        call_span^,
    )
    return lower_kir_module(kir^, target)


def scalar_parameter_name(tree: SyntaxTree, node: SyntaxNode) -> String:
    var in_parameters = False
    for index in range(node.first_token, node.last_token + 1):
        var token = SyntaxToken(
            tree.lexed.tokens[index].kind.copy(),
            tree.lexed.tokens[index].text.copy(),
            tree.lexed.tokens[index].span.copy(),
        )
        if token.text == "(":
            in_parameters = True
            continue
        if token.text == ")":
            break
        if in_parameters and token.kind == "WORD":
            return token.text.copy()
    return String("")


def scalar_parameter_count(tree: SyntaxTree, node: SyntaxNode) -> Int:
    var in_parameters = False
    var count = 0
    var segment_has_name = False
    for index in range(node.first_token, node.last_token + 1):
        var token = SyntaxToken(
            tree.lexed.tokens[index].kind.copy(),
            tree.lexed.tokens[index].text.copy(),
            tree.lexed.tokens[index].span.copy(),
        )
        if token.text == "(":
            in_parameters = True
            continue
        if token.text == ")":
            break
        if not in_parameters:
            continue
        if token.text == ",":
            if segment_has_name:
                count += 1
            segment_has_name = False
        elif token.text == ":":
            continue
        elif token.kind == "WORD" and not segment_has_name:
            segment_has_name = True
    if segment_has_name:
        count += 1
    return count


def scalar_parameter_type(tree: SyntaxTree, node: SyntaxNode) -> String:
    var in_parameters = False
    var saw_separator = False
    for index in range(node.first_token, node.last_token + 1):
        var token = SyntaxToken(
            tree.lexed.tokens[index].kind.copy(),
            tree.lexed.tokens[index].text.copy(),
            tree.lexed.tokens[index].span.copy(),
        )
        if token.text == "(":
            in_parameters = True
            continue
        if token.text == ")":
            break
        if not in_parameters:
            continue
        if token.text == ":":
            saw_separator = True
            continue
        if saw_separator and token.kind == "WORD":
            return token.text.copy()
    return String("")


def scalar_return_type(tree: SyntaxTree, node: SyntaxNode) -> String:
    var saw_arrow = False
    for index in range(node.first_token, node.last_token + 1):
        var token = SyntaxToken(
            tree.lexed.tokens[index].kind.copy(),
            tree.lexed.tokens[index].text.copy(),
            tree.lexed.tokens[index].span.copy(),
        )
        if token.text == "-":
            if index + 1 <= node.last_token and tree.lexed.tokens[index + 1].text == ">":
                saw_arrow = True
            continue
        if saw_arrow and token.kind == "WORD":
            return token.text.copy()
    return String("")


def lower_scalar_module(tree: SyntaxTree, target: MlirToolchain) -> MlirModule:
    var top_level_function_count = 0
    for index in range(1, len(tree.nodes)):
        if tree.nodes[index].kind == "function_decl":
            top_level_function_count += 1
    if top_level_function_count > 1:
        for index in range(1, len(tree.nodes)):
            if tree.nodes[index].kind != "function_decl":
                continue
            var candidate = SyntaxNode(
                tree.nodes[index].kind.copy(),
                tree.nodes[index].span.copy(),
                tree.nodes[index].parent,
                tree.nodes[index].first_token,
                tree.nodes[index].last_token,
            )
            if (
                mlir_function_name(tree, candidate) == "main"
                and result_return_type(tree, candidate) == "Result[I32,I32]"
            ):
                if has_owned_collection_binding(scalar_body_tokens(tree, candidate)):
                    return lower_cleanup_result_module(tree, candidate, target)
                return lower_result_module(tree, candidate, target)
        return lower_call_module(tree, target)
    if top_level_function_count == 1:
        for index in range(1, len(tree.nodes)):
            if tree.nodes[index].kind != "function_decl":
                continue
            var candidate = SyntaxNode(
                tree.nodes[index].kind.copy(),
                tree.nodes[index].span.copy(),
                tree.nodes[index].parent,
                tree.nodes[index].first_token,
                tree.nodes[index].last_token,
            )
            if result_return_type(tree, candidate) == "Result[I32,I32]":
                if has_owned_collection_binding(scalar_body_tokens(tree, candidate)):
                    return lower_cleanup_result_module(tree, candidate, target)
                return lower_result_module(tree, candidate, target)
    if tree_has_owned_collection_branch(tree):
        for index in range(1, len(tree.nodes)):
            if tree.nodes[index].kind != "function_decl":
                continue
            var candidate = SyntaxNode(
                tree.nodes[index].kind.copy(),
                tree.nodes[index].span.copy(),
                tree.nodes[index].parent,
                tree.nodes[index].first_token,
                tree.nodes[index].last_token,
            )
            return lower_owned_collection_branch_module(tree, candidate, target)
    if tree_has_while_statement(tree):
        return lower_loop_module(tree, target)
    if tree_has_nested_if_expression(tree):
        return lower_nested_conditional_module(tree, target)
    if tree_has_if_expression(tree):
        return lower_conditional_module(tree, target)
    var module = MlirModule(target.target.copy(), tree.nodes[0].span.source.copy())
    var function_name = String("")
    var function_span = SourceSpan(tree.nodes[0].span.source.copy(), 0, 0)

    var function_index = -1
    var function_count = 0
    for index in range(1, len(tree.nodes)):
        if tree.nodes[index].kind == "function_decl":
            function_index = index
            function_count += 1

    if function_count != 1:
        add_mlir_diagnostic(
            module.diagnostics,
            "M9004",
            "scalar MLIR v0 requires exactly one function",
        )
        return module^

    var function = SyntaxNode(
        tree.nodes[function_index].kind.copy(),
        tree.nodes[function_index].span.copy(),
        tree.nodes[function_index].parent,
        tree.nodes[function_index].first_token,
        tree.nodes[function_index].last_token,
    )
    var saw_fn = False
    for index in range(function.first_token, function.last_token + 1):
        if tree.lexed.tokens[index].text == "fn":
            saw_fn = True
            function_span = tree.lexed.tokens[index].span.copy()
        elif saw_fn and tree.lexed.tokens[index].kind == "WORD":
            function_name = tree.lexed.tokens[index].text.copy()
            break

    var body = scalar_body_tokens(tree, function)
    if has_owned_collection_binding(body):
        return lower_owned_collection_module(tree, function, body^, target)
    if has_computed_scalar_binding(body):
        return lower_computed_scalar_module(tree, function, body^, target)
    var expression_body: List[SyntaxToken] = []
    var binding_names: List[String] = []
    var binding_values: List[String] = []
    var binding_mutable: List[Bool] = []
    var body_index = 0
    var saw_expression = False
    while body_index < len(body):
        while body_index < len(body) and body[body_index].kind == "NEWLINE":
            body_index += 1
        if body_index >= len(body):
            break
        var line_start = body_index
        while body_index < len(body) and body[body_index].kind != "NEWLINE":
            body_index += 1
        var line_end = body_index
        if line_end <= line_start:
            continue
        var first = body[line_start].text.copy()
        if first == "let" or first == "var":
            if saw_expression:
                add_mlir_diagnostic(
                    module.diagnostics,
                    "M9003",
                    "scalar MLIR v0 requires bindings before the final expression",
                )
                return module^
            if line_end - line_start != 4:
                add_mlir_diagnostic(
                    module.diagnostics,
                    "M9003",
                    "scalar MLIR v0 bindings require `let name = integer` or `var name = integer`",
                )
                return module^
            if body[line_start + 1].kind != "WORD" or body[line_start + 2].text != "=":
                add_mlir_diagnostic(
                    module.diagnostics,
                    "M9003",
                    "scalar MLIR v0 bindings require `let name = integer` or `var name = integer`",
                )
                return module^
            var binding_value = body[line_start + 3].text.copy()
            if not is_integer_literal(binding_value):
                add_mlir_diagnostic(
                    module.diagnostics,
                    "M9003",
                    "scalar MLIR v0 binding values must be integer literals",
                )
                return module^
            binding_names.append(body[line_start + 1].text.copy())
            binding_values.append(binding_value^)
            binding_mutable.append(first == "var")
            continue
        if first == "return":
            if saw_expression:
                add_mlir_diagnostic(
                    module.diagnostics,
                    "M9003",
                    "scalar MLIR v0 requires one final expression or return",
                )
                return module^
            if line_end - line_start <= 1:
                add_mlir_diagnostic(
                    module.diagnostics,
                    "M9003",
                    "scalar MLIR v0 return requires an integer expression",
                )
                return module^
            saw_expression = True
            for line_index in range(line_start + 1, line_end):
                expression_body.append(
                    SyntaxToken(
                        body[line_index].kind.copy(),
                        body[line_index].text.copy(),
                        body[line_index].span.copy(),
                    )
                )
            continue
        if (
            line_end - line_start >= 2
            and body[line_start].kind == "WORD"
            and body[line_start + 1].text == "="
        ):
            if saw_expression:
                add_mlir_diagnostic(
                    module.diagnostics,
                    "M9003",
                    "scalar MLIR v0 requires assignments before the final expression",
                )
                return module^
            if line_end - line_start != 3:
                add_mlir_diagnostic(
                    module.diagnostics,
                    "M9003",
                    "scalar MLIR v0 assignments require `name = integer`",
                )
                return module^
            var assignment_index = scalar_binding_index(
                binding_names,
                body[line_start].text,
            )
            if assignment_index < 0 or not binding_mutable[assignment_index]:
                add_mlir_diagnostic(
                    module.diagnostics,
                    "M9003",
                    "scalar MLIR v0 assignments require a prior `var` binding",
                )
                return module^
            var assignment_value = body[line_start + 2].text.copy()
            if not is_integer_literal(assignment_value):
                add_mlir_diagnostic(
                    module.diagnostics,
                    "M9003",
                    "scalar MLIR v0 assignment values must be integer literals",
                )
                return module^
            binding_values[assignment_index] = assignment_value^
            continue
        if saw_expression:
            add_mlir_diagnostic(
                module.diagnostics,
                "M9003",
                "scalar MLIR v0 supports bindings before one final expression",
            )
            return module^
        saw_expression = True
        for line_index in range(line_start, line_end):
            expression_body.append(
                SyntaxToken(
                    body[line_index].kind.copy(),
                    body[line_index].text.copy(),
                    body[line_index].span.copy(),
                )
            )

    var resolved_body: List[SyntaxToken] = []
    for index in range(len(expression_body)):
        var token = SyntaxToken(
            expression_body[index].kind.copy(),
            expression_body[index].text.copy(),
            expression_body[index].span.copy(),
        )
        if token.kind == "WORD" and not is_integer_literal(token.text):
            var value = scalar_binding_value(binding_names, binding_values, token.text)
            if value.byte_length() > 0:
                resolved_body.append(
                    SyntaxToken(
                        token.kind.copy(),
                        value.copy(),
                        token.span.copy(),
                    )
                )
                continue
        resolved_body.append(token^)
    body = resolved_body^
    var normalized_body: List[SyntaxToken] = []
    var normalize_index = 0
    while normalize_index < len(body):
        var token = SyntaxToken(
            body[normalize_index].kind.copy(),
            body[normalize_index].text.copy(),
            body[normalize_index].span.copy(),
        )
        var unary_context = len(normalized_body) == 0
        if not unary_context and normalized_body[len(normalized_body) - 1].text == "(":
            unary_context = True
        if (
            not unary_context
            and is_scalar_operator(
                normalized_body[len(normalized_body) - 1].text
            )
        ):
            unary_context = True
        if (
            token.text == "-"
            and unary_context
            and normalize_index + 1 < len(body)
            and is_integer_literal(body[normalize_index + 1].text)
        ):
            var next_token = SyntaxToken(
                body[normalize_index + 1].kind.copy(),
                body[normalize_index + 1].text.copy(),
                body[normalize_index + 1].span.copy(),
            )
            var combined_span = SourceSpan(
                token.span.source.copy(),
                token.span.start,
                next_token.span.end,
            )
            normalized_body.append(
                SyntaxToken(
                    String("INTEGER"),
                    String("-") + next_token.text,
                    combined_span^,
                )
            )
            normalize_index += 2
            continue
        normalized_body.append(token^)
        normalize_index += 1
    body = normalized_body^
    var postfix_text: List[String] = []
    var postfix_kind: List[String] = []
    var postfix_spans: List[SourceSpan] = []
    var operator_stack: List[String] = []
    var operator_spans: List[SourceSpan] = []
    var expecting_value = True

    for index in range(len(body)):
        var token = SyntaxToken(
            body[index].kind.copy(),
            body[index].text.copy(),
            body[index].span.copy(),
        )
        if is_integer_literal(token.text):
            if not expecting_value:
                add_mlir_diagnostic(
                    module.diagnostics,
                    "M9003",
                    "scalar MLIR v0 body has adjacent integer literals",
                )
                return module^
            postfix_text.append(token.text.copy())
            postfix_kind.append(String("literal"))
            postfix_spans.append(token.span.copy())
            expecting_value = False
        elif token.text == "(":
            if not expecting_value:
                add_mlir_diagnostic(
                    module.diagnostics,
                    "M9003",
                    "scalar MLIR v0 body has an unexpected opening parenthesis",
                )
                return module^
            operator_stack.append(token.text.copy())
            operator_spans.append(token.span.copy())
        elif token.text == ")":
            if expecting_value:
                add_mlir_diagnostic(
                    module.diagnostics,
                    "M9003",
                    "scalar MLIR v0 body has an empty or incomplete parenthesized expression",
                )
                return module^
            var found_open = False
            while len(operator_stack) > 0:
                var top_index = len(operator_stack) - 1
                var top = operator_stack[top_index].copy()
                var top_span = operator_spans[top_index].copy()
                _ = operator_stack.pop()
                _ = operator_spans.pop()
                if top == "(":
                    found_open = True
                    break
                postfix_text.append(top^)
                postfix_kind.append(String("operator"))
                postfix_spans.append(top_span^)
            if not found_open:
                add_mlir_diagnostic(
                    module.diagnostics,
                    "M9003",
                    "scalar MLIR v0 body has an unmatched closing parenthesis",
                )
                return module^
            expecting_value = False
        elif is_scalar_operator(token.text):
            if expecting_value:
                add_mlir_diagnostic(
                    module.diagnostics,
                    "M9003",
                    "scalar MLIR v0 does not support unary operators",
                )
                return module^
            while len(operator_stack) > 0:
                var top_index = len(operator_stack) - 1
                var top = operator_stack[top_index].copy()
                if top == "(" or scalar_precedence(top) < scalar_precedence(token.text):
                    break
                var top_span = operator_spans[top_index].copy()
                _ = operator_stack.pop()
                _ = operator_spans.pop()
                postfix_text.append(top^)
                postfix_kind.append(String("operator"))
                postfix_spans.append(top_span^)
            operator_stack.append(token.text.copy())
            operator_spans.append(token.span.copy())
            expecting_value = True
        else:
            add_mlir_diagnostic(
                module.diagnostics,
                "M9003",
                "scalar MLIR v0 body must be an integer expression using +, -, *, /, %, and parentheses",
            )
            return module^

    if len(postfix_text) == 0 or expecting_value:
        add_mlir_diagnostic(
            module.diagnostics,
            "M9003",
            "scalar MLIR v0 body must end with an integer value",
        )
        return module^
    while len(operator_stack) > 0:
        var top_index = len(operator_stack) - 1
        var top = operator_stack[top_index].copy()
        var top_span = operator_spans[top_index].copy()
        _ = operator_stack.pop()
        _ = operator_spans.pop()
        if top == "(":
            add_mlir_diagnostic(
                module.diagnostics,
                "M9003",
                "scalar MLIR v0 body has an unmatched opening parenthesis",
            )
            return module^
        postfix_text.append(top^)
        postfix_kind.append(String("operator"))
        postfix_spans.append(top_span^)

    if function_name.byte_length() == 0:
        add_mlir_diagnostic(module.diagnostics, "M9001", "scalar MLIR lowering requires a function")
        return module^
    var literal_count = 0
    var operator_count = 0
    for index in range(len(postfix_kind)):
        if postfix_kind[index] == "literal":
            literal_count += 1
        else:
            operator_count += 1
    if literal_count == 0:
        add_mlir_diagnostic(module.diagnostics, "M9002", "scalar MLIR lowering requires an integer literal")
        return module^
    if literal_count > 8 or operator_count != literal_count - 1:
        add_mlir_diagnostic(
            module.diagnostics,
            "M9003",
            "scalar MLIR v0 supports one literal or an expression with up to eight integer values",
        )
        return module^

    module.kir = build_scalar_kir(
        tree.nodes[0].span.source.copy(),
        function_name.copy(),
        postfix_text,
        postfix_kind,
        postfix_spans,
    )
    if not module.kir.is_valid():
        for index in range(len(module.kir.diagnostics.records)):
            var message = module.kir.diagnostics.records[index].message.copy()
            if module.kir.diagnostics.records[index].code == "M9011":
                message = String("scalar MLIR v0 rejects a statically known zero divisor")
            add_mlir_diagnostic(
                module.diagnostics,
                module.kir.diagnostics.records[index].code.copy(),
                message^,
            )
        if len(module.diagnostics.records) == 0:
            add_mlir_diagnostic(
                module.diagnostics,
                "M9012",
                "cannot lower invalid KIR",
            )
        return module^

    var text = "module attributes {llvm.target_triple = \""
    text += target.target + "\"} {\n"
    text += "  func.func @" + function_name + "() -> i32 {\n"
    var value_names: List[String] = []
    for index in range(len(module.kir.functions[0].blocks[0].operations)):
        var kir_op = module.kir.functions[0].blocks[0].operations[index].copy()
        var result_name: String
        var operation_name: String
        var operands: String
        if kir_op.opcode == "const":
            result_name = "%k" + String(kir_op.result)
            operation_name = String("arith.constant")
            operands = kir_op.literal.copy()
            text += "    " + result_name + " = " + operation_name
            text += " " + operands + " : i32 " + location(kir_op.span) + "\n"
        else:
            result_name = "%v" + String(kir_op.result)
            operation_name = kir_mlir_operation(kir_op.opcode)
            operands = value_names[kir_op.left] + ", " + value_names[kir_op.right]
            text += "    " + result_name + " = " + operation_name
            text += " " + operands + " : i32 " + location(kir_op.span) + "\n"
        module.operations.append(
            MlirOperation(
                operation_name.copy(),
                result_name.copy(),
                operands.copy(),
                kir_op.span.copy(),
            )
        )
        value_names.append(result_name^)

    var current = value_names[module.kir.functions[0].blocks[0].return_value].copy()
    text += "    return " + current + " : i32 " + location(function_span) + "\n"
    text += "  }\n}\n"
    module.text = text^
    return module^


def make_mlir_plan(module: MlirModule, tools: MlirToolchain) -> MlirPlan:
    var plan = MlirPlan(module.text.copy(), module.target.copy(), tools.cwd.copy())
    if not module.is_valid():
        add_mlir_diagnostic(plan.diagnostics, "M9005", "cannot plan an invalid MLIR module")
        return plan^
    if tools.optimizer.find("mojo") >= 0 or tools.translator.find("mojo") >= 0 or tools.linker.find("mojo") >= 0:
        plan.invokes_mojo = True
        add_mlir_diagnostic(plan.diagnostics, "M9006", "direct MLIR plan must not invoke the Mojo compiler")
        return plan^
    plan.commands.append(
        "cwd=" + tools.cwd + " " + tools.optimizer
        + " --verify-each --lower-affine --finalize-memref-to-llvm"
        + " --convert-arith-to-llvm --convert-index-to-llvm"
        + " --convert-cf-to-llvm --convert-func-to-llvm"
        + " --reconcile-unrealized-casts"
    )
    plan.commands.append(
        "cwd=" + tools.cwd + " " + tools.translator + " --mlir-to-llvmir"
    )
    plan.commands.append(
        "cwd=" + tools.cwd + " " + tools.linker
        + " <llvm-ir> -o <binary> --target=" + module.target
    )
    return plan^


def validate_mlir_result(plan: MlirPlan, result: MlirRunResult) -> DiagnosticBag:
    var diagnostics = DiagnosticBag()
    if not plan.is_valid():
        add_mlir_diagnostic(diagnostics, "M9007", "cannot accept a result for an invalid MLIR plan")
    if result.invoked_mojo:
        add_mlir_diagnostic(diagnostics, "M9006", "direct MLIR execution invoked the Mojo compiler")
    if not result.complete:
        add_mlir_diagnostic(diagnostics, "M9008", "MLIR execution response must be complete")
    if result.exit_code != 0:
        add_mlir_diagnostic(diagnostics, "M9009", "MLIR CPU execution failed")
    return diagnostics^


def location(span: SourceSpan) -> String:
    return "loc(\"kero:" + String(span.source.raw) + ":" + String(span.start) + ":" + String(span.end) + "\")"


def scalar_diagnostic(
    mut result: ScalarPostfix,
    span: SourceSpan,
    message: String,
):
    result.diagnostics.add(
        Diagnostic(String("M9003"), span.copy(), message.copy())
    )


def normalized_scalar_tokens(tokens: List[SyntaxToken]) -> List[SyntaxToken]:
    var result: List[SyntaxToken] = []
    var index = 0
    while index < len(tokens):
        var token = SyntaxToken(
            tokens[index].kind.copy(),
            tokens[index].text.copy(),
            tokens[index].span.copy(),
        )
        var unary_context = len(result) == 0
        if not unary_context and result[len(result) - 1].text == "(":
            unary_context = True
        if (
            not unary_context
            and is_scalar_operator(result[len(result) - 1].text)
        ):
            unary_context = True
        if (
            token.text == "-"
            and unary_context
            and index + 1 < len(tokens)
            and is_integer_literal(tokens[index + 1].text)
        ):
            var next_token = SyntaxToken(
                tokens[index + 1].kind.copy(),
                tokens[index + 1].text.copy(),
                tokens[index + 1].span.copy(),
            )
            result.append(
                SyntaxToken(
                    String("INTEGER"),
                    String("-") + next_token.text,
                    SourceSpan(
                        token.span.source.copy(),
                        token.span.start,
                        next_token.span.end,
                    ),
                )
            )
            index += 2
            continue
        result.append(token^)
        index += 1
    return result^


def parse_scalar_postfix(tokens: List[SyntaxToken]) -> ScalarPostfix:
    var result = ScalarPostfix()
    var body = normalized_scalar_tokens(tokens)
    var operator_stack: List[String] = []
    var operator_spans: List[SourceSpan] = []
    var expecting_value = True
    var operand_count = 0

    for index in range(len(body)):
        var token = SyntaxToken(
            body[index].kind.copy(),
            body[index].text.copy(),
            body[index].span.copy(),
        )
        if is_integer_literal(token.text):
            if not expecting_value:
                scalar_diagnostic(
                    result,
                    token.span.copy(),
                    String("scalar MLIR v0 body has adjacent integer values"),
                )
                return result^
            result.text.append(token.text.copy())
            result.kind.append(String("literal"))
            result.spans.append(token.span.copy())
            operand_count += 1
            expecting_value = False
        elif token.kind == "WORD":
            if not expecting_value:
                scalar_diagnostic(
                    result,
                    token.span.copy(),
                    String("scalar MLIR v0 body has adjacent names"),
                )
                return result^
            result.text.append(token.text.copy())
            result.kind.append(String("binding"))
            result.spans.append(token.span.copy())
            operand_count += 1
            expecting_value = False
        elif token.text == "(":
            if not expecting_value:
                scalar_diagnostic(
                    result,
                    token.span.copy(),
                    String("scalar MLIR v0 body has an unexpected opening parenthesis"),
                )
                return result^
            operator_stack.append(token.text.copy())
            operator_spans.append(token.span.copy())
        elif token.text == ")":
            if expecting_value:
                scalar_diagnostic(
                    result,
                    token.span.copy(),
                    String("scalar MLIR v0 body has an empty or incomplete parenthesized expression"),
                )
                return result^
            var found_open = False
            while len(operator_stack) > 0:
                var top_index = len(operator_stack) - 1
                var top = operator_stack[top_index].copy()
                var top_span = operator_spans[top_index].copy()
                _ = operator_stack.pop()
                _ = operator_spans.pop()
                if top == "(":
                    found_open = True
                    break
                result.text.append(top^)
                result.kind.append(String("operator"))
                result.spans.append(top_span^)
            if not found_open:
                scalar_diagnostic(
                    result,
                    token.span.copy(),
                    String("scalar MLIR v0 body has an unmatched closing parenthesis"),
                )
                return result^
            expecting_value = False
        elif is_scalar_operator(token.text):
            if expecting_value:
                scalar_diagnostic(
                    result,
                    token.span.copy(),
                    String("scalar MLIR v0 does not support unary operators"),
                )
                return result^
            while len(operator_stack) > 0:
                var top_index = len(operator_stack) - 1
                var top = operator_stack[top_index].copy()
                if top == "(" or scalar_precedence(top) < scalar_precedence(token.text):
                    break
                var top_span = operator_spans[top_index].copy()
                _ = operator_stack.pop()
                _ = operator_spans.pop()
                result.text.append(top^)
                result.kind.append(String("operator"))
                result.spans.append(top_span^)
            operator_stack.append(token.text.copy())
            operator_spans.append(token.span.copy())
            expecting_value = True
        else:
            scalar_diagnostic(
                result,
                token.span.copy(),
                String("scalar MLIR v0 body must use integer values, names, +, -, *, /, %, and parentheses"),
            )
            return result^

    if len(result.text) == 0 or expecting_value:
        scalar_diagnostic(
            result,
            SourceSpan(SourceId(0), 0, 0),
            String("scalar MLIR v0 body must end with an integer value or name"),
        )
        return result^
    while len(operator_stack) > 0:
        var top_index = len(operator_stack) - 1
        var top = operator_stack[top_index].copy()
        var top_span = operator_spans[top_index].copy()
        _ = operator_stack.pop()
        _ = operator_spans.pop()
        if top == "(":
            scalar_diagnostic(
                result,
                top_span.copy(),
                String("scalar MLIR v0 body has an unmatched opening parenthesis"),
            )
            return result^
        result.text.append(top^)
        result.kind.append(String("operator"))
        result.spans.append(top_span^)

    var operator_count = len(result.text) - operand_count
    if operand_count == 0 or operand_count > 8 or operator_count != operand_count - 1:
        scalar_diagnostic(
            result,
            SourceSpan(SourceId(0), 0, 0),
            String("scalar MLIR v0 supports up to eight integer values in one expression"),
        )
    return result^


def append_mlir_diagnostics(
    mut target: DiagnosticBag,
    source: DiagnosticBag,
):
    for index in range(len(source.records)):
        target.add(
            Diagnostic(
                source.records[index].code.copy(),
                source.records[index].span.copy(),
                source.records[index].message.copy(),
            )
        )


def has_owned_collection_binding(body: List[SyntaxToken]) -> Bool:
    var body_index = 0
    while body_index < len(body):
        while body_index < len(body) and body[body_index].kind == "NEWLINE":
            body_index += 1
        if body_index >= len(body):
            break
        var line_start = body_index
        while body_index < len(body) and body[body_index].kind != "NEWLINE":
            body_index += 1
        var line_end = body_index
        if (
            line_end - line_start >= 4
            and (body[line_start].text == "var" or body[line_start].text == "let")
            and body[line_start + 2].text == "="
            and body[line_start + 3].text == "["
        ):
            return True
    return False


def has_computed_scalar_binding(body: List[SyntaxToken]) -> Bool:
    var body_index = 0
    while body_index < len(body):
        while body_index < len(body) and body[body_index].kind == "NEWLINE":
            body_index += 1
        if body_index >= len(body):
            break
        var line_start = body_index
        while body_index < len(body) and body[body_index].kind != "NEWLINE":
            body_index += 1
        var line_end = body_index
        if line_end - line_start < 4:
            continue
        if body[line_start].text != "let" and body[line_start].text != "var":
            continue
        if body[line_start + 2].text != "=":
            continue
        if line_end - line_start != 4 or not is_integer_literal(body[line_start + 3].text):
            return True
    return False


def is_integer_literal(text: String) -> Bool:
    if text.byte_length() == 0:
        return False
    var first = True
    var digits = 0
    for codepoint in text.codepoint_slices():
        var value = String(codepoint)
        if first and value == "-":
            first = False
            continue
        first = False
        if value < "0" or value > "9":
            return False
        digits += 1
    return digits > 0


def is_scalar_operator(text: String) -> Bool:
    return (
        text == "+"
        or text == "-"
        or text == "*"
        or text == "/"
        or text == "%"
    )


def scalar_precedence(text: String) -> Int:
    if text == "*" or text == "/" or text == "%":
        return 2
    if text == "+" or text == "-":
        return 1
    return -1


def kir_mlir_operation(opcode: String) -> String:
    if opcode == "add":
        return String("arith.addi")
    if opcode == "sub":
        return String("arith.subi")
    if opcode == "mul":
        return String("arith.muli")
    if opcode == "div":
        return String("arith.divsi")
    return String("arith.remsi")


def tree_has_owned_collection_branch(tree: SyntaxTree) -> Bool:
    for function_index in range(1, len(tree.nodes)):
        if tree.nodes[function_index].kind != "function_decl":
            continue
        var function_suite = -1
        for index in range(1, len(tree.nodes)):
            if (
                tree.nodes[index].kind == "suite"
                and tree.nodes[index].parent == function_index
            ):
                function_suite = index
                break
        var has_binding = False
        var has_if = False
        for index in range(1, len(tree.nodes)):
            if tree.nodes[index].parent != function_suite:
                continue
            if tree.nodes[index].kind == "var_stmt":
                var tokens = scalar_node_tokens(tree, index)
                if len(tokens) > 3 and tokens[0].text == "var" and tokens[3].text == "[":
                    has_binding = True
            elif tree.nodes[index].kind == "if_expression":
                has_if = True
        if has_binding and has_if:
            return True
    return False


def tree_has_nested_if_expression(tree: SyntaxTree) -> Bool:
    for index in range(1, len(tree.nodes)):
        if tree.nodes[index].kind != "if_expression":
            continue
        var suite = tree.nodes[index].parent
        if suite < 0 or tree.nodes[suite].kind != "suite":
            continue
        var parent = tree.nodes[suite].parent
        if parent >= 0 and tree.nodes[parent].kind == "if_expression":
            return True
    return False


def nested_conditional_values(tree: SyntaxTree, if_index: Int) -> List[Int]:
    var values: List[Int] = []
    var operator = String("")
    var colon = -1
    for index in range(tree.nodes[if_index].first_token, tree.nodes[if_index].last_token + 1):
        if tree.lexed.tokens[index].text == ":":
            colon = index
            break
    if colon < 0:
        return values^
    for index in range(tree.nodes[if_index].first_token + 1, colon):
        var token = SyntaxToken(
            tree.lexed.tokens[index].kind.copy(),
            tree.lexed.tokens[index].text.copy(),
            tree.lexed.tokens[index].span.copy(),
        )
        if token.kind == "WORD" and kir_integer_literal_is_valid(token.text):
            values.append(kir_parse_integer(token.text))
        elif token.kind == "PUNCT" and token.text == ">":
            operator = String(">")
        elif token.kind != "WHITESPACE" and token.kind != "COMMENT":
            values = []
            return values^
    if operator != ">" or len(values) != 2:
        values = []
    return values^


def tree_has_if_expression(tree: SyntaxTree) -> Bool:
    for index in range(1, len(tree.nodes)):
        if tree.nodes[index].kind == "if_expression":
            return True
    return False


def tree_has_while_statement(tree: SyntaxTree) -> Bool:
    for index in range(1, len(tree.nodes)):
        if tree.nodes[index].kind == "while_stmt":
            return True
    return False


def mlir_function_name(tree: SyntaxTree, node: SyntaxNode) -> String:
    var saw_fn = False
    for index in range(node.first_token, node.last_token + 1):
        if tree.lexed.tokens[index].text == "fn":
            saw_fn = True
        elif saw_fn and tree.lexed.tokens[index].kind == "WORD":
            return tree.lexed.tokens[index].text.copy()
    return String("")


def conditional_return_value(tree: SyntaxTree, suite_index: Int) -> Int:
    for index in range(1, len(tree.nodes)):
        if (
            tree.nodes[index].kind != "return_stmt"
            or tree.nodes[index].parent != suite_index
        ):
            continue
        var start = tree.nodes[index].first_token + 1
        var end = tree.nodes[index].last_token
        while start <= end:
            var token = SyntaxToken(
                tree.lexed.tokens[start].kind.copy(),
                tree.lexed.tokens[start].text.copy(),
                tree.lexed.tokens[start].span.copy(),
            )
            if token.kind != "WHITESPACE" and token.kind != "COMMENT":
                if kir_integer_literal_is_valid(token.text) and start == end:
                    return kir_parse_integer(token.text)
                break
            start += 1
    return -1


def conditional_binding_value(
    tree: SyntaxTree,
    function_suite: Int,
    before_source: Int,
    name: String,
) -> String:
    var value = String("")
    for index in range(1, len(tree.nodes)):
        if (
            tree.nodes[index].parent != function_suite
            or tree.nodes[index].span.start >= before_source
            or (
                tree.nodes[index].kind != "let_stmt"
                and tree.nodes[index].kind != "var_stmt"
            )
        ):
            continue
        var significant: List[Int] = []
        for token_index in range(
            tree.nodes[index].first_token,
            tree.nodes[index].last_token + 1,
        ):
            if (
                tree.lexed.tokens[token_index].kind != "WHITESPACE"
                and tree.lexed.tokens[token_index].kind != "COMMENT"
            ):
                significant.append(token_index)
        if len(significant) != 4:
            continue
        var keyword = tree.lexed.tokens[significant[0]].text.copy()
        if (
            (keyword != "let" and keyword != "var")
            or tree.lexed.tokens[significant[1]].kind != "WORD"
            or tree.lexed.tokens[significant[1]].text != name
            or tree.lexed.tokens[significant[2]].text != "="
            or not kir_integer_literal_is_valid(tree.lexed.tokens[significant[3]].text)
        ):
            continue
        value = tree.lexed.tokens[significant[3]].text.copy()
    return value^


def scalar_binding_value(
    names: List[String],
    values: List[String],
    name: String,
) -> String:
    var index = len(names) - 1
    while index >= 0:
        if names[index] == name:
            return values[index].copy()
        index -= 1
    return String("")


def scalar_binding_index(
    names: List[String],
    name: String,
) -> Int:
    var index = len(names) - 1
    while index >= 0:
        if names[index] == name:
            return index
        index -= 1
    return -1


def scalar_node_tokens(tree: SyntaxTree, node: Int) -> List[SyntaxToken]:
    var result: List[SyntaxToken] = []
    for index in range(tree.nodes[node].first_token, tree.nodes[node].last_token + 1):
        var token = SyntaxToken(
            tree.lexed.tokens[index].kind.copy(),
            tree.lexed.tokens[index].text.copy(),
            tree.lexed.tokens[index].span.copy(),
        )
        if (
            token.kind != "WHITESPACE"
            and token.kind != "COMMENT"
            and token.kind != "NEWLINE"
            and token.kind != "INDENT"
            and token.kind != "DEDENT"
            and token.kind != "EOF"
        ):
            result.append(token^)
    return result^


def scalar_body_tokens(tree: SyntaxTree, node: SyntaxNode) -> List[SyntaxToken]:
    var result: List[SyntaxToken] = []
    var header_end = node.first_token
    while (
        header_end <= node.last_token
        and tree.lexed.tokens[header_end].kind != "NEWLINE"
    ):
        header_end += 1
    for index in range(header_end + 1, node.last_token + 1):
        var token = SyntaxToken(
            tree.lexed.tokens[index].kind.copy(),
            tree.lexed.tokens[index].text.copy(),
            tree.lexed.tokens[index].span.copy(),
        )
        if token.kind == "NEWLINE":
            result.append(token^)
            continue
        if (
            token.kind == "WHITESPACE"
            or token.kind == "COMMENT"
            or token.kind == "INDENT"
            or token.kind == "DEDENT"
            or token.kind == "EOF"
        ):
            continue
        result.append(token^)
    return result^


def add_mlir_diagnostic(mut diagnostics: DiagnosticBag, code: String, message: String):
    diagnostics.add(
        Diagnostic(code.copy(), SourceSpan(SourceId(0), 0, 0), message.copy())
    )
