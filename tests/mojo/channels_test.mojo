from kero.channels import ChannelReport, analyze_channels
from kero.parser import parse_source
from kero.source import SourceFile, SourceId
from std.testing import assert_equal, assert_true


def has_code(report: ChannelReport, code: String) -> Bool:
    for index in range(len(report.diagnostics.records)):
        if report.diagnostics.records[index].code == code:
            return True
    return False


def has_operation(report: ChannelReport, operation: String, on_cancel: String) -> Bool:
    for index in range(len(report.operations)):
        if (
            report.operations[index].operation == operation
            and report.operations[index].on_cancel == on_cancel
        ):
            return True
    return False


def has_cancellation(report: ChannelReport, operation: String, linked_to: String) -> Bool:
    for index in range(len(report.cancellations)):
        if (
            report.cancellations[index].operation == operation
            and report.cancellations[index].linked_to == linked_to
        ):
            return True
    return False


def main() raises:
    var source = SourceFile(
        SourceId(2000),
        String(
            "fn worker() async -> I32!Error using cancel: Cancellation:\n"
            "    let channel = Channel[String].try_new(capacity: 2)\n"
            "    await channel.send(message)?\n"
            "    channel.try_send(message)\n"
            "    await channel.recv()?\n"
            "    channel.clone()\n"
            "    channel.close()\n"
            "    cancel.link(parent)\n"
            "    cancel.request()\n"
            "    cancel.check()?\n"
            "fn bad():\n"
            "    let raw = Channel[RawPtr[Byte]].new(capacity: 0)\n"
            "    cancel.check()\n"
        ),
    )
    var report = analyze_channels(parse_source(source))
    assert_equal(len(report.channels), 2)
    assert_equal(report.channels[0].element_type, String("String"))
    assert_equal(report.channels[0].capacity, String("2"))
    assert_true(report.channels[0].valid)
    assert_true(not report.channels[1].valid)
    assert_true(has_operation(report, String("send"), String("return_value")))
    assert_true(has_operation(report, String("recv"), String("leave_queued")))
    assert_true(has_operation(report, String("close"), String("drain")))
    assert_true(has_cancellation(report, String("link"), String("parent")))
    assert_true(has_code(report, String("H3001")))
    assert_true(has_code(report, String("H3002")))
    assert_true(has_code(report, String("H3003")))
    assert_equal(report.channels[0].span.source.raw, 2000)
    print("channel tests passed")
