# Scalar math

[Standard library](../stdlib.md)

## `std.math`

`PI`, `E`, and `TAU` are `f64` constants for π, Euler's number, and 2π.
The scalar operations below are available as functions (`math.sqrt(x)`)
and as methods (`x.sqrt()`). For a call with several operands, all have
the same type. There is no implicit conversion between float widths.

| Operations | Operands and result |
|---|---|
| `abs(x)`, `clamp(x, lo, hi)` | `f32`, `f64`, or any built-in integer type; returns the operand type. |
| `sqrt(x)`, `floor(x)`, `ceil(x)`, `round(x)`, `trunc(x)` | `f32` or `f64`; returns the operand type. |
| `min(x, y)`, `max(x, y)` | `f32` or `f64`; returns the operand type. |
| `sin(x)`, `cos(x)`, `tan(x)`, `atan2(y, x)` | `f32` or `f64`; angles are in radians. |
| `exp(x)`, `ln(x)`, `log2(x)`, `log10(x)`, `pow(base, exponent)` | `f32` or `f64`; returns the operand type. |
| `is_nan(x)`, `is_infinite(x)`, `is_finite(x)` | `f32` or `f64`; returns `bool`. |

`round` rounds to the nearest integer, ties to even; `trunc` rounds
toward zero. `min` and `max` propagate NaN and order `-0.0` before
`+0.0`. `clamp` traps unless `lo <= hi`, including when a float bound
is NaN. It returns `x` unchanged if neither bound compares outside it,
including when `x` is NaN. Signed integer `abs` traps on the minimum
representable value; unsigned `abs` returns its input. These operations
do not allocate or suspend. Transcendental results can vary with the
native math library.
