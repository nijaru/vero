from std.origin import Origin


def payload[o: Origin](page: Span[UInt8, o]) raises -> Span[UInt8, o]:
    if len(page) != 8 or page[0] != 80:
        raise Error("invalid header")
    var end = 3 + (Int(page[1]) << 8) + Int(page[2])
    if end > len(page):
        raise Error("short payload")
    return page[3:end]


def inspect(page: List[UInt8]) raises -> UInt8:
    return payload(Span(page))[0]


def main() raises:
    var page: List[UInt8] = [80, 0, 2, 65, 66, 0, 0, 0]
    var first = inspect(page)
    var edit = payload(Span(page))
    edit[0] = 67
    print(first, page[3])
