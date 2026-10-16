# Compile-rejection control, not an executable dangling-view probe.
from records import parse, Index


def main() raises:
    var input: List[UInt8] = [97, 61, 111, 108, 100, 10]
    var index: Index
    try:
        index = parse(input^)
    except error:
        raise Error(error.message())
    var entry = index.find("a")
    var recovered = index^.into_bytes()
    recovered[2] = 110
    print(entry.value().value[0])
