from std.memory import ArcPointer
from std.testing import assert_equal, assert_true, TestSuite
from source import Pool, Framed, Header, next_selected
from store import Bounded
from records import parse, Index
from output import (
    Memory,
    Sink,
    ProgressWriter,
    ProgressError,
    Buffered,
    write_all,
)
from process import ProcessError, Completed, with_buffer
from drivers import Counter, CompletionGuard


# Test adapters convert only unexpected typed errors; expected failures below
# retain and inspect the original error and its owned buffer.
def feed[W: ProgressWriter](mut writer: W, input: Span[UInt8, _]) raises:
    try:
        _ = write_all(writer, input)
    except error:
        raise Error(error.cause)


def finish[W: Sink](var output: Buffered[W]) raises -> W:
    try:
        return output^.into_flushed()
    except failure:
        raise Error(failure.error.cause)


def test_selected_item_identity_and_busy_pool() raises:
    var pool = Pool(List[UInt8](length=4, fill=0))
    var input: List[UInt8] = [2, 0, 3, 2, 1, 10, 2, 1, 20]
    var source = Framed(input^, pool.copy())

    def keep(header: Header) -> Bool:
        return header.kind == 1

    var first = next_selected(source, keep)
    assert_true(Bool(first))
    assert_equal(source.frames, 2)
    assert_equal(pool.state[].returns, 1)
    var record = first.value().decode()
    var address = Int(record.payload.unsafe_ptr())
    assert_equal(address, Int(first.value().lease.item.unsafe_ptr()))
    assert_equal(Int(record.header.value), 10)
    var busy = False
    try:
        var unexpected = pool.checkout()
    except error:
        busy = String(error) == "NoBuffer"
    assert_true(busy)
    _ = record^
    _ = first^

    var second = next_selected(source, keep)
    assert_true(Bool(second))
    assert_equal(Int(second.value().decode().header.value), 20)
    assert_equal(Int(second.value().lease.item.unsafe_ptr()), address)
    _ = second^
    assert_equal(pool.state[].checkouts, pool.state[].returns)


def test_stored_lease_returns_on_store_destruction() raises:
    var pool = Pool(List[UInt8](length=4, fill=0))
    var lease = pool.checkout()
    var address = Int(lease.item.unsafe_ptr())
    var store = Bounded[type_of(lease)](1)
    var refusal = store.insert(lease^)
    assert_true(not refusal)
    assert_true(not pool.state[].slot)
    assert_equal(Int(store.items[0].item.unsafe_ptr()), address)
    store.items[0].item[0] = 77
    _ = store^
    var again = pool.checkout()
    assert_equal(Int(again.item.unsafe_ptr()), address)
    assert_equal(Int(again.item[0]), 77)
    _ = again^
    assert_equal(pool.state[].returns, 2)


def test_index_live_view_and_recovery_move() raises:
    var input: List[UInt8] = [97, 61, 111, 108, 100, 10]
    var address = Int(input.unsafe_ptr())
    var index: Index
    try:
        index = parse(input^)
    except error:
        raise Error(error.message())
    var entry = index.find("a")
    assert_true(Bool(entry))
    assert_equal(Int(entry.value().value.unsafe_ptr()), address + 2)
    # The index keeps all storage alive. Origins do not freeze its bytes.
    index.input[3] = 117
    assert_equal(Int(entry.value().value[1]), 117)
    _ = entry^
    var recovered = index^.into_bytes()
    assert_equal(Int(recovered.unsafe_ptr()), address)
    recovered[2] = 110
    var reparsed: Index
    try:
        reparsed = parse(recovered^)
    except error:
        raise Error(error.message())
    assert_equal(Int(reparsed.find("a").value().value[0]), 110)


@fieldwise_init
struct Step(Copyable, Movable):
    var count: Int
    var error: String


@fieldwise_init
struct Scripted(Sink):
    var memory: Memory
    var steps: List[Step]
    var cursor: Int

    def write_some(mut self, input: Span[UInt8, _]) raises ProgressError -> Int:
        if self.cursor == len(self.steps):
            return self.memory.write_some(input)
        var step = self.steps[self.cursor].copy()
        self.cursor += 1
        var count = 0
        if step.count > 0:
            count = self.memory.write_some(input[: step.count])
        if step.error != "":
            raise ProgressError(count, step.error)
        return count

    def flush(mut self) raises ProgressError:
        self.memory.flush()


