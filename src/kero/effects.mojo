from kero.diagnostics import Diagnostic, DiagnosticBag
from kero.source import SourceSpan
from kero.syntax import SyntaxToken, SyntaxTree


struct AllocationFact(Movable):
    var function: String
    var call: String
    var binding: String
    var region: String
    var fallible: Bool
    var span: SourceSpan

    def __init__(
        out self,
        var function: String,
        var call: String,
        var binding: String,
        var region: String,
        fallible: Bool,
        var span: SourceSpan,
    ):
        self.function = function^
        self.call = call^
        self.binding = binding^
        self.region = region^
        self.fallible = fallible
        self.span = span^


struct EffectCall(Movable):
    var caller: String
    var callee: String
    var binding: String
    var region: String
    var span: SourceSpan

    def __init__(
        out self,
        var caller: String,
        var callee: String,
        var binding: String,
        var region: String,
        var span: SourceSpan,
    ):
        self.caller = caller^
        self.callee = callee^
        self.binding = binding^
        self.region = region^
        self.span = span^


struct RegionFact(Movable):
    var function: String
    var region: String
    var binding: String
    var escaped: Bool
    var span: SourceSpan

    def __init__(
        out self,
        var function: String,
        var region: String,
        var binding: String,
        escaped: Bool,
        var span: SourceSpan,
    ):
        self.function = function^
        self.region = region^
        self.binding = binding^
        self.escaped = escaped
        self.span = span^


struct EffectSummary(Movable):
    var name: String
    var may_allocate: Bool
    var verified_no_alloc: Bool
    var assumed_no_alloc: Bool
    var may_suspend: Bool
    var may_block: Bool
    var unsafe: Bool
    var requires_unsafe: Bool
    var foreign: Bool
    var fallible_allocations: Int
    var capabilities: List[String]
    var allocator_provenance: List[String]
    var span: SourceSpan

    def __init__(
        out self,
        var name: String,
        may_allocate: Bool,
        verified_no_alloc: Bool,
        assumed_no_alloc: Bool,
        may_suspend: Bool,
        may_block: Bool,
        unsafe: Bool,
        requires_unsafe: Bool,
        foreign: Bool,
        fallible_allocations: Int,
        var capabilities: List[String],
        var allocator_provenance: List[String],
        var span: SourceSpan,
    ):
        self.name = name^
        self.may_allocate = may_allocate
        self.verified_no_alloc = verified_no_alloc
        self.assumed_no_alloc = assumed_no_alloc
        self.may_suspend = may_suspend
        self.may_block = may_block
        self.unsafe = unsafe
        self.requires_unsafe = requires_unsafe
        self.foreign = foreign
        self.fallible_allocations = fallible_allocations
        self.capabilities = capabilities^
        self.allocator_provenance = allocator_provenance^
        self.span = span^


def find_text(tokens: List[SyntaxToken], start: Int, end: Int, text: String) -> Int:
    if start > end:
        return -1
    for index in range(start, end + 1):
        if tokens[index].text == text:
            return index
    return -1


def next_nontrivia(tokens: List[SyntaxToken], start: Int, end: Int) -> Int:
    for index in range(start, end + 1):
        if tokens[index].kind != "WHITESPACE" and tokens[index].kind != "COMMENT":
            return index
    return -1


def next_word(tokens: List[SyntaxToken], start: Int, end: Int) -> Int:
    for index in range(start, end + 1):
        if tokens[index].kind == "WORD":
            return index
    return -1


def matching_close(tokens: List[SyntaxToken], open: Int, end: Int) -> Int:
    var depth = 0
    for index in range(open, end + 1):
        if tokens[index].text == "(":
            depth += 1
        elif tokens[index].text == ")":
            depth -= 1
            if depth == 0:
                return index
    return -1


