struct SourceId(Copyable, Equatable):
    var raw: Int

    def __init__(out self, raw: Int):
        self.raw = raw

struct LineColumn(Copyable, Equatable):
    var line: Int
    var column: Int

    def __init__(out self, line: Int, column: Int):
        self.line = line
        self.column = column

struct SourceSpan(Copyable, Equatable):
    var source: SourceId
    var start: Int
    var end: Int

    def __init__(out self, var source: SourceId, start: Int, end: Int):
        self.source = source^
        self.start = start
        self.end = end

    def is_valid(self, byte_length: Int) -> Bool:
        return self.start >= 0 and self.start <= self.end and self.end <= byte_length

struct SourceFile:
    var id: SourceId
    var text: String
    var line_starts: List[Int]

    def __init__(out self, var id: SourceId, var text: String):
        self.id = id^
        self.text = text^
        self.line_starts = [0]

        var offset = 0
        for codepoint in self.text.codepoint_slices():
            offset += codepoint.byte_length()
            if codepoint == "\n":
                self.line_starts.append(offset)

    def byte_length(self) -> Int:
        return self.text.byte_length()

    def line_column(self, byte_offset: Int) -> LineColumn:
        var offset = byte_offset
        if offset < 0:
            offset = 0
        if offset > self.byte_length():
            offset = self.byte_length()

        var line_index = 0
        for index in range(len(self.line_starts)):
            if self.line_starts[index] <= offset:
                line_index = index
        return LineColumn(
            line_index + 1,
            offset - self.line_starts[line_index] + 1,
        )

struct NameInterner(Movable):
    var names: List[String]

    def __init__(out self):
        self.names = []

    def intern(mut self, var name: String) -> Int:
        for index in range(len(self.names)):
            if self.names[index] == name:
                return index
        self.names.append(name^)
        return len(self.names) - 1

    def get(self, index: Int) -> String:
        return self.names[index].copy()