def check_combined_drain(
    second_count: Int, second_error: String, expected_error: String
) raises:
    var memory = Memory()
    var steps: List[Step] = [Step(1, ""), Step(second_count, second_error)]
    var output = Buffered(Scripted(memory.copy(), steps^, 0))
    var input: List[UInt8] = [10, 20]
    feed(output, Span(input))
    try:
        var unexpected = output^.into_flushed()
    except failure:
        assert_equal(failure.error.cause, expected_error)
        assert_equal(failure.error.accepted, 1 + second_count)
        assert_equal(failure.output.pending, 1 - second_count)
        if second_count == 0:
            assert_equal(Int(failure.output.pending_view()[0]), 20)
        assert_equal(memory.state[].written, 1 + second_count)
        assert_equal(memory.state[].flushes, 0)
        try:
            var completed = failure^.retry()
        except again:
            raise Error(again.error.cause)
        assert_true(memory.view() == Span(input))
        assert_equal(memory.state[].flushes, 1)
        return
    raise Error("expected drain failure")


def test_combined_prefix_and_zero_progress() raises:
    check_combined_drain(1, "Refused", "Refused")
    check_combined_drain(0, "", "NoProgress")


def test_failed_drain_accepts_no_new_input() raises:
    var memory = Memory(allowance=1)
    var output = Buffered(memory.copy())
    var old: List[UInt8] = [10, 20]
    var new: List[UInt8] = [30]
    feed(output, Span(old))
    var failed = False
    try:
        _ = write_all(output, Span(new))
    except error:
        assert_equal(error.cause, "Refused")
        assert_equal(error.accepted, 0)
        assert_equal(output.pending, 1)
        assert_equal(Int(output.pending_view()[0]), 20)
        assert_equal(memory.state[].written, 1)
        failed = True
    assert_true(failed)
    feed(output, Span(new))
    var completed = finish(output^)
    var expected: List[UInt8] = [10, 20, 30]
    assert_true(memory.view() == Span(expected))
    assert_equal(memory.state[].flushes, 1)


def test_body_failure_discards_suffix_without_flush() raises:
    var memory = Memory()

    def body(mut output: Buffered[Memory]) raises ProcessError -> Int:
        var input: List[UInt8] = [10, 20, 30]
        try:
            _ = write_all(output, Span(input))
        except error:
            raise ProcessError(error.cause, None)
        raise ProcessError("BodyFailed", None)

    try:
        var unexpected = with_buffer[T=Int](Buffered(memory.copy()), body)
    except failure:
        assert_equal(failure.cause, "BodyFailed")
        assert_true(not failure.output)
        var expected: List[UInt8] = [10, 20]
        assert_true(memory.view() == Span(expected))
        assert_equal(memory.state[].flushes, 0)
        return
    raise Error("expected body failure")


@fieldwise_init
struct TrackedSink(Sink):
    var memory: Memory
    var guard: CompletionGuard
    var value_count: ArcPointer[Counter]

    def write_some(mut self, input: Span[UInt8, _]) raises ProgressError -> Int:
        return self.memory.write_some(input)

    def flush(mut self) raises ProgressError:
        if self.value_count[].destroyed != 0:
            raise ProgressError(0, "SuccessDestroyedBeforeFlush")
        self.memory.flush()


def check_completion_lifetime(fail: Bool) raises:
    var value_count = ArcPointer(Counter(0))
    var sink_count = ArcPointer(Counter(0))
    var memory = Memory(flush_failures=1 if fail else 0)
    var sink = TrackedSink(
        memory.copy(), CompletionGuard(sink_count), value_count
    )

    def body(
        mut output: Buffered[TrackedSink],
    ) raises ProcessError {imm value_count} -> CompletionGuard:
        var input: List[UInt8] = [9]
        try:
            _ = write_all(output, Span(input))
        except error:
            raise ProcessError(error.cause, None)
        return CompletionGuard(value_count)

    var completed: Optional[Completed[CompletionGuard, TrackedSink]] = None
    try:
        completed = Optional(
            with_buffer[T=CompletionGuard](Buffered(sink^), body^)
        )
    except failure:
        assert_true(fail)
        assert_equal(failure.cause, "Downstream")
        assert_true(Bool(failure.output))
        assert_equal(value_count[].destroyed, 1)
        assert_equal(sink_count[].destroyed, 0)
        assert_equal(failure.output.value().pending, 0)
        _ = failure^
    if completed:
        assert_true(not fail)
        assert_equal(value_count[].destroyed, 0)
        assert_equal(sink_count[].destroyed, 0)
        _ = completed^
    assert_equal(value_count[].destroyed, 1)
    assert_equal(sink_count[].destroyed, 1)
    assert_equal(memory.state[].flushes, 1)
    assert_equal(memory.state[].written, 1)
    assert_equal(Int(memory.view()[0]), 9)


def test_completion_resource_lifetimes() raises:
    check_completion_lifetime(False)
    check_completion_lifetime(True)


def main() raises:
    TestSuite.discover_tests[__functions_in_module()]().run()
