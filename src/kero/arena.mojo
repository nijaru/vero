struct SyntaxId(Copyable, Equatable):
    var raw: Int

    def __init__(out self, raw: Int):
        self.raw = raw

struct DefId(Copyable, Equatable):
    var raw: Int

    def __init__(out self, raw: Int):
        self.raw = raw


struct ModuleId(Copyable, Equatable):
    var raw: Int

    def __init__(out self, raw: Int):
        self.raw = raw


struct ScopeId(Copyable, Equatable):
    var raw: Int

    def __init__(out self, raw: Int):
        self.raw = raw


struct TypeId(Copyable, Equatable):
    var raw: Int

    def __init__(out self, raw: Int):
        self.raw = raw


struct PlaceId(Copyable, Equatable):
    var raw: Int

    def __init__(out self, raw: Int):
        self.raw = raw

struct Arena(Movable):
    var next_id: Int

    def __init__(out self):
        self.next_id = 0

    def allocate(mut self) -> Int:
        var result = self.next_id
        self.next_id += 1
        return result

    def syntax(mut self) -> SyntaxId:
        return SyntaxId(self.allocate())

    def definition(mut self) -> DefId:
        return DefId(self.allocate())

    def module(mut self) -> ModuleId:
        return ModuleId(self.allocate())

    def scope(mut self) -> ScopeId:
        return ScopeId(self.allocate())

    def type(mut self) -> TypeId:
        return TypeId(self.allocate())

    def place(mut self) -> PlaceId:
        return PlaceId(self.allocate())
