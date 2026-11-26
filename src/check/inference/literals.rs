use crate::{
    ast,
    ir::{FloatType, IntegerType},
};

#[derive(Debug, PartialEq, Eq)]
pub(super) struct Literal {
    digits: String,
    radix: u32,
    negative: bool,
    pub kind: ast::NumberKind,
    pub suffix: Option<crate::ir::NumericType>,
}

#[derive(Clone, Copy)]
pub(super) enum Value {
    Integer(u64),
    Float(u64),
}

impl Literal {
    pub fn new(source: &ast::NumberLiteral, negative: bool) -> Self {
        Self {
            digits: source.digits.chars().filter(|&ch| ch != '_').collect(),
            radix: source.radix,
            negative,
            kind: source.kind,
            suffix: source.suffix,
        }
    }

    pub fn mathematical_integer(&self) -> Option<i128> {
        assert!(
            self.kind != ast::NumberKind::Float,
            "integer-selected mathematical literal"
        );
        let magnitude = self.digits.chars().try_fold(0_u64, |n, digit| {
            n.checked_mul(u64::from(self.radix))?.checked_add(u64::from(
                digit.to_digit(self.radix).expect("validated digit"),
            ))
        })?;
        Some(if self.negative {
            -i128::from(magnitude)
        } else {
            i128::from(magnitude)
        })
    }

    pub fn integer(&self, kind: IntegerType) -> Option<Value> {
        let value = self.mathematical_integer()?;
        if value < kind.min() || value > kind.max() {
            return None;
        }
        // Representability is checked above; preserve the two's-complement
        // bit pattern of a negative signed value before masking its width.
        let bits = value as u64;
        Some(Value::Integer(bits & (u64::MAX >> (64 - kind.width()))))
    }

    pub fn float(&self, kind: FloatType) -> Option<Value> {
        let bits = if self.radix == 10 {
            // Parse directly in the selected format: a binary64 intermediate
            // would double-round some binary32 literals. Rust FromStr specifies
            // nearest, ties-to-even, including integer decimal spellings.
            match kind {
                FloatType::F32 => {
                    let value = self
                        .digits
                        .parse::<f32>()
                        .expect("validated decimal number");
                    if !value.is_finite() {
                        return None;
                    }
                    u64::from(value.to_bits())
                }
                FloatType::F64 => {
                    let value = self
                        .digits
                        .parse::<f64>()
                        .expect("validated decimal number");
                    if !value.is_finite() {
                        return None;
                    }
                    value.to_bits()
                }
            }
        } else {
            self.radix_float(kind)?
        };
        Some(Value::Float(
            bits | (u64::from(self.negative) << (kind.width() - 1)),
        ))
    }

    fn radix_float(&self, kind: FloatType) -> Option<u64> {
        // Binary and hexadecimal integer literals are bit streams. Retain the
        // selected precision, one guard bit, and sticky discarded bits; no
        // machine integer or other floating format is an intermediate.
        let digits = self.digits.trim_start_matches('0');
        if digits.is_empty() {
            return Some(0);
        }
        let stride = match self.radix {
            2 => 1,
            16 => 4,
            _ => unreachable!("literal radix"),
        };
        let first = digits.as_bytes()[0] as char;
        let first = first.to_digit(self.radix).expect("validated digit");
        let leading = 32 - first.leading_zeros();
        let length = (digits.len() - 1)
            .saturating_mul(stride as usize)
            .saturating_add(leading as usize);
        if length > kind.bias() as usize + 1 {
            return None;
        }
        let precision = kind.precision();
        let mut kept = 0_u64;
        let mut seen = 0_u32;
        let mut sticky = false;
        for (index, ch) in digits.chars().enumerate() {
            let digit = ch.to_digit(self.radix).expect("validated digit");
            let width = if index == 0 { leading } else { stride };
            for bit in (0..width).rev() {
                let set = digit & (1 << bit) != 0;
                if seen <= precision {
                    kept = (kept << 1) | u64::from(set);
                } else {
                    sticky |= set;
                }
                seen += 1;
            }
        }
        let mut exponent = length as u32 - 1 + kind.bias();
        let significand = if seen <= precision {
            kept << (precision - seen)
        } else {
            let guard = kept & 1 != 0;
            let mut significand = kept >> 1;
            if guard && (sticky || significand & 1 != 0) {
                significand += 1;
            }
            if significand == 1 << precision {
                significand >>= 1;
                exponent += 1;
            }
            significand
        };
        if exponent > 2 * kind.bias() {
            return None;
        }
        let fraction = precision - 1;
        Some((u64::from(exponent) << fraction) | (significand & ((1 << fraction) - 1)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn radix_rounding_matches_direct_integer_to_selected_format() {
        let mut samples = vec![0, 1, u128::MAX];
        for power in [23, 24, 25, 52, 53, 54, 63, 64, 100, 127] {
            let base = 1_u128 << power;
            samples.extend([base - 1, base, base + 1, base + 3]);
        }
        // Exercise discarded sticky bits independently of exact powers/ties.
        let mut state = 0x1ab2_c3d4_e5f6_7890_1234_5678_9abc_def0_u128;
        for _ in 0..64 {
            state = state.wrapping_mul(0xda94_2042_e4dd_58b5).wrapping_add(1);
            samples.push(state);
        }
        for value in samples {
            for (radix, digits) in [(2, format!("{value:b}")), (16, format!("{value:x}"))] {
                let mut literal = Literal {
                    digits,
                    radix,
                    negative: false,
                    kind: ast::NumberKind::Integer,
                    suffix: None,
                };
                for negative in [false, true] {
                    literal.negative = negative;
                    let f32 = if negative {
                        -(value as f32)
                    } else {
                        value as f32
                    };
                    let actual = literal.float(FloatType::F32).map(|value| match value {
                        Value::Float(bits) => bits,
                        _ => unreachable!(),
                    });
                    assert_eq!(
                        actual,
                        f32.is_finite().then(|| u64::from(f32.to_bits())),
                        "{literal:?}"
                    );
                    let f64 = if negative {
                        -(value as f64)
                    } else {
                        value as f64
                    };
                    let Some(Value::Float(bits)) = literal.float(FloatType::F64) else {
                        panic!("finite f64: {literal:?}");
                    };
                    assert_eq!(bits, f64.to_bits(), "{literal:?}");
                }
            }
        }
    }
}
