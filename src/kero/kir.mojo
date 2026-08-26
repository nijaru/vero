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


def kir_cleanup_ownership_valid(
    function: KirFunction,
    dominators: List[List[Bool]],
    operation_blocks: List[Int],
) -> Bool:
    # Sound two-lattice cleanup analysis over the CFG.
    # may_dropped[b][k]  (union merge): handle k may be dropped on entry to b;
    #   uses of a possibly-dropped handle are rejected.
    # must_dropped[b][k] (intersection merge): handle k is definitely dropped
    #   on every path into b; returns require this for every handle.
    var alloc_count = 0
    var alloc_value_ids: List[Int] = []
    for block_index in range(len(function.blocks)):
        var block = function.blocks[block_index].copy()
        for operation_index in range(len(block.operations)):
            if block.operations[operation_index].opcode == "alloc":
                alloc_value_ids.append(
                    block.operations[operation_index].result
                )
                alloc_count += 1

    # Map each op's left operand (handle value id) to its alloc slot once.
    var block_count = len(function.blocks)
    var op_alloc_slot: List[List[Int]] = []
    for block_index in range(block_count):
        var slots_row: List[Int] = []
        var block = function.blocks[block_index].copy()
        for operation_index in range(len(block.operations)):
            var operation = block.operations[operation_index].copy()
            var slot = -1
            if (
                operation.opcode == "load"
                or operation.opcode == "store"
                or operation.opcode == "fload"
                or operation.opcode == "fstore"
                or operation.opcode == "len_load"
                or operation.opcode == "drop"
            ):
                var candidate = operation.left
                for slot_scan in range(alloc_count):
                    if alloc_value_ids[slot_scan] == candidate:
                        slot = slot_scan
                        break
            slots_row.append(slot)
        op_alloc_slot.append(slots_row^)

    def is_use(opcode: String) -> Bool:
        return (
            opcode == "load"
            or opcode == "store"
            or opcode == "fload"
            or opcode == "fstore"
            or opcode == "len_load"
            or opcode == "drop"
        )

    var may_dropped: List[List[Bool]] = []
    var must_dropped: List[List[Bool]] = []
    var block_known: List[Bool] = []
    for _ in range(block_count):
        var may_row: List[Bool] = []
        var must_row: List[Bool] = []
        for _ in range(alloc_count):
            may_row.append(False)
            must_row.append(True)
        may_dropped.append(may_row^)
        must_dropped.append(must_row^)
        block_known.append(False)

    # Entry block: nothing dropped on entry.
    if block_count > 0:
        block_known[0] = True

    var changed = True
    var rounds = 0
    while changed and rounds <= block_count * 2 + 2:
        changed = False
        rounds += 1
        for block_index in range(block_count):
            # Process the entry block and any block with a known predecessor.
            var schedulable = block_index == 0
            if not schedulable:
                for pred_scan in range(block_count):
                    if block_known[pred_scan]:
                        var pred_probe = function.blocks[pred_scan].copy()
                        var pred_reaches = (
                            pred_probe.terminator == "jump"
                            and pred_probe.target_block == block_index
                        ) or (
                            pred_probe.terminator == "branch"
                            and (
                                pred_probe.true_block == block_index
                                or pred_probe.false_block == block_index
                            )
                        )
                        if pred_reaches:
                            schedulable = True
                            break
            if not schedulable:
                continue
            var entry_may: List[Bool] = []
            var entry_must: List[Bool] = []
            var entry_initialized = block_index == 0
            for k in range(alloc_count):
                if block_index == 0:
                    entry_may.append(False)
                    entry_must.append(False)
                else:
                    entry_may.append(may_dropped[block_index][k])
                    entry_must.append(must_dropped[block_index][k])
            if block_index != 0:
                for pred_index in range(block_count):
                    if not block_known[pred_index]:
                        continue
                    var pred = function.blocks[pred_index].copy()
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
                    if not reaches:
                        continue
                    var pred_may_exit: List[Bool] = []
                    var pred_must_exit: List[Bool] = []
                    for k in range(alloc_count):
                        pred_may_exit.append(may_dropped[pred_index][k])
                        pred_must_exit.append(must_dropped[pred_index][k])
                    for operation_index in range(len(pred.operations)):
                        var slot = op_alloc_slot[pred_index][operation_index]
                        if slot >= 0 and pred.operations[operation_index].opcode == "drop":
                            pred_may_exit[slot] = True
                            pred_must_exit[slot] = True
                    for k in range(alloc_count):
                        if pred_may_exit[k]:
                            entry_may[k] = True
                        if not pred_must_exit[k]:
                            entry_must[k] = False
                    entry_initialized = True
            if not entry_initialized:
                continue

            # Walk the block's ops against its entry state.
            var seq_may: List[Bool] = []
            var seq_must: List[Bool] = []
            for k in range(alloc_count):
                seq_may.append(entry_may[k])
                seq_must.append(entry_must[k])
            var block = function.blocks[block_index].copy()
            var valid = True
            for operation_index in range(len(block.operations)):
                var operation = block.operations[operation_index].copy()
                var slot = op_alloc_slot[block_index][operation_index]
                if slot < 0:
                    continue
                if is_use(operation.opcode):
                    if seq_may[slot]:
                        valid = False
                if operation.opcode == "drop":
                    if seq_may[slot]:
                        valid = False
                    seq_may[slot] = True
                    seq_must[slot] = True
            if not valid:
                return False

            # Converge stored entry states.
            for k in range(alloc_count):
                if entry_may[k] != may_dropped[block_index][k]:
                    may_dropped[block_index][k] = entry_may[k]
                    changed = True
                if entry_must[k] != must_dropped[block_index][k]:
                    must_dropped[block_index][k] = entry_must[k]
                    changed = True
            if not block_known[block_index]:
                block_known[block_index] = True
                changed = True

    # Returns: every handle definitely dropped on exit.
    for block_index in range(block_count):
        var block = function.blocks[block_index].copy()
        if block.terminator != "return" or not block_known[block_index]:
            continue
        var exit_must: List[Bool] = []
        for k in range(alloc_count):
            exit_must.append(must_dropped[block_index][k])
        for operation_index in range(len(block.operations)):
            var slot = op_alloc_slot[block_index][operation_index]
            if slot >= 0 and block.operations[operation_index].opcode == "drop":
                exit_must[slot] = True
        for k in range(alloc_count):
            if not exit_must[k]:
                return False
    return True



def values_of_handle(function: KirFunction, operand: Int) -> Int:
    return operand


def computed_block(row: List[Bool], target: Int) -> Bool:
    return target < len(row) and row[target]


def computed_pred_state(
    may_dropped: List[List[Bool]],
    must_dropped: List[List[Bool]],
    pred_index: Int,
    alloc_count: Int,
) -> Bool:
    if pred_index >= len(may_dropped):
        return False
    var seen = False
    for k in range(alloc_count):
        if may_dropped[pred_index][k]:
            seen = True
        if not must_dropped[pred_index][k]:
            seen = True
    return seen or pred_index == 0 or True


def exit_state(state: List[Bool], block: KirBlock) -> List[Bool]:
    var result = state.copy()
    for operation_index in range(len(block.operations)):
        if block.operations[operation_index].opcode == "drop":
            result[operation_index] = True
    return result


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


def kir_span_base_value(function: KirFunction, value: Int) -> Int:
    var owner = kir_struct_owner_function(function, value)
    if owner.opcode == "span_view":
        return owner.left
    return -1


def kir_member_array_owner(
    function: KirFunction,
    value: Int,
) -> KirOperation:
    # Returns the member_load op when `value` aliases an array-typed
    # struct field, else an empty op.
    var owner = kir_struct_owner_function(function, value)
    if owner.opcode == "member_load" and kir_array_type_length(owner.type_name) >= 0:
        return owner^
    return KirOperation(String(""), -1, -1, -1, String(""), String(""), String(""), False, SourceSpan(SourceId(0), 0, 0))


