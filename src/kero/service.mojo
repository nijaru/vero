from kero.diagnostics import Diagnostic, DiagnosticBag
from kero.formatter import format_source
from kero.parser import parse_source
from kero.source import SourceFile, SourceId, SourceSpan
from kero.syntax import SyntaxToken, SyntaxTree


struct DocumentState(Movable):
    var uri: String
    var text: String
    var source: SourceId
    var revision: Int
    var document_id: Int
    var open: Bool

    def __init__(
        out self,
        var uri: String,
        var text: String,
        source: SourceId,
        revision: Int,
        document_id: Int,
    ):
        self.uri = uri^
        self.text = text^
        self.source = source.copy()
        self.revision = revision
        self.document_id = document_id
        self.open = True


struct TextEdit(Movable):
    var start: Int
    var end: Int
    var replacement: String

    def __init__(out self, start: Int, end: Int, var replacement: String):
        self.start = start
        self.end = end
        self.replacement = replacement^


struct ServiceResponse(Movable):
    var revision: Int
    var document_id: Int
    var stale: Bool
    var data: String
    var diagnostics: DiagnosticBag
    var edits: List[TextEdit]

    def __init__(out self, revision: Int, document_id: Int, stale: Bool):
        self.revision = revision
        self.document_id = document_id
        self.stale = stale
        self.data = String("")
        self.diagnostics = DiagnosticBag()
        self.edits = []

    def is_valid(self) -> Bool:
        return not self.stale and len(self.diagnostics.records) == 0


