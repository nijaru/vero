//! Metal Shading Language entry ABI and platform primitives.
pub(super) const PRELUDE: &str = r#"
#include <metal_stdlib>
#pragma clang fp contract(off)
using namespace metal;
#define VERO_DEVICE device
#define VERO_SHARED threadgroup
#define VERO_SHARED_PTR threadgroup
#define VERO_LOCAL thread
#define VERO_FN inline
#define VERO_SYNC() threadgroup_barrier(mem_flags::mem_threadgroup)
#define VERO_ATOMIC atomic_uint
inline void vero_clear(threadgroup atomic_uint& bin) { atomic_store_explicit(&bin, 0u, memory_order_relaxed); }
inline void vero_inc(threadgroup atomic_uint& bin) { atomic_fetch_add_explicit(&bin, 1u, memory_order_relaxed); }
inline uint vero_count(threadgroup atomic_uint& bin) { return atomic_load_explicit(&bin, memory_order_relaxed); }
inline void vero_merge(device ulong* bins, uint i, uint count) {
    // The two words form a u64 after the dispatch completes. Every low-word
    // wrap contributes exactly one high-word increment.
    device atomic_uint* words = (device atomic_uint*)bins + 2u * i;
    uint old = atomic_fetch_add_explicit(words, count, memory_order_relaxed);
    if (old > 0xffffffffu - count)
        atomic_fetch_add_explicit(words + 1, 1u, memory_order_relaxed);
}

