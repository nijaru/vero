from std.memory import bitcast
from std.testing import assert_equal


def pairwise[dtype: DType](input: List[Scalar[dtype]], gain: Scalar[dtype]) -> Scalar[dtype]:
    var nodes = List[Scalar[dtype]](capacity=len(input))
    for i in range(len(input)):
        nodes.append(input[i] * gain)
    if len(nodes) == 0:
        return 0
    var n = len(nodes)
    while n > 1:
        var pairs = n // 2
        for i in range(pairs):
            nodes[i] = nodes[2 * i] + nodes[2 * i + 1]
        if n % 2 != 0:
            nodes[pairs] = nodes[n - 1]
        n = pairs + n % 2
    return nodes[0]


def serial[dtype: DType](input: List[Scalar[dtype]], gain: Scalar[dtype]) -> Scalar[dtype]:
    var sum = Scalar[dtype](0)
    for i in range(len(input)):
        sum += input[i] * gain
    return sum


def main() raises:
    var a = Float32(67108864)
    var input: List[Float32] = [a, 1, -a, 1, 0.25]
    var adjacent = pairwise(input, 1)
    var left_fold = serial(input, 1)
    var split_prefix = SIMD[DType.float32, 4](a, 1, -a, 1).reduce_add()
    var split_with_tail = split_prefix + input[4]
    assert_equal(adjacent, 0.25)
    assert_equal(left_fold, 1.25)
    assert_equal(split_with_tail, 2.25)

    var wide_a = Float64(1 << 55)
    var wide: List[Float64] = [wide_a, 1, -wide_a, 1, 0.25]
    assert_equal(pairwise(wide, 1), 0.25)
    assert_equal(serial(wide, 1), 1.25)

    var empty = List[Float32]()
    var minus_zero = Float32(from_bits=UInt32(0x80000000))
    var smallest = Float32(from_bits=UInt32(1))
    var thin = Float32(from_bits=UInt32(0x00800000))
    assert_equal(bitcast[.uint32](pairwise(empty, 1)), UInt32(0))
    assert_equal(bitcast[.uint32](pairwise([minus_zero], 1)), UInt32(0x80000000))
    assert_equal(bitcast[.uint32](pairwise([minus_zero, minus_zero, minus_zero], 1)), UInt32(0x80000000))
    assert_equal(bitcast[.uint32](pairwise([smallest, smallest], 1)), UInt32(2))
    assert_equal(bitcast[.uint32](pairwise([thin], 0.5)), UInt32(0x00400000))
    var near_up = Float32(from_bits=UInt32(0x3f800001))
    var near_down = Float32(from_bits=UInt32(0x3f7ffffe))
    assert_equal(bitcast[.uint32](pairwise([near_up, -near_up], near_down)), UInt32(0))
    print("f32 adjacent:", adjacent, "serial:", left_fold, "SIMD prefix plus tail:", split_with_tail)
    print("f64 adjacent and serial checks passed")
    print("empty, signed-zero carry, and gradual underflow checks passed")
