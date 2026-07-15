from kero.borrow import BorrowReport, analyze_borrows
from kero.parser import parse_source
from kero.source import SourceFile, SourceId
from std.testing import assert_equal, assert_true


def has_code(report: BorrowReport, code: String) -> Bool:
    for index in range(len(report.diagnostics.records)):
        if report.diagnostics.records[index].code == code:
            return True
    return False


def has_borrow(report: BorrowReport, binding: String, projection: String) -> Bool:
    for index in range(len(report.borrows)):
        if (
            report.borrows[index].binding == binding
            and report.borrows[index].projection == projection
            and report.borrows[index].disjoint
        ):
            return True
    return False


def has_return(report: BorrowReport, function: String, valid: Bool) -> Bool:
    for index in range(len(report.returns)):
        if (
            report.returns[index].function == function
            and report.returns[index].valid == valid
        ):
            return True
    return False


def main() raises:
    var source = SourceFile(
        SourceId(1300),
        String(
            "fn inspect(value: Span[Int]):\n"
            "    value.get(0)\n"
            "fn clear(value: mut Span[Int]):\n"
            "    value.set(0, 1)\n"
            "fn invalid():\n"
            "    var samples: Span[Int] = make()\n"
            "    let view = samples.as_span()\n"
            "    clear(samples)\n"
            "    let immutable: Span[Int] = make()\n"
            "    clear(immutable)\n"
            "fn disjoint():\n"
            "    var samples: Span[Int] = make()\n"
            "    let (left, right) = samples.split_at_mut(mid)?\n"
            "    clear(left)\n"
            "    clear(right)\n"
            "    clear(samples)\n"
            "fn first(items: Span[Int]) -> borrow Int:\n"
            "    return items.get(0)\n"
            "fn ambiguous(a: Span[Int], b: Span[Int]) -> borrow Int:\n"
            "    return a.get(0)\n"
            "fn escape():\n"
            "    let buf: Buffer = make()\n"
            "    let view = buf.as_str()\n"
            "    return view\n"
        ),
    )
    var tree = parse_source(source)
    var report = analyze_borrows(tree^)
    assert_true(has_code(report, String("O4101")))
    assert_true(has_code(report, String("O4102")))
    assert_true(has_code(report, String("O4103")))
    assert_true(has_code(report, String("O4104")))
    assert_true(has_borrow(report, String("left"), String("left")))
    assert_true(has_borrow(report, String("right"), String("right")))
    assert_true(has_return(report, String("first"), True))
    assert_true(has_return(report, String("ambiguous"), False))
    assert_equal(len(report.returns), 2)
    print("borrow tests passed")
