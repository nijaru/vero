from kero.compat import (
    InterfaceItem,
    MigrationRule,
    apply_migration,
    compare_interfaces,
    format_migration,
    plan_migration,
)
from kero.source import SourceFile, SourceId
from std.testing import assert_equal, assert_true


def main() raises:
    var previous: List[InterfaceItem] = []
    previous.append(InterfaceItem(String("keep"), String("fn keep() -> I32"), True))
    previous.append(InterfaceItem(String("removed"), String("fn removed()"), True))
    var current: List[InterfaceItem] = []
    current.append(InterfaceItem(String("keep"), String("fn keep() -> I64"), True))
    var report = compare_interfaces(previous, current)
    assert_true(not report.is_valid())
    assert_equal(len(report.source_changes), 2)
    assert_equal(report.diagnostics.records[0].code, String("M7002"))

    var source = SourceFile(SourceId(2400), String("fn old_name():\n    1\n"))
    var rules: List[MigrationRule] = []
    rules.append(MigrationRule(String("old_name"), String("new_name"), False))
    var plan = plan_migration(source, String("0"), String("1"), rules)
    assert_true(plan.is_valid())
    assert_equal(len(plan.edits), 1)
    assert_true(apply_migration(source, plan).find("new_name") >= 0)
    assert_true(format_migration(source, plan).find("new_name") >= 0)

    var ambiguous_rules: List[MigrationRule] = []
    ambiguous_rules.append(MigrationRule(String("old_name"), String("new_name"), True))
    var ambiguous = plan_migration(source, String("0"), String("1"), ambiguous_rules)
    assert_true(not ambiguous.is_valid())
    assert_equal(ambiguous.diagnostics.records[0].code, String("M7001"))
    print("compat tests passed")