def kir_span_base_is_field_view(
    function: KirFunction,
    span_base: Int,
    operation_ownership: List[String],
) -> Bool:
    # True when a span's base is a live array-typed struct field view;
    # such bases are never dropped because structs stay frame-local.
    if span_base < 0 or span_base >= len(operation_ownership):
        return False
    if operation_ownership[span_base] != "view":
        return False
    return kir_member_array_owner(function, span_base).opcode == "member_load"


def kir_span_typed_param(function: KirFunction, value: Int) -> Bool:
    # True when the value is a parameter declared as a Span view; such
    # spans have no defining span_view op inside the function body.
    var owner = kir_struct_owner_function(function, value)
    if owner.opcode != "param":
        return False
    return (
        kir_type_name_is_i32_span(owner.type_name)
        or kir_type_name_is_float_span(owner.type_name)
    )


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


def kir_is_result_label(text: String) -> Bool:
    # Result[...] with an I32-trailing error slot; payloads may be scalars
    # or integer-domain handles such as struct labels.
    var prefix = String("Result[")
    if text.byte_length() < prefix.byte_length() + 4:
        return False
    for index in range(prefix.byte_length()):
        if String(text[byte=index]) != String(prefix[byte=index]):
            return False
    if String(text[byte=text.byte_length() - 1]) != "]":
        return False
    var comma = -1
    for index in range(prefix.byte_length(), text.byte_length()):
        if String(text[byte=index]) == ",":
            comma = index
            break
    if comma < 0:
        return False
    var error_text = String(text[byte=comma + 1 : text.byte_length() - 1])
    # Trim one leading space from the error slot spelling.
    if error_text.byte_length() > 0 and String(error_text[byte=0]) == " ":
        var trimmed = String("")
        for index in range(1, error_text.byte_length()):
            trimmed += String(error_text[byte=index : index + 1])
        error_text = trimmed^
    return error_text == "I32"


def kir_result_payload_type(text: String) -> String:
    # Result[X, I32] -> X; "" when the label is not a well-formed result.
    if not kir_is_result_label(text):
        return String("")
    var comma = -1
    for index in range(7, text.byte_length()):
        if String(text[byte=index]) == ",":
            comma = index
            break
    if comma < 7:
        return String("")
    return String(text[byte=7 : comma])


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


def kir_type_name_is_i32_span(text: String) -> Bool:
    return text == "Span[I32]"


def kir_array_type_length(text: String) -> Int:
    # [T; N] -> N when the label is well-formed, else -1.
    if not kir_type_name_is_i32_array(text):
        if not kir_type_name_is_float_array(text):
            return -1
    var semicolon = -1
    for index in range(text.byte_length()):
        if String(text[byte=index]) == ";":
            semicolon = index
            break
    if semicolon < 0:
        return -1
    var length_text = String("")
    for index in range(semicolon + 1, text.byte_length() - 1):
        length_text += String(text[byte=index : index + 1])
    if length_text.byte_length() == 0:
        return -1
    if length_text[byte=0] == " ":
        var source = length_text.copy()
        length_text = String(source[byte=1 :])
    if not kir_integer_literal_is_valid(length_text):
        return -1
    return kir_parse_integer(length_text)


def kir_type_name_is_float_span(text: String) -> Bool:
    return text == "Span[F64]" or text == "Span[F32]"


def kir_type_name_is_span(text: String) -> Bool:
    return kir_type_name_is_i32_span(text) or kir_type_name_is_float_span(text)


def kir_type_name_is_int_list(text: String) -> Bool:
    return text == "List[I32]"


def kir_type_name_is_float_list(text: String) -> Bool:
    return text == "List[F64]" or text == "List[F32]"


