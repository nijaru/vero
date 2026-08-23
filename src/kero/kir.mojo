from kero.diagnostics import Diagnostic, DiagnosticBag
from kero.source import SourceId, SourceSpan


comptime KIR_MAX_STEPS = 100000
comptime KIR_MAX_COLLECTION_ELEMENTS = 64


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
    var aux: Int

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
        var aux: Int = -1,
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
        self.aux = aux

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
            self.aux,
        )


struct KirScalarBinding(Movable):
    var name: String
    var postfix_text: List[String]
    var postfix_kind: List[String]
    var postfix_spans: List[SourceSpan]

    def __init__(
        out self,
        var name: String,
        var postfix_text: List[String],
        var postfix_kind: List[String],
        var postfix_spans: List[SourceSpan],
    ):
        self.name = name^
        self.postfix_text = postfix_text^
        self.postfix_kind = postfix_kind^
        self.postfix_spans = postfix_spans^

    def copy(self) -> KirScalarBinding:
        var copied_text: List[String] = []
        var copied_kind: List[String] = []
        var copied_spans: List[SourceSpan] = []
        for index in range(len(self.postfix_text)):
            copied_text.append(self.postfix_text[index].copy())
            copied_kind.append(self.postfix_kind[index].copy())
            copied_spans.append(self.postfix_spans[index].copy())
        return KirScalarBinding(
            self.name.copy(),
            copied_text^,
            copied_kind^,
            copied_spans^,
        )


struct KirBlock(Movable):
    var id: Int
    var operations: List[KirOperation]
    var terminator: String
    var return_value: Int
    var condition: Int
    var true_block: Int
    var false_block: Int
    var target_block: Int
    var target_values: List[Int]
    var span: SourceSpan

    def __init__(out self, id: Int, var span: SourceSpan):
        self.id = id
        self.operations = []
        self.terminator = String("")
        self.return_value = -1
        self.condition = -1
        self.true_block = -1
        self.false_block = -1
        self.target_block = -1
        self.target_values = []
        self.span = span^

    def copy(self) -> KirBlock:
        var copied = KirBlock(self.id, self.span.copy())
        copied.terminator = self.terminator.copy()
        copied.return_value = self.return_value
        copied.condition = self.condition
        copied.true_block = self.true_block
        copied.false_block = self.false_block
        copied.target_block = self.target_block
        for index in range(len(self.target_values)):
            copied.target_values.append(self.target_values[index])
        for index in range(len(self.operations)):
            copied.operations.append(self.operations[index].copy())
        return copied^


struct KirFunction(Movable):
    var name: String
    var parameter_count: Int
    var result_type: String
    var blocks: List[KirBlock]
    var span: SourceSpan

    def __init__(
        out self,
        var name: String,
        parameter_count: Int,
        var result_type: String,
        var span: SourceSpan,
    ):
        self.name = name^
        self.parameter_count = parameter_count
        self.result_type = result_type^
        self.blocks = []
        self.span = span^

    def copy(self) -> KirFunction:
        var copied = KirFunction(
            self.name.copy(),
            self.parameter_count,
            self.result_type.copy(),
            self.span.copy(),
        )
        for index in range(len(self.blocks)):
            copied.blocks.append(self.blocks[index].copy())
        return copied^


def kir_cleanup_path_valid(
    function: KirFunction,
    block_index: Int,
    visited: List[Int],
    dropped: Bool,
) -> Bool:
    for index in range(len(visited)):
        if visited[index] == block_index:
            # Collection ownership is currently path-sensitive over acyclic
            # CFGs. A loop needs an explicit carried ownership state before it
            # can be admitted without risking an unbounded path proof.
            return False
    var next_visited = visited.copy()
    next_visited.append(block_index)
    var path_dropped = dropped
    var block = function.blocks[block_index].copy()
    for operation_index in range(len(block.operations)):
        var operation = block.operations[operation_index].copy()
        if operation.opcode == "alloc":
            if path_dropped:
                return False
        elif operation.opcode == "load" or operation.opcode == "store":
            if path_dropped:
                return False
        elif operation.opcode == "drop":
            if path_dropped:
                return False
            path_dropped = True

    if block.terminator == "return":
        return path_dropped
    if block.terminator == "jump":
        return kir_cleanup_path_valid(
            function,
            block.target_block,
            next_visited,
            path_dropped,
        )
    if block.terminator == "branch":
        var true_visited = next_visited.copy()
        var false_visited = next_visited.copy()
        return (
            kir_cleanup_path_valid(
                function,
                block.true_block,
                true_visited^,
                path_dropped,
            )
            and kir_cleanup_path_valid(
                function,
                block.false_block,
                false_visited^,
                path_dropped,
            )
        )
    return False


def kir_cleanup_ownership_valid(function: KirFunction) -> Bool:
    # Fixpoint over the CFG: one bounded allocation, dropped exactly once on
    # every return path, never used after its drop. Cycles converge because a
    # non-dropped collection stays non-dropped around the loop.
    var block_count = len(function.blocks)
    var dropped_in: List[Bool] = []
    var computed: List[Bool] = []
    for _ in range(block_count):
        dropped_in.append(False)
        computed.append(False)

    var changed = True
    var rounds = 0
    while changed and rounds <= block_count + 2:
        changed = False
        rounds += 1
        for block_index in range(block_count):
            var entry_dropped = False
            if block_index == 0:
                entry_dropped = False
            else:
                var any_pred = False
                for pred_index in range(block_count):
                    var pred = function.blocks[pred_index].copy()
                    if not computed[pred_index]:
                        continue
                    var reaches = False
                    if pred.terminator == "jump" and pred.target_block == block_index:
                        reaches = True
                    elif (
                        pred.terminator == "branch"
                        and (
                            pred.true_block == block_index
                            or pred.false_block == block_index
                        )
                    ):
                        reaches = True
                    if reaches:
                        any_pred = True
                        var pred_exit = dropped_in[pred_index]
                        for operation_index in range(len(pred.operations)):
                            if pred.operations[operation_index].opcode == "drop":
                                pred_exit = True
                        entry_dropped = entry_dropped or pred_exit
                if not any_pred:
                    continue
            dropped_in[block_index] = entry_dropped
            computed[block_index] = True

    # With entry states stable, verify op order per block and returns.
    for block_index in range(block_count):
        var block = function.blocks[block_index].copy()
        var path_dropped = dropped_in[block_index]
        if block_index == 0:
            path_dropped = False
        for operation_index in range(len(block.operations)):
            var operation = block.operations[operation_index].copy()
            if operation.opcode == "alloc":
                if path_dropped:
                    return False
            elif (
                operation.opcode == "load"
                or operation.opcode == "store"
                or operation.opcode == "len_load"
            ):
                if path_dropped:
                    return False
            elif operation.opcode == "drop":
                if path_dropped:
                    return False
                path_dropped = True
        if block.terminator == "return":
            if not path_dropped:
                return False
        elif block.terminator == "branch":
            if path_dropped:
                return False
        elif block.terminator == "jump":
            pass
        else:
            return False
    return True


def kir_validate_cleanup_collection(function: KirFunction) -> Bool:
    # One bounded allocation may flow through an acyclic branch CFG. Every
    # reachable return path must perform exactly one drop, and all collection
    # accesses must occur before that path's drop. KIR remains the authority;
    # the interpreter and native adapter only consume this validated result.
    var allocation_block = -1
    var allocation_count = 0
    for block_index in range(len(function.blocks)):
        var block = function.blocks[block_index].copy()
        for operation_index in range(len(block.operations)):
            if block.operations[operation_index].opcode == "alloc":
                allocation_block = block_index
                allocation_count += 1
    if allocation_count != 1 or allocation_block != 0:
        print('INVALID validate-cleanup'); return False
    var visited: List[Int] = []
    return kir_cleanup_path_valid(function, 0, visited^, False)


def kir_struct_owner_function(
    function: KirFunction,
    value: Int,
) -> KirOperation:
    # Values are unique per sequential operation result; find the defining op.
    var running = 0
    for block_index in range(len(function.blocks)):
        for operation_index in range(len(function.blocks[block_index].operations)):
            if running == value:
                return function.blocks[block_index].operations[operation_index].copy()
            running += 1
    return KirOperation(String(""), -1, -1, -1, String(""), String(""), String(""), False, SourceSpan(SourceId(0), 0, 0))


def kir_float_literal_is_valid(text: String) -> Bool:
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


def kir_is_result_type(type_name: String) -> Bool:
    return type_name == "Result[I32,I32]"


