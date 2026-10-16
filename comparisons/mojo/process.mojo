from std.collections import Array
from source import Source, Message, Header, Row, next_selected
from store import Bounded
from output import Buffered, Sink, write_all


@fieldwise_init
struct Stats(ImplicitlyCopyable):
    var accepted: Int
    var sum: Int


@fieldwise_init
struct Config(ImplicitlyCopyable):
    var minimum: UInt8
    var enabled: Bool


struct Audit:
    var calls: Int

    def __init__(out self):
        self.calls = 0

    def account(
        mut self, mut stats: Stats, config: Config, accepted: Bool, value: UInt8
    ):
        self.calls += 1
        if accepted and config.enabled:
            stats.accepted += 1
            stats.sum += Int(value)


@fieldwise_init
struct Report(ImplicitlyCopyable):
    var accepted: Int
    var sum: Int
    var checksum: Int


@fieldwise_init
struct ProcessError(Movable):
    var cause: String
    var refused: Optional[Row]

    def into_run[W: Sink](deinit self) -> RunError[W]:
        return RunError[W](self.cause, self.refused^, None)


@fieldwise_init
struct RunError[W: Sink](Movable):
    var cause: String
    var refused: Optional[Row]
    var output: Optional[Buffered[Self.W]]


@fieldwise_init
struct Completed[T: Movable & Deinitable, W: Sink](Movable):
    var value: Self.T
    var sink: Self.W


def with_buffer[
    W: Sink,
    T: Movable & Deinitable,
    F: def(mut Buffered[W]) raises ProcessError -> T,
](var output: Buffered[W], var body: F) raises RunError[W] -> Completed[T, W]:
    var value: T
    try:
        value = body(output)
    except error:
        # No success exists, and ordinary destruction discards without flush.
        raise error^.into_run[W]()
    var sink: W
    try:
        sink = output^.into_flushed()
    except failure:
        # 'value' is still owned here: its real destructor runs on this path.
        var cause = failure.error.cause
        raise RunError[W](cause, None, Optional(failure^.into_output()))
    return Completed(value^, sink^)


def process_item[
    I: Message,
    W: Sink,
    A: def(mut Stats, Config, Bool, UInt8) -> None,
](
    var item: I,
    mut stats: Stats,
    config: Config,
    account: A,
    mut target: Bounded[Row],
    mut output: Buffered[W],
) raises ProcessError -> Int:
    var header: Header
    var row: Row
    var checksum: Int
    try:
        header = item.inspect()
        account(stats, config, False, header.value)
        row = item.own()
        checksum = item.checksum()
    except error:
        raise ProcessError(String(error), None)
    var refusal = target.insert(row^)
    if refusal:
        var cause = refusal.value().cause
        raise ProcessError(cause, Optional(refusal.take().into_item()))
    var one = Array[UInt8, 1](fill=header.value)
    try:
        _ = write_all(output, Span(one))
    except error:
        raise ProcessError(error.cause, None)
    account(stats, config, True, header.value)
    return checksum


def process[
    S: Source,
    W: Sink,
    A: def(mut Stats, Config, Bool, UInt8) -> None,
    F: def(Header) -> Bool,
](
    mut source: S,
    mut stats: Stats,
    config: Config,
    account: A,
    select_record: F,
    mut target: Bounded[Row],
    mut output: Buffered[W],
) raises ProcessError -> Report:
    var checksum = 0
    while True:
        var item: Optional[S.Item]
        try:
            item = next_selected(source, select_record)
        except error:
            raise ProcessError(String(error), None)
        if not item:
            return Report(stats.accepted, stats.sum, checksum)
        checksum += process_item(
            item.take(), stats, config, account, target, output
        )


def forward_process[
    S: Source,
    W: Sink,
    A: def(mut Stats, Config, Bool, UInt8) -> None,
    F: def(Header) -> Bool,
](
    mut source: S,
    mut stats: Stats,
    config: Config,
    account: A,
    select_record: F,
    mut target: Bounded[Row],
    mut output: Buffered[W],
) raises ProcessError -> Report:
    return process(
        source, stats, config, account, select_record, target, output
    )


def run_processor[
    S: Source, W: Sink
](
    mut source: S,
    mut stats: Stats,
    mut audit: Audit,
    config: Config,
    mut target: Bounded[Row],
    var sink: W,
) raises RunError[W] -> Completed[Report, W]:
    var minimum = config.minimum

    def select_record(header: Header) {imm minimum} -> Bool:
        return header.kind == 1 and header.value >= minimum

    def account(
        mut stats: Stats, config: Config, accepted: Bool, value: UInt8
    ) {mut audit}:
        audit.account(stats, config, accepted, value)

    def body(
        mut output: Buffered[W],
    ) raises ProcessError {
        mut source,
        mut stats,
        mut target,
        imm config,
        imm account,
        imm select_record,
    } -> Report:
        return forward_process(
            source,
            stats,
            config,
            account,
            select_record,
            target,
            output,
        )

    return with_buffer[T=Report](Buffered(sink^), body^)