def kir_type_name_is_list(text: String) -> Bool:
    return kir_type_name_is_int_list(text) or kir_type_name_is_float_list(text)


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
        # Struct labels declared anywhere in the module: legal parameter
        # and receiver types ride the integer domain as handles. Field
        # counts come from the widest construction site per label.
        var struct_labels: List[String] = []
        var struct_label_fields: List[Int] = []
        for label_function_index in range(len(self.functions)):
            for label_block_index in range(len(self.functions[label_function_index].blocks)):
                for label_operation_index in range(
                    len(
                        self.functions[label_function_index].blocks[
                            label_block_index
                        ].operations
                    )
                ):
                    var label_op = (
                        self.functions[label_function_index].blocks[
                            label_block_index
                        ].operations[label_operation_index].copy()
                    )
                    if label_op.opcode != "struct_new":
                        continue
                    var label_slot = -1
                    for label_index in range(len(struct_labels)):
                        if struct_labels[label_index] == label_op.literal:
                            label_slot = label_index
                    if label_slot < 0:
                        struct_labels.append(label_op.literal.copy())
                        struct_label_fields.append(label_op.right)
                    elif struct_label_fields[label_slot] < label_op.right:
                        struct_label_fields[label_slot] = label_op.right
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
                        var load_is_array = (
                            operation.left >= 0
                            and operation.left < operation_count
                            and kir_type_name_is_i32_array(operation_types[operation.left])
                        )
                        load_is_span = (
                            operation.left >= 0
                            and operation.left < operation_count
                            and kir_type_name_is_i32_span(operation_types[operation.left])
                        )
                        var load_is_list = (
                            operation.left >= 0
                            and operation.left < operation_count
                            and kir_type_name_is_int_list(operation_types[operation.left])
                        )
                        var load_field_view = kir_member_array_owner(
                            function,
                            operation.left,
                        )
                        var load_base = kir_span_base_value(function, operation.left)
                        if (
                            operation.left < 0
                            or operation.left >= operation_count
                            or not dominators[block_index][operation_blocks[operation.left]]
                            or operation.right != -1
                            or operation.type_name != "I32"
                            or (
                                not load_is_array
                                and not load_is_span
                                and not load_is_list
                                and load_field_view.opcode != "member_load"
                            )
                            or (
                                load_is_array
                                and operation_ownership[operation.left] != "live"
                                and kir_member_array_owner(
                                    function,
                                    operation.left,
                                ).opcode != "member_load"
                            )
                            or (
                                load_is_span
                                and (
                                    load_base < 0
                                    or load_base >= operation_count
                                    or operation_ownership[load_base] != "live"
                                )
                            )
                        ):
                            print("INVALID line 615")
                            return False
                        if load_field_view.opcode == "member_load":
                            operation_length = kir_array_type_length(load_field_view.type_name)
                        elif load_is_list:
                            # List lengths are dynamic; the executor bounds-checks.
                            operation_length = KIR_MAX_COLLECTION_ELEMENTS
                        else:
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
                        var store_is_array = (
                            operation.left >= 0
                            and operation.left < operation_count
                            and kir_type_name_is_i32_array(operation_types[operation.left])
                        )
                        store_is_span = (
                            operation.left >= 0
                            and operation.left < operation_count
                            and kir_type_name_is_i32_span(operation_types[operation.left])
                        )
                        var store_is_list = (
                            operation.left >= 0
                            and operation.left < operation_count
                            and kir_type_name_is_int_list(operation_types[operation.left])
                        )
                        var store_field_view = kir_member_array_owner(
                            function,
                            operation.left,
                        )
                        var store_base = kir_span_base_value(function, operation.left)
                        if (
                            operation.left < 0
                            or operation.left >= operation_count
                            or not dominators[block_index][operation_blocks[operation.left]]
                            or operation.right < 0
                            or operation.right >= operation_count
                            or not dominators[block_index][operation_blocks[operation.right]]
                            or operation.type_name != "Unit"
                            or (
                                not store_is_array
                                and not store_is_span
                                and not store_is_list
                                and store_field_view.opcode != "member_load"
                            )
                            or operation_types[operation.right] != "I32"
                            or (
                                store_is_array
                                and operation_ownership[operation.left] != "live"
                                and kir_member_array_owner(
                                    function,
                                    operation.left,
                                ).opcode != "member_load"
                            )
                            or (
                                store_is_span
                                and not kir_span_typed_param(
                                    function,
                                    operation.left,
                                )
                                and (
                                    store_base < 0
                                    or store_base >= operation_count
                                    or (
                                        operation_ownership[store_base] != "live"
                                        and not kir_span_base_is_field_view(
                                            function,
                                            store_base,
                                            operation_ownership,
                                        )
                                    )
                                )
                            )
                        ):
                            print("INVALID line 646")
                            return False
                        if store_field_view.opcode == "member_load":
                            operation_length = kir_array_type_length(store_field_view.type_name)
                        elif store_is_list:
                            # List lengths are dynamic; the executor bounds-checks.
                            operation_length = KIR_MAX_COLLECTION_ELEMENTS
                        else:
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
                    elif operation.opcode == "span_view":
                        var span_base = operation.left
                        var span_base_type = String("")
                        if span_base >= 0 and span_base < operation_count:
                            span_base_type = operation_types[span_base].copy()
                        var span_is_int = kir_type_name_is_i32_span(operation.type_name)
                        var span_is_float = kir_type_name_is_float_span(operation.type_name)
                        var span_base_is_int = kir_type_name_is_i32_array(span_base_type)
                        var span_base_is_float = kir_type_name_is_float_array(span_base_type)
                        if (
                            span_base < 0
                            or span_base >= operation_count
                            or not dominators[block_index][operation_blocks[span_base]]
                            or operation.right != -1
                            or operation.aux != -1
                            or operation.literal.byte_length() != 0
                            or (not span_is_int and not span_is_float)
                            or (span_is_int and not span_base_is_int)
                            or (span_is_float and not span_base_is_float)
                            or (
                                operation_ownership[span_base] != "live"
                                and not kir_span_base_is_field_view(
                                    function,
                                    span_base,
                                    operation_ownership,
                                )
                            )
                        ):
                            print("INVALID span_view")
                            return False
                        operation_length = operation_lengths[span_base]
                        operation_ownership_state = String("view")
                    elif operation.opcode == "list_new":
                        var list_is_int = kir_type_name_is_int_list(
                            operation.type_name,
                        )
                        var list_is_float = kir_type_name_is_float_list(
                            operation.type_name,
                        )
                        if (
                            operation.left != -1
                            or operation.right != -1
                            or operation.aux != -1
                            or operation.literal.byte_length() != 0
                            or (not list_is_int and not list_is_float)
                        ):
                            print("INVALID line 705")
                            return False
                        has_collection = True
                    elif operation.opcode == "list_push":
                        var push_list_is_int = (
                            operation.left >= 0
                            and operation.left < operation_count
                            and kir_type_name_is_int_list(
                                operation_types[operation.left],
                            )
                        )
                        var push_list_is_float = (
                            operation.left >= 0
                            and operation.left < operation_count
                            and kir_type_name_is_float_list(
                                operation_types[operation.left],
                            )
                        )
                        if (
                            operation.left < 0
                            or operation.left >= operation_count
                            or not dominators[block_index][operation_blocks[operation.left]]
                            or operation.right < 0
                            or operation.right >= operation_count
                            or not dominators[block_index][operation_blocks[operation.right]]
                            or operation.aux != -1
                            or operation.type_name != "Unit"
                            or (
                                push_list_is_int
                                and (
                                    operation.literal != "i"
                                    or operation_types[operation.right] != "I32"
                                )
                            )
                            or (
                                push_list_is_float
                                and (
                                    operation.literal == "f"
                                    and operation_types[operation.right] != "F32"
                                    and operation_types[operation.right] != "F64"
                                )
                            )
                            or (not push_list_is_int and not push_list_is_float)
                        ):
                            print("INVALID line 709")
                            return False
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
                    elif (
                        operation.opcode == "result_ok"
                        or operation.opcode == "result_err"
                    ):
                        var result_payload = kir_result_payload_type(
                            operation.type_name,
                        )
                        # Ok carries the payload; Err carries the I32 tag.
                        var ok_operand_matches = (
                            operation_types[operation.left] == result_payload
                        ) or (
                            operation.opcode == "result_ok"
                            and kir_struct_owner_function(
                                function,
                                operation.left,
                            ).opcode
                            == "struct_new"
                            and kir_struct_owner_function(
                                function,
                                operation.left,
                            ).literal
                            == result_payload
                        )
                        if (
                            operation.left < 0
                            or operation.left >= operation_count
                            or not dominators[block_index][operation_blocks[operation.left]]
                            or operation.right != -1
                            or result_payload.byte_length() == 0
                            or (
                                operation.opcode == "result_ok"
                                and not ok_operand_matches
                            )
                            or (
                                operation.opcode == "result_err"
                                and operation_types[operation.left] != "I32"
                            )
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
                            or not kir_is_result_label(operation_types[operation.left])
                        ):
                            print("INVALID line 704")
                            return False
                    elif operation.opcode == "result_value" or operation.opcode == "result_error":
                        var unwrap_payload = kir_result_payload_type(
                            operation_types[operation.left],
                        )
                        if (
                            operation.left < 0
                            or operation.left >= operation_count
                            or not dominators[block_index][operation_blocks[operation.left]]
                            or operation.right != -1
                            or unwrap_payload.byte_length() == 0
                            or (
                                operation.opcode == "result_error"
                                and operation.type_name != "I32"
                            )
                            or (
                                operation.opcode == "result_value"
                                and operation.type_name != unwrap_payload
                            )
                        ):
                            print("INVALID line 714")
                            return False
                    elif operation.opcode == "param":
                        var parameter_index = kir_parse_integer(operation.literal)
                        var parameter_is_struct = False
                        for label_index in range(len(struct_labels)):
                            if struct_labels[label_index] == operation.type_name:
                                parameter_is_struct = True
                        var parameter_is_span = (
                            kir_type_name_is_i32_span(operation.type_name)
                            or kir_type_name_is_float_span(operation.type_name)
                        )
                        var parameter_is_list = kir_type_name_is_list(
                            operation.type_name,
                        )
                        if (
                            operation.left != -1
                            or operation.right != -1
                            or parameter_index < 0
                            or parameter_index >= function.parameter_count
                            or (
                                operation.type_name != "I32"
                                and operation.type_name != "F32"
                                and operation.type_name != "F64"
                                and not parameter_is_struct
                                and not parameter_is_span
                                and not parameter_is_list
                            )
                        ):
                            return False
                    elif operation.opcode == "block_arg":
                        block_argument_count += 1
                        var block_arg_is_struct = False
                        for label_index in range(len(struct_labels)):
                            if struct_labels[label_index] == operation.type_name:
                                block_arg_is_struct = True
                        var block_arg_is_result = kir_is_result_label(
                            operation.type_name,
                        )
                        if (
                            block_index == 0
                            or operation_index != block_argument_count - 1
                            or operation.left != -1
                            or operation.right != -1
                            or operation.literal != String(block_argument_count - 1)
                            or (
                                operation.type_name != "I32"
                                and operation.type_name != "F32"
                                and operation.type_name != "F64"
                                and not block_arg_is_struct
                                and not block_arg_is_result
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
                        if operation.literal == "i":
                            var argument_label_op = kir_struct_owner_function(
                                function,
                                operation.left,
                            )
                            var argument_label = String("")
                            if argument_label_op.opcode == "struct_new":
                                argument_label = argument_label_op.literal.copy()
                            elif argument_label_op.opcode == "param":
                                argument_label = argument_label_op.type_name.copy()
                            elif (
                                argument_label_op.opcode == "call"
                                or argument_label_op.opcode == "block_arg"
                                or argument_label_op.opcode == "result_value"
                            ):
                                argument_label = argument_label_op.type_name.copy()
                            var argument_is_struct = False
                            for label_index in range(len(struct_labels)):
                                if struct_labels[label_index] == argument_label:
                                    argument_is_struct = True
                            var argument_type = operation_types[operation.left].copy()
                            var argument_is_span = (
                                kir_type_name_is_i32_span(argument_type)
                                or kir_type_name_is_float_span(argument_type)
                            )
                            var argument_is_list = kir_type_name_is_list(
                                argument_type,
                            )
                            if (
                                argument_type != "I32"
                                and not argument_is_struct
                                and not argument_is_span
                                and not argument_is_list
                            ):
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
                        or operation.opcode == "fcmp_eq"
                        or operation.opcode == "fcmp_ne"
                    ):
                        if (
                            operation.left < 0
                            or operation.left >= operation_count
                            or operation.right < 0
                            or operation.right >= operation_count
                            or not dominators[block_index][operation_blocks[operation.left]]
                            or not dominators[block_index][operation_blocks[operation.right]]
                            or operation.type_name != "Bool"
                            or (
                                operation_types[operation.left] != "F32"
                                and operation_types[operation.left] != "F64"
                            )
                            or operation_types[operation.right] != operation_types[operation.left]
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
                        var load_field_is_array = (
                            kir_array_type_length(operation.type_name) >= 0
                        )
                        var load_field_is_list = kir_type_name_is_list(
                            operation.type_name,
                        )
                        if (
                            operation.left < 0
                            or not dominators[block_index][operation_blocks[operation.left]]
                            or operation.right != -1
                            or (
                                not load_field_is_array
                                and not load_field_is_list
                                and operation.type_name != "I32"
                                and operation.type_name != "F32"
                                and operation.type_name != "F64"
                            )
                            or operation.aux != -1
                        ):
                            print("INVALID line 823")
                            return False
                        if load_field_is_array:
                            operation_ownership_state = String("view")
                            operation_length = kir_array_type_length(
                                operation.type_name
                            )
                        var load_owner = kir_struct_owner_function(function, operation.left)
                        var load_owner_valid = load_owner.opcode == "struct_new"
                        var load_field_bound = 0
                        if load_owner.opcode == "struct_new":
                            load_field_bound = load_owner.right
                        elif load_owner.opcode == "param":
                            for label_index in range(len(struct_labels)):
                                if struct_labels[label_index] == load_owner.type_name:
                                    load_owner_valid = True
                                    load_field_bound = struct_label_fields[label_index]
                        elif load_owner.opcode == "block_arg":
                            for label_index in range(len(struct_labels)):
                                if struct_labels[label_index] == load_owner.type_name:
                                    load_owner_valid = True
                                    load_field_bound = struct_label_fields[label_index]
                        elif load_owner.opcode == "call":
                            for label_index in range(len(struct_labels)):
                                if struct_labels[label_index] == load_owner.type_name:
                                    load_owner_valid = True
                                    load_field_bound = struct_label_fields[label_index]
                        if (
                            not load_owner_valid
                            or kir_parse_integer(operation.literal) >= load_field_bound
                            or kir_parse_integer(operation.literal) < 0
                        ):
                            print("INVALID line 830")
                            return False
                    elif operation.opcode == "fload":
                        var fload_is_array = (
                            operation.left >= 0
                            and operation.left < operation_count
                            and kir_type_name_is_float_array(operation_types[operation.left])
                        )
                        fload_is_span = (
                            operation.left >= 0
                            and operation.left < operation_count
                            and kir_type_name_is_float_span(operation_types[operation.left])
                        )
                        var fload_is_list = (
                            operation.left >= 0
                            and operation.left < operation_count
                            and kir_type_name_is_float_list(operation_types[operation.left])
                        )
                        var fload_field_view = kir_member_array_owner(
                            function,
                            operation.left,
                        )
                        var fload_base = kir_span_base_value(function, operation.left)
                        if (
                            operation.left < 0
                            or operation.left >= operation_count
                            or not dominators[block_index][operation_blocks[operation.left]]
                            or operation.right != -1
                            or (
                                operation.type_name != "F64"
                                and operation.type_name != "F32"
                            )
                            or (
                                not fload_is_array
                                and not fload_is_span
                                and not fload_is_list
                                and (
                                    fload_field_view.opcode != "member_load"
                                    or operation.type_name
                                        != kir_array_element_type(
                                            fload_field_view.type_name
                                        )
                                )
                            )
                            or (
                                fload_is_array
                                and operation_ownership[operation.left] != "live"
                                and kir_member_array_owner(
                                    function,
                                    operation.left,
                                ).opcode != "member_load"
                            )
                            or (
                                fload_is_span
                                and not kir_span_typed_param(
                                    function,
                                    operation.left,
                                )
                                and (
                                    fload_base < 0
                                    or fload_base >= operation_count
                                    or (
                                        operation_ownership[fload_base] != "live"
                                        and not kir_span_base_is_field_view(
                                            function,
                                            fload_base,
                                            operation_ownership,
                                        )
                                    )
                                )
                            )
                        ):
                            print("INVALID line 844")
                            return False
                        if fload_field_view.opcode == "member_load":
                            operation_length = kir_array_type_length(fload_field_view.type_name)
                        elif fload_is_list:
                            # List lengths are dynamic; the executor bounds-checks.
                            operation_length = KIR_MAX_COLLECTION_ELEMENTS
                        else:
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
                        var fstore_is_array = (
                            operation.left >= 0
                            and operation.left < operation_count
                            and kir_type_name_is_float_array(operation_types[operation.left])
                        )
                        fstore_is_span = (
                            operation.left >= 0
                            and operation.left < operation_count
                            and kir_type_name_is_float_span(operation_types[operation.left])
                        )
                        var fstore_is_list = (
                            operation.left >= 0
                            and operation.left < operation_count
                            and kir_type_name_is_float_list(operation_types[operation.left])
                        )
                        var fstore_field_view = kir_member_array_owner(
                            function,
                            operation.left,
                        )
                        var fstore_base = kir_span_base_value(function, operation.left)
                        if (
                            operation.left < 0
                            or operation.left >= operation_count
                            or not dominators[block_index][operation_blocks[operation.left]]
                            or operation.right < 0
                            or operation.right >= operation_count
                            or not dominators[block_index][operation_blocks[operation.right]]
                            or operation.type_name != "Unit"
                            or (
                                not fstore_is_array
                                and not fstore_is_span
                                and not fstore_is_list
                                and (
                                    fstore_field_view.opcode != "member_load"
                                    or operation.type_name
                                        != kir_array_element_type(
                                            fstore_field_view.type_name
                                        )
                                )
                            )
                            or (
                                operation_types[operation.right] != "F64"
                                and operation_types[operation.right] != "F32"
                            )
                            or (
                                fstore_is_array
                                and operation_ownership[operation.left] != "live"
                                and kir_member_array_owner(
                                    function,
                                    operation.left,
                                ).opcode != "member_load"
                            )
                            or (
                                fstore_is_span
                                and not kir_span_typed_param(
                                    function,
                                    operation.left,
                                )
                                and (
                                    fstore_base < 0
                                    or fstore_base >= operation_count
                                    or (
                                        operation_ownership[fstore_base] != "live"
                                        and not kir_span_base_is_field_view(
                                            function,
                                            fstore_base,
                                            operation_ownership,
                                        )
                                    )
                                )
                            )
                        ):
                            print("INVALID line 877")
                            return False
                        if fstore_field_view.opcode == "member_load":
                            operation_length = kir_array_type_length(fstore_field_view.type_name)
                        elif fstore_is_list:
                            # List lengths are dynamic; the executor bounds-checks.
                            operation_length = KIR_MAX_COLLECTION_ELEMENTS
                        else:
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
                        var len_is_array = (
                            operation.left >= 0
                            and operation.left < operation_count
                            and (
                                kir_type_name_is_i32_array(operation_types[operation.left])
                                or kir_type_name_is_float_array(operation_types[operation.left])
                            )
                        )
                        var len_is_span = (
                            operation.left >= 0
                            and operation.left < operation_count
                            and kir_type_name_is_span(operation_types[operation.left])
                        )
                        var len_is_list = (
                            operation.left >= 0
                            and operation.left < operation_count
                            and kir_type_name_is_list(operation_types[operation.left])
                        )
                        var len_field_view = kir_member_array_owner(
                            function,
                            operation.left,
                        )
                        var len_base = kir_span_base_value(function, operation.left)
                        if (
                            operation.left < 0
                            or operation.left >= operation_count
                            or not dominators[block_index][operation_blocks[operation.left]]
                            or operation.right != -1
                            or operation.aux != -1
                            or operation.literal.byte_length() != 0
                            or operation.type_name != "I32"
                            or (
                                not len_is_array
                                and not len_is_span
                                and not len_is_list
                                and len_field_view.opcode != "member_load"
                            )
                            or (
                                len_is_array
                                and operation_ownership[operation.left] != "live"
                                and kir_member_array_owner(
                                    function,
                                    operation.left,
                                ).opcode != "member_load"
                            )
                            or (
                                len_is_span
                                and not kir_span_typed_param(
                                    function,
                                    operation.left,
                                )
                                and (
                                    len_base < 0
                                    or len_base >= operation_count
                                    or (
                                        operation_ownership[len_base] != "live"
                                        and not kir_span_base_is_field_view(
                                            function,
                                            len_base,
                                            operation_ownership,
                                        )
                                    )
                                )
                            )
                        ):
                            return False
                        has_collection = True
                    elif operation.opcode == "member_store":
                        var member_value_is_array = (
                            operation.right >= 0
                            and operation.right < operation_count
                            and (
                                kir_type_name_is_i32_array(operation_types[operation.right])
                                or kir_type_name_is_float_array(operation_types[operation.right])
                            )
                        )
                        var member_value_is_list = (
                            operation.right >= 0
                            and operation.right < operation_count
                            and kir_type_name_is_list(operation_types[operation.right])
                        )
                        if (
                            operation.left < 0
                            or not dominators[block_index][operation_blocks[operation.left]]
                            or operation.right < 0
                            or operation.right >= operation_count
                            or not dominators[block_index][operation_blocks[operation.right]]
                            or operation.type_name != "Unit"
                            or (
                                not member_value_is_array
                                and not member_value_is_list
                                and (
                                    (
                                        operation.aux == -1
                                        and operation_types[operation.right] != "I32"
                                    )
                                    or (
                                        operation.aux >= 0
                                        and operation_types[operation.right] != "F32"
                                        and operation_types[operation.right] != "F64"
                                    )
                                )
                            )
                        ):
                            print("INVALID line 918")
                            return False
                        var store_owner = kir_struct_owner_function(function, operation.left)
                        var store_owner_valid = store_owner.opcode == "struct_new"
                        var store_field_bound = 0
                        if store_owner.opcode == "struct_new":
                            store_field_bound = store_owner.right
                        elif store_owner.opcode == "param":
                            for label_index in range(len(struct_labels)):
                                if struct_labels[label_index] == store_owner.type_name:
                                    store_owner_valid = True
                                    store_field_bound = struct_label_fields[label_index]
                        elif store_owner.opcode == "block_arg":
                            for label_index in range(len(struct_labels)):
                                if struct_labels[label_index] == store_owner.type_name:
                                    store_owner_valid = True
                                    store_field_bound = struct_label_fields[label_index]
                        elif store_owner.opcode == "call":
                            for label_index in range(len(struct_labels)):
                                if struct_labels[label_index] == store_owner.type_name:
                                    store_owner_valid = True
                                    store_field_bound = struct_label_fields[label_index]
                        if (
                            not store_owner_valid
                            or kir_parse_integer(operation.literal) >= store_field_bound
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
                        or operation.opcode == "cmp_ne"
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
                            or operation.opcode == "cmp_ne"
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
                    var return_matches = (
                        operation_types[block.return_value] == function.result_type
                    )
                    if not return_matches:
                        # Struct expressions are typed by their label in the
                        # source; the defining struct_new op carries it.
                        var return_def = kir_struct_owner_function(
                            function,
                            block.return_value,
                        )
                        if (
                            return_def.opcode == "struct_new"
                            and return_def.literal == function.result_type
                        ):
                            return_matches = True
                    if (
                        block.return_value < 0
                        or block.return_value >= operation_count
                        or not dominators[block_index][operation_blocks[block.return_value]]
                        or not return_matches
                    ):
                        print("INVALID line 986 fn=" + function.name + " res=" + function.result_type + " rv=" + String(block.return_value) + " ocount=" + String(operation_count) + " optype=" + operation_types[block.return_value])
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
            # Param ops must enumerate per-kind ordinals consistently.
            var expected_int_ordinal = 0
            var expected_float_ordinal = 0
            var seen_param_ops = 0
            for pb_index in range(len(function.blocks)):
                for po_index in range(len(function.blocks[pb_index].operations)):
                    var p_op = function.blocks[pb_index].operations[po_index].copy()
                    if p_op.opcode != "param":
                        continue
                    seen_param_ops += 1
                    var p_literal = kir_parse_integer(p_op.literal)
                    if p_op.type_name == "F64" or p_op.type_name == "F32":
                        if p_literal != expected_float_ordinal:
                            return False
                        expected_float_ordinal += 1
                    else:
                        if p_literal != expected_int_ordinal:
                            return False
                        expected_int_ordinal += 1
            if seen_param_ops != function.parameter_count:
                return False

            if has_collection:
                if len(function.blocks) == 1:
                    for operation_index in range(len(operation_ownership)):
                        if operation_ownership[operation_index] == "live":
                            print("INVALID line 1074")
                            return False
                elif not kir_cleanup_ownership_valid(
                    function,
                    dominators,
                    operation_blocks,
                ):
                    return False
            var result_label_known = (
                function.result_type == "I32"
                or function.result_type == "F32"
                or function.result_type == "F64"
                or kir_is_result_type(function.result_type)
                or kir_is_result_label(function.result_type)
            )
            if not result_label_known:
                for label_index in range(len(struct_labels)):
                    if struct_labels[label_index] == function.result_type:
                        result_label_known = True
            if not result_label_known:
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


struct KirHeap(Movable):
    # Execution-wide storage shared across call frames: collection and
    # struct handles stay valid when a receiver crosses a call boundary.
    var handle_kinds: List[String]
    var handle_slots: List[Int]
    var handle_bases: List[Int]
    var handle_offsets: List[Int]
    var handle_lengths: List[Int]
    var handle_dropped: List[Bool]
    var list_storage: List[List[Int]]
    var list_live: List[Bool]
    var float_list_storage: List[List[Float64]]
    var struct_storage: List[List[Int]]
    var struct_float_storage: List[List[Float64]]
    var struct_array_int_storage: List[List[List[Int]]]
    var struct_array_float_storage: List[List[List[Float64]]]

    def __init__(out self):
        self.handle_kinds = []
        self.handle_slots = []
        self.handle_bases = []
        self.handle_offsets = []
        self.handle_lengths = []
        self.handle_dropped = []
        self.list_storage = []
        self.list_live = []
        self.float_list_storage = []
        self.struct_storage = []
        self.struct_float_storage = []
        self.struct_array_int_storage = []
        self.struct_array_float_storage = []


def kir_normalize_block_order(var function: KirFunction) -> KirFunction:
    # Operation ids are dense across a function; reordering blocks by their
    # first operation id keeps the canonical layout contiguous even when a
    # nested construct emits its latch after inner blocks exist.
    var count = len(function.blocks)
    if count <= 1:
        return function^
    var keys: List[Int] = []
    var order: List[Int] = []
    for block_index in range(count):
        keys.append(KIR_MAX_COLLECTION_ELEMENTS * KIR_MAX_COLLECTION_ELEMENTS)
        order.append(block_index)
    for block_index in range(count):
        var block = function.blocks[block_index].copy()
        if len(block.operations) > 0:
            keys[block_index] = block.operations[0].result
    for scan_index in range(1, count):
        var probe = order[scan_index]
        var probe_key = keys[probe]
        var place = scan_index - 1
        while place >= 0 and keys[order[place]] > probe_key:
            order[place + 1] = order[place]
            place -= 1
        order[place + 1] = probe
    var remap: List[Int] = []
    for new_index in range(count):
        remap.append(-1)
    for new_index in range(count):
        remap[order[new_index]] = new_index
    var normalized_blocks: List[KirBlock] = []
    for new_index in range(count):
        var source_index = order[new_index]
        var moved = function.blocks[source_index].copy()
        moved.id = new_index
        if moved.terminator == "jump":
            moved.target_block = remap[moved.target_block]
        elif moved.terminator == "branch":
            moved.true_block = remap[moved.true_block]
            moved.false_block = remap[moved.false_block]
        normalized_blocks.append(moved^)
    var normalized = function.copy()
    normalized.blocks = normalized_blocks^
    return normalized.copy()


def execute_kir_function(
    module: KirModule,
    function_index: Int,
    arguments: List[Int],
    float_arguments: List[Float64],
    depth: Int,
    mut heap: KirHeap,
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
    var float_values: List[Float64] = []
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
                    heap.float_list_storage.append(fslots^)
                    heap.handle_kinds.append(String("float-array"))
                    heap.handle_slots.append(len(heap.float_list_storage) - 1)
                    heap.handle_bases.append(-1)
                    heap.handle_offsets.append(0)
                    heap.handle_lengths.append(kir_parse_integer(operation.literal))
                    heap.handle_dropped.append(False)
                    computed = len(heap.handle_kinds) - 1
                else:
                    var length = kir_parse_integer(operation.literal)
                    var elements: List[Int] = []
                    for _ in range(length):
                        elements.append(0)
                    heap.list_storage.append(elements^)
                    heap.list_live.append(True)
                    heap.handle_kinds.append(String("int-array"))
                    heap.handle_slots.append(len(heap.list_storage) - 1)
                    heap.handle_bases.append(-1)
                    heap.handle_offsets.append(0)
                    heap.handle_lengths.append(length)
                    heap.handle_dropped.append(False)
                    computed = len(heap.handle_kinds) - 1
            elif operation.opcode == "span_view":
                var base_handle = values[operation.left]
                var base_kind = String("")
                if base_handle >= 0 and base_handle < len(heap.handle_kinds):
                    base_kind = heap.handle_kinds[base_handle].copy()
                var base_is_int = (
                    operation.type_name == "Span[I32]"
                    and (base_kind == "int-array" or base_kind == "struct-int-field")
                )
                var base_is_float = (
                    (operation.type_name == "Span[F32]" or operation.type_name == "Span[F64]")
                    and (base_kind == "float-array" or base_kind == "struct-float-field")
                )
                if (
                    (not base_is_int and not base_is_float)
                    or heap.handle_dropped[base_handle]
                ):
                    kir_add_diagnostic(
                        result.diagnostics,
                        String("KIR1014"),
                        operation.span.copy(),
                        String("KIR Span view owner is invalid or dropped"),
                    )
                    return result^
                if base_is_int:
                    heap.handle_kinds.append(String("int-view"))
                else:
                    heap.handle_kinds.append(String("float-view"))
                heap.handle_slots.append(-1)
                heap.handle_bases.append(base_handle)
                heap.handle_offsets.append(0)
                heap.handle_lengths.append(heap.handle_lengths[base_handle])
                heap.handle_dropped.append(False)
                computed = len(heap.handle_kinds) - 1
            elif operation.opcode == "list_new":
                if operation.type_name == "List[I32]":
                    var list_elements: List[Int] = []
                    heap.list_storage.append(list_elements^)
                    heap.handle_kinds.append(String("int-list"))
                    heap.handle_slots.append(len(heap.list_storage) - 1)
                else:
                    var float_list_elements: List[Float64] = []
                    heap.float_list_storage.append(float_list_elements^)
                    heap.handle_kinds.append(String("float-list"))
                    heap.handle_slots.append(len(heap.float_list_storage) - 1)
                heap.handle_bases.append(-1)
                heap.handle_offsets.append(0)
                heap.handle_lengths.append(0)
                heap.handle_dropped.append(False)
                computed = len(heap.handle_kinds) - 1
            elif operation.opcode == "list_push":
                var push_handle = values[operation.left]
                if (
                    push_handle < 0
                    or push_handle >= len(heap.handle_kinds)
                    or heap.handle_dropped[push_handle]
                    or (
                        heap.handle_kinds[push_handle] != "int-list"
                        and heap.handle_kinds[push_handle] != "float-list"
                    )
                ):
                    kir_add_diagnostic(
                        result.diagnostics,
                        String("KIR1014"),
                        operation.span.copy(),
                        String("KIR list push target is invalid or dropped"),
                    )
                    return result^
                if heap.handle_kinds[push_handle] == "int-list":
                    heap.list_storage[heap.handle_slots[push_handle]].append(
                        values[operation.right],
                    )
                else:
                    heap.float_list_storage[heap.handle_slots[push_handle]].append(
                        float_values[operation.right],
                    )
                heap.handle_lengths[push_handle] += 1
                computed = 0
            elif operation.opcode == "load":
                var handle = values[operation.left]
                var index = (
                    values[operation.aux] if operation.aux >= 0
                    else kir_parse_integer(operation.literal)
                )
                if (
                    handle < 0
                    or handle >= len(heap.handle_kinds)
                    or (
                        heap.handle_kinds[handle] != "int-array"
                        and heap.handle_kinds[handle] != "int-view"
                        and heap.handle_kinds[handle] != "struct-int-field"
                        and heap.handle_kinds[handle] != "int-list"
                    )
                    or heap.handle_dropped[handle]
                ):
                    kir_add_diagnostic(
                        result.diagnostics,
                        String("KIR1014"),
                        operation.span.copy(),
                        String("KIR collection load is out of bounds or after drop"),
                    )
                    return result^
                var load_handle = handle
                if heap.handle_kinds[handle] == "int-view":
                    load_handle = heap.handle_bases[handle]
                    index += heap.handle_offsets[handle]
                    if (
                        load_handle < 0
                        or load_handle >= len(heap.handle_kinds)
                        or heap.handle_dropped[load_handle]
                        or index < heap.handle_offsets[handle]
                        or index >= heap.handle_offsets[handle] + heap.handle_lengths[handle]
                    ):
                        kir_add_diagnostic(
                            result.diagnostics,
                            String("KIR1014"),
                            operation.span.copy(),
                            String("KIR Span load is out of bounds or after drop"),
                        )
                        return result^
                if heap.handle_kinds[load_handle] == "struct-int-field":
                    if index < 0 or index >= heap.handle_lengths[load_handle]:
                        kir_add_diagnostic(
                            result.diagnostics,
                            String("KIR1014"),
                            operation.span.copy(),
                            String("KIR field element load is out of bounds"),
                        )
                        return result^
                    computed = heap.struct_array_int_storage[
                        heap.handle_bases[load_handle]
                    ][heap.handle_offsets[load_handle]][index]
                else:
                    var load_slot = heap.handle_slots[load_handle]
                    if index < 0 or index >= len(heap.list_storage[load_slot]):
                        kir_add_diagnostic(
                            result.diagnostics,
                            String("KIR1014"),
                            operation.span.copy(),
                            String("KIR collection load is out of bounds or after drop"),
                        )
                        return result^
                    computed = heap.list_storage[load_slot][index]
            elif operation.opcode == "len_load":
                var len_handle = values[operation.left]
                if (
                    len_handle < 0
                    or len_handle >= len(heap.handle_kinds)
                    or heap.handle_dropped[len_handle]
                ):
                    kir_add_diagnostic(
                        result.diagnostics,
                        String("KIR1014"),
                        operation.span.copy(),
                        String("KIR length load is out of bounds or after drop"),
                    )
                    return result^
                var len_kind = heap.handle_kinds[len_handle]
                if len_kind == "struct-int-field" or len_kind == "struct-float-field":
                    computed = heap.handle_lengths[len_handle]
                elif len_kind == "float-array":
                    computed = len(heap.float_list_storage[heap.handle_slots[len_handle]])
                elif len_kind == "int-array":
                    computed = len(heap.list_storage[heap.handle_slots[len_handle]])
                elif len_kind == "float-list":
                    computed = len(heap.float_list_storage[heap.handle_slots[len_handle]])
                elif len_kind == "int-list":
                    computed = len(heap.list_storage[heap.handle_slots[len_handle]])
                elif len_kind == "float-view" or len_kind == "int-view":
                    computed = heap.handle_lengths[len_handle]
                else:
                    kir_add_diagnostic(
                        result.diagnostics,
                        String("KIR1014"),
                        operation.span.copy(),
                        String("KIR length load requires an array or Span view"),
                    )
                    return result^
            elif operation.opcode == "store":
                var handle = values[operation.left]
                var index = (
                    values[operation.aux] if operation.aux >= 0
                    else kir_parse_integer(operation.literal)
                )
                if (
                    handle < 0
                    or handle >= len(heap.handle_kinds)
                    or (
                        heap.handle_kinds[handle] != "int-array"
                        and heap.handle_kinds[handle] != "int-view"
                        and heap.handle_kinds[handle] != "struct-int-field"
                        and heap.handle_kinds[handle] != "int-list"
                    )
                    or heap.handle_dropped[handle]
                ):
                    kir_add_diagnostic(
                        result.diagnostics,
                        String("KIR1014"),
                        operation.span.copy(),
                        String("KIR collection store is out of bounds or after drop"),
                    )
                    return result^
                var store_handle = handle
                if heap.handle_kinds[handle] == "int-view":
                    store_handle = heap.handle_bases[handle]
                    index += heap.handle_offsets[handle]
                    if (
                        store_handle < 0
                        or store_handle >= len(heap.handle_kinds)
                        or heap.handle_dropped[store_handle]
                        or index < heap.handle_offsets[handle]
                        or index >= heap.handle_offsets[handle] + heap.handle_lengths[handle]
                    ):
                        kir_add_diagnostic(
                            result.diagnostics,
                            String("KIR1014"),
                            operation.span.copy(),
                            String("KIR Span store is out of bounds or after drop"),
                        )
                        return result^
                if heap.handle_kinds[store_handle] == "struct-int-field":
                    if index < 0 or index >= heap.handle_lengths[store_handle]:
                        kir_add_diagnostic(
                            result.diagnostics,
                            String("KIR1014"),
                            operation.span.copy(),
                            String("KIR field element store is out of bounds"),
                        )
                        return result^
                    heap.struct_array_int_storage[heap.handle_bases[store_handle]][
                        heap.handle_offsets[store_handle]
                    ][index] = values[operation.right]
                else:
                    var store_slot = heap.handle_slots[store_handle]
                    if index < 0 or index >= len(heap.list_storage[store_slot]):
                        kir_add_diagnostic(
                            result.diagnostics,
                            String("KIR1014"),
                            operation.span.copy(),
                            String("KIR collection store is out of bounds or after drop"),
                        )
                        return result^
                    heap.list_storage[store_slot][index] = values[operation.right]
                computed = 0
            elif operation.opcode == "fload":
                var fload_handle = values[operation.left]
                var fload_index = (
                    values[operation.aux] if operation.aux >= 0
                    else kir_parse_integer(operation.literal)
                )
                if (
                    fload_handle < 0
                    or fload_handle >= len(heap.handle_kinds)
                    or (
                        heap.handle_kinds[fload_handle] != "float-array"
                        and heap.handle_kinds[fload_handle] != "float-view"
                        and heap.handle_kinds[fload_handle] != "struct-float-field"
                        and heap.handle_kinds[fload_handle] != "float-list"
                    )
                    or heap.handle_dropped[fload_handle]
                    or fload_index < 0
                ):
                    kir_add_diagnostic(
                        result.diagnostics,
                        String("KIR1014"),
                        operation.span.copy(),
                        String("KIR float load is out of bounds"),
                    )
                    return result^
                var fload_handle_slot = fload_handle
                if heap.handle_kinds[fload_handle] == "float-view":
                    fload_handle_slot = heap.handle_bases[fload_handle]
                    fload_index += heap.handle_offsets[fload_handle]
                    if (
                        fload_handle_slot < 0
                        or fload_handle_slot >= len(heap.handle_kinds)
                        or heap.handle_dropped[fload_handle_slot]
                        or fload_index < heap.handle_offsets[fload_handle]
                        or fload_index >= heap.handle_offsets[fload_handle] + heap.handle_lengths[fload_handle]
                    ):
                        kir_add_diagnostic(
                            result.diagnostics,
                            String("KIR1014"),
                            operation.span.copy(),
                            String("KIR Span load is out of bounds or after drop"),
                        )
                        return result^
                if heap.handle_kinds[fload_handle_slot] == "struct-float-field":
                    if fload_index >= heap.handle_lengths[fload_handle_slot]:
                        kir_add_diagnostic(
                            result.diagnostics,
                            String("KIR1014"),
                            operation.span.copy(),
                            String("KIR field element load is out of bounds"),
                        )
                        return result^
                    float_values[operation.result] = heap.struct_array_float_storage[
                        heap.handle_bases[fload_handle_slot]
                    ][heap.handle_offsets[fload_handle_slot]][fload_index]
                    computed = 0
                else:
                    var fload_slot = heap.handle_slots[fload_handle_slot]
                    if fload_index >= len(heap.float_list_storage[fload_slot]):
                        kir_add_diagnostic(
                            result.diagnostics,
                            String("KIR1014"),
                            operation.span.copy(),
                            String("KIR float load is out of bounds"),
                        )
                        return result^
                    float_values[operation.result] = heap.float_list_storage[
                        fload_slot
                    ][fload_index]
                    computed = 0
            elif operation.opcode == "fstore":
                var fst_handle = values[operation.left]
                var fst_index = (
                    values[operation.aux] if operation.aux >= 0
                    else kir_parse_integer(operation.literal)
                )
                if (
                    fst_handle < 0
                    or fst_handle >= len(heap.handle_kinds)
                    or (
                        heap.handle_kinds[fst_handle] != "float-array"
                        and heap.handle_kinds[fst_handle] != "float-view"
                        and heap.handle_kinds[fst_handle] != "struct-float-field"
                        and heap.handle_kinds[fst_handle] != "float-list"
                    )
                    or heap.handle_dropped[fst_handle]
                    or fst_index < 0
                ):
                    kir_add_diagnostic(
                        result.diagnostics,
                        String("KIR1014"),
                        operation.span.copy(),
                        String("KIR float store is out of bounds"),
                    )
                    return result^
                var fst_handle_slot = fst_handle
                if heap.handle_kinds[fst_handle] == "float-view":
                    fst_handle_slot = heap.handle_bases[fst_handle]
                    fst_index += heap.handle_offsets[fst_handle]
                    if (
                        fst_handle_slot < 0
                        or fst_handle_slot >= len(heap.handle_kinds)
                        or heap.handle_dropped[fst_handle_slot]
                        or fst_index < heap.handle_offsets[fst_handle]
                        or fst_index >= heap.handle_offsets[fst_handle] + heap.handle_lengths[fst_handle]
                    ):
                        kir_add_diagnostic(
                            result.diagnostics,
                            String("KIR1014"),
                            operation.span.copy(),
                            String("KIR Span store is out of bounds or after drop"),
                        )
                        return result^
                if heap.handle_kinds[fst_handle_slot] == "struct-float-field":
                    if fst_index >= heap.handle_lengths[fst_handle_slot]:
                        kir_add_diagnostic(
                            result.diagnostics,
                            String("KIR1014"),
                            operation.span.copy(),
                            String("KIR field element store is out of bounds"),
                        )
                        return result^
                    heap.struct_array_float_storage[heap.handle_bases[fst_handle_slot]][
                        heap.handle_offsets[fst_handle_slot]
                    ][fst_index] = float_values[operation.right]
                else:
                    var fst_slot = heap.handle_slots[fst_handle_slot]
                    if fst_index >= len(heap.float_list_storage[fst_slot]):
                        kir_add_diagnostic(
                            result.diagnostics,
                            String("KIR1014"),
                            operation.span.copy(),
                            String("KIR float store is out of bounds"),
                        )
                        return result^
                    heap.float_list_storage[fst_slot][fst_index] = float_values[
                        operation.right
                    ]
                computed = 0
            elif operation.opcode == "struct_new":
                var fields: List[Int] = []
                for _ in range(operation.right):
                    fields.append(0)
                heap.struct_storage.append(fields^)
                var float_fields: List[Float64] = []
                for _ in range(operation.right):
                    float_fields.append(0.0)
                heap.struct_float_storage.append(float_fields^)
                var field_arrays: List[List[Int]] = []
                for _ in range(operation.right):
                    field_arrays.append(List[Int]())
                heap.struct_array_int_storage.append(field_arrays^)
                var field_float_arrays: List[List[Float64]] = []
                for _ in range(operation.right):
                    field_float_arrays.append(List[Float64]())
                heap.struct_array_float_storage.append(field_float_arrays^)
                heap.handle_kinds.append(String("struct"))
                heap.handle_slots.append(len(heap.struct_storage) - 1)
                heap.handle_bases.append(-1)
                heap.handle_offsets.append(0)
                heap.handle_lengths.append(0)
                heap.handle_dropped.append(False)
                computed = len(heap.handle_kinds) - 1
            elif operation.opcode == "member_load":
                var load_struct_handle = values[operation.left]
                var member_index = kir_parse_integer(operation.literal)
                if (
                    load_struct_handle < 0
                    or load_struct_handle >= len(heap.handle_kinds)
                    or heap.handle_kinds[load_struct_handle] != "struct"
                    or heap.handle_slots[load_struct_handle] < 0
                    or heap.handle_slots[load_struct_handle]
                    >= len(heap.struct_storage)
                ):
                    kir_add_diagnostic(
                        result.diagnostics,
                        String("KIR1020"),
                        operation.span.copy(),
                        String("KIR member load is out of bounds"),
                    )
                    return result^
                var struct_slot = heap.handle_slots[load_struct_handle]
                if (
                    member_index < 0
                    or member_index >= len(heap.struct_storage[struct_slot])
                ):
                    kir_add_diagnostic(
                        result.diagnostics,
                        String("KIR1020"),
                        operation.span.copy(),
                        String("KIR member load is out of bounds"),
                    )
                    return result^
                if (
                    operation.type_name == "F32"
                    or operation.type_name == "F64"
                ):
                    float_values[operation.result] = heap.struct_float_storage[
                        struct_slot
                    ][member_index]
                    computed = 0
                elif kir_array_type_length(operation.type_name) >= 0:
                    if operation.type_name.startswith("[I32"):
                        heap.handle_kinds.append(String("struct-int-field"))
                    else:
                        heap.handle_kinds.append(String("struct-float-field"))
                    heap.handle_slots.append(-1)
                    heap.handle_bases.append(struct_slot)
                    heap.handle_offsets.append(member_index)
                    heap.handle_lengths.append(kir_array_type_length(operation.type_name))
                    heap.handle_dropped.append(False)
                    computed = len(heap.handle_kinds) - 1
                else:
                    computed = heap.struct_storage[struct_slot][member_index]
            elif operation.opcode == "member_store":
                var store_struct_handle = values[operation.left]
                var store_member_index = kir_parse_integer(operation.literal)
                var store_struct_slot = -1
                if (
                    store_struct_handle >= 0
                    and store_struct_handle < len(heap.handle_kinds)
                    and heap.handle_kinds[store_struct_handle] == "struct"
                    and heap.handle_slots[store_struct_handle] >= 0
                    and heap.handle_slots[store_struct_handle]
                    < len(heap.struct_storage)
                ):
                    store_struct_slot = heap.handle_slots[store_struct_handle]
                if (
                    store_struct_slot < 0
                    or store_member_index < 0
                    or store_member_index
                    >= len(heap.struct_storage[store_struct_slot])
                ):
                    kir_add_diagnostic(
                        result.diagnostics,
                        String("KIR1020"),
                        operation.span.copy(),
                        String("KIR member store is out of bounds"),
                    )
                    return result^
                var store_value_handle = values[operation.right]
                var store_value_kind = String("")
                if (
                    store_value_handle >= 0
                    and store_value_handle < len(heap.handle_kinds)
                ):
                    store_value_kind = heap.handle_kinds[store_value_handle].copy()
                if store_value_kind == "int-array":
                    var copied_ints: List[Int] = []
                    for element_index in range(
                        len(heap.list_storage[heap.handle_slots[store_value_handle]])
                    ):
                        copied_ints.append(
                            heap.list_storage[heap.handle_slots[store_value_handle]][element_index]
                        )
                    heap.struct_array_int_storage[store_struct_slot][
                        store_member_index
                    ] = copied_ints^
                elif store_value_kind == "float-array":
                    var copied_floats: List[Float64] = []
                    for element_index in range(
                        len(heap.float_list_storage[heap.handle_slots[store_value_handle]])
                    ):
                        copied_floats.append(
                            heap.float_list_storage[heap.handle_slots[store_value_handle]][
                                element_index
                            ]
                        )
                    heap.struct_array_float_storage[store_struct_slot][
                        store_member_index
                    ] = copied_floats^
                elif operation.aux >= 0:
                    heap.struct_float_storage[store_struct_slot][store_member_index] = (
                        float_values[operation.right]
                    )
                else:
                    heap.struct_storage[store_struct_slot][store_member_index] = values[
                        operation.right
                    ]
                computed = 0
            elif operation.opcode == "drop":
                var handle = values[operation.left]
                if (
                    handle < 0
                    or handle >= len(heap.handle_kinds)
                    or heap.handle_dropped[handle]
                ):
                    kir_add_diagnostic(
                        result.diagnostics,
                        String("KIR1015"),
                        operation.span.copy(),
                        String("KIR collection was dropped more than once"),
                    )
                    return result^
                if (
                    heap.handle_kinds[handle] == "int-view"
                    or heap.handle_kinds[handle] == "float-view"
                ):
                    kir_add_diagnostic(
                        result.diagnostics,
                        String("KIR1015"),
                        operation.span.copy(),
                        String("KIR non-owning Span view cannot be dropped"),
                    )
                    return result^
                heap.handle_dropped[handle] = True
                if heap.handle_kinds[handle] == "int-array":
                    heap.list_live[heap.handle_slots[handle]] = False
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
                    heap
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
                or operation.opcode == "fcmp_eq"
                or operation.opcode == "fcmp_ne"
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
                    elif operation.opcode == "fcmp_eq":
                        computed = 1 if left_f == right_f else 0
                    elif operation.opcode == "fcmp_ne":
                        computed = 1 if left_f != right_f else 0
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
                elif operation.opcode == "cmp_ne":
                    if left != right:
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
            if kir_is_result_label(function.result_type):
                result.success = value_result_ok[block.return_value]
                result.error = value_result_error[block.return_value]
                if not result.success:
                    result.value = 0
            return result^
        if block.terminator == "jump":
            # Incoming lists stay position-aligned with the target block's
            # block args: each edge value lands at its global ordinal in
            # both lists, so mixed int/float headers read by ordinal.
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
                    incoming_values.append(0)
                else:
                    incoming_values.append(values[source_value])
                    incoming_floats.append(0.0)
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
    var heap = KirHeap()
    return execute_kir_function(
        module,
        entry_index,
        arguments^,
        entry_floats^,
        0,
        heap
    )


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
                    # An empty value means zero arguments (bare jump).
                    if value_text.byte_length() > 0:
                        var raw_values = value_text.split(",")
                        var values: List[String] = List[String]()
                        for raw_index in range(len(raw_values)):
                            values.append(String(raw_values[raw_index]))
                        for value_index in range(len(values)):
                            module.functions[current_function].blocks[current_block].target_values.append(
                                kir_parse_canonical_int(values[value_index])
                            )
    return module^
