def sha256_rotr(var value: UInt32, amount: Int) -> UInt32:
    return (value >> UInt32(amount)) | (value << UInt32(32 - amount))


def sha256_initial_state() -> List[UInt32]:
    var state = List[UInt32]()
    state.append(0x6A09E667)
    state.append(0xBB67AE85)
    state.append(0x3C6EF372)
    state.append(0xA54FF53A)
    state.append(0x510E527F)
    state.append(0x9B05688C)
    state.append(0x1F83D9AB)
    state.append(0x5BE0CD19)
    return state^


def sha256_round_constants() -> List[UInt32]:
    var constants = List[UInt32]()
    constants.append(0x428A2F98)
    constants.append(0x71374491)
    constants.append(0xB5C0FBCF)
    constants.append(0xE9B5DBA5)
    constants.append(0x3956C25B)
    constants.append(0x59F111F1)
    constants.append(0x923F82A4)
    constants.append(0xAB1C5ED5)
    constants.append(0xD807AA98)
    constants.append(0x12835B01)
    constants.append(0x243185BE)
    constants.append(0x550C7DC3)
    constants.append(0x72BE5D74)
    constants.append(0x80DEB1FE)
    constants.append(0x9BDC06A7)
    constants.append(0xC19BF174)
    constants.append(0xE49B69C1)
    constants.append(0xEFBE4786)
    constants.append(0x0FC19DC6)
    constants.append(0x240CA1CC)
    constants.append(0x2DE92C6F)
    constants.append(0x4A7484AA)
    constants.append(0x5CB0A9DC)
    constants.append(0x76F988DA)
    constants.append(0x983E5152)
    constants.append(0xA831C66D)
    constants.append(0xB00327C8)
    constants.append(0xBF597FC7)
    constants.append(0xC6E00BF3)
    constants.append(0xD5A79147)
    constants.append(0x06CA6351)
    constants.append(0x14292967)
    constants.append(0x27B70A85)
    constants.append(0x2E1B2138)
    constants.append(0x4D2C6DFC)
    constants.append(0x53380D13)
    constants.append(0x650A7354)
    constants.append(0x766A0ABB)
    constants.append(0x81C2C92E)
    constants.append(0x92722C85)
    constants.append(0xA2BFE8A1)
    constants.append(0xA81A664B)
    constants.append(0xC24B8B70)
    constants.append(0xC76C51A3)
    constants.append(0xD192E819)
    constants.append(0xD6990624)
    constants.append(0xF40E3585)
    constants.append(0x106AA070)
    constants.append(0x19A4C116)
    constants.append(0x1E376C08)
    constants.append(0x2748774C)
    constants.append(0x34B0BCB5)
    constants.append(0x391C0CB3)
    constants.append(0x4ED8AA4A)
    constants.append(0x5B9CCA4F)
    constants.append(0x682E6FF3)
    constants.append(0x748F82EE)
    constants.append(0x78A5636F)
    constants.append(0x84C87814)
    constants.append(0x8CC70208)
    constants.append(0x90BEFFFA)
    constants.append(0xA4506CEB)
    constants.append(0xBEF9A3F7)
    constants.append(0xC67178F2)
    return constants^


def sha256_append_string(mut buffer: List[UInt8], data: String):
    for index in range(data.byte_length()):
        buffer.append(data.unsafe_ptr()[unsafe_offset=index])


def sha256_hex(data: String) -> String:
    var buffer = List[UInt8]()
    sha256_append_string(buffer, data)
    return sha256_hex_bytes(buffer^)


def sha256_hex_bytes(data: List[UInt8]) -> String:
    # Message length in bits before padding (64-bit big-endian).
    var bit_length = UInt64(len(data)) * 8

    # Padded message: data ++ 0x80 ++ zeros ++ 8-byte big-endian bit length.
    var padded_length = data.byte_length() + 1
    while padded_length % 64 != 56:
        padded_length += 1
    padded_length += 8
    var buffer = List[UInt8]()
    for _zero_index in range(padded_length):
        buffer.append(0)
    for index in range(len(data)):
        buffer[index] = data[index]
    buffer[len(data)] = 0x80
    var length_offset = padded_length - 8
    for shift in range(8):
        buffer[length_offset + shift] = UInt8(
            (bit_length >> UInt64(56 - 8 * shift)) & 0xFF
        )

    var state = sha256_initial_state()
    var schedule = List[UInt32]()
    for _zero_index in range(64):
        schedule.append(0)
    var constants = sha256_round_constants()

    var block_start = 0
    while block_start < padded_length:
        for t in range(16):
            var word = UInt32(0)
            for octet in range(4):
                word = (
                    (word << 8)
                    | buffer[block_start + 4 * t + octet].cast[DType.uint32]()
                )
            schedule[t] = word
        for t in range(16, 64):
            var s0 = (
                sha256_rotr(schedule[t - 15], 7)
                ^ sha256_rotr(schedule[t - 15], 18)
                ^ (schedule[t - 15] >> 3)
            )
            var s1 = (
                sha256_rotr(schedule[t - 2], 17)
                ^ sha256_rotr(schedule[t - 2], 19)
                ^ (schedule[t - 2] >> 10)
            )
            schedule[t] = schedule[t - 16] + s0 + schedule[t - 7] + s1

        var a = state[0]
        var b = state[1]
        var c = state[2]
        var d = state[3]
        var e = state[4]
        var f = state[5]
        var g = state[6]
        var h = state[7]
        for t in range(64):
            var sum1 = (
                sha256_rotr(e, 6) ^ sha256_rotr(e, 11) ^ sha256_rotr(e, 25)
            )
            var choice = (e & f) ^ ((~e) & g)
            var temp1 = h + sum1 + choice + constants[t] + schedule[t]
            var sum0 = (
                sha256_rotr(a, 2) ^ sha256_rotr(a, 13) ^ sha256_rotr(a, 22)
            )
            var majority = (a & b) ^ (a & c) ^ (b & c)
            var temp2 = sum0 + majority
            h = g
            g = f
            f = e
            e = d + temp1
            d = c
            c = b
            b = a
            a = temp1 + temp2
        state[0] = state[0] + a
        state[1] = state[1] + b
        state[2] = state[2] + c
        state[3] = state[3] + d
        state[4] = state[4] + e
        state[5] = state[5] + f
        state[6] = state[6] + g
        state[7] = state[7] + h
        block_start += 64

    var hex_digits = String("0123456789abcdef")
    var digest = String("")
    for index in range(8):
        for byte_index in range(4):
            var byte_value = (
                state[index] >> UInt32(8 * (3 - byte_index))
            ) & 0xFF
            var high = Int((byte_value >> 4) & 0xF)
            var low = Int(byte_value & 0xF)
            digest += String(hex_digits[byte=high : high + 1])
            digest += String(hex_digits[byte=low : low + 1])
    return digest^


def sha256_matches(data: String, expected_hex: String) -> Bool:
    var actual = sha256_hex(data)
    if actual.byte_length() != expected_hex.byte_length():
        return False
    for index in range(actual.byte_length()):
        var a = actual.unsafe_ptr()[unsafe_offset=index].cast[DType.uint32]()
        var e = expected_hex.unsafe_ptr()[unsafe_offset=index].cast[DType.uint32]()
        if a >= 65 and a <= 90:
            a += 32
        if e >= 65 and e <= 90:
            e += 32
        if a != e:
            return False
    return True
