# Mojo 1.2.0: owned formatting and a deferred template do not capture alike.

from std.testing import assert_equal

def main() raises:
    var found: UInt8 = 10
    var snapshot = hex(found)
    var delayed = t"found={found}"
    assert_equal(String(delayed), "found=10")
    found = UInt8(80)
    assert_equal(snapshot, "0xa")
    assert_equal(String(delayed), "found=80")
    assert_equal(hex(UInt8(10), prefix=""), "a")
    print("owned hex retains 0xa; deferred t-string reads 80 after the edit")