def split_ranges(tokens: List[SyntaxToken], start: Int, end: Int) -> List[List[Int]]:
    var result: List[List[Int]] = []
    if start > end:
        return result^
    var depth = 0
    var current = start
    for index in range(start, end + 1):
        if tokens[index].text == "(" or tokens[index].text == "[":
            depth += 1
        elif tokens[index].text == ")" or tokens[index].text == "]":
            depth -= 1
        elif tokens[index].text == "," and depth == 0:
            result.append([current, index - 1])
            current = index + 1
    result.append([current, end])
    return result^


def declaration_name(tokens: List[SyntaxToken], start: Int, end: Int) -> String:
    var seen = False
    for index in range(start, end + 1):
        if tokens[index].kind != "WORD":
            continue
        if seen:
            return tokens[index].text.copy()
        if tokens[index].text == "fn":
            seen = True
    return String("")


def header_end(tree: SyntaxTree, node: Int) -> Int:
    for index in range(tree.nodes[node].first_token, tree.nodes[node].last_token + 1):
        if tree.lexed.tokens[index].kind == "NEWLINE":
            return index - 1
    return tree.nodes[node].last_token


def find_child(tree: SyntaxTree, parent: Int, kind: String) -> Int:
    for index in range(1, len(tree.nodes)):
        if tree.nodes[index].parent == parent and tree.nodes[index].kind == kind:
            return index
    return -1


def has_word(tokens: List[SyntaxToken], start: Int, end: Int, text: String) -> Bool:
    return find_text(tokens, start, end, text) >= 0


def has_preceding_attribute(tree: SyntaxTree, function: Int, text: String) -> Bool:
    var start = tree.nodes[function].first_token
    for attribute in range(1, len(tree.nodes)):
        if tree.nodes[attribute].kind != "attribute":
            continue
        if tree.nodes[attribute].last_token >= start:
            continue
        var interrupted = False
        for other in range(1, len(tree.nodes)):
            if tree.nodes[other].kind != "function_decl":
                continue
            if (
                tree.nodes[other].first_token > tree.nodes[attribute].last_token
                and tree.nodes[other].first_token < start
            ):
                interrupted = True
                break
        if interrupted:
            continue
        if has_word(
            tree.lexed.tokens,
            tree.nodes[attribute].first_token,
            tree.nodes[attribute].last_token,
            text,
        ):
            return True
    return False


def contains_string(values: List[String], value: String) -> Bool:
    for index in range(len(values)):
        if values[index] == value:
            return True
    return False


def is_call_keyword(text: String) -> Bool:
    return (
        text == "if"
        or text == "for"
        or text == "while"
        or text == "match"
        or text == "return"
        or text == "let"
        or text == "var"
        or text == "using"
        or text == "unsafe"
    )


def is_allocator_call(text: String) -> Bool:
    return (
        text == "new"
        or text == "try_new"
        or text == "with_capacity"
        or text == "try_with_capacity"
        or text == "reserve"
        or text == "try_reserve"
        or text == "spawn"
        or text == "clone"
        or text == "alloc"
        or text == "allocate"
    )


def is_fallible_allocator(text: String) -> Bool:
    return (
        text == "try_new"
        or text == "try_with_capacity"
        or text == "try_reserve"
    )


def is_blocking_call(text: String) -> Bool:
    return (
        text == "blocking"
        or text == "blocking_read"
        or text == "blocking_write"
        or text == "with_lock"
        or text == "read_blocking"
        or text == "write_blocking"
    )


def binding_name(tree: SyntaxTree, node: Int) -> String:
    var keyword = next_word(
        tree.lexed.tokens,
        tree.nodes[node].first_token,
        tree.nodes[node].last_token,
    )
    if keyword < 0:
        return String("")
    if tree.lexed.tokens[keyword].text == "async":
        keyword = next_word(
            tree.lexed.tokens,
            keyword + 1,
            tree.nodes[node].last_token,
        )
        if keyword < 0:
            return String("")
    var equals = find_text(
        tree.lexed.tokens,
        keyword + 1,
        tree.nodes[node].last_token,
        "=",
    )
    if equals < 0:
        return String("")
    var name = next_word(tree.lexed.tokens, keyword + 1, equals - 1)
    if name < 0:
        return String("")
    return tree.lexed.tokens[name].text.copy()


