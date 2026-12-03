from std.testing import assert_equal

def lookup(pixel: UInt8, table: Array[UInt8, 256]) -> UInt8:
    return table[Int(pixel)]

def main() raises:
    var curve = Array[UInt8, 256](fill=0)
    for i in range(256):
        curve[i] = UInt8(255 - i)
    var palette = curve.copy()
    curve[0] = UInt8(7)

    for i in range(256):
        assert_equal(lookup(UInt8(i), palette), UInt8(255 - i))
    assert_equal(lookup(UInt8(0), curve), UInt8(7))
    print("snapshot matched all 256 byte indices after editing the source")
