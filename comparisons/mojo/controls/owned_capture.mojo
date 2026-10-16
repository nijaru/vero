# Unqualified optimizer-sensitive owned capture through the completion API.
# Non-owning instrumentation keeps the counter alive even if deinit repeats.
from std.memory import Pointer
from std.origin import MutOrigin
from std.testing import assert_equal
from output import Memory, Buffered, write_all
from process import ProcessError, with_buffer


@fieldwise_init
struct Guard[origin: MutOrigin](Movable):
    var counter: Pointer[Int, Self.origin]

    def __deinit__(deinit self):
        self.counter[] += 1


def main() raises:
    var counter = 0
    comptime G = Guard[origin_of(counter)]
    var held = Optional(Guard(Pointer(to=counter)))
    var live_count: Int

    def body(
        mut output: Buffered[Memory],
    ) raises ProcessError {var held^} -> G:
        var input: List[UInt8] = [9]
        try:
            _ = write_all(output, Span(input))
        except error:
            raise ProcessError(error.cause, None)
        return held.take()

    try:
        var completed = with_buffer[T=G](Buffered(Memory()), body^)
        live_count = counter
        print("while success is alive:", live_count)
        _ = completed^
    except failure:
        raise Error(failure.cause)
    print("after success destruction:", counter)
    assert_equal(live_count, 0)
    assert_equal(counter, 1)
    _ = counter
