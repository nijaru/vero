@fieldwise_init
struct Refused[T: Movable & Deinitable](Movable):
    var item: Self.T
    var cause: String

    def into_item(deinit self) -> Self.T:
        return self.item^


struct Bounded[T: Movable & Deinitable](Movable):
    var items: List[Self.T]
    var limit: Int

    def __init__(out self, limit: Int):
        self.items = List[Self.T](capacity=limit)
        self.limit = limit

    def insert(mut self, var item: Self.T) -> Optional[Refused[Self.T]]:
        if len(self.items) == self.limit:
            return Optional(Refused(item^, "Policy"))
        self.items.append(item^)
        return None
