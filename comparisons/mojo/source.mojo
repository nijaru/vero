from std.memory import ArcPointer
from std.origin import Origin


@fieldwise_init
struct PoolState[T: Movable & Deinitable](Movable):
    var slot: Optional[Self.T]
    var checkouts: Int
    var returns: Int
    var closed: Bool


struct Pool[T: Movable & Deinitable](Copyable, Movable):
    # Copies share protocol state, never the scratch payload.
    var state: ArcPointer[PoolState[Self.T]]

    def __init__(out self, var item: Self.T):
        self.state = ArcPointer(PoolState(Optional(item^), 0, 0, False))

    def checkout(mut self) raises -> Lease[Self.T]:
        if self.state[].closed or not self.state[].slot:
            raise Error("NoBuffer")
        self.state[].checkouts += 1
        return Lease(self.state, self.state[].slot.take())

    def close(mut self) raises -> Self.T:
        if self.state[].closed or not self.state[].slot:
            raise Error("NoBuffer")
        self.state[].closed = True
        return self.state[].slot.take()


@fieldwise_init
struct Lease[T: Movable & Deinitable](Movable):
    var pool: ArcPointer[PoolState[Self.T]]
    var item: Self.T

    def __deinit__(deinit self):
        self.pool[].slot = Optional(self.item^)
        self.pool[].returns += 1


@fieldwise_init
struct Header(ImplicitlyCopyable):
    var kind: UInt8
    var value: UInt8


@fieldwise_init
struct Row(Copyable, Movable):
    var value: UInt8
    var payload: List[UInt8]


@fieldwise_init
struct Record[origin: Origin](Copyable, Movable):
    var header: Header
    var payload: Span[UInt8, Self.origin]

    def own(self) -> Row:
        # The only application payload copy: selected frame -> stored row.
        return Row(self.header.value, List(self.payload))

    def checksum(self) -> Int:
        var total = 0
        for byte in self.payload:
            total += Int(byte)
        return total


trait Message(Deinitable, Movable):
    def inspect(self) raises -> Header:
        ...

    def own(self) raises -> Row:
        ...

    def checksum(self) raises -> Int:
        ...


@fieldwise_init
struct Frame(Message):
    var lease: Lease[List[UInt8]]
    var length: Int

    def decode(self) raises -> Record[origin_of(self.lease.item)]:
        if self.length != 2:
            raise Error("WrongLength")
        var payload = Span(self.lease.item)[: self.length]
        return Record(Header(payload[0], payload[1]), payload)

    def inspect(self) raises -> Header:
        return self.decode().header

    def own(self) raises -> Row:
        return self.decode().own()

    def checksum(self) raises -> Int:
        return self.decode().checksum()


trait Source(Deinitable, Movable):
    comptime Item: Message

    def next(mut self) raises -> Optional[Self.Item]:
        ...


struct Framed(Source):
    comptime Item = Frame

    var input: List[UInt8]
    var cursor: Int
    var frames: Int
    var pool: Pool[List[UInt8]]

    def __init__(out self, var input: List[UInt8], var pool: Pool[List[UInt8]]):
        self.input = input^
        self.cursor = 0
        self.frames = 0
        self.pool = pool^

    def next(mut self) raises -> Optional[Self.Item]:
        if self.cursor == len(self.input):
            return None
        var length = Int(self.input[self.cursor])
        self.cursor += 1
        var lease = self.pool.checkout()
        if length > len(lease.item):
            raise Error("TooLong")
        if length > len(self.input) - self.cursor:
            raise Error("Truncated")
        for i in range(length):
            lease.item[i] = self.input[self.cursor + i]
        self.cursor += length
        self.frames += 1
        return Optional(Frame(lease^, length))


def next_selected[
    S: Source, F: def(Header) -> Bool
](mut source: S, select_record: F,) raises -> Optional[S.Item]:
    while True:
        var item = source.next()
        if not item:
            return None
        if select_record(item.value().inspect()):
            return item^
        # Destruction returns rejected scratch before the next source call.
