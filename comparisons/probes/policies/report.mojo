# Compare snapshot and continuing policies through one runtime-closure helper.
# Run with Mojo 1.2.0; see README.md for the observations and limits.

from std.testing import assert_equal


def summarize[F: def(UInt64) -> Bool](values: List[UInt64], keep: F) -> Tuple[Int, UInt64, Bool]:
    var count = 0
    var sum = UInt64(0)
    for value in values:
        var n = value
        if keep(n):
            if UInt64.MAX - sum < n:
                return (count, sum, False)
            count += 1
            sum += n
    return (count, sum, True)


def via_helper[F: def(UInt64) -> Bool](values: List[UInt64], keep: F) -> Tuple[Int, UInt64, Bool]:
    return summarize(values, keep)


def main() raises:
    var min = UInt64(20)

    def select(n: UInt64) {var min} -> Bool:
        return n >= min

    min = UInt64(30)
    var first: List[UInt64] = [10, 25]
    var summary = via_helper(first, select)
    assert_equal(summary[0], 1)
    assert_equal(summary[1], UInt64(25))
    assert_equal(summary[2], True)
    assert_equal(min, UInt64(30))

    var left = 2
    var audit = 2

    def primary(n: UInt64) {mut left} -> Bool:
        if left == 0:
            return False
        left -= 1
        return True

    def audit_first(n: UInt64) {mut audit} -> Bool:
        if audit == 0:
            return False
        audit -= 1
        return n >= 2

    var below: List[UInt64] = [1]
    var overflows: List[UInt64] = [UInt64.MAX, 1, 9]
    var later: List[UInt64] = [7]
    var rejected = via_helper(below, audit_first)
    assert_equal(rejected[0], 0)
    var failed = via_helper(overflows, primary)
    assert_equal(failed[0], 1)
    assert_equal(failed[1], UInt64.MAX)
    assert_equal(failed[2], False)
    var retry = via_helper(later, primary)
    var independent = via_helper(later, audit_first)
    assert_equal(retry[0], 0)
    assert_equal(independent[0], 1)
    assert_equal(independent[1], UInt64(7))
    print("threshold snapshot (1,25); partial (1,max); spent budget and independent audit retained")