struct SemanticService(Movable):
    var documents: List[DocumentState]
    var next_document_id: Int

    def __init__(out self):
        self.documents = []
        self.next_document_id = 1

    def open_document(mut self, var uri: String, var text: String, revision: Int):
        var existing = self.find_document(uri)
        if existing >= 0:
            self.documents[existing].text = text^
            self.documents[existing].revision = revision
            self.documents[existing].open = True
            return
        var document_id = self.next_document_id
        self.next_document_id += 1
        self.documents.append(
            DocumentState(
                uri^,
                text^,
                SourceId(document_id),
                revision,
                document_id,
            )
        )

    def change_document(
        mut self,
        var uri: String,
        var text: String,
        revision: Int,
    ) -> ServiceResponse:
        var index = self.find_document(uri)
        if index < 0:
            var missing = ServiceResponse(revision, 0, False)
            missing.diagnostics.add(
                Diagnostic(
                    "L6001",
                    SourceSpan(SourceId(0), 0, 0),
                    "cannot change a document that is not open",
                )
            )
            return missing^
        if revision <= self.documents[index].revision:
            return self.stale_response(index, revision)
        self.documents[index].text = text^
        self.documents[index].revision = revision
        return ServiceResponse(revision, self.documents[index].document_id, False)

    def close_document(mut self, uri: String):
        var index = self.find_document(uri)
        if index >= 0:
            self.documents[index].open = False

    def check(self, uri: String, revision: Int) -> ServiceResponse:
        var response = self.prepare(uri, revision)
        if response.stale or len(response.diagnostics.records) > 0:
            return response^
        var index = self.find_document(uri)
        var source = SourceFile(
            self.documents[index].source.copy(),
            self.documents[index].text.copy(),
        )
        var tree = parse_source(source)
        copy_diagnostics(response.diagnostics, tree)
        response.data = String("syntax=") + String(len(tree.nodes))
        return response^

    def hover(self, uri: String, revision: Int, offset: Int) -> ServiceResponse:
        var response = self.prepare(uri, revision)
        if response.stale or len(response.diagnostics.records) > 0:
            return response^
        var tree = self.parse(uri)
        var token = token_at(tree.lexed.tokens, offset)
        if token >= 0:
            response.data = tree.lexed.tokens[token].text.copy()
        return response^

    def definition(self, uri: String, revision: Int, offset: Int) -> ServiceResponse:
        var response = self.prepare(uri, revision)
        if response.stale or len(response.diagnostics.records) > 0:
            return response^
        var tree = self.parse(uri)
        var token = token_at(tree.lexed.tokens, offset)
        if token < 0:
            return response^
        var name = tree.lexed.tokens[token].text
        for index in range(len(tree.lexed.tokens)):
            if tree.lexed.tokens[index].kind == "WORD" and tree.lexed.tokens[index].text == name:
                response.edits.append(
                    TextEdit(
                        tree.lexed.tokens[index].span.start,
                        tree.lexed.tokens[index].span.end,
                        String(""),
                    )
                )
                break
        return response^

    def completion(self, uri: String, revision: Int) -> ServiceResponse:
        var response = self.prepare(uri, revision)
        if response.stale or len(response.diagnostics.records) > 0:
            return response^
        var tree = self.parse(uri)
        var names: List[String] = []
        for index in range(len(tree.lexed.tokens)):
            if tree.lexed.tokens[index].kind == "WORD":
                var name = tree.lexed.tokens[index].text.copy()
                if not contains_string(names, name):
                    names.append(name^)
        sort_strings(names)
        for index in range(len(names)):
            response.data += names[index] + "\n"
        return response^

    def rename(self, uri: String, revision: Int, offset: Int, replacement: String) -> ServiceResponse:
        var response = self.prepare(uri, revision)
        if response.stale or len(response.diagnostics.records) > 0:
            return response^
        var tree = self.parse(uri)
        var token = token_at(tree.lexed.tokens, offset)
        if token < 0:
            return response^
        var name = tree.lexed.tokens[token].text
        for index in range(len(tree.lexed.tokens)):
            if tree.lexed.tokens[index].kind == "WORD" and tree.lexed.tokens[index].text == name:
                response.edits.append(
                    TextEdit(
                        tree.lexed.tokens[index].span.start,
                        tree.lexed.tokens[index].span.end,
                        replacement.copy(),
                    )
                )
        return response^

    def format(self, uri: String, revision: Int) -> ServiceResponse:
        var response = self.prepare(uri, revision)
        if response.stale or len(response.diagnostics.records) > 0:
            return response^
        var index = self.find_document(uri)
        var source = SourceFile(
            self.documents[index].source.copy(),
            self.documents[index].text.copy(),
        )
        response.data = format_source(source)
        return response^

    def fix(self, uri: String, revision: Int) -> ServiceResponse:
        var response = self.check(uri, revision)
        if response.stale:
            return response^
        response.data = String("no applicable source-only fix")
        return response^

    def parse(self, uri: String) -> SyntaxTree:
        var index = self.find_document(uri)
        var source = SourceFile(
            self.documents[index].source.copy(),
            self.documents[index].text.copy(),
        )
        return parse_source(source)

    def prepare(self, uri: String, revision: Int) -> ServiceResponse:
        var index = self.find_document(uri)
        if index < 0:
            var missing = ServiceResponse(revision, 0, False)
            missing.diagnostics.add(
                Diagnostic(
                    "L6001",
                    SourceSpan(SourceId(0), 0, 0),
                    "document is not open",
                )
            )
            return missing^
        if not self.documents[index].open or revision != self.documents[index].revision:
            return self.stale_response(index, revision)
        return ServiceResponse(revision, self.documents[index].document_id, False)

    def stale_response(self, index: Int, revision: Int) -> ServiceResponse:
        var response = ServiceResponse(
            self.documents[index].revision,
            self.documents[index].document_id,
            True,
        )
        response.diagnostics.add(
            Diagnostic(
                "L6002",
                SourceSpan(self.documents[index].source.copy(), 0, 0),
                "request revision is stale and cannot publish a partial result",
            )
        )
        return response^

    def find_document(self, uri: String) -> Int:
        for index in range(len(self.documents)):
            if self.documents[index].uri == uri:
                return index
        return -1


def copy_diagnostics(mut destination: DiagnosticBag, tree: SyntaxTree):
    for index in range(len(tree.lexed.layout.diagnostics.records)):
        destination.add(
            Diagnostic(
                tree.lexed.layout.diagnostics.records[index].code.copy(),
                tree.lexed.layout.diagnostics.records[index].span.copy(),
                tree.lexed.layout.diagnostics.records[index].message.copy(),
            )
        )


def token_at(tokens: List[SyntaxToken], offset: Int) -> Int:
    for index in range(len(tokens)):
        if tokens[index].span.start <= offset and offset < tokens[index].span.end:
            if tokens[index].kind == "WORD":
                return index
    return -1


def contains_string(values: List[String], value: String) -> Bool:
    for index in range(len(values)):
        if values[index] == value:
            return True
    return False


def sort_strings(mut values: List[String]):
    for index in range(len(values)):
        var smallest = index
        for candidate in range(index + 1, len(values)):
            if values[candidate] < values[smallest]:
                smallest = candidate
        if smallest != index:
            var value = values[index].copy()
            values[index] = values[smallest].copy()
            values[smallest] = value^
