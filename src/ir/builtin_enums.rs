#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BuiltinEnum {
    IoError,
    NumericError,
}

impl BuiltinEnum {
    pub fn name(self) -> &'static str {
        match self {
            Self::IoError => "IoError",
            Self::NumericError => "NumericError",
        }
    }

    pub fn named(name: &str) -> Option<Self> {
        [Self::IoError, Self::NumericError]
            .into_iter()
            .find(|kind| kind.name() == name)
    }

    pub fn variants(self) -> &'static [BuiltinVariant] {
        use BuiltinVariant::*;
        match self {
            // These ordinals preserve the internal runtime's I/O ABI.
            Self::IoError => &[Argument, Open, Read, TooLarge, Write],
            Self::NumericError => &[Overflow, ZeroDivisor, OutOfRange, InvalidShift, Inexact],
        }
    }

    pub fn variant(self, name: &str) -> Option<BuiltinVariant> {
        self.variants()
            .iter()
            .copied()
            .find(|variant| variant.name() == name)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BuiltinVariant {
    Argument,
    Open,
    Read,
    TooLarge,
    Write,
    Overflow,
    ZeroDivisor,
    OutOfRange,
    InvalidShift,
    Inexact,
}

impl BuiltinVariant {
    pub fn owner(self) -> BuiltinEnum {
        match self {
            Self::Argument | Self::Open | Self::Read | Self::TooLarge | Self::Write => {
                BuiltinEnum::IoError
            }
            Self::Overflow
            | Self::ZeroDivisor
            | Self::OutOfRange
            | Self::InvalidShift
            | Self::Inexact => BuiltinEnum::NumericError,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Argument => "Argument",
            Self::Open => "Open",
            Self::Read => "Read",
            Self::TooLarge => "TooLarge",
            Self::Write => "Write",
            Self::Overflow => "Overflow",
            Self::ZeroDivisor => "ZeroDivisor",
            Self::OutOfRange => "OutOfRange",
            Self::InvalidShift => "InvalidShift",
            Self::Inexact => "Inexact",
        }
    }

    pub fn number(self) -> usize {
        self.owner()
            .variants()
            .iter()
            .position(|&variant| variant == self)
            .expect("builtin variant belongs to its declaration")
    }
}