struct EffectReport(Movable):
    var summaries: List[EffectSummary]
    var calls: List[EffectCall]
    var allocations: List[AllocationFact]
    var regions: List[RegionFact]
    var diagnostics: DiagnosticBag

    def __init__(out self):
        self.summaries = []
        self.calls = []
        self.allocations = []
        self.regions = []
        self.diagnostics = DiagnosticBag()

    def is_valid(self) -> Bool:
        return len(self.diagnostics.records) == 0

    def find_summary(self, name: String) -> Int:
        for index in range(len(self.summaries)):
            if self.summaries[index].name == name:
                return index
        return -1

    def check_tree(mut self, tree: SyntaxTree):
        self.collect_summaries(tree)
        for node in range(1, len(tree.nodes)):
            if tree.nodes[node].kind != "function_decl":
                continue
            var name = declaration_name(
                tree.lexed.tokens,
                tree.nodes[node].first_token,
                tree.nodes[node].last_token,
            )
            var function = self.find_summary(name)
            if function < 0:
                continue
            var suite = find_child(tree, node, "suite")
            if suite >= 0:
                self.scan_suite(tree, node, suite, function, String(""))
        self.propagate_calls()
        self.validate_region_returns(tree)
        self.validate_calls()

    def collect_summaries(mut self, tree: SyntaxTree):
        for node in range(1, len(tree.nodes)):
            if tree.nodes[node].kind != "function_decl":
                continue
            var start = tree.nodes[node].first_token
            var end = header_end(tree, node)
            var name = declaration_name(tree.lexed.tokens, start, end)
            if name == "":
                continue
            var capabilities: List[String] = []
            var using = find_text(tree.lexed.tokens, start, end, "using")
            if using >= 0:
                var ranges = split_ranges(tree.lexed.tokens, using + 1, end)
                for range in ranges:
                    var capability = next_word(tree.lexed.tokens, range[0], range[1])
                    if capability >= 0:
                        capabilities.append(tree.lexed.tokens[capability].text.copy())
            var verified_no_alloc = has_preceding_attribute(tree, node, "no_alloc")
            var assumed_no_alloc = has_preceding_attribute(
                tree,
                node,
                "assume_no_alloc",
            )
            var may_suspend = has_word(tree.lexed.tokens, start, end, "async")
            var foreign = has_word(tree.lexed.tokens, start, end, "extern")
            self.summaries.append(
                EffectSummary(
                    name^,
                    False,
                    verified_no_alloc,
                    assumed_no_alloc,
                    may_suspend,
                    foreign,
                    foreign,
                    foreign,
                    foreign,
                    0,
                    capabilities^,
                    [],
                    tree.nodes[node].span.copy(),
                )
            )

    def scan_suite(
        mut self,
        tree: SyntaxTree,
        function_node: Int,
        suite: Int,
        function: Int,
        region: String,
    ):
        for node in range(1, len(tree.nodes)):
            if tree.nodes[node].parent != suite:
                continue
            if tree.nodes[node].kind == "region_stmt":
                var region_keyword = find_text(
                    tree.lexed.tokens,
                    tree.nodes[node].first_token,
                    header_end(tree, node),
                    "region",
                )
                var region_name_index = next_word(
                    tree.lexed.tokens,
                    region_keyword + 1,
                    header_end(tree, node),
                )
                var nested_region = String("")
                if region_name_index >= 0:
                    nested_region = tree.lexed.tokens[region_name_index].text.copy()
                self.summaries[function].may_allocate = True
                self.allocations.append(
                    AllocationFact(
                        self.summaries[function].name.copy(),
                        String("region"),
                        String(""),
                        nested_region.copy(),
                        False,
                        tree.nodes[node].span.copy(),
                    )
                )
                var nested_suite = find_child(tree, node, "suite")
                if nested_suite >= 0:
                    self.scan_suite(
                        tree,
                        function_node,
                        nested_suite,
                        function,
                        nested_region^,
                    )
                continue
            var before = len(self.allocations)
            var binding = String("")
            if (
                tree.nodes[node].kind == "let_stmt"
                or tree.nodes[node].kind == "let_else_stmt"
                or tree.nodes[node].kind == "async_let_stmt"
                or tree.nodes[node].kind == "var_stmt"
            ):
                binding = binding_name(tree, node)
            self.scan_node(tree, node, function, binding.copy(), region.copy())
            if region != "" and len(self.allocations) > before and binding != "":
                self.add_region_value(
                    function,
                    region.copy(),
                    binding.copy(),
                    tree.nodes[node].span.copy(),
                )
            if tree.nodes[node].kind == "return_stmt":
                self.check_return(tree, node, function)
            var nested_suite = find_child(tree, node, "suite")
            if nested_suite >= 0:
                self.scan_suite(
                    tree,
                    function_node,
                    nested_suite,
                    function,
                    region.copy(),
                )

    def scan_node(
        mut self,
        tree: SyntaxTree,
        node: Int,
        function: Int,
        binding: String,
        region: String,
    ):
        var start = tree.nodes[node].first_token
        var end = tree.nodes[node].last_token
        for index in range(start, end + 1):
            var text = tree.lexed.tokens[index].text
            if text == "await":
                self.summaries[function].may_suspend = True
            elif text == "unsafe":
                self.summaries[function].unsafe = True
            elif text == "extern":
                self.summaries[function].foreign = True
                self.summaries[function].requires_unsafe = True
            if tree.lexed.tokens[index].kind != "WORD" or is_call_keyword(text):
                continue
            var open = next_nontrivia(tree.lexed.tokens, index + 1, end)
            if open < 0 or tree.lexed.tokens[open].text != "(":
                continue
            var callee = self.find_summary(text)
            self.calls.append(
                EffectCall(
                    self.summaries[function].name.copy(),
                    text.copy(),
                    binding.copy(),
                    region.copy(),
                    tree.lexed.tokens[index].span.copy(),
                )
            )
            if is_allocator_call(text):
                var fallible = is_fallible_allocator(text)
                self.summaries[function].may_allocate = True
                if fallible:
                    self.summaries[function].fallible_allocations += 1
                self.allocations.append(
                    AllocationFact(
                        self.summaries[function].name.copy(),
                        text.copy(),
                        binding.copy(),
                        region.copy(),
                        fallible,
                        tree.lexed.tokens[index].span.copy(),
                    )
                )
            if is_blocking_call(text):
                self.summaries[function].may_block = True
            if callee >= 0 and self.summaries[callee].may_suspend:
                self.summaries[function].may_suspend = True

    def check_return(mut self, tree: SyntaxTree, node: Int, function: Int):
        var value = next_word(
            tree.lexed.tokens,
            tree.nodes[node].first_token + 1,
            tree.nodes[node].last_token,
        )
        if value < 0:
            return
        var binding = tree.lexed.tokens[value].text.copy()
        for index in range(len(self.regions)):
            if (
                self.regions[index].function == self.summaries[function].name
                and self.regions[index].binding == binding
            ):
                if not self.regions[index].escaped:
                    self.regions[index].escaped = True
                    self.diagnostics.add(
                        Diagnostic(
                            "E1104",
                            tree.lexed.tokens[value].span.copy(),
                            "region-owned value cannot escape its region",
                        )
                    )

    def validate_region_returns(mut self, tree: SyntaxTree):
        for node in range(1, len(tree.nodes)):
            if tree.nodes[node].kind != "return_stmt":
                continue
            var parent = tree.nodes[node].parent
            while parent > 0 and tree.nodes[parent].kind != "function_decl":
                parent = tree.nodes[parent].parent
            if parent <= 0:
                continue
            var name = declaration_name(
                tree.lexed.tokens,
                tree.nodes[parent].first_token,
                tree.nodes[parent].last_token,
            )
            var function = self.find_summary(name)
            if function >= 0:
                self.check_return(tree, node, function)

    def add_region_value(
        mut self,
        function: Int,
        var region: String,
        var binding: String,
        var span: SourceSpan,
    ):
        for index in range(len(self.regions)):
            if (
                self.regions[index].function == self.summaries[function].name
                and self.regions[index].binding == binding
            ):
                return
        self.regions.append(
            RegionFact(
                self.summaries[function].name.copy(),
                region.copy(),
                binding.copy(),
                False,
                span.copy(),
            )
        )
        self.summaries[function].allocator_provenance.append(
            binding + "@" + self.regions[len(self.regions) - 1].region
        )

    def propagate_calls(mut self):
        for _ in range(len(self.summaries) + 1):
            var changed = False
            for call_index in range(len(self.calls)):
                var caller = self.find_summary(self.calls[call_index].caller)
                var callee = self.find_summary(self.calls[call_index].callee)
                if caller < 0 or callee < 0:
                    continue
                if self.summaries[callee].may_allocate and not self.summaries[caller].may_allocate:
                    self.summaries[caller].may_allocate = True
                    changed = True
                if self.summaries[callee].may_suspend and not self.summaries[caller].may_suspend:
                    self.summaries[caller].may_suspend = True
                    changed = True
                if self.summaries[callee].may_block and not self.summaries[caller].may_block:
                    self.summaries[caller].may_block = True
                    changed = True
                if self.summaries[callee].unsafe and not self.summaries[caller].unsafe:
                    self.summaries[caller].unsafe = True
                    changed = True
                if self.summaries[callee].requires_unsafe and not self.summaries[caller].requires_unsafe:
                    self.summaries[caller].requires_unsafe = True
                    changed = True
                if (
                    self.summaries[callee].may_allocate
                    and self.calls[call_index].region != ""
                    and self.calls[call_index].binding != ""
                ):
                    self.add_region_value(
                        caller,
                        self.calls[call_index].region.copy(),
                        self.calls[call_index].binding.copy(),
                        self.calls[call_index].span.copy(),
                    )
            if not changed:
                return

    def validate_calls(mut self):
        for call_index in range(len(self.calls)):
            var caller = self.find_summary(self.calls[call_index].caller)
            var callee = self.find_summary(self.calls[call_index].callee)
            if caller < 0:
                continue
            if callee < 0:
                if (
                    self.summaries[caller].verified_no_alloc
                    and not is_allocator_call(self.calls[call_index].callee)
                    and not is_blocking_call(self.calls[call_index].callee)
                ):
                    self.diagnostics.add(
                        Diagnostic(
                            "E1105",
                            self.calls[call_index].span.copy(),
                            "unknown call has unverified effects in @no_alloc code",
                        )
                    )
                continue
            if self.summaries[caller].verified_no_alloc and self.summaries[callee].may_allocate:
                self.diagnostics.add(
                    Diagnostic(
                        "E1101",
                        self.calls[call_index].span.copy(),
                        "allocation is forbidden in @no_alloc code",
                    )
                )
            if self.summaries[callee].assumed_no_alloc:
                self.summaries[caller].requires_unsafe = True
                if not self.summaries[caller].unsafe:
                    self.diagnostics.add(
                        Diagnostic(
                            "E1106",
                            self.calls[call_index].span.copy(),
                            "@assume_no_alloc calls require an unsafe boundary",
                        )
                    )
            for capability_index in range(len(self.summaries[callee].capabilities)):
                var capability = self.summaries[callee].capabilities[capability_index]
                if not contains_string(self.summaries[caller].capabilities, capability):
                    self.diagnostics.add(
                        Diagnostic(
                            "E1103",
                            self.calls[call_index].span.copy(),
                            "call requires an unavailable named capability",
                        )
                    )

        for allocation_index in range(len(self.allocations)):
            var caller = self.find_summary(self.allocations[allocation_index].function)
            if caller >= 0 and self.summaries[caller].verified_no_alloc:
                self.diagnostics.add(
                    Diagnostic(
                        "E1101",
                        self.allocations[allocation_index].span.copy(),
                        "allocation is forbidden in @no_alloc code",
                    )
                )


def analyze_effects(tree: SyntaxTree) -> EffectReport:
    var report = EffectReport()
    report.check_tree(tree)
    return report^
