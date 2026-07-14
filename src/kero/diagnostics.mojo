from kero.source import SourceSpan


struct Diagnostic(Movable):
    var code: String
    var span: SourceSpan
    var message: String

    def __init__(out self, var code: String, var span: SourceSpan, var message: String):
        self.code = code^
        self.span = span^
        self.message = message^

struct DiagnosticBag(Movable):
    var records: List[Diagnostic]

    def __init__(out self):
        self.records = []

    def add(mut self, var diagnostic: Diagnostic):
        self.records.append(diagnostic^)

    def count(self) -> Int:
        return len(self.records)
