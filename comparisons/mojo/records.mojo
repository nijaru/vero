from std.origin import Origin


@fieldwise_init
struct ParseError(ImplicitlyCopyable):
    var reason: String
    var offset: Int

    def message(self) -> String:
        return self.reason + " at " + String(self.offset) + "\n"


@fieldwise_init
struct Bounds(ImplicitlyCopyable):
    var start: Int
    var equals: Int
    var end: Int


@fieldwise_init
struct Entry[origin: Origin](Copyable, Movable):
    var key: Span[UInt8, Self.origin]
    var value: Span[UInt8, Self.origin]


@fieldwise_init
struct Index(Movable):
    var input: List[UInt8]
    var rows: List[Bounds]

    def entry(self, i: Int) -> Entry[origin_of(self.input)]:
        var bounds = self.rows[i]
        var bytes = Span(self.input)
        return Entry(
            bytes[bounds.start : bounds.equals],
            bytes[bounds.equals + 1 : bounds.end],
        )

    def find(self, key: String) -> Optional[Entry[origin_of(self.input)]]:
        var expected = key.as_bytes()
        for i in range(len(self.rows)):
            var entry = self.entry(i)
            if entry.key == expected:
                return Optional(entry^)
        return None

    def into_bytes(deinit self) -> List[UInt8]:
        return self.input^


def key_byte(byte: UInt8) -> Bool:
    return (
        byte >= 97
        and byte <= 122
        or byte >= 65
        and byte <= 90
        or byte >= 48
        and byte <= 57
        or byte == 95
    )


def parse(var input: List[UInt8]) raises ParseError -> Index:
    var rows = List[Bounds]()
    var start = 0
    var equals = -1
    for i in range(len(input)):
        var byte = input[i]
        if byte == 10:
            if equals < 0:
                raise ParseError("missing equals", start)
            rows.append(Bounds(start, equals, i))
            start = i + 1
            equals = -1
        elif equals < 0:
            if byte == 61 and i > start:
                equals = i
            elif not key_byte(byte):
                raise ParseError("invalid byte", i)
        elif byte < 32 or byte > 126:
            raise ParseError("invalid byte", i)
    if start != len(input):
        raise ParseError("missing newline", len(input))
    return Index(input^, rows^)
