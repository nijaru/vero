from std.collections import Array
from std.memory import ArcPointer


@fieldwise_init
struct ProgressError(ImplicitlyCopyable):
    var accepted: Int
    var cause: String


trait ProgressWriter:
    def write_some(mut self, input: Span[UInt8, _]) raises ProgressError -> Int:
        ...


trait Sink(Deinitable, Movable, ProgressWriter):
    def flush(mut self) raises ProgressError:
        ...


def write_all[
    W: ProgressWriter
](mut writer: W, input: Span[UInt8, _]) raises ProgressError -> Int:
    var done = 0
    while done < len(input):
        var count: Int
        try:
            count = writer.write_some(input[done:])
        except error:
            if error.accepted < 0 or error.accepted > len(input) - done:
                raise ProgressError(done, "InvalidProgress")
            raise ProgressError(done + error.accepted, error.cause)
        if count < 0 or count > len(input) - done:
            raise ProgressError(done, "InvalidProgress")
        if count == 0:
            raise ProgressError(done, "NoProgress")
        done += count
    return done


@fieldwise_init
struct MemoryState(Movable):
    var bytes: Array[UInt8, 8]
    var written: Int
    var allowance: Int
    var flush_failures: Int
    var flushes: Int
    var max_each: Int


struct Memory(Copyable, Sink):
    # Reference semantics let observation survive an adapter's destruction.
    var state: ArcPointer[MemoryState]

    def __init__(
        out self,
        allowance: Int = -1,
        flush_failures: Int = 0,
        max_each: Int = 1,
    ):
        self.state = ArcPointer(
            MemoryState(
                Array[UInt8, 8](fill=0),
                0,
                allowance,
                flush_failures,
                0,
                max_each,
            )
        )

    def write_some(mut self, input: Span[UInt8, _]) raises ProgressError -> Int:
        if len(input) == 0:
            return 0
        ref state = self.state[]
        if state.allowance == 0:
            state.allowance = -1
            raise ProgressError(0, "Refused")
        var count = min(len(input), 8 - state.written, state.max_each)
        if state.allowance > 0:
            count = min(count, state.allowance)
        if count == 0:
            raise ProgressError(0, "NoSpace")
        for i in range(count):
            state.bytes[state.written + i] = input[i]
        state.written += count
        if state.allowance > 0:
            state.allowance -= count
        return count

    def flush(mut self) raises ProgressError:
        self.state[].flushes += 1
        if self.state[].flush_failures > 0:
            self.state[].flush_failures -= 1
            raise ProgressError(0, "Downstream")

    def view(self) -> Span[UInt8, origin_of(self.state[].bytes)]:
        return Span(self.state[].bytes)[: self.state[].written]


struct PrefixError[W: Sink](Sink):
    var sink: Self.W
    var armed: Bool

    def __init__(out self, var sink: Self.W):
        self.sink = sink^
        self.armed = True

    def write_some(mut self, input: Span[UInt8, _]) raises ProgressError -> Int:
        if self.armed and len(input) > 0:
            self.armed = False
            var count = self.sink.write_some(input[:1])
            raise ProgressError(count, "Refused")
        return self.sink.write_some(input)

    def flush(mut self) raises ProgressError:
        self.sink.flush()


struct Buffered[W: Sink](Movable, ProgressWriter):
    var sink: Self.W
    var bytes: Array[UInt8, 2]
    var pending: Int

    def __init__(out self, var sink: Self.W):
        self.sink = sink^
        self.bytes = Array[UInt8, 2](fill=0)
        self.pending = 0

    def discard_prefix(mut self, count: Int):
        for i in range(self.pending - count):
            self.bytes[i] = self.bytes[count + i]
        self.pending -= count

    def drain(mut self) raises ProgressError -> Int:
        var sent: Int
        try:
            sent = write_all(self.sink, Span(self.bytes)[: self.pending])
        except error:
            self.discard_prefix(error.accepted)
            raise error
        self.discard_prefix(sent)
        return sent

    def write_some(mut self, input: Span[UInt8, _]) raises ProgressError -> Int:
        if len(input) == 0:
            return 0
        if self.pending == 2:
            try:
                _ = self.drain()
            except error:
                # Progress here concerns OLD bytes, not the new caller's input.
                raise ProgressError(0, error.cause)
        var count = min(len(input), 2 - self.pending)
        for i in range(count):
            self.bytes[self.pending + i] = input[i]
        self.pending += count
        return count

    def flush(mut self) raises ProgressError:
        _ = self.drain()
        self.sink.flush()

    def pending_view(self) -> Span[UInt8, origin_of(self.bytes)]:
        return Span(self.bytes)[: self.pending]

    def into_flushed(deinit self) raises FinishError[Self.W] -> Self.W:
        try:
            self.flush()
        except error:
            raise FinishError(self^, error)
        return self.sink^


@fieldwise_init
struct FinishError[W: Sink](Movable):
    var output: Buffered[Self.W]
    var error: ProgressError

    def into_output(deinit self) -> Buffered[Self.W]:
        return self.output^

    def retry(deinit self) raises Self -> Self.W:
        return self.output^.into_flushed()