def kir_array_element_type(text: String) -> String:
    # [T; N] -> T when the label is well-formed, else "".
    if (
        text.byte_length() < 6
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
    if element.byte_length() > 0 and String(element[byte=element.byte_length() - 1]) == " ":
        var trimmed = String("")
        for index in range(element.byte_length() - 1):
            trimmed += String(element[byte=index : index + 1])
        return trimmed^
    return element^


def kir_type_name_is_i32_array(text: String) -> Bool:
    return kir_array_element_type(text) == "I32"


def kir_type_name_is_float_array(text: String) -> Bool:
    var element = kir_array_element_type(text)
    return element == "F64" or element == "F32"


def kir_type_name_is_i32_array_old(text: String) -> Bool:
    # Fixed array labels have the shape [I32; N] with a non-negative length.
    var prefix = String("[I32; ")
    if text.byte_length() < prefix.byte_length() + 2:
        return False
    if String(text[byte=text.byte_length() - 1]) != "]":
        return False
    for index in range(prefix.byte_length()):
        if String(text[byte=index]) != String(prefix[byte=index]):
            return False
    var length_text = String("")
    for index in range(prefix.byte_length(), text.byte_length() - 1):
        length_text += String(text[byte=index])
    if length_text.byte_length() == 0 or not kir_integer_literal_is_valid(length_text):
        return False
    return True


def kir_integer_literal_is_valid(text: String) -> Bool:
    if text.byte_length() == 0:
        return False
    var negative = False
    var digits = text.copy()
    if digits[byte=0] == "-":
        negative = True
        var source = digits.copy()
        digits = String(source[byte=1 : digits.byte_length()])
    if digits.byte_length() == 0:
        return False
    for item in digits.codepoint_slices():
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
    var first_nonzero = 0
    while (
        first_nonzero < digits.byte_length()
        and digits[byte=first_nonzero] == "0"
    ):
        first_nonzero += 1
    var significant_length = digits.byte_length() - first_nonzero
    if significant_length < 10:
        return True
    if significant_length > 10:
        return False
    var significant = String(
        digits[byte=first_nonzero : digits.byte_length()]
    )
    var maximum = String("2147483647")
    if negative:
        maximum = String("2147483648")
    return significant <= maximum


struct KirModule(Movable):
    var schema: String
    var source: SourceId
    var entry_function: String
    var functions: List[KirFunction]
    var diagnostics: DiagnosticBag

    def __init__(out self, source: SourceId, var entry_function: String):
        self.schema = String("kero.kir.v0")
        self.source = source.copy()
        self.entry_function = entry_function^
        self.functions = []
        self.diagnostics = DiagnosticBag()

    def is_valid(self) -> Bool:
        if len(self.diagnostics.records) != 0 or len(self.functions) == 0:
            print("INVALID line 473")
            return False
        var entry_found = False
        for function_index in range(len(self.functions)):
            var function = self.functions[function_index].copy()
            if function.name == self.entry_function:
                entry_found = True
                if function.parameter_count != 0:
                    print("INVALID line 480")
                    return False
            if function.name.byte_length() == 0 or len(function.blocks) == 0:
                print("INVALID line 482")
                return False
            for previous_index in range(function_index):
                if self.functions[previous_index].name == function.name:
                    print("INVALID line 485")
                    return False
            if function.blocks[0].id != 0:
                print("INVALID line 487")
                return False
            var operation_count = 0
            var operation_types: List[String] = []
            var operation_blocks: List[Int] = []
            var operation_ownership: List[String] = []
            var operation_lengths: List[Int] = []
            var has_collection = False
            var dominators: List[List[Bool]] = []
            for block_index in range(len(function.blocks)):
                var row: List[Bool] = []
                for candidate_index in range(len(function.blocks)):
                    if block_index == 0:
                        row.append(candidate_index == 0)
                    else:
                        row.append(True)
                dominators.append(row^)
            var dominators_changed = True
            while dominators_changed:
                dominators_changed = False
                for block_index in range(1, len(function.blocks)):
                    var next_row: List[Bool] = []
                    for _ in range(len(function.blocks)):
                        next_row.append(True)
                    var has_predecessor = False
                    for predecessor_index in range(len(function.blocks)):
                        var predecessor = function.blocks[predecessor_index].copy()
                        var is_predecessor = False
                        if (
                            predecessor.terminator == "jump"
                            and predecessor.target_block == block_index
                        ):
                            is_predecessor = True
                        elif predecessor.terminator == "branch":
                            is_predecessor = (
                                predecessor.true_block == block_index
                                or predecessor.false_block == block_index
                            )
                        if not is_predecessor:
                            continue
                        if not has_predecessor:
                            next_row = dominators[predecessor_index].copy()
                            has_predecessor = True
                        else:
                            for candidate_index in range(len(function.blocks)):
                                next_row[candidate_index] = (
                                    next_row[candidate_index]
                                    and dominators[predecessor_index][candidate_index]
                                )
                    if has_predecessor:
                        next_row[block_index] = True
                    else:
                        for candidate_index in range(len(function.blocks)):
                            next_row[candidate_index] = False
                        next_row[block_index] = True
                    for candidate_index in range(len(function.blocks)):
                        if (
                            next_row[candidate_index]
                            != dominators[block_index][candidate_index]
                        ):
                            dominators_changed = True
                    dominators[block_index] = next_row^
            for block_index in range(len(function.blocks)):
                var block = function.blocks[block_index].copy()
                if block.id != block_index:
                    print("INVALID line 551")
                    return False
                var block_argument_count = 0
                # Call arguments travel as a contiguous run of `arg` ops
                # immediately before their consuming `call`.
                var run_pending_arguments = 0
                for scanned_index in range(len(block.operations)):
                    var scanned = block.operations[scanned_index].copy()
                    if scanned.opcode == "arg":
                        run_pending_arguments += 1
                    elif scanned.opcode == "call":
                        if run_pending_arguments != scanned.right:
                            print("INVALID line 562")
                            return False
                        run_pending_arguments = 0
                    elif run_pending_arguments != 0:
                        print("INVALID line 565")
                        return False
                if run_pending_arguments != 0:
                    print("INVALID line 567")
                    return False
                for operation_index in range(len(block.operations)):
                    var operation = block.operations[operation_index].copy()
                    if operation.result != operation_count:
                        print("INVALID line 571")
                        return False
                    var operation_ownership_state = String("")
                    var operation_length = -1
                    if operation.opcode == "const":
                        if (
                            operation.left != -1
                            or operation.right != -1
                            or operation.type_name != "I32"
                            or not kir_integer_literal_is_valid(operation.literal)
                        ):
                            print("INVALID line 581")
                            return False
                    elif operation.opcode == "alloc":
                        var alloc_element = kir_array_element_type(operation.type_name)
                        if (
                            operation.left != -1
                            or operation.right != -1
                            or (
                                alloc_element != "I32"
                                and alloc_element != "F64"
                                and alloc_element != "F32"
                            )
                            or operation.type_name
                            != "[" + alloc_element + "; " + operation.literal + "]"
                            or not kir_integer_literal_is_valid(operation.literal)
                        ):
                            print("INVALID line 596")
                            return False
                        operation_length = kir_parse_integer(operation.literal)
                        if (
                            operation_length < 0
                            or operation_length > KIR_MAX_COLLECTION_ELEMENTS
                        ):
                            print("INVALID line 602")
                            return False
                        has_collection = True
                        operation_ownership_state = String("live")
                    elif operation.opcode == "load":
                        if (
                            operation.left < 0
                            or operation.left >= operation_count
                            or not dominators[block_index][operation_blocks[operation.left]]
                            or operation.right != -1
                            or operation.type_name != "I32"
                            or not kir_type_name_is_i32_array(operation_types[operation.left])
                            or operation_ownership[operation.left] != "live"
                        ):
                            print("INVALID line 615")
                            return False
                        operation_length = operation_lengths[operation.left]
                        if operation.aux >= 0:
                            # Dynamic index: aux carries the index value id.
                            if (
                                operation.aux >= operation_count
                                or not dominators[block_index][operation_blocks[operation.aux]]
                                or operation_types[operation.aux] != "I32"
                                or operation.literal.byte_length() != 0
                            ):
                                print("INVALID line 625")
                                return False
                        else:
                            if not kir_integer_literal_is_valid(operation.literal):
                                print("INVALID line 628")
                                return False
                            var load_index = kir_parse_integer(operation.literal)
                            if load_index < 0 or load_index >= operation_length:
                                print("INVALID line 631")
                                return False
                        has_collection = True
                    elif operation.opcode == "store":
                        if (
                            operation.left < 0
                            or operation.left >= operation_count
                            or not dominators[block_index][operation_blocks[operation.left]]
                            or operation.right < 0
                            or operation.right >= operation_count
                            or not dominators[block_index][operation_blocks[operation.right]]
                            or operation.type_name != "Unit"
                            or not kir_type_name_is_i32_array(operation_types[operation.left])
                            or operation_types[operation.right] != "I32"
                            or operation_ownership[operation.left] != "live"
                        ):
                            print("INVALID line 646")
                            return False
                        operation_length = operation_lengths[operation.left]
                        if operation.aux >= 0:
                            if (
                                operation.aux >= operation_count
                                or not dominators[block_index][operation_blocks[operation.aux]]
                                or operation_types[operation.aux] != "I32"
                                or operation.literal.byte_length() != 0
                            ):
                                print(
                                    "FAIL store aux: opcode=", operation.opcode,
                                    "aux=", operation.aux,
                                    "auxtype=", operation_types[operation.aux],
                                    "lit='", operation.literal, "'",
                                )
                                return False
                        else:
                            if not kir_integer_literal_is_valid(operation.literal):
                                print("INVALID line 658")
                                return False
                            var store_index = kir_parse_integer(operation.literal)
                            if store_index < 0 or store_index >= operation_length:
                                print("INVALID line 661")
                                return False
                        has_collection = True
                    elif operation.opcode == "drop":
                        if (
                            operation.left < 0
                            or operation.left >= operation_count
                            or not dominators[block_index][operation_blocks[operation.left]]
                            or operation.right != -1
                            or operation.type_name != "Unit"
                            or (
                                not kir_type_name_is_i32_array(operation_types[operation.left])
                                and not kir_type_name_is_float_array(operation_types[operation.left])
                            )
                            or operation_ownership[operation.left] != "live"
                        ):
                            return False
                        if len(function.blocks) == 1:
                            operation_ownership[operation.left] = String("dropped")
                        has_collection = True
                    elif operation.opcode == "cleanup":
                        if (
                            operation.left != -1
                            or operation.right != -1
                            or operation.type_name != "Unit"
                            or operation.literal.byte_length() == 0
                        ):
                            print("INVALID line 684")
                            return False
                    elif operation.opcode == "result_ok" or operation.opcode == "result_err":
                        if (
                            operation.left < 0
                            or operation.left >= operation_count
                            or not dominators[block_index][operation_blocks[operation.left]]
                            or operation.right != -1
                            or operation.type_name != "Result[I32,I32]"
                            or operation_types[operation.left] != "I32"
                        ):
                            print("INVALID line 694")
                            return False
                    elif operation.opcode == "result_tag":
                        if (
                            operation.left < 0
                            or operation.left >= operation_count
                            or not dominators[block_index][operation_blocks[operation.left]]
                            or operation.right != -1
                            or operation.type_name != "Bool"
                            or operation_types[operation.left] != "Result[I32,I32]"
                        ):
                            print("INVALID line 704")
                            return False
                    elif operation.opcode == "result_value" or operation.opcode == "result_error":
                        if (
                            operation.left < 0
                            or operation.left >= operation_count
                            or not dominators[block_index][operation_blocks[operation.left]]
                            or operation.right != -1
                            or operation.type_name != "I32"
                            or operation_types[operation.left] != "Result[I32,I32]"
                        ):
                            print("INVALID line 714")
                            return False
                    elif operation.opcode == "param":
                        var parameter_index = kir_parse_integer(operation.literal)
                        if (
                            operation.left != -1
                            or operation.right != -1
                            or parameter_index < 0
                            or parameter_index >= function.parameter_count
                            or (
                                operation.type_name != "I32"
                                and operation.type_name != "F64"
                            )
                        ):
                            print("INVALID line 727")
                            return False
                    elif operation.opcode == "block_arg":
                        block_argument_count += 1
                        if (
                            block_index == 0
                            or operation_index != block_argument_count - 1
                            or operation.left != -1
                            or operation.right != -1
                            or operation.literal != String(block_argument_count - 1)
                            or (
                                operation.type_name != "I32"
                                and operation.type_name != "F64"
                            )
                        ):
                            return False
                    elif operation.opcode == "arg":
                        if (
                            operation.left < 0
                            or operation.left >= operation_count
                            or not dominators[block_index][operation_blocks[operation.left]]
                            or operation.right != -1
                            or operation.type_name != "Unit"
                            or operation.literal != "i"
                            and operation.literal != "f"
                        ):
                            print("INVALID line 749")
                            return False
                        if operation.literal == "i" and operation_types[operation.left] != "I32":
                            print("INVALID line 751")
                            return False
                        if (
                            operation.literal == "f"
                            and operation_types[operation.left] != "F64"
                            and operation_types[operation.left] != "F32"
                        ):
                            print("INVALID line 757")
                            return False
                    elif (
                        operation.opcode == "fconst"
                    ):
                        if (
                            operation.left != -1
                            or operation.right != -1
                            or (
                                operation.type_name != "F32"
                                and operation.type_name != "F64"
                            )
                            or not kir_float_literal_is_valid(operation.literal)
                        ):
                            print("INVALID line 770")
                            return False
                    elif (
                        operation.opcode == "fadd"
                        or operation.opcode == "fsub"
                        or operation.opcode == "fmul"
                        or operation.opcode == "fdiv"
                    ):
                        if (
                            operation.left < 0
                            or operation.left >= operation_count
                            or operation.right < 0
                            or operation.right >= operation_count
                            or not dominators[block_index][operation_blocks[operation.left]]
                            or not dominators[block_index][operation_blocks[operation.right]]
                            or (
                                operation.type_name != "F32"
                                and operation.type_name != "F64"
                            )
                            or operation_types[operation.left] != operation.type_name
                            or operation_types[operation.right] != operation.type_name
                        ):
                            print("INVALID line 791")
                            return False
                    elif (
                        operation.opcode == "fcmp_gt"
                        or operation.opcode == "fcmp_lt"
                    ):
                        if (
                            operation.left < 0
                            or operation.left >= operation_count
                            or operation.right < 0
                            or operation.right >= operation_count
                            or not dominators[block_index][operation_blocks[operation.left]]
                            or not dominators[block_index][operation_blocks[operation.right]]
                            or operation.type_name != "Bool"
                            or operation_types[operation.left] != "F64"
                            or operation_types[operation.right] != "F64"
                        ):
                            print("INVALID line 807")
                            return False
                    elif operation.opcode == "struct_new":
                        if (
                            operation.left != -1
                            or operation.right < 0
                            or operation.type_name != "Unit"
                            or operation.literal.byte_length() == 0
                        ):
                            print("INVALID line 815")
                            return False
                    elif operation.opcode == "member_load":
                        if (
                            operation.left < 0
                            or not dominators[block_index][operation_blocks[operation.left]]
                            or operation.right != -1
                            or operation.type_name != "I32"
                        ):
                            print("INVALID line 823")
                            return False
                        var load_owner = kir_struct_owner_function(function, operation.left)
                        if (
                            load_owner.opcode != "struct_new"
                            or kir_parse_integer(operation.literal) >= load_owner.right
                            or kir_parse_integer(operation.literal) < 0
                        ):
                            print("INVALID line 830")
                            return False
                    elif operation.opcode == "fload":
                        if (
                            operation.left < 0
                            or operation.left >= operation_count
                            or not dominators[block_index][operation_blocks[operation.left]]
                            or operation.right != -1
                            or (
                                operation.type_name != "F64"
                                and operation.type_name != "F32"
                            )
                            or not kir_type_name_is_float_array(operation_types[operation.left])
                            or operation_ownership[operation.left] != "live"
                        ):
                            print("INVALID line 844")
                            return False
                        operation_length = operation_lengths[operation.left]
                        if operation.aux >= 0:
                            if (
                                operation.aux >= operation_count
                                or not dominators[block_index][operation_blocks[operation.aux]]
                                or operation_types[operation.aux] != "I32"
                                or operation.literal.byte_length() != 0
                            ):
                                print("INVALID line 853")
                                return False
                        else:
                            if not kir_integer_literal_is_valid(operation.literal):
                                print("INVALID line 856")
                                return False
                            var fload_index = kir_parse_integer(operation.literal)
                            if fload_index < 0 or fload_index >= operation_length:
                                print("INVALID line 859")
                                return False
                        has_collection = True
                    elif operation.opcode == "fstore":
                        if (
                            operation.left < 0
                            or operation.left >= operation_count
                            or not dominators[block_index][operation_blocks[operation.left]]
                            or operation.right < 0
                            or operation.right >= operation_count
                            or not dominators[block_index][operation_blocks[operation.right]]
                            or operation.type_name != "Unit"
                            or not kir_type_name_is_float_array(operation_types[operation.left])
                            or (
                                operation_types[operation.right] != "F64"
                                and operation_types[operation.right] != "F32"
                            )
                            or operation_ownership[operation.left] != "live"
                        ):
                            print("INVALID line 877")
                            return False
                        operation_length = operation_lengths[operation.left]
                        if operation.aux >= 0:
                            if (
                                operation.aux >= operation_count
                                or not dominators[block_index][operation_blocks[operation.aux]]
                                or operation_types[operation.aux] != "I32"
                                or operation.literal.byte_length() != 0
                            ):
                                print("INVALID line 886")
                                return False
                        else:
                            if not kir_integer_literal_is_valid(operation.literal):
                                print("INVALID line 889")
                                return False
                            var fstore_index = kir_parse_integer(operation.literal)
                            if fstore_index < 0 or fstore_index >= operation_length:
                                print("INVALID line 892")
                                return False
                        has_collection = True
                    elif operation.opcode == "len_load":
                        if (
                            operation.left < 0
                            or operation.left >= operation_count
                            or not dominators[block_index][operation_blocks[operation.left]]
                            or operation.right != -1
                            or operation.aux != -1
                            or operation.literal.byte_length() != 0
                            or operation.type_name != "I32"
                            or (
                                not kir_type_name_is_i32_array(operation_types[operation.left])
                                and not kir_type_name_is_float_array(operation_types[operation.left])
                            )
                            or operation_ownership[operation.left] != "live"
                        ):
                            return False
                        has_collection = True
                    elif operation.opcode == "member_store":
                        if (
                            operation.left < 0
                            or not dominators[block_index][operation_blocks[operation.left]]
                            or operation.right < 0
                            or operation.right >= operation_count
                            or not dominators[block_index][operation_blocks[operation.right]]
                            or operation.type_name != "Unit"
                            or operation_types[operation.right] != "I32"
                        ):
                            print("INVALID line 918")
                            return False
                        var store_owner = kir_struct_owner_function(function, operation.left)
                        if (
                            store_owner.opcode != "struct_new"
                            or kir_parse_integer(operation.literal) >= store_owner.right
                            or kir_parse_integer(operation.literal) < 0
                        ):
                            print("INVALID line 925")
                            return False
                    elif operation.opcode == "call":
                        var target_index = -1
                        for candidate_index in range(len(self.functions)):
                            if self.functions[candidate_index].name == operation.literal:
                                target_index = candidate_index
                                break
                        var call_arity = operation.right
                        if (
                            target_index < 0
                            or call_arity < 0
                            or operation.left != -1
                            or operation.type_name != self.functions[target_index].result_type
                        ):
                            print("INVALID line 939")
                            return False
                        if self.functions[target_index].parameter_count != call_arity:
                            print("INVALID line 941")
                            return False
                    elif (
                        operation.opcode == "add"
                        or operation.opcode == "sub"
                        or operation.opcode == "mul"
                        or operation.opcode == "div"
                        or operation.opcode == "rem"
                        or operation.opcode == "cmp_gt"
                        or operation.opcode == "cmp_lt"
                        or operation.opcode == "cmp_eq"
                    ):
                        if (
                            operation.left < 0
                            or operation.left >= operation_count
                            or operation.right < 0
                            or operation.right >= operation_count
                            or not dominators[block_index][operation_blocks[operation.left]]
                            or not dominators[block_index][operation_blocks[operation.right]]
                            or operation_types[operation.left] != "I32"
                            or operation_types[operation.right] != "I32"
                        ):
                            print("INVALID line 962")
                            return False
                        if (
                            operation.opcode == "cmp_gt"
                            or operation.opcode == "cmp_lt"
                            or operation.opcode == "cmp_eq"
                        ):
                            if operation.type_name != "Bool":
                                print("INVALID line 969")
                                return False
                        elif operation.type_name != "I32":
                            print("INVALID line 971")
                            return False
                    else:
                        print("INVALID line 973")
                        return False
                    operation_types.append(operation.type_name.copy())
                    operation_blocks.append(block_index)
                    operation_ownership.append(operation_ownership_state^)
                    operation_lengths.append(operation_length)
                    operation_count += 1
                if block.terminator == "return":
                    if (
                        block.return_value < 0
                        or block.return_value >= operation_count
                        or not dominators[block_index][operation_blocks[block.return_value]]
                        or operation_types[block.return_value] != function.result_type
                    ):
                        print("INVALID line 986")
                        return False
                elif block.terminator == "jump":
                    if (
                        block.target_block < 0
                        or block.target_block >= len(function.blocks)
                    ):
                        print("INVALID line 992")
                        return False
                    var target_argument_count = 0
                    for target_operation_index in range(
                        len(function.blocks[block.target_block].operations)
                    ):
                        var target_operation = function.blocks[block.target_block].operations[target_operation_index].copy()
                        if target_operation.opcode != "block_arg":
                            break
                        target_argument_count += 1
                    if len(block.target_values) != target_argument_count:
                        print("INVALID line 1002")
                        return False
                    for argument_index in range(len(block.target_values)):
                        var target_value = block.target_values[argument_index]
                        var target_arg_type = function.blocks[block.target_block].operations[argument_index].type_name
                        if (
                            target_value < 0
                            or target_value >= operation_count
                            or not dominators[block_index][operation_blocks[target_value]]
                            or operation_types[target_value] != target_arg_type
                        ):
                            return False
                elif block.terminator == "branch":
                    # Conditions may be Bool comparisons or plain integers
                    # (nonzero means true); both ride the I32 domain.
                    if (
                        block.condition < 0
                        or block.condition >= operation_count
                        or not dominators[block_index][operation_blocks[block.condition]]
                        or (
                            operation_types[block.condition] != "Bool"
                            and operation_types[block.condition] != "I32"
                        )
                        or block.true_block < 0
                        or block.true_block >= len(function.blocks)
                        or block.false_block < 0
                        or block.false_block >= len(function.blocks)
                        or block.true_block == block.false_block
                    ):
                        print("INVALID line 1029")
                        return False
                    var true_has_argument = (
                        len(function.blocks[block.true_block].operations) > 0
                        and function.blocks[block.true_block].operations[0].opcode
                            == "block_arg"
                    )
                    var false_has_argument = (
                        len(function.blocks[block.false_block].operations) > 0
                        and function.blocks[block.false_block].operations[0].opcode
                            == "block_arg"
                    )
                    if true_has_argument or false_has_argument:
                        print("INVALID line 1041")
                        return False
                else:
                    print("INVALID line 1043")
                    return False
            for target_index in range(len(function.blocks)):
                var target_has_argument = False
                if len(function.blocks[target_index].operations) > 0:
                    target_has_argument = (
                        function.blocks[target_index].operations[0].opcode
                        == "block_arg"
                    )
                if target_has_argument:
                    var target_argument_count = 0
                    for operation_index in range(len(function.blocks[target_index].operations)):
                        var operation = function.blocks[target_index].operations[operation_index].copy()
                        if operation.opcode != "block_arg":
                            break
                        target_argument_count += 1
                    var incoming_edges = 0
                    for source_index in range(len(function.blocks)):
                        var source_block = function.blocks[source_index].copy()
                        if (
                            source_block.terminator == "jump"
                            and source_block.target_block == target_index
                        ):
                            if len(source_block.target_values) != target_argument_count:
                                print("INVALID line 1066")
                                return False
                            incoming_edges += 1
                    if incoming_edges == 0:
                        print("INVALID line 1069")
                        return False
            if has_collection:
                if len(function.blocks) == 1:
                    for operation_index in range(len(operation_ownership)):
                        if operation_ownership[operation_index] == "live":
                            print("INVALID line 1074")
                            return False
                elif not kir_cleanup_ownership_valid(function):
                    print("INVALID line 1076")
                    return False
            if (
                function.result_type != "I32"
                and not kir_is_result_type(function.result_type)
                and function.result_type != "F32"
                and function.result_type != "F64"
            ):
                print("INVALID line 1083")
                return False
        return entry_found

    def canonical(self) -> String:
        var result = "schema=" + self.schema + "\n"
        result += "source=" + String(self.source.raw) + "\n"
        result += "entry=" + self.entry_function + "\n"
        result += "functions=" + String(len(self.functions)) + "\n"
        for function_index in range(len(self.functions)):
            var function = self.functions[function_index].copy()
            result += "function=" + function.name
            result += " params=" + String(function.parameter_count)
            result += " result=" + function.result_type + "\n"
            for block_index in range(len(function.blocks)):
                result += "block=" + String(function.blocks[block_index].id) + "\n"
                for operation_index in range(len(function.blocks[block_index].operations)):
                    var operation = function.blocks[block_index].operations[operation_index].copy()
                    result += "op=" + operation.opcode
                    result += " result=" + String(operation.result)
                    result += " left=" + String(operation.left)
                    result += " right=" + String(operation.right)
                    result += " type=" + operation.type_name
                    result += " literal=" + operation.literal
                    if operation.aux != -1:
                        result += " aux=" + String(operation.aux)
                    result += " origin=" + String(operation.span.start)
                    result += ":" + String(operation.span.end) + "\n"
                result += "terminator=" + function.blocks[block_index].terminator
                result += " value=" + String(function.blocks[block_index].return_value)
                if function.blocks[block_index].terminator == "branch":
                    result += " condition=" + String(function.blocks[block_index].condition)
                    result += " true=" + String(function.blocks[block_index].true_block)
                    result += " false=" + String(function.blocks[block_index].false_block)
                elif function.blocks[block_index].terminator == "jump":
                    result += " target=" + String(function.blocks[block_index].target_block)
                    if len(function.blocks[block_index].target_values) == 1:
                        result += " argument=" + String(function.blocks[block_index].target_values[0])
                    else:
                        result += " arguments="
                        for argument_index in range(len(function.blocks[block_index].target_values)):
                            if argument_index > 0:
                                result += ","
                            result += String(function.blocks[block_index].target_values[argument_index])
                result += "\n"
        for index in range(len(self.diagnostics.records)):
            result += "diagnostic=" + self.diagnostics.records[index].code
            result += "\n"
        return result


struct KirExecutionResult(Movable):
    var value: Int
    var success: Bool
    var error: Int
    var float_value: Float64
    var cleanup_events: List[String]
    var diagnostics: DiagnosticBag

    def __init__(out self):
        self.value = 0
        self.success = True
        self.error = 0
        self.float_value = 0.0
        self.cleanup_events = []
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


def kir_typed_operation(
    opcode: String,
    result: Int,
    left: Int,
    right: Int,
    type_name: String,
    literal: String,
    span: SourceSpan,
) -> KirOperation:
    return KirOperation(
        opcode,
        result,
        left,
        right,
        type_name,
        literal,
        String(""),
        False,
        span.copy(),
    )


def kir_parameter_operation(
    result: Int,
    parameter_index: Int,
    span: SourceSpan,
) -> KirOperation:
    return KirOperation(
        String("param"),
        result,
        -1,
        -1,
        String("I32"),
        String(parameter_index),
        String(""),
        False,
        span.copy(),
    )


def kir_block_argument_operation(
    result: Int,
    argument_index: Int,
    span: SourceSpan,
) -> KirOperation:
    return KirOperation(
        String("block_arg"),
        result,
        -1,
        -1,
        String("I32"),
        String(argument_index),
        String(""),
        False,
        span.copy(),
    )


def kir_arg_operation(
    result: Int,
    argument: Int,
    span: SourceSpan,
) -> KirOperation:
    return KirOperation(
        String("arg"),
        result,
        argument,
        -1,
        String("Unit"),
        String("i"),
        String(""),
        False,
        span.copy(),
    )


def kir_call_operation(
    result: Int,
    argument_count: Int,
    callee: String,
    span: SourceSpan,
) -> KirOperation:
    return KirOperation(
        String("call"),
        result,
        -1,
        argument_count,
        String("I32"),
        callee,
        String(""),
        False,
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


def build_owned_collection_kir(
    source: SourceId,
    function_name: String,
    elements: List[Int],
    first_index: Int,
    second_index: Int,
    binding_span: SourceSpan,
    access_span: SourceSpan,
    mutation_index: Int,
    mutation_value: Int,
    mutation_span: SourceSpan,
) -> KirModule:
    var module = KirModule(source.copy(), function_name.copy())
    if (
        len(elements) == 0
        or len(elements) > KIR_MAX_COLLECTION_ELEMENTS
        or first_index < 0
        or first_index >= len(elements)
        or second_index < 0
        or second_index >= len(elements)
    ):
        kir_add_diagnostic(
            module.diagnostics,
            String("KIR1020"),
            binding_span.copy(),
            String("KIR owned collection has an invalid shape"),
        )
        return module^

    var block = KirBlock(0, binding_span.copy())
    var next_result = 0
    block.operations.append(
        kir_typed_operation(
            String("alloc"),
            next_result,
            -1,
            -1,
            String("[I32; " + String(len(elements)) + "]"),
            String(len(elements)),
            binding_span.copy(),
        )
    )
    var collection_value = next_result
    next_result += 1
    for index in range(len(elements)):
        block.operations.append(
            kir_operation(
                String("const"),
                next_result,
                -1,
                -1,
                String(elements[index]),
                String(elements[index]),
                elements[index] == 0,
                binding_span.copy(),
            )
        )
        var element_value = next_result
        next_result += 1
        block.operations.append(
            kir_typed_operation(
                String("store"),
                next_result,
                collection_value,
                element_value,
                String("Unit"),
                String(index),
                binding_span.copy(),
            )
        )
        next_result += 1

    if mutation_index >= 0:
        if mutation_index >= len(elements):
            kir_add_diagnostic(
                module.diagnostics,
                String("KIR1020"),
                mutation_span.copy(),
                String("KIR owned collection mutation index is out of bounds"),
            )
            return module^
        block.operations.append(
            kir_operation(
                String("const"),
                next_result,
                -1,
                -1,
                String(mutation_value),
                String(mutation_value),
                mutation_value == 0,
                mutation_span.copy(),
            )
        )
        var mutation_value_id = next_result
        next_result += 1
        block.operations.append(
            kir_typed_operation(
                String("store"),
                next_result,
                collection_value,
                mutation_value_id,
                String("Unit"),
                String(mutation_index),
                mutation_span.copy(),
            )
        )
        next_result += 1

    block.operations.append(
        kir_typed_operation(
            String("load"),
            next_result,
            collection_value,
            -1,
            String("I32"),
            String(first_index),
            access_span.copy(),
        )
    )
    var first_value = next_result
    next_result += 1
    block.operations.append(
        kir_typed_operation(
            String("load"),
            next_result,
            collection_value,
            -1,
            String("I32"),
            String(second_index),
            access_span.copy(),
        )
    )
    var second_value = next_result
    next_result += 1
    block.operations.append(
        kir_typed_operation(
            String("drop"),
            next_result,
            collection_value,
            -1,
            String("Unit"),
            String(""),
            binding_span.copy(),
        )
    )
    next_result += 1
    block.operations.append(
        kir_typed_operation(
            String("add"),
            next_result,
            first_value,
            second_value,
            String("I32"),
            String(""),
            access_span.copy(),
        )
    )
    block.terminator = String("return")
    block.return_value = next_result
    var function = KirFunction(
        module.entry_function.copy(),
        0,
        String("I32"),
        binding_span.copy(),
    )
    function.blocks.append(block^)
    module.functions.append(function^)
    return module^


def append_owned_collection_branch_path(
    mut block: KirBlock,
    mut next_result: Int,
    collection: Int,
    mutation_index: Int,
    mutation_value: Int,
    first_index: Int,
    second_index: Int,
    path_span: SourceSpan,
) -> Int:
    block.operations.append(
        kir_operation(
            String("const"),
            next_result,
            -1,
            -1,
            String(mutation_value),
            String(mutation_value),
            mutation_value == 0,
            path_span.copy(),
        )
    )
    var mutation_value_id = next_result
    next_result += 1
    block.operations.append(
        kir_typed_operation(
            String("store"),
            next_result,
            collection,
            mutation_value_id,
            String("Unit"),
            String(mutation_index),
            path_span.copy(),
        )
    )
    next_result += 1
    block.operations.append(
        kir_typed_operation(
            String("load"),
            next_result,
            collection,
            -1,
            String("I32"),
            String(first_index),
            path_span.copy(),
        )
    )
    var first_value = next_result
    next_result += 1
    block.operations.append(
        kir_typed_operation(
            String("load"),
            next_result,
            collection,
            -1,
            String("I32"),
            String(second_index),
            path_span.copy(),
        )
    )
    var second_value = next_result
    next_result += 1
    block.operations.append(
        kir_typed_operation(
            String("drop"),
            next_result,
            collection,
            -1,
            String("Unit"),
            String(""),
            path_span.copy(),
        )
    )
    next_result += 1
    block.operations.append(
        kir_typed_operation(
            String("add"),
            next_result,
            first_value,
            second_value,
            String("I32"),
            String(""),
            path_span.copy(),
        )
    )
    var result = next_result
    next_result += 1
    return result


def build_owned_collection_branch_kir(
    source: SourceId,
    function_name: String,
    elements: List[Int],
    condition_left: Int,
    condition_right: Int,
    true_mutation_index: Int,
    true_mutation_value: Int,
    false_mutation_index: Int,
    false_mutation_value: Int,
    true_first_index: Int,
    true_second_index: Int,
    false_first_index: Int,
    false_second_index: Int,
    binding_span: SourceSpan,
    condition_span: SourceSpan,
    true_span: SourceSpan,
    false_span: SourceSpan,
) -> KirModule:
    var module = KirModule(source.copy(), function_name.copy())
    if len(elements) == 0 or len(elements) > KIR_MAX_COLLECTION_ELEMENTS:
        kir_add_diagnostic(
            module.diagnostics,
            String("KIR1020"),
            binding_span.copy(),
            String("KIR owned collection has an invalid shape"),
        )
        return module^
    var indices = [
        true_mutation_index,
        false_mutation_index,
        true_first_index,
        true_second_index,
        false_first_index,
        false_second_index,
    ]
    for index in range(len(indices)):
        if indices[index] < 0 or indices[index] >= len(elements):
            kir_add_diagnostic(
                module.diagnostics,
                String("KIR1020"),
                binding_span.copy(),
                String("KIR owned collection branch index is out of bounds"),
            )
            return module^

    var entry = KirBlock(0, binding_span.copy())
    var next_result = 0
    entry.operations.append(
        kir_typed_operation(
            String("alloc"),
            next_result,
            -1,
            -1,
            String("[I32; " + String(len(elements)) + "]"),
            String(len(elements)),
            binding_span.copy(),
        )
    )
    var collection = next_result
    next_result += 1
    for index in range(len(elements)):
        entry.operations.append(
            kir_operation(
                String("const"),
                next_result,
                -1,
                -1,
                String(elements[index]),
                String(elements[index]),
                elements[index] == 0,
                binding_span.copy(),
            )
        )
        var item = next_result
        next_result += 1
        entry.operations.append(
            kir_typed_operation(
                String("store"),
                next_result,
                collection,
                item,
                String("Unit"),
                String(index),
                binding_span.copy(),
            )
        )
        next_result += 1
    entry.operations.append(
        kir_operation(
            String("const"),
            next_result,
            -1,
            -1,
            String(condition_left),
            String(condition_left),
            condition_left == 0,
            condition_span.copy(),
        )
    )
    var left = next_result
    next_result += 1
    entry.operations.append(
        kir_operation(
            String("const"),
            next_result,
            -1,
            -1,
            String(condition_right),
            String(condition_right),
            condition_right == 0,
            condition_span.copy(),
        )
    )
    var right = next_result
    next_result += 1
    entry.operations.append(
        kir_typed_operation(
            String("cmp_gt"),
            next_result,
            left,
            right,
            String("Bool"),
            String(""),
            condition_span.copy(),
        )
    )
    var condition = next_result
    next_result += 1
    entry.terminator = String("branch")
    entry.condition = condition
    entry.true_block = 1
    entry.false_block = 2

    var true_block = KirBlock(1, true_span.copy())
    var true_result = append_owned_collection_branch_path(
        true_block,
        next_result,
        collection,
        true_mutation_index,
        true_mutation_value,
        true_first_index,
        true_second_index,
        true_span.copy(),
    )
    true_block.terminator = String("return")
    true_block.return_value = true_result

    var false_block = KirBlock(2, false_span.copy())
    var false_result = append_owned_collection_branch_path(
        false_block,
        next_result,
        collection,
        false_mutation_index,
        false_mutation_value,
        false_first_index,
        false_second_index,
        false_span.copy(),
    )
    false_block.terminator = String("return")
    false_block.return_value = false_result

    var function = KirFunction(
        module.entry_function.copy(),
        0,
        String("I32"),
        binding_span.copy(),
    )
    function.blocks.append(entry^)
    function.blocks.append(true_block^)
    function.blocks.append(false_block^)
    module.functions.append(function^)
    return module^


def kir_is_collection_drop_action(expression: String) -> Bool:
    if expression.byte_length() < 7:
        return False
    var start = expression.byte_length() - 7
    return expression[byte=start : expression.byte_length()] == ".drop()"


def build_cleanup_result_kir_with_actions(
    source: SourceId,
    function_name: String,
    elements: List[Int],
    payload: Int,
    initial_success: Bool,
    action_kinds: List[String],
    action_expressions: List[String],
    action_spans: List[SourceSpan],
    source_span: SourceSpan,
    success_span: SourceSpan,
    error_span: SourceSpan,
) -> KirModule:
    var module = KirModule(source.copy(), function_name.copy())
    if len(elements) == 0 or len(elements) > KIR_MAX_COLLECTION_ELEMENTS:
        kir_add_diagnostic(
            module.diagnostics,
            String("KIR1021"),
            source_span.copy(),
            String("KIR cleanup result requires a bounded owned collection"),
        )
        return module^
    if (
        len(action_kinds) != len(action_expressions)
        or len(action_kinds) != len(action_spans)
    ):
        kir_add_diagnostic(
            module.diagnostics,
            String("KIR1022"),
            source_span.copy(),
            String("KIR cleanup action metadata must have matching kinds, expressions, and origins"),
        )
        return module^

    var entry = KirBlock(0, source_span.copy())
    var next_result = 0
    entry.operations.append(
        kir_typed_operation(
            String("alloc"),
            next_result,
            -1,
            -1,
            String("[I32; " + String(len(elements)) + "]"),
            String(len(elements)),
            source_span.copy(),
        )
    )
    var collection = next_result
    next_result += 1
    for index in range(len(elements)):
        entry.operations.append(
            kir_operation(
                String("const"),
                next_result,
                -1,
                -1,
                String(elements[index]),
                String(elements[index]),
                elements[index] == 0,
                source_span.copy(),
            )
        )
        var item = next_result
        next_result += 1
        entry.operations.append(
            kir_typed_operation(
                String("store"),
                next_result,
                collection,
                item,
                String("Unit"),
                String(index),
                source_span.copy(),
            )
        )
        next_result += 1

    entry.operations.append(
        kir_operation(
            String("const"),
            next_result,
            -1,
            -1,
            String(payload),
            String(payload),
            payload == 0,
            source_span.copy(),
        )
    )
    var payload_value = next_result
    next_result += 1
    var initial_opcode = String("result_err")
    if initial_success:
        initial_opcode = String("result_ok")
    entry.operations.append(
        kir_typed_operation(
            initial_opcode,
            next_result,
            payload_value,
            -1,
            String("Result[I32,I32]"),
            String(""),
            source_span.copy(),
        )
    )
    var initial_result = next_result
    next_result += 1
    entry.operations.append(
        kir_typed_operation(
            String("result_tag"),
            next_result,
            initial_result,
            -1,
            String("Bool"),
            String(""),
            source_span.copy(),
        )
    )
    var condition = next_result
    next_result += 1
    entry.terminator = String("branch")
    entry.condition = condition
    entry.true_block = 1
    entry.false_block = 2

    var success = KirBlock(1, success_span.copy())
    if len(action_kinds) == 0:
        success.operations.append(
            kir_typed_operation(
                String("drop"),
                next_result,
                collection,
                -1,
                String("Unit"),
                String(""),
                success_span.copy(),
            )
        )
        next_result += 1
    else:
        for action_index in range(len(action_kinds)):
            var reverse_index = len(action_kinds) - 1 - action_index
            if action_kinds[reverse_index] == "errdefer":
                continue
            if kir_is_collection_drop_action(action_expressions[reverse_index]):
                success.operations.append(
                    kir_typed_operation(
                        String("drop"),
                        next_result,
                        collection,
                        -1,
                        String("Unit"),
                        String(""),
                        action_spans[reverse_index].copy(),
                    )
                )
            else:
                success.operations.append(
                    kir_typed_operation(
                        String("cleanup"),
                        next_result,
                        -1,
                        -1,
                        String("Unit"),
                        action_expressions[reverse_index].copy(),
                        action_spans[reverse_index].copy(),
                    )
                )
            next_result += 1
    success.operations.append(
        kir_typed_operation(
            String("result_ok"),
            next_result,
            payload_value,
            -1,
            String("Result[I32,I32]"),
            String(""),
            success_span.copy(),
        )
    )
    success.terminator = String("return")
    success.return_value = next_result
    next_result += 1

    var error = KirBlock(2, error_span.copy())
    if len(action_kinds) == 0:
        error.operations.append(
            kir_typed_operation(
                String("drop"),
                next_result,
                collection,
                -1,
                String("Unit"),
                String(""),
                error_span.copy(),
            )
        )
        next_result += 1
    else:
        for action_index in range(len(action_kinds)):
            var reverse_index = len(action_kinds) - 1 - action_index
            if kir_is_collection_drop_action(action_expressions[reverse_index]):
                error.operations.append(
                    kir_typed_operation(
                        String("drop"),
                        next_result,
                        collection,
                        -1,
                        String("Unit"),
                        String(""),
                        action_spans[reverse_index].copy(),
                    )
                )
            else:
                error.operations.append(
                    kir_typed_operation(
                        String("cleanup"),
                        next_result,
                        -1,
                        -1,
                        String("Unit"),
                        action_expressions[reverse_index].copy(),
                        action_spans[reverse_index].copy(),
                    )
                )
            next_result += 1
    error.operations.append(
        kir_typed_operation(
            String("result_err"),
            next_result,
            payload_value,
            -1,
            String("Result[I32,I32]"),
            String(""),
            error_span.copy(),
        )
    )
    error.terminator = String("return")
    error.return_value = next_result

    var function = KirFunction(
        function_name.copy(),
        0,
        String("Result[I32,I32]"),
        source_span.copy(),
    )
    function.blocks.append(entry^)
    function.blocks.append(success^)
    function.blocks.append(error^)
    module.functions.append(function^)
    return module^


def build_cleanup_result_kir(
    source: SourceId,
    function_name: String,
    var elements: List[Int],
    payload: Int,
    initial_success: Bool,
    source_span: SourceSpan,
    success_span: SourceSpan,
    error_span: SourceSpan,
) -> KirModule:
    var action_kinds: List[String] = []
    var action_expressions: List[String] = []
    var action_spans: List[SourceSpan] = []
    return build_cleanup_result_kir_with_actions(
        source,
        function_name,
        elements^,
        payload,
        initial_success,
        action_kinds^,
        action_expressions^,
        action_spans^,
        source_span,
        success_span,
        error_span,
    )


def build_result_propagation_kir(
    source: SourceId,
    function_name: String,
    payload: Int,
    initial_success: Bool,
    source_span: SourceSpan,
    success_span: SourceSpan,
    error_span: SourceSpan,
) -> KirModule:
    var module = KirModule(source.copy(), function_name.copy())
    var entry = KirBlock(0, source_span.copy())
    entry.operations.append(
        kir_operation(
            String("const"),
            0,
            -1,
            -1,
            String(payload),
            String(payload),
            payload == 0,
            source_span.copy(),
        )
    )
    var initial_opcode = String("result_err")
    if initial_success:
        initial_opcode = String("result_ok")
    entry.operations.append(
        kir_typed_operation(
            initial_opcode,
            1,
            0,
            -1,
            String("Result[I32,I32]"),
            String(""),
            source_span.copy(),
        )
    )
    entry.operations.append(
        kir_typed_operation(
            String("result_tag"),
            2,
            1,
            -1,
            String("Bool"),
            String(""),
            source_span.copy(),
        )
    )
    entry.terminator = String("branch")
    entry.condition = 2
    entry.true_block = 1
    entry.false_block = 2

    var success = KirBlock(1, success_span.copy())
    success.operations.append(
        kir_typed_operation(
            String("result_value"),
            3,
            1,
            -1,
            String("I32"),
            String(""),
            success_span.copy(),
        )
    )
    success.operations.append(
        kir_typed_operation(
            String("result_ok"),
            4,
            3,
            -1,
            String("Result[I32,I32]"),
            String(""),
            success_span.copy(),
        )
    )
    success.terminator = String("return")
    success.return_value = 4

    var error = KirBlock(2, error_span.copy())
    error.operations.append(
        kir_typed_operation(
            String("result_error"),
            5,
            1,
            -1,
            String("I32"),
            String(""),
            error_span.copy(),
        )
    )
    error.operations.append(
        kir_typed_operation(
            String("result_err"),
            6,
            5,
            -1,
            String("Result[I32,I32]"),
            String(""),
            error_span.copy(),
        )
    )
    error.terminator = String("return")
    error.return_value = 6

    var function = KirFunction(
        function_name.copy(),
        0,
        String("Result[I32,I32]"),
        source_span.copy(),
    )
    function.blocks.append(entry^)
    function.blocks.append(success^)
    function.blocks.append(error^)
    module.functions.append(function^)
    return module^


def kir_result_call_operation(
    result: Int,
    argument_count: Int,
    callee: String,
    span: SourceSpan,
) -> KirOperation:
    return KirOperation(
        String("call"),
        result,
        -1,
        argument_count,
        String("Result[I32,I32]"),
        callee,
        String(""),
        False,
        span.copy(),
    )


def build_result_call_propagation_kir(
    source: SourceId,
    entry_name: String,
    callee_name: String,
    parameter_name: String,
    argument: Int,
    callee_success: Bool,
    call_span: SourceSpan,
    success_span: SourceSpan,
    error_span: SourceSpan,
) -> KirModule:
    var module = KirModule(source.copy(), entry_name.copy())
    var entry = KirBlock(0, call_span.copy())
    entry.operations.append(
        kir_operation(
            String("const"),
            0,
            -1,
            -1,
            String(argument),
            String(argument),
            argument == 0,
            call_span.copy(),
        )
    )
    entry.operations.append(kir_arg_operation(1, 0, call_span.copy()))
    entry.operations.append(
        kir_result_call_operation(
            2,
            1,
            callee_name.copy(),
            call_span.copy(),
        )
    )
    entry.operations.append(
        kir_typed_operation(
            String("result_tag"),
            3,
            2,
            -1,
            String("Bool"),
            String(""),
            call_span.copy(),
        )
    )
    entry.terminator = String("branch")
    entry.condition = 3
    entry.true_block = 1
    entry.false_block = 2

    var success = KirBlock(1, success_span.copy())
    success.operations.append(
        kir_typed_operation(
            String("result_value"),
            4,
            2,
            -1,
            String("I32"),
            String(""),
            success_span.copy(),
        )
    )
    success.operations.append(
        kir_typed_operation(
            String("result_ok"),
            5,
            4,
            -1,
            String("Result[I32,I32]"),
            String(""),
            success_span.copy(),
        )
    )
    success.terminator = String("return")
    success.return_value = 5

    var error = KirBlock(2, error_span.copy())
    error.operations.append(
        kir_typed_operation(
            String("result_error"),
            6,
            2,
            -1,
            String("I32"),
            String(""),
            error_span.copy(),
        )
    )
    error.operations.append(
        kir_typed_operation(
            String("result_err"),
            7,
            6,
            -1,
            String("Result[I32,I32]"),
            String(""),
            error_span.copy(),
        )
    )
    error.terminator = String("return")
    error.return_value = 7

    var main_function = KirFunction(
        entry_name.copy(),
        0,
        String("Result[I32,I32]"),
        call_span.copy(),
    )
    main_function.blocks.append(entry^)
    main_function.blocks.append(success^)
    main_function.blocks.append(error^)
    module.functions.append(main_function^)

    var callee_block = KirBlock(0, call_span.copy())
    callee_block.operations.append(
        kir_parameter_operation(0, 0, call_span.copy())
    )
    var callee_opcode = String("result_err")
    if callee_success:
        callee_opcode = String("result_ok")
    callee_block.operations.append(
        kir_typed_operation(
            callee_opcode,
            1,
            0,
            -1,
            String("Result[I32,I32]"),
            String(""),
            call_span.copy(),
        )
    )
    callee_block.terminator = String("return")
    callee_block.return_value = 1
    var callee_function = KirFunction(
        callee_name.copy(),
        1,
        String("Result[I32,I32]"),
        call_span.copy(),
    )
    callee_function.blocks.append(callee_block^)
    module.functions.append(callee_function^)
    return module^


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
    var function = KirFunction(
        module.entry_function.copy(),
        0,
        String("I32"),
        block.span.copy(),
    )
    function.blocks.append(block^)
    module.functions.append(function^)
    return module^


def kir_binding_index(names: List[String], name: String) -> Int:
    for index in range(len(names) - 1, -1, -1):
        if names[index] == name:
            return index
    return -1


def append_scalar_expression_kir(
    mut module: KirModule,
    mut block: KirBlock,
    postfix_text: List[String],
    postfix_kind: List[String],
    postfix_spans: List[SourceSpan],
    binding_names: List[String],
    binding_values: List[Int],
    mut known_values: List[String],
    mut values_are_zero: List[Bool],
    mut next_result: Int,
) -> Int:
    var values: List[Int] = []
    var known: List[String] = []
    var zeroes: List[Bool] = []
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
            known.append(literal^)
            zeroes.append(postfix_text[index] == "0" or postfix_text[index] == "-0")
            known_values.append(block.operations[len(block.operations) - 1].known.copy())
            values_are_zero.append(block.operations[len(block.operations) - 1].known_zero)
            next_result += 1
            continue

        if postfix_kind[index] == "binding":
            var binding_index = kir_binding_index(binding_names, postfix_text[index])
            if binding_index < 0:
                kir_add_diagnostic(
                    module.diagnostics,
                    String("KIR1004"),
                    postfix_spans[index].copy(),
                    String("KIR scalar expression references an unknown binding"),
                )
                return -1
            values.append(binding_values[binding_index])
            var binding_value = binding_values[binding_index]
            known.append(known_values[binding_value].copy())
            zeroes.append(values_are_zero[binding_value])
            continue

        if len(values) < 2:
            kir_add_diagnostic(
                module.diagnostics,
                String("KIR1001"),
                postfix_spans[index].copy(),
                String("KIR scalar operation is missing an operand"),
            )
            return -1

        var right = values[len(values) - 1]
        _ = values.pop()
        var right_known = known[len(known) - 1].copy()
        _ = known.pop()
        var right_is_zero = zeroes[len(zeroes) - 1]
        _ = zeroes.pop()
        var left = values[len(values) - 1]
        _ = values.pop()
        var left_known = known[len(known) - 1].copy()
        _ = known.pop()
        var left_is_zero = zeroes[len(zeroes) - 1]
        _ = zeroes.pop()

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
            return -1

        var operation_known = String("")
        if postfix_text[index] == "-" and left_known.byte_length() > 0 and left_known == right_known:
            operation_known = String("0")
        elif postfix_text[index] == "+" and left_is_zero:
            operation_known = right_known.copy()
        elif postfix_text[index] == "+" and right_is_zero:
            operation_known = left_known.copy()
        elif postfix_text[index] == "-" and right_is_zero:
            operation_known = left_known.copy()
        elif postfix_text[index] == "*" and (left_is_zero or right_is_zero):
            operation_known = String("0")
        elif (postfix_text[index] == "/" or postfix_text[index] == "%") and left_is_zero:
            operation_known = String("0")

        block.operations.append(
            kir_operation(
                scalar_kir_opcode(postfix_text[index]),
                next_result,
                left,
                right,
                String(""),
                operation_known.copy(),
                operation_known == "0",
                postfix_spans[index].copy(),
            )
        )
        values.append(next_result)
        known.append(operation_known.copy())
        var operation_is_zero = operation_known == "0"
        zeroes.append(operation_is_zero)
        known_values.append(operation_known^)
        values_are_zero.append(operation_is_zero)
        next_result += 1
    if len(values) != 1:
        kir_add_diagnostic(
            module.diagnostics,
            String("KIR1002"),
            SourceSpan(module.source.copy(), 0, 0),
            String("KIR scalar expression must produce exactly one value"),
        )
        return -1
    return values[0]


def build_scalar_kir_with_bindings(
    source: SourceId,
    function_name: String,
    bindings: List[KirScalarBinding],
    final_text: List[String],
    final_kind: List[String],
    final_spans: List[SourceSpan],
) -> KirModule:
    var module = KirModule(source.copy(), function_name)
    var block = KirBlock(0, SourceSpan(source.copy(), 0, 0))
    var binding_names: List[String] = []
    var binding_values: List[Int] = []
    var known_values: List[String] = []
    var values_are_zero: List[Bool] = []
    var next_result = 0

    for binding_index in range(len(bindings)):
        var binding = bindings[binding_index].copy()
        var value = append_scalar_expression_kir(
            module,
            block,
            binding.postfix_text,
            binding.postfix_kind,
            binding.postfix_spans,
            binding_names,
            binding_values,
            known_values,
            values_are_zero,
            next_result,
        )
        if value < 0:
            return module^
        binding_names.append(binding.name.copy())
        binding_values.append(value)
    var final_value = append_scalar_expression_kir(
        module,
        block,
        final_text,
        final_kind,
        final_spans,
        binding_names,
        binding_values,
        known_values,
        values_are_zero,
        next_result,
    )
    if final_value < 0:
        return module^
    block.terminator = String("return")
    block.return_value = final_value
    var function = KirFunction(
        module.entry_function.copy(),
        0,
        String("I32"),
        block.span.copy(),
    )
    function.blocks.append(block^)
    module.functions.append(function^)
    return module^


def build_call_kir(
    source: SourceId,
    entry_name: String,
    callee_name: String,
    parameter_name: String,
    argument: Int,
    callee_postfix_text: List[String],
    callee_postfix_kind: List[String],
    callee_postfix_spans: List[SourceSpan],
    call_span: SourceSpan,
) -> KirModule:
    var module = KirModule(source.copy(), entry_name.copy())

    var entry_block = KirBlock(0, call_span.copy())
    entry_block.operations.append(
        kir_operation(
            String("const"),
            0,
            -1,
            -1,
            String(argument),
            String(argument),
            argument == 0,
            call_span.copy(),
        )
    )
    entry_block.operations.append(kir_arg_operation(1, 0, call_span.copy()))
    entry_block.operations.append(
        kir_call_operation(
            2,
            1,
            callee_name.copy(),
            call_span.copy(),
        )
    )
    entry_block.terminator = String("return")
    entry_block.return_value = 2
    var entry = KirFunction(
        entry_name.copy(),
        0,
        String("I32"),
        call_span.copy(),
    )
    entry.blocks.append(entry_block^)
    module.functions.append(entry^)

    var callee_block = KirBlock(0, call_span.copy())
    callee_block.operations.append(kir_parameter_operation(0, 0, call_span.copy()))
    var binding_names: List[String] = []
    var binding_values: List[Int] = []
    var known_values: List[String] = [String("")]
    var values_are_zero: List[Bool] = [False]
    binding_names.append(parameter_name.copy())
    binding_values.append(0)
    var next_result = 1
    var callee_value = append_scalar_expression_kir(
        module,
        callee_block,
        callee_postfix_text,
        callee_postfix_kind,
        callee_postfix_spans,
        binding_names,
        binding_values,
        known_values,
        values_are_zero,
        next_result,
    )
    if callee_value < 0:
        return module^
    callee_block.terminator = String("return")
    callee_block.return_value = callee_value
    var callee = KirFunction(
        callee_name.copy(),
        1,
        String("I32"),
        call_span.copy(),
    )
    callee.blocks.append(callee_block^)
    module.functions.append(callee^)
    return module^


def build_conditional_kir(
    source: SourceId,
    function_name: String,
    condition_left: Int,
    condition_right: Int,
    then_value: Int,
    else_value: Int,
    condition_span: SourceSpan,
    then_span: SourceSpan,
    else_span: SourceSpan,
) -> KirModule:
    var module = KirModule(source, function_name)
    var entry = KirBlock(0, condition_span.copy())
    entry.operations.append(
        kir_operation(
            String("const"),
            0,
            -1,
            -1,
            String(condition_left),
            String(condition_left),
            condition_left == 0,
            condition_span.copy(),
        )
    )
    entry.operations.append(
        kir_operation(
            String("const"),
            1,
            -1,
            -1,
            String(condition_right),
            String(condition_right),
            condition_right == 0,
            condition_span.copy(),
        )
    )
    entry.operations.append(
        kir_typed_operation(
            String("cmp_gt"),
            2,
            0,
            1,
            String("Bool"),
            String(""),
            condition_span.copy(),
        )
    )
    entry.terminator = String("branch")
    entry.condition = 2
    entry.true_block = 1
    entry.false_block = 2

    var then_block = KirBlock(1, then_span.copy())
    then_block.operations.append(
        kir_operation(
            String("const"),
            3,
            -1,
            -1,
            String(then_value),
            String(then_value),
            then_value == 0,
            then_span.copy(),
        )
    )
    then_block.terminator = String("return")
    then_block.return_value = 3

    var else_block = KirBlock(2, else_span.copy())
    else_block.operations.append(
        kir_operation(
            String("const"),
            4,
            -1,
            -1,
            String(else_value),
            String(else_value),
            else_value == 0,
            else_span.copy(),
        )
    )
    else_block.terminator = String("return")
    else_block.return_value = 4

    var function = KirFunction(
        module.entry_function.copy(),
        0,
        String("I32"),
        entry.span.copy(),
    )
    function.blocks.append(entry^)
    function.blocks.append(then_block^)
    function.blocks.append(else_block^)
    module.functions.append(function^)
    return module^


def build_nested_conditional_kir(
    source: SourceId,
    function_name: String,
    outer_left: Int,
    outer_right: Int,
    inner_left: Int,
    inner_right: Int,
    inner_then_value: Int,
    inner_else_value: Int,
    outer_else_value: Int,
    outer_span: SourceSpan,
    inner_span: SourceSpan,
    inner_then_span: SourceSpan,
    inner_else_span: SourceSpan,
    outer_else_span: SourceSpan,
) -> KirModule:
    var module = KirModule(source.copy(), function_name.copy())
    var entry = KirBlock(0, outer_span.copy())
    entry.operations.append(
        kir_operation(
            String("const"),
            0,
            -1,
            -1,
            String(outer_left),
            String(outer_left),
            outer_left == 0,
            outer_span.copy(),
        )
    )
    entry.operations.append(
        kir_operation(
            String("const"),
            1,
            -1,
            -1,
            String(outer_right),
            String(outer_right),
            outer_right == 0,
            outer_span.copy(),
        )
    )
    entry.operations.append(
        kir_typed_operation(
            String("cmp_gt"),
            2,
            0,
            1,
            String("Bool"),
            String(""),
            outer_span.copy(),
        )
    )
    entry.terminator = String("branch")
    entry.condition = 2
    entry.true_block = 1
    entry.false_block = 4

    var inner = KirBlock(1, inner_span.copy())
    inner.operations.append(
        kir_operation(
            String("const"),
            3,
            -1,
            -1,
            String(inner_left),
            String(inner_left),
            inner_left == 0,
            inner_span.copy(),
        )
    )
    inner.operations.append(
        kir_operation(
            String("const"),
            4,
            -1,
            -1,
            String(inner_right),
            String(inner_right),
            inner_right == 0,
            inner_span.copy(),
        )
    )
    inner.operations.append(
        kir_typed_operation(
            String("cmp_gt"),
            5,
            3,
            4,
            String("Bool"),
            String(""),
            inner_span.copy(),
        )
    )
    inner.terminator = String("branch")
    inner.condition = 5
    inner.true_block = 2
    inner.false_block = 3

    var inner_then = KirBlock(2, inner_then_span.copy())
    inner_then.operations.append(
        kir_operation(
            String("const"),
            6,
            -1,
            -1,
            String(inner_then_value),
            String(inner_then_value),
            inner_then_value == 0,
            inner_then_span.copy(),
        )
    )
    inner_then.terminator = String("return")
    inner_then.return_value = 6

    var inner_else = KirBlock(3, inner_else_span.copy())
    inner_else.operations.append(
        kir_operation(
            String("const"),
            7,
            -1,
            -1,
            String(inner_else_value),
            String(inner_else_value),
            inner_else_value == 0,
            inner_else_span.copy(),
        )
    )
    inner_else.terminator = String("return")
    inner_else.return_value = 7

    var outer_else = KirBlock(4, outer_else_span.copy())
    outer_else.operations.append(
        kir_operation(
            String("const"),
            8,
            -1,
            -1,
            String(outer_else_value),
            String(outer_else_value),
            outer_else_value == 0,
            outer_else_span.copy(),
        )
    )
    outer_else.terminator = String("return")
    outer_else.return_value = 8

    var function = KirFunction(
        module.entry_function.copy(),
        0,
        String("I32"),
        outer_span.copy(),
    )
    function.blocks.append(entry^)
    function.blocks.append(inner^)
    function.blocks.append(inner_then^)
    function.blocks.append(inner_else^)
    function.blocks.append(outer_else^)
    module.functions.append(function^)
    return module^


def build_loop_kir(
    source: SourceId,
    function_name: String,
    initial_value: Int,
    limit_value: Int,
    increment_value: Int,
    loop_span: SourceSpan,
    body_span: SourceSpan,
    result_span: SourceSpan,
) -> KirModule:
    var module = KirModule(source.copy(), function_name.copy())
    if increment_value <= 0:
        kir_add_diagnostic(
            module.diagnostics,
            String("KIR1013"),
            body_span.copy(),
            String("KIR loop increment must be positive"),
        )
        return module^
    var iterations = 0
    if initial_value < limit_value:
        var distance = limit_value - initial_value
        iterations = (distance + increment_value - 1) / increment_value
    var estimated_steps = iterations * 2 + 3
    if estimated_steps > KIR_MAX_STEPS:
        kir_add_diagnostic(
            module.diagnostics,
            String("KIR1012"),
            loop_span.copy(),
            String("KIR loop exceeds its bounded execution budget"),
        )
        return module^
    var final_value = initial_value + iterations * increment_value
    if final_value < -2147483648 or final_value > 2147483647:
        kir_add_diagnostic(
            module.diagnostics,
            String("KIR1013"),
            body_span.copy(),
            String("KIR loop value exceeds the I32 range"),
        )
        return module^

    var entry = KirBlock(0, loop_span.copy())
    entry.operations.append(
        kir_operation(
            String("const"),
            0,
            -1,
            -1,
            String(initial_value),
            String(initial_value),
            initial_value == 0,
            loop_span.copy(),
        )
    )
    entry.terminator = String("jump")
    entry.target_block = 1
    entry.target_values.append(0)

    var header = KirBlock(1, loop_span.copy())
    header.operations.append(kir_block_argument_operation(1, 0, loop_span.copy()))
    header.operations.append(
        kir_operation(
            String("const"),
            2,
            -1,
            -1,
            String(limit_value),
            String(limit_value),
            limit_value == 0,
            loop_span.copy(),
        )
    )
    header.operations.append(
        kir_typed_operation(
            String("cmp_lt"),
            3,
            1,
            2,
            String("Bool"),
            String(""),
            loop_span.copy(),
        )
    )
    header.terminator = String("branch")
    header.condition = 3
    header.true_block = 2
    header.false_block = 3

    var body = KirBlock(2, body_span.copy())
    body.operations.append(
        kir_operation(
            String("const"),
            4,
            -1,
            -1,
            String(increment_value),
            String(increment_value),
            increment_value == 0,
            body_span.copy(),
        )
    )
    body.operations.append(
        kir_operation(
            String("add"),
            5,
            1,
            4,
            String(""),
            String(""),
            False,
            body_span.copy(),
        )
    )
    body.terminator = String("jump")
    body.target_block = 1
    body.target_values.append(5)

    var exit = KirBlock(3, result_span.copy())
    exit.terminator = String("return")
    exit.return_value = 1

    var function = KirFunction(
        function_name.copy(),
        0,
        String("I32"),
        loop_span.copy(),
    )
    function.blocks.append(entry^)
    function.blocks.append(header^)
    function.blocks.append(body^)
    function.blocks.append(exit^)
    module.functions.append(function^)
    return module^


def build_accumulator_loop_kir(
    source: SourceId,
    function_name: String,
    initial_index: Int,
    initial_total: Int,
    limit_value: Int,
    index_increment: Int,
    total_increment: Int,
    loop_span: SourceSpan,
    body_span: SourceSpan,
    result_span: SourceSpan,
) -> KirModule:
    var module = KirModule(source.copy(), function_name.copy())
    if index_increment <= 0 or total_increment <= 0:
        kir_add_diagnostic(
            module.diagnostics,
            String("KIR1013"),
            body_span.copy(),
            String("KIR accumulator loop increments must be positive"),
        )
        return module^
    var iterations = 0
    if initial_index < limit_value:
        var distance = limit_value - initial_index
        iterations = (distance + index_increment - 1) / index_increment
    var estimated_steps = iterations * 2 + 3
    if estimated_steps > KIR_MAX_STEPS:
        kir_add_diagnostic(
            module.diagnostics,
            String("KIR1012"),
            loop_span.copy(),
            String("KIR accumulator loop exceeds its bounded execution budget"),
        )
        return module^
    var final_index = initial_index + iterations * index_increment
    var final_total = initial_total + iterations * total_increment
    if (
        initial_index < -2147483648
        or initial_index > 2147483647
        or initial_total < -2147483648
        or initial_total > 2147483647
        or limit_value < -2147483648
        or limit_value > 2147483647
        or final_index < -2147483648
        or final_index > 2147483647
        or final_total < -2147483648
        or final_total > 2147483647
    ):
        kir_add_diagnostic(
            module.diagnostics,
            String("KIR1013"),
            body_span.copy(),
            String("KIR accumulator loop value exceeds the I32 range"),
        )
        return module^

    var entry = KirBlock(0, loop_span.copy())
    entry.operations.append(
        kir_operation(
            String("const"),
            0,
            -1,
            -1,
            String(initial_index),
            String(initial_index),
            initial_index == 0,
            loop_span.copy(),
        )
    )
    entry.operations.append(
        kir_operation(
            String("const"),
            1,
            -1,
            -1,
            String(initial_total),
            String(initial_total),
            initial_total == 0,
            loop_span.copy(),
        )
    )
    entry.operations.append(
        kir_operation(
            String("const"),
            2,
            -1,
            -1,
            String(limit_value),
            String(limit_value),
            limit_value == 0,
            loop_span.copy(),
        )
    )
    entry.operations.append(
        kir_operation(
            String("const"),
            3,
            -1,
            -1,
            String(index_increment),
            String(index_increment),
            index_increment == 0,
            body_span.copy(),
        )
    )
    entry.operations.append(
        kir_operation(
            String("const"),
            4,
            -1,
            -1,
            String(total_increment),
            String(total_increment),
            total_increment == 0,
            body_span.copy(),
        )
    )
    entry.terminator = String("jump")
    entry.target_block = 1
    entry.target_values.append(0)
    entry.target_values.append(1)

    var header = KirBlock(1, loop_span.copy())
    header.operations.append(kir_block_argument_operation(5, 0, loop_span.copy()))
    header.operations.append(kir_block_argument_operation(6, 1, loop_span.copy()))
    header.operations.append(
        kir_typed_operation(
            String("cmp_lt"),
            7,
            5,
            2,
            String("Bool"),
            String(""),
            loop_span.copy(),
        )
    )
    header.terminator = String("branch")
    header.condition = 7
    header.true_block = 2
    header.false_block = 3

    var body = KirBlock(2, body_span.copy())
    body.operations.append(
        kir_operation(
            String("add"),
            8,
            5,
            3,
            String(""),
            String(""),
            False,
            body_span.copy(),
        )
    )
    body.operations.append(
        kir_operation(
            String("add"),
            9,
            6,
            4,
            String(""),
            String(""),
            False,
            body_span.copy(),
        )
    )
    body.terminator = String("jump")
    body.target_block = 1
    body.target_values.append(8)
    body.target_values.append(9)

    var exit = KirBlock(3, result_span.copy())
    exit.terminator = String("return")
    exit.return_value = 6

    var function = KirFunction(
        function_name.copy(),
        0,
        String("I32"),
        loop_span.copy(),
    )
    function.blocks.append(entry^)
    function.blocks.append(header^)
    function.blocks.append(body^)
    function.blocks.append(exit^)
    module.functions.append(function^)
    return module^


def kir_parse_integer(text: String) -> Int:
    var negative = False
    var digits = text.copy()
    if digits.byte_length() > 0 and digits[byte=0] == "-":
        negative = True
        var source = digits.copy()
        digits = String(source[byte=1 : digits.byte_length()])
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


def kir_function_index(module: KirModule, name: String) -> Int:
    for index in range(len(module.functions)):
        if module.functions[index].name == name:
            return index
    return -1


def execute_kir_function(
    module: KirModule,
    function_index: Int,
    arguments: List[Int],
    float_arguments: List[Float64],
    depth: Int,
) -> KirExecutionResult:
    var result = KirExecutionResult()
    if depth > 64:
        kir_add_diagnostic(
            result.diagnostics,
            String("KIR1009"),
            SourceSpan(module.source.copy(), 0, 0),
            String("KIR call depth exceeded its bound"),
        )
        return result^

    var function = module.functions[function_index].copy()
    if len(arguments) + len(float_arguments) != function.parameter_count:
        kir_add_diagnostic(
            result.diagnostics,
            String("KIR1010"),
            function.span.copy(),
            String("KIR call argument count does not match the function signature"),
        )
        return result^
    var values: List[Int] = []
    var value_result_ok: List[Bool] = []
    var value_result_error: List[Int] = []
    var pending_call_values: List[Int] = []
    var pending_call_kinds: List[String] = []
    var list_storage: List[List[Int]] = []
    var list_live: List[Bool] = []
    var struct_storage: List[List[Int]] = []
    var float_values: List[Float64] = []
    var float_list_storage: List[List[Float64]] = []
    var float_list_handles: List[Int] = []
    var operation_count = 0
    for block_index in range(len(function.blocks)):
        operation_count += len(function.blocks[block_index].operations)
    for _ in range(operation_count):
        values.append(0)
        value_result_ok.append(True)
        value_result_error.append(0)
        float_values.append(0.0)

    var block_index = 0
    var incoming_values: List[Int] = []
    var incoming_floats: List[Float64] = []
    var has_incoming_values = False
    var steps = 0
    while steps < KIR_MAX_STEPS:
        var block = function.blocks[block_index].copy()
        for operation_index in range(len(block.operations)):
            var operation = block.operations[operation_index].copy()
            var computed: Int
            if operation.opcode == "const":
                computed = kir_parse_integer(operation.literal)
            elif operation.opcode == "alloc":
                if kir_type_name_is_float_array(operation.type_name):
                    var fslots: List[Float64] = []
                    for _ in range(kir_parse_integer(operation.literal)):
                        fslots.append(0.0)
                    float_list_storage.append(fslots^)
                    float_list_handles.append(len(float_list_storage) - 1)
                    computed = len(float_list_storage) - 1
                else:
                    var length = kir_parse_integer(operation.literal)
                    var elements: List[Int] = []
                    for _ in range(length):
                        elements.append(0)
                    list_storage.append(elements^)
                    list_live.append(True)
                    computed = len(list_storage) - 1
            elif operation.opcode == "load":
                var handle = values[operation.left]
                var index = (
                    values[operation.aux] if operation.aux >= 0
                    else kir_parse_integer(operation.literal)
                )
                if (
                    handle < 0
                    or handle >= len(list_storage)
                    or not list_live[handle]
                    or index < 0
                    or index >= len(list_storage[handle])
                ):
                    kir_add_diagnostic(
                        result.diagnostics,
                        String("KIR1014"),
                        operation.span.copy(),
                        String("KIR collection load is out of bounds or after drop"),
                    )
                    return result^
                computed = list_storage[handle][index]
            elif operation.opcode == "len_load":
                var len_handle = values[operation.left]
                var len_is_float = False
                var len_float_slot = -1
                for float_scan in range(len(float_list_handles)):
                    if float_list_handles[float_scan] == len_handle:
                        len_is_float = True
                        len_float_slot = float_scan
                        break
                if len_is_float:
                    computed = len(float_list_storage[len_float_slot])
                elif (
                    len_handle < 0
                    or len_handle >= len(list_storage)
                    or not list_live[len_handle]
                ):
                    kir_add_diagnostic(
                        result.diagnostics,
                        String("KIR1014"),
                        operation.span.copy(),
                        String("KIR length load is out of bounds or after drop"),
                    )
                    return result^
                else:
                    computed = len(list_storage[len_handle])
            elif operation.opcode == "store":
                var handle = values[operation.left]
                var index = (
                    values[operation.aux] if operation.aux >= 0
                    else kir_parse_integer(operation.literal)
                )
                if (
                    handle < 0
                    or handle >= len(list_storage)
                    or not list_live[handle]
                    or index < 0
                    or index >= len(list_storage[handle])
                ):
                    kir_add_diagnostic(
                        result.diagnostics,
                        String("KIR1014"),
                        operation.span.copy(),
                        String("KIR collection store is out of bounds or after drop"),
                    )
                    return result^
                list_storage[handle][index] = values[operation.right]
                computed = 0
            elif operation.opcode == "fload":
                var fload_handle = values[operation.left]
                var fload_index = (
                    values[operation.aux] if operation.aux >= 0
                    else kir_parse_integer(operation.literal)
                )
                if (
                    fload_handle < 0
                    or fload_handle >= len(float_list_storage)
                    or fload_index < 0
                    or fload_index >= len(float_list_storage[fload_handle])
                ):
                    kir_add_diagnostic(
                        result.diagnostics,
                        String("KIR1014"),
                        operation.span.copy(),
                        String("KIR float load is out of bounds"),
                    )
                    return result^
                float_values[operation.result] = float_list_storage[fload_handle][fload_index]
                computed = 0
            elif operation.opcode == "fstore":
                var fst_handle = values[operation.left]
                var fst_index = (
                    values[operation.aux] if operation.aux >= 0
                    else kir_parse_integer(operation.literal)
                )
                if (
                    fst_handle < 0
                    or fst_handle >= len(float_list_storage)
                    or fst_index < 0
                    or fst_index >= len(float_list_storage[fst_handle])
                ):
                    kir_add_diagnostic(
                        result.diagnostics,
                        String("KIR1014"),
                        operation.span.copy(),
                        String("KIR float store is out of bounds"),
                    )
                    return result^
                float_list_storage[fst_handle][fst_index] = float_values[operation.right]
                computed = 0
            elif operation.opcode == "struct_new":
                var fields: List[Int] = []
                for _ in range(operation.right):
                    fields.append(0)
                struct_storage.append(fields^)
                computed = len(struct_storage) - 1
            elif operation.opcode == "member_load":
                var struct_handle = values[operation.left]
                var member_index = kir_parse_integer(operation.literal)
                if (
                    struct_handle < 0
                    or struct_handle >= len(struct_storage)
                    or member_index < 0
                    or member_index >= len(struct_storage[struct_handle])
                ):
                    kir_add_diagnostic(
                        result.diagnostics,
                        String("KIR1020"),
                        operation.span.copy(),
                        String("KIR member load is out of bounds"),
                    )
                    return result^
                computed = struct_storage[struct_handle][member_index]
            elif operation.opcode == "member_store":
                var store_struct_handle = values[operation.left]
                var store_member_index = kir_parse_integer(operation.literal)
                if (
                    store_struct_handle < 0
                    or store_struct_handle >= len(struct_storage)
                    or store_member_index < 0
                    or store_member_index >= len(struct_storage[store_struct_handle])
                ):
                    kir_add_diagnostic(
                        result.diagnostics,
                        String("KIR1020"),
                        operation.span.copy(),
                        String("KIR member store is out of bounds"),
                    )
                    return result^
                struct_storage[store_struct_handle][store_member_index] = values[operation.right]
                computed = 0
            elif operation.opcode == "drop":
                var handle = values[operation.left]
                var drop_is_float = False
                var drop_float_slot = -1
                for float_scan in range(len(float_list_handles)):
                    if float_list_handles[float_scan] == handle:
                        drop_is_float = True
                        drop_float_slot = float_scan
                        break
                if drop_is_float:
                    # Float arrays are region-freed with the frame; dropping
                    # records the cleanup event only.
                    result.cleanup_events.append(String("drop"))
                    computed = 0
                elif (
                    handle < 0
                    or handle >= len(list_storage)
                    or not list_live[handle]
                ):
                    kir_add_diagnostic(
                        result.diagnostics,
                        String("KIR1015"),
                        operation.span.copy(),
                        String("KIR collection was dropped more than once"),
                    )
                    return result^
                else:
                    list_live[handle] = False
                result.cleanup_events.append(String("drop"))
                computed = 0
            elif operation.opcode == "cleanup":
                result.cleanup_events.append(operation.literal.copy())
                computed = 0
            elif operation.opcode == "result_ok":
                computed = values[operation.left]
                value_result_ok[operation.result] = True
                value_result_error[operation.result] = 0
            elif operation.opcode == "result_err":
                computed = 0
                value_result_ok[operation.result] = False
                value_result_error[operation.result] = values[operation.left]
            elif operation.opcode == "result_tag":
                if value_result_ok[operation.left]:
                    computed = 1
                else:
                    computed = 0
            elif operation.opcode == "result_value":
                computed = values[operation.left]
            elif operation.opcode == "result_error":
                computed = value_result_error[operation.left]
            elif operation.opcode == "block_arg":
                var argument_index = kir_parse_integer(operation.literal)
                if operation.type_name == "F64" or operation.type_name == "F32":
                    if (
                        not has_incoming_values
                        or argument_index < 0
                        or argument_index >= len(incoming_floats)
                    ):
                        kir_add_diagnostic(
                            result.diagnostics,
                            String("KIR1011"),
                            operation.span.copy(),
                            String("KIR block argument has no incoming edge value"),
                        )
                        return result^
                    float_values[operation.result] = incoming_floats[argument_index]
                    computed = 0
                elif (
                    not has_incoming_values
                    or argument_index < 0
                    or argument_index >= len(incoming_values)
                ):
                    kir_add_diagnostic(
                        result.diagnostics,
                        String("KIR1011"),
                        operation.span.copy(),
                        String("KIR block argument has no incoming edge value"),
                    )
                    return result^
                else:
                    computed = incoming_values[argument_index]
            elif operation.opcode == "param":
                var parameter_index = kir_parse_integer(operation.literal)
                if operation.type_name == "F64" or operation.type_name == "F32":
                    if parameter_index < 0 or parameter_index >= len(float_arguments):
                        kir_add_diagnostic(
                            result.diagnostics,
                            String("KIR1012"),
                            operation.span.copy(),
                            String("KIR parameter index is out of range"),
                        )
                        return result^
                    float_values[operation.result] = float_arguments[parameter_index]
                    computed = 0
                elif parameter_index < 0 or parameter_index >= len(arguments):
                    kir_add_diagnostic(
                        result.diagnostics,
                        String("KIR1012"),
                        operation.span.copy(),
                        String("KIR parameter index is out of range"),
                    )
                    return result^
                else:
                    computed = arguments[parameter_index]
            elif operation.opcode == "arg":
                pending_call_values.append(operation.left)
                pending_call_kinds.append(operation.literal.copy())
                computed = 0
            elif operation.opcode == "call":
                var callee_index = kir_function_index(module, operation.literal)
                var call_arity = operation.right
                var call_start = len(pending_call_values) - call_arity
                if (
                    callee_index < 0
                    or call_arity < 0
                    or call_start < 0
                ):
                    kir_add_diagnostic(
                        result.diagnostics,
                        String("KIR1012"),
                        operation.span.copy(),
                        String("KIR call arguments do not match the callee"),
                    )
                    return result^
                var call_ints: List[Int] = []
                var call_floats: List[Float64] = []
                for pair_index in range(call_start, len(pending_call_values)):
                    if pending_call_kinds[pair_index] == "f":
                        call_floats.append(float_values[pending_call_values[pair_index]])
                    else:
                        call_ints.append(values[pending_call_values[pair_index]])
                while len(pending_call_values) > call_start:
                    _ = pending_call_values.pop()
                    _ = pending_call_kinds.pop()
                var call_result = execute_kir_function(
                    module,
                    callee_index,
                    call_ints^,
                    call_floats^,
                    depth + 1,
                )
                if not call_result.is_valid():
                    for diagnostic_index in range(len(call_result.diagnostics.records)):
                        result.diagnostics.add(
                            Diagnostic(
                                call_result.diagnostics.records[diagnostic_index].code.copy(),
                                call_result.diagnostics.records[diagnostic_index].span.copy(),
                                call_result.diagnostics.records[diagnostic_index].message.copy(),
                            )
                        )
                    return result^
                computed = call_result.value
                float_values[operation.result] = call_result.float_value
                value_result_ok[operation.result] = call_result.success
                value_result_error[operation.result] = call_result.error
            elif (
                operation.opcode == "fconst"
                or operation.opcode == "fadd"
                or operation.opcode == "fsub"
                or operation.opcode == "fmul"
                or operation.opcode == "fdiv"
                or operation.opcode == "fcmp_gt"
                or operation.opcode == "fcmp_lt"
            ):
                computed = 0
                if operation.opcode == "fconst":
                    float_values[operation.result] = kir_parse_float(operation.literal)
                    computed = 0
                else:
                    var left_f = float_values[operation.left]
                    var right_f = float_values[operation.right]
                    if operation.opcode == "fadd":
                        float_values[operation.result] = left_f + right_f
                    elif operation.opcode == "fsub":
                        float_values[operation.result] = left_f - right_f
                    elif operation.opcode == "fmul":
                        float_values[operation.result] = left_f * right_f
                    elif operation.opcode == "fdiv":
                        float_values[operation.result] = left_f / right_f
                    elif operation.opcode == "fcmp_gt":
                        computed = 1 if left_f > right_f else 0
                    elif operation.opcode == "fcmp_lt":
                        computed = 1 if left_f < right_f else 0
            else:
                var left = values[operation.left]
                var right = values[operation.right]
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
                            String("KIR division by zero"),
                        )
                        return result^
                    computed = left / right
                elif operation.opcode == "rem":
                    if right == 0:
                        kir_add_diagnostic(
                            result.diagnostics,
                            String("KIR1005"),
                            operation.span.copy(),
                            String("KIR remainder by zero"),
                        )
                        return result^
                    computed = left % right
                elif operation.opcode == "cmp_gt":
                    if left > right:
                        computed = 1
                    else:
                        computed = 0
                elif operation.opcode == "cmp_lt":
                    if left < right:
                        computed = 1
                    else:
                        computed = 0
                elif operation.opcode == "cmp_eq":
                    if left == right:
                        computed = 1
                    else:
                        computed = 0
                else:
                    kir_add_diagnostic(
                        result.diagnostics,
                        String("KIR1006"),
                        operation.span.copy(),
                        String("unknown KIR operation"),
                    )
                    return result^
            values[operation.result] = computed

        if block.terminator == "return":
            result.value = values[block.return_value]
            if (
                function.result_type == "F32"
                or function.result_type == "F64"
            ):
                result.float_value = float_values[block.return_value]
            if function.result_type == "Result[I32,I32]":
                result.success = value_result_ok[block.return_value]
                result.error = value_result_error[block.return_value]
                if not result.success:
                    result.value = 0
            return result^
        if block.terminator == "jump":
            incoming_values = []
            incoming_floats = []
            for argument_index in range(len(block.target_values)):
                var source_value = block.target_values[argument_index]
                var target_is_float = (
                    argument_index < len(function.blocks[block.target_block].operations)
                    and (
                        function.blocks[block.target_block].operations[argument_index].type_name == "F64"
                        or function.blocks[block.target_block].operations[argument_index].type_name == "F32"
                    )
                )
                if target_is_float:
                    incoming_floats.append(float_values[source_value])
                else:
                    incoming_values.append(values[source_value])
            for argument_index in range(len(block.target_values)):
                var source_value = block.target_values[argument_index]
                var target_is_float = (
                    function.blocks[block.target_block].operations[argument_index].type_name == "F64"
                )
                if target_is_float:
                    incoming_floats.append(float_values[source_value])
                else:
                    incoming_values.append(values[source_value])
            has_incoming_values = (
                len(incoming_values) > 0 or len(incoming_floats) > 0
            )
            block_index = block.target_block
        elif block.terminator == "branch":
            incoming_values = []
            incoming_floats = []
            has_incoming_values = False
            if values[block.condition] != 0:
                block_index = block.true_block
            else:
                block_index = block.false_block
        steps += 1

    kir_add_diagnostic(
        result.diagnostics,
        String("KIR1008"),
        SourceSpan(module.source.copy(), 0, 0),
        String("KIR execution exceeded its step limit"),
    )
    return result^


def execute_kir(module: KirModule) -> KirExecutionResult:
    var result = KirExecutionResult()
    if not module.is_valid():
        kir_add_diagnostic(
            result.diagnostics,
            String("KIR1003"),
            SourceSpan(module.source.copy(), 0, 0),
            String("cannot execute invalid KIR"),
        )
        return result^
    var entry_index = kir_function_index(module, module.entry_function)
    if entry_index < 0:
        kir_add_diagnostic(
            result.diagnostics,
            String("KIR1003"),
            SourceSpan(module.source.copy(), 0, 0),
            String("KIR entry function is missing"),
        )
        return result^
    var arguments: List[Int] = []
    var entry_floats: List[Float64] = []
    return execute_kir_function(module, entry_index, arguments^, entry_floats^, 0)


def execute_scalar_kir(module: KirModule) -> KirExecutionResult:
    return execute_kir(module)


def kir_parse_float(text: String) -> Float64:
    var whole = 0.0
    var fraction = 0.0
    var scale = 1.0
    var after_dot = False
    for index in range(text.byte_length()):
        var ch = text.unsafe_ptr()[unsafe_offset=index]
        if ch == 46:
            after_dot = True
        elif after_dot:
            fraction = fraction * 10.0 + Float64(ch - 48)
            scale *= 10.0
        else:
            whole = whole * 10.0 + Float64(ch - 48)
    return (whole + fraction / scale)


def kir_parse_canonical_int(text: String) -> Int:
    var value = 0
    var negative = False
    var start = 0
    if text.byte_length() > 0 and text[byte=0] == "-":
        negative = True
        start = 1
    for index in range(start, text.byte_length()):
        var digit = text.unsafe_ptr()[unsafe_offset=index] - 48
        value = value * 10 + Int(digit)
    if negative:
        return -value
    return value


def kir_canonical_field(line: String, prefix: String) -> String:
    if line.byte_length() < prefix.byte_length():
        return String("")
    if line[byte=0 : prefix.byte_length()] != prefix:
        return String("")
    return String(line[byte=prefix.byte_length() :])


def kir_module_from_canonical(text: String) -> KirModule:
    # Serialized-consumer path: rebuild the module from the deterministic
    # canonical serialization embedded in a verified envelope. Known-value
    # metadata is optimization hinting and is not part of the contract.
    var module = KirModule(SourceId(0), String(""))
    var current_function = -1
    var current_block = -1
    var lines = text.split("\n")
    for line_index in range(len(lines)):
        var line = String(lines[line_index])
        if line.startswith(String("source=")):
            var raw = kir_canonical_field(line, String("source="))
            module.source = SourceId(kir_parse_canonical_int(raw))
        elif line.startswith(String("entry=")):
            module.entry_function = kir_canonical_field(line, String("entry="))
        elif line.startswith(String("function=")):
            var rest = kir_canonical_field(line, String("function="))
            var name = String("")
            var parameter_count = 0
            var result_type = String("I32")
            var segments = rest.split(" ")
            if len(segments) > 0:
                name = String(segments[0])
            for segment_index in range(1, len(segments)):
                var segment = String(segments[segment_index])
                var equals = segment.find("=")
                if equals < 0:
                    continue
                var field = String(segment[byte=0:equals])
                var value_text = String(segment[byte=equals + 1 :])
                if field == String("params"):
                    parameter_count = kir_parse_canonical_int(value_text)
                elif field == String("result"):
                    result_type = value_text.copy()
            var function = KirFunction(
                name^,
                parameter_count,
                result_type^,
                SourceSpan(module.source.copy(), 0, 0),
            )
            module.functions.append(function^)
            current_function = len(module.functions) - 1
            current_block = -1
        elif line.startswith(String("block=")):
            var block_id = kir_parse_canonical_int(
                kir_canonical_field(line, String("block="))
            )
            var block = KirBlock(
                block_id,
                SourceSpan(module.source.copy(), 0, 0),
            )
            module.functions[current_function].blocks.append(block^)
            current_block = len(module.functions[current_function].blocks) - 1
        elif line.startswith(String("op=")):
            var body = kir_canonical_field(line, String("op="))
            var operation = KirOperation(
                String(""),
                0,
                -1,
                -1,
                String("I32"),
                String(""),
                String(""),
                False,
                SourceSpan(module.source.copy(), 0, 0),
            )
            var first_space = body.find(" ")
            if first_space < 0:
                operation.opcode = body^
            else:
                operation.opcode = String(body[byte=0:first_space])
                var fields = String(body[byte=first_space + 1 :])
                var segments = fields.split(" ")
                var segment_index = 0
                while segment_index < len(segments):
                    var segment = String(segments[segment_index])
                    var equals = segment.find("=")
                    if equals < 0:
                        continue
                    var field = String(segment[byte=0:equals])
                    var value_text = String(segment[byte=equals + 1 :])
                    # Bracketed types contain spaces ("[I32; 2]"); rejoin
                    # segments until the value's brackets balance.
                    if value_text.find("[") >= 0:
                        var open_count = 0
                        var close_count = 0
                        for char_index in range(value_text.byte_length()):
                            var ch = value_text.unsafe_ptr()[unsafe_offset=char_index]
                            if ch == 91:
                                open_count += 1
                            elif ch == 93:
                                close_count += 1
                        while open_count > close_count and segment_index + 1 < len(segments):
                            segment_index += 1
                            value_text += " " + String(segments[segment_index])
                            var merge_ch = String(segments[segment_index])
                            for char_index2 in range(merge_ch.byte_length()):
                                var ch2 = merge_ch.unsafe_ptr()[unsafe_offset=char_index2]
                                if ch2 == 91:
                                    open_count += 1
                                elif ch2 == 93:
                                    close_count += 1
                    if field == String("result"):
                        operation.result = kir_parse_canonical_int(value_text)
                    elif field == String("left"):
                        operation.left = kir_parse_canonical_int(value_text)
                    elif field == String("right"):
                        operation.right = kir_parse_canonical_int(value_text)
                    elif field == String("type"):
                        operation.type_name = value_text.copy()
                    elif field == String("literal"):
                        operation.literal = value_text.copy()
                    elif field == String("aux"):
                        operation.aux = kir_parse_canonical_int(value_text)
                    elif field == String("origin"):
                        var origin_parts = value_text.split(":")
                        if len(origin_parts) == 2:
                            operation.span = SourceSpan(
                                module.source.copy(),
                                kir_parse_canonical_int(String(origin_parts[0])),
                                kir_parse_canonical_int(String(origin_parts[1])),
                            )
                    segment_index += 1
            module.functions[current_function].blocks[current_block].operations.append(
                operation^
            )
        elif line.startswith(String("terminator=")):
            var rest = kir_canonical_field(line, String("terminator="))
            var segments = rest.split(" ")
            if len(segments) > 0:
                module.functions[current_function].blocks[current_block].terminator = (
                    String(segments[0])
                )
            for segment_index in range(1, len(segments)):
                var segment = String(segments[segment_index])
                var equals = segment.find("=")
                if equals < 0:
                    continue
                var field = String(segment[byte=0:equals])
                var value_text = String(segment[byte=equals + 1 :])
                if field == String("value"):
                    module.functions[current_function].blocks[current_block].return_value = (
                        kir_parse_canonical_int(value_text)
                    )
                elif field == String("condition"):
                    module.functions[current_function].blocks[current_block].condition = (
                        kir_parse_canonical_int(value_text)
                    )
                elif field == String("true"):
                    module.functions[current_function].blocks[current_block].true_block = (
                        kir_parse_canonical_int(value_text)
                    )
                elif field == String("false"):
                    module.functions[current_function].blocks[current_block].false_block = (
                        kir_parse_canonical_int(value_text)
                    )
                elif field == String("target"):
                    module.functions[current_function].blocks[current_block].target_block = (
                        kir_parse_canonical_int(value_text)
                    )
                elif field == String("argument") or field == String("arguments"):
                    var raw_values = value_text.split(",")
                    var values: List[String] = List[String]()
                    for raw_index in range(len(raw_values)):
                        values.append(String(raw_values[raw_index]))
                    for value_index in range(len(values)):
                        module.functions[current_function].blocks[current_block].target_values.append(
                            kir_parse_canonical_int(values[value_index])
                        )
    return module^
