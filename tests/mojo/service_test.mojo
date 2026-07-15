from kero.service import SemanticService
from std.testing import assert_equal, assert_true


def main() raises:
    var service = SemanticService()
    service.open_document(
        String("file:///main.kero"),
        String("fn main():\n    let value = 1\n"),
        1,
    )
    var checked = service.check(String("file:///main.kero"), 1)
    assert_true(checked.is_valid())
    assert_true(checked.data.find("syntax=") >= 0)
    assert_equal(checked.document_id, 1)
    var hover = service.hover(String("file:///main.kero"), 1, 21)
    assert_equal(hover.data, String("value"))
    var completion = service.completion(String("file:///main.kero"), 1)
    assert_true(completion.data.find("value") >= 0)
    var renamed = service.rename(String("file:///main.kero"), 1, 21, String("answer"))
    assert_true(len(renamed.edits) >= 1)
    var formatted = service.format(String("file:///main.kero"), 1)
    assert_true(formatted.is_valid())
    var stale = service.check(String("file:///main.kero"), 0)
    assert_true(stale.stale)
    assert_equal(stale.diagnostics.records[0].code, String("L6002"))
    var changed = service.change_document(
        String("file:///main.kero"),
        String("fn main():\n    let answer = 2\n"),
        2,
    )
    assert_true(changed.is_valid())
    var after = service.hover(String("file:///main.kero"), 2, 21)
    assert_equal(after.document_id, 1)
    service.close_document(String("file:///main.kero"))
    var closed = service.check(String("file:///main.kero"), 2)
    assert_true(closed.stale)
    print("service tests passed")