// Safe Metal math disables reassociation, but Apple GPU f32 arithmetic can
// still flush denormals. Preserve gradual underflow on-device using integer
// significands. Normal add/mul/fma stay on native GPU FP instructions.
inline uint vero_mag(uint bits) { return bits & 0x7fffffffu; }
inline uint vero_exp(uint bits) { return vero_mag(bits) >> 23; }
inline uint vero_sig(uint bits) {
    return (bits & 0x7fffffu) | (vero_exp(bits) != 0u ? 0x800000u : 0u);
}
inline int vero_power(uint bits) { return int(max(vero_exp(bits), 1u)) - 150; }
inline int vero_top(ulong x) {
    uint hi = uint(x >> 32);
    return hi ? 63 - int(clz(hi)) : 31 - int(clz(uint(x)));
}
inline ulong vero_jam(ulong x, int shift) {
    if (shift == 0) return x;
    if (shift >= 64) return ulong(x != 0);
    return (x >> shift) | ulong((x << (64 - shift)) != 0);
}
inline float vero_pack(uint sign, ulong sig, int power) {
    if (sig == 0) return as_type<float>(sign);
    int shift = max(vero_top(sig) - 23, -149 - power);
    ulong rounded;
    if (shift <= 0) {
        rounded = sig << -shift;
    } else if (shift >= 64) {
        rounded = ulong(shift == 64 && sig > (1ul << 63));
    } else {
        ulong half_bit = 1ul << (shift - 1);
        ulong rest = sig & ((1ul << shift) - 1ul);
        rounded = sig >> shift;
        rounded += ulong(rest > half_bit || (rest == half_bit && (rounded & 1ul)));
    }
    if (rounded < 0x800000ul) return as_type<float>(sign | uint(rounded));
    int exp = power + shift + 150;
    if (rounded == 0x1000000ul) { rounded >>= 1; ++exp; }
    if (exp >= 255) return as_type<float>(sign | 0x7f800000u);
    return as_type<float>(sign | (uint(exp) << 23) | (uint(rounded) & 0x7fffffu));
}
inline float vero_sum(uint sa, ulong a, int ea, uint sb, ulong b, int eb) {
    if (a == 0) {
        if (b == 0) return as_type<float>(sa & sb);
        return vero_pack(sb, b, eb);
    }
    if (b == 0) return vero_pack(sa, a, ea);
    int na = 62 - vero_top(a), nb = 62 - vero_top(b);
    a <<= na; ea -= na;
    b <<= nb; eb -= nb;
    int power = max(ea, eb);
    a = vero_jam(a, power - ea);
    b = vero_jam(b, power - eb);
    if (sa == sb) return vero_pack(sa, a + b, power);
    if (a == b) return 0.0f;
    return a > b ? vero_pack(sa, a - b, power) : vero_pack(sb, b - a, power);
}
inline float vero_fadd(float x, float y) {
    float native = x + y;
    uint a = as_type<uint>(x), b = as_type<uint>(y);
    uint ae = vero_exp(a), be = vero_exp(b);
    if (ae == 255u || be == 255u || (ae && be && vero_exp(as_type<uint>(native)))) return native;
    return vero_sum(a & 0x80000000u, vero_sig(a), vero_power(a), b & 0x80000000u, vero_sig(b), vero_power(b));
}
inline float vero_fneg(float x) { return as_type<float>(as_type<uint>(x) ^ 0x80000000u); }
inline float vero_fsub(float x, float y) { return vero_fadd(x, vero_fneg(y)); }
inline float vero_fmul(float x, float y) {
    float native = x * y;
    uint a = as_type<uint>(x), b = as_type<uint>(y);
    uint ae = vero_exp(a), be = vero_exp(b);
    if (ae == 255u || be == 255u) {
        if (vero_mag(a) > 0x7f800000u || vero_mag(b) > 0x7f800000u || !vero_mag(a) || !vero_mag(b)) return as_type<float>(0x7fc00000u);
        return as_type<float>(((a ^ b) & 0x80000000u) | 0x7f800000u);
    }
    if (ae && be && vero_exp(as_type<uint>(native))) return native;
    return vero_pack((a ^ b) & 0x80000000u, ulong(vero_sig(a)) * vero_sig(b), vero_power(a) + vero_power(b));
}
inline float vero_fdiv(float x, float y) {
    uint a = as_type<uint>(x), b = as_type<uint>(y);
    uint am = vero_mag(a), bm = vero_mag(b), sign = (a ^ b) & 0x80000000u;
    if (am > 0x7f800000u || bm > 0x7f800000u || (am == bm && (am == 0u || am == 0x7f800000u))) return as_type<float>(0x7fc00000u);
    if (am == 0x7f800000u || bm == 0u) return as_type<float>(sign | 0x7f800000u);
    if (bm == 0x7f800000u || am == 0u) return as_type<float>(sign);
    uint sa = vero_sig(a), sb = vero_sig(b);
    int na = int(clz(sa)) - 8, nb = int(clz(sb)) - 8;
    ulong dividend = ulong(sa << na) << 39, divisor = sb << nb;
    ulong quotient = dividend / divisor;
    quotient |= ulong(dividend % divisor != 0);
    return vero_pack(sign, quotient, vero_power(a) - vero_power(b) - na + nb - 39);
}
inline float vero_fma(float x, float y, float z) {
    uint a = as_type<uint>(x), b = as_type<uint>(y), c = as_type<uint>(z);
    uint ae = vero_exp(a), be = vero_exp(b), ce = vero_exp(c);
    if (ae == 255u || be == 255u || ce == 255u) {
        uint am = vero_mag(a), bm = vero_mag(b), cm = vero_mag(c), sign = (a ^ b) & 0x80000000u;
        if (am > 0x7f800000u || bm > 0x7f800000u || cm > 0x7f800000u || (ae == 255u && !bm) || (be == 255u && !am)) return as_type<float>(0x7fc00000u);
        if (ae != 255u && be != 255u) return z;
        if (ce == 255u && (c & 0x80000000u) != sign) return as_type<float>(0x7fc00000u);
        return as_type<float>(sign | 0x7f800000u);
    }
    float native = fma(x, y, z);
    if (ae && be && ce && vero_exp(as_type<uint>(native))) return native;
    return vero_sum((a ^ b) & 0x80000000u, ulong(vero_sig(a)) * vero_sig(b), vero_power(a) + vero_power(b), c & 0x80000000u, vero_sig(c), vero_power(c));
}
inline bool vero_feq(float x, float y) {
    uint a = as_type<uint>(x), b = as_type<uint>(y);
    return vero_mag(a) <= 0x7f800000u && vero_mag(b) <= 0x7f800000u && (a == b || !(vero_mag(a) | vero_mag(b)));
}
inline bool vero_flt(float x, float y) {
    uint a = as_type<uint>(x), b = as_type<uint>(y);
    if (vero_mag(a) > 0x7f800000u || vero_mag(b) > 0x7f800000u || !(vero_mag(a) | vero_mag(b))) return false;
    uint ka = a ^ ((a >> 31) ? 0xffffffffu : 0x80000000u);
    uint kb = b ^ ((b >> 31) ? 0xffffffffu : 0x80000000u);
    return ka < kb;
}
"#;

pub(super) const COORDINATES: &str = "uint3 g [[threadgroup_position_in_grid]], uint3 l [[thread_position_in_threadgroup]], uint3 n [[threadgroups_per_grid]]";
