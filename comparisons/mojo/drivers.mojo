from std.memory import ArcPointer
from source import Pool, Framed, Row
from store import Bounded
from output import Memory, PrefixError, Buffered, Sink, write_all
from process import (
    Stats,
    Audit,
    Config,
    ProcessError,
    Completed,
    Report,
    run_processor,
    with_buffer,
)


def numbers(bytes: Span[UInt8, _]) -> String:
    var result = String("[")
    for i in range(len(bytes)):
        if i != 0:
            result += ","
        result += String(Int(bytes[i]))
    return result + "]"


def boolean(value: Bool) -> String:
    return "true" if value else "false"


def row_json(row: Row) -> String:
    return (
        '{"value":'
        + String(Int(row.value))
        + ',"payload":'
        + numbers(Span(row.payload))
        + "}"
    )


def rows_json(rows: List[Row]) -> String:
    var result = String("[")
    for i in range(len(rows)):
        if i != 0:
            result += ","
        result += row_json(rows[i])
    return result + "]"


def pool_reusable(mut pool: Pool[List[UInt8]]) -> Bool:
    try:
        var lease = pool.checkout()
        _ = lease^
        return True
    except:
        return False


def set_sentinel(mut pool: Pool[List[UInt8]]) raises:
    var lease = pool.checkout()
    lease.item[3] = 99


def check_sentinel(mut pool: Pool[List[UInt8]]) raises -> Bool:
    var lease = pool.checkout()
    return lease.item[3] == 99


def pipeline_records(name: String, var input: List[UInt8]) raises -> String:
    var pool = Pool(List[UInt8](length=4, fill=0))
    var source = Framed(input^, pool.copy())
    var minimum = UInt8(20 if name == "threshold" else 10)
    var stats = Stats(0, 0)
    var audit = Audit()
    var config = Config(minimum, True)
    var rows = Bounded[Row](1 if name == "refused_item" else 8)
    var memory = Memory()
    var completed: Completed[Report, Memory]
    try:
        completed = run_processor(
            source, stats, audit, config, rows, memory.copy()
        )
    except failure:
        var reusable = pool_reusable(pool)
        if failure.refused:
            return (
                '{"error":"'
                + failure.cause
                + '","refused":'
                + row_json(failure.refused.value())
                + ',"rows":'
                + rows_json(rows.items)
                + ',"accepted":'
                + String(stats.accepted)
                + ',"sum":'
                + String(stats.sum)
                + ',"audit_calls":'
                + String(audit.calls)
                + ',"output":'
                + numbers(memory.view())
                + ',"pool_reusable":'
                + boolean(reusable)
                + "}"
            )
        return (
            '{"error":"'
            + failure.cause
            + '","cursor":'
            + String(source.cursor)
            + ',"rows":'
            + rows_json(rows.items)
            + ',"output":'
            + numbers(memory.view())
            + ',"pool_reusable":'
            + boolean(reusable)
            + "}"
        )
    set_sentinel(pool)
    var reused = check_sentinel(pool)
    var backing = pool.close()
    return (
        '{"accepted":'
        + String(completed.value.accepted)
        + ',"sum":'
        + String(completed.value.sum)
        + ',"checksum":'
        + String(completed.value.checksum)
        + ',"audit_calls":'
        + String(audit.calls)
        + ',"frames":'
        + String(source.frames)
        + ',"rows":'
        + rows_json(rows.items)
        + ',"output":'
        + numbers(memory.view())
        + ',"flushes":'
        + String(memory.state[].flushes)
        + ',"reused":'
        + boolean(reused)
        + ',"backing":'
        + String(Int(backing[3]))
        + ',"checkouts":'
        + String(pool.state[].checkouts)
        + ',"returns":'
        + String(pool.state[].returns)
        + "}"
    )


def borrowed_refusal() raises -> String:
    var pool = Pool(List[UInt8](length=4, fill=0))
    var lease = pool.checkout()
    var address = Int(lease.item.unsafe_ptr())
    var target = Bounded[type_of(lease)](0)
    var refusal = target.insert(lease^)
    if not refusal:
        raise Error("expected refusal")
    var actual = refusal.take().into_item()
    var identity = Int(actual.item.unsafe_ptr()) == address
    actual.item[0] = 7
    _ = actual^
    var again = pool.checkout()
    var reused = Int(again.item.unsafe_ptr()) == address
    var value = again.item[0]
    _ = again^
    var backing = pool.close()
    return (
        '{"refused_identity":'
        + boolean(identity)
        + ',"reused":'
        + boolean(reused)
        + ',"value":'
        + String(Int(value))
        + "}"
    )


def retry_output[W: Sink](var sink: W, memory: Memory) raises -> String:
    var output = Buffered(sink^)
    var input: List[UInt8] = [10, 20]
    try:
        _ = write_all(output, Span(input))
    except error:
        raise Error(error.cause)
    try:
        var completed = output^.into_flushed()
    except failure:
        var accepted = memory.state[].written
        var pending = numbers(failure.output.pending_view())
        try:
            var completed = failure^.retry()
        except again:
            raise Error(again.error.cause)
        return (
            '{"accepted_before_retry":'
            + String(accepted)
            + ',"pending_before_retry":'
            + pending
            + ',"output":'
            + numbers(memory.view())
            + ',"flushes":'
            + String(memory.state[].flushes)
            + "}"
        )
    raise Error("expected failed completion")


@fieldwise_init
struct Counter(Movable):
    var destroyed: Int


@fieldwise_init
struct CompletionGuard(Movable):
    var counter: ArcPointer[Counter]

    def __deinit__(deinit self):
        self.counter[].destroyed += 1


def completion_failure() raises -> String:
    var counter = ArcPointer(Counter(0))
    var memory = Memory(flush_failures=1)

    def body(
        mut writer: Buffered[Memory],
    ) raises ProcessError {imm counter} -> CompletionGuard:
        var input: List[UInt8] = [9]
        try:
            _ = write_all(writer, Span(input))
        except error:
            raise ProcessError(error.cause, None)
        return CompletionGuard(counter)

    try:
        var completed = with_buffer[T=CompletionGuard](
            Buffered(memory.copy()), body^
        )
    except failure:
        if not failure.output:
            raise Error("expected completion failure")
        return (
            '{"output":'
            + numbers(memory.view())
            + ',"destroyed":'
            + String(counter[].destroyed)
            + ',"flushes":'
            + String(memory.state[].flushes)
            + ',"pending":'
            + numbers(failure.output.value().pending_view())
            + "}"
        )
    raise Error("expected completion failure")


def run_pipeline(name: String, var input: List[UInt8]) raises -> String:
    if name == "borrowed_refusal":
        return borrowed_refusal()
    if name == "completion_failure_destroys_success":
        return completion_failure()
    if (
        name == "partial_write_retry"
        or name == "error_with_prefix_retry"
        or name == "empty_buffer_retries_flush"
    ):
        var memory = Memory(
            allowance=1 if name == "partial_write_retry" else -1,
            flush_failures=1 if name == "empty_buffer_retries_flush" else 0,
        )
        if name == "error_with_prefix_retry":
            return retry_output(PrefixError(memory.copy()), memory)
        return retry_output(memory.copy(), memory)
    if (
        name == "success"
        or name == "threshold"
        or name == "refused_item"
        or name == "parse_error_returns_buffer"
        or name == "too_long_returns_buffer"
        or name == "truncated_returns_buffer"
    ):
        return pipeline_records(name, input^)
    raise Error("unknown pipeline case")
