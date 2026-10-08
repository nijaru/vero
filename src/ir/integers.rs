#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum IntegerType {
    I8,
    I16,
    I32,
    I64,
    U8,
    U16,
    U32,
    U64,
}

impl IntegerType {
    pub const ALL: [Self; 8] = [
        Self::I8,
        Self::I16,
        Self::I32,
        Self::I64,
        Self::U8,
        Self::U16,
        Self::U32,
        Self::U64,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::I8 => "I8",
            Self::I16 => "I16",
            Self::I32 => "I32",
            Self::I64 => "I64",
            Self::U8 => "U8",
            Self::U16 => "U16",
            Self::U32 => "U32",
            Self::U64 => "U64",
        }
    }

    pub fn named(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.name() == name)
    }

    pub fn width(self) -> u32 {
        match self {
            Self::I8 | Self::U8 => 8,
            Self::I16 | Self::U16 => 16,
            Self::I32 | Self::U32 => 32,
            Self::I64 | Self::U64 => 64,
        }
    }

    pub fn signed(self) -> bool {
        matches!(self, Self::I8 | Self::I16 | Self::I32 | Self::I64)
    }

    pub fn min(self) -> i128 {
        if self.signed() {
            -(1_i128 << (self.width() - 1))
        } else {
            0
        }
    }

    pub fn max(self) -> i128 {
        (1_i128 << (self.width() - u32::from(self.signed()))) - 1
    }
}

// Mathematical source values survive until the whole function's type
// constraints have been solved. Overflow here means larger than every integer
// magnitude we support; it is not a wrapped or clipped source value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct IntegerLiteral {
    pub magnitude: Option<u64>,
    pub negative: bool,
}

impl IntegerLiteral {
    pub fn bits(self, kind: IntegerType) -> Option<u64> {
        let magnitude = self.magnitude?;
        let value = if self.negative {
            -i128::from(magnitude)
        } else {
            i128::from(magnitude)
        };
        if value < kind.min() || value > kind.max() {
            return None;
        }
        let bits = if self.negative {
            0_u64.wrapping_sub(magnitude)
        } else {
            magnitude
        };
        Some(bits & (u64::MAX >> (64 - kind.width())))
    }
}
