from kero.diagnostics import Diagnostic, DiagnosticBag
from kero.formatter import format_source
from kero.source import SourceFile, SourceId, SourceSpan


struct InterfaceItem(Movable):
    var name: String
    var signature: String
    var public: Bool

    def __init__(out self, var name: String, var signature: String, public: Bool):
        self.name = name^
        self.signature = signature^
        self.public = public


struct CompatibilityChange(Movable):
    var name: String
    var kind: String
    var before: String
    var after: String

    def __init__(
        out self,
        var name: String,
        var kind: String,
        var before: String,
        var after: String,
    ):
        self.name = name^
        self.kind = kind^
        self.before = before^
        self.after = after^


struct MigrationRule(Movable):
    var old_text: String
    var new_text: String
    var ambiguous: Bool

    def __init__(out self, var old_text: String, var new_text: String, ambiguous: Bool):
        self.old_text = old_text^
        self.new_text = new_text^
        self.ambiguous = ambiguous


struct MigrationEdit(Movable):
    var start: Int
    var end: Int
    var replacement: String
    var reason: String

    def __init__(
        out self,
        start: Int,
        end: Int,
        var replacement: String,
        var reason: String,
    ):
        self.start = start
        self.end = end
        self.replacement = replacement^
        self.reason = reason^


struct MigrationPlan(Movable):
    var from_edition: String
    var to_edition: String
    var edits: List[MigrationEdit]
    var diagnostics: DiagnosticBag

    def __init__(out self, var from_edition: String, var to_edition: String):
        self.from_edition = from_edition^
        self.to_edition = to_edition
        self.edits = []
        self.diagnostics = DiagnosticBag()

    def is_valid(self) -> Bool:
        return len(self.diagnostics.records) == 0


struct CompatibilityReport(Movable):
    var source_changes: List[CompatibilityChange]
    var c_abi_changes: List[CompatibilityChange]
    var diagnostics: DiagnosticBag

    def __init__(out self):
        self.source_changes = []
        self.c_abi_changes = []
        self.diagnostics = DiagnosticBag()

    def is_valid(self) -> Bool:
        return len(self.diagnostics.records) == 0


def compare_interfaces(
    previous: List[InterfaceItem],
    current: List[InterfaceItem],
    previous_c: List[InterfaceItem] = [],
    current_c: List[InterfaceItem] = [],
) -> CompatibilityReport:
    var report = CompatibilityReport()
    compare_items(previous, current, report.source_changes, report.diagnostics, String("M7002"))
    compare_c_items(previous_c, current_c, report.c_abi_changes, report.diagnostics)
    return report^


def plan_migration(
    source: SourceFile,
    from_edition: String,
    to_edition: String,
    rules: List[MigrationRule],
) -> MigrationPlan:
    var plan = MigrationPlan(from_edition.copy(), to_edition.copy())
    if from_edition == to_edition:
        return plan^
    for index in range(len(rules)):
        var start = source.text.find(rules[index].old_text)
        if start < 0:
            continue
        if rules[index].ambiguous:
            plan.diagnostics.add(
                Diagnostic(
                    "M7001",
                    SourceSpan(
                        source.id.copy(),
                        start,
                        start + rules[index].old_text.byte_length(),
                    ),
                    "edition migration is ambiguous and needs an explicit fix",
                )
            )
            continue
        plan.edits.append(
            MigrationEdit(
                start,
                start + rules[index].old_text.byte_length(),
                rules[index].new_text.copy(),
                String("edition migration"),
            )
        )
    return plan^


def apply_migration(source: SourceFile, plan: MigrationPlan) -> String:
    var text = source.text.copy()
    if not plan.is_valid():
        return text
    for index in range(len(plan.edits)):
        var original = text.copy()
        text = String(original[byte=0 : plan.edits[index].start])
        text += plan.edits[index].replacement
        text += String(
            original[byte=plan.edits[index].end :]
        )
    return text


def format_migration(source: SourceFile, plan: MigrationPlan) -> String:
    var migrated = apply_migration(source, plan)
    return format_source(SourceFile(source.id.copy(), migrated^))


def compare_items(
    previous: List[InterfaceItem],
    current: List[InterfaceItem],
    mut changes: List[CompatibilityChange],
    mut diagnostics: DiagnosticBag,
    code: String,
):
    for index in range(len(previous)):
        if not previous[index].public:
            continue
        var current_index = find_item(current, previous[index].name)
        if current_index < 0:
            changes.append(
                CompatibilityChange(
                    previous[index].name.copy(),
                    String("removed"),
                    previous[index].signature.copy(),
                    String(""),
                )
            )
            diagnostics.add(
                Diagnostic(code.copy(), SourceSpan(SourceId(0), 0, 0), "public item was removed")
            )
        elif current[current_index].signature != previous[index].signature:
            changes.append(
                CompatibilityChange(
                    previous[index].name.copy(),
                    String("changed"),
                    previous[index].signature.copy(),
                    current[current_index].signature.copy(),
                )
            )
            diagnostics.add(
                Diagnostic(code.copy(), SourceSpan(SourceId(0), 0, 0), "public signature changed")
            )


def compare_c_items(
    previous: List[InterfaceItem],
    current: List[InterfaceItem],
    mut changes: List[CompatibilityChange],
    mut diagnostics: DiagnosticBag,
):
    compare_items(previous, current, changes, diagnostics, String("B7001"))


def find_item(items: List[InterfaceItem], name: String) -> Int:
    for index in range(len(items)):
        if items[index].public and items[index].name == name:
            return index
    return -1
