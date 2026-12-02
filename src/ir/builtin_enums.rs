#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum BuiltinEnum {
    Io,
    Numeric,
    Utf8,
    Slice,
}

impl BuiltinEnum {
    pub fn name(self) -> &'static str {
        match self {
            Self::Io => "IoError",
            Self::Numeric => "NumericError",
            Self::Utf8 => "Utf8Error",
            Self::Slice => "SliceError",
        }
    }

    pub fn named(name: &str) -> Option<Self> {
        [Self::Io, Self::Numeric, Self::Utf8, Self::Slice]
            .into_iter()
            .find(|kind| kind.name() == name)
    }

    pub fn variants(self) -> &'static [BuiltinVariant] {
        use BuiltinVariant::*;
        match self {
            // These ordinals preserve the internal runtime's I/O ABI.
            Self::Io => &[Argument, Open, Read, TooLarge, Write, InvalidPath],
            Self::Numeric => &[Overflow, ZeroDivisor, OutOfRange, InvalidShift, Inexact],
            Self::Utf8 => &[InvalidSequence],
            Self::Slice => &[Bounds, Boundary],
        }
    }

    pub fn variant(self, name: &str) -> Option<BuiltinVariant> {
        self.variants()
            .iter()
            .copied()
            .find(|variant| variant.name() == name)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum BuiltinVariant {
    Argument,
    Open,
    Read,
    TooLarge,
    Write,
    InvalidPath,
    Overflow,
    ZeroDivisor,
    OutOfRange,
    InvalidShift,
    Inexact,
    InvalidSequence,
    Bounds,
    Boundary,
}

impl BuiltinVariant {
    pub fn owner(self) -> BuiltinEnum {
        match self {
            Self::Argument
            | Self::Open
            | Self::Read
            | Self::TooLarge
            | Self::Write
            | Self::InvalidPath => BuiltinEnum::Io,
            Self::Overflow
            | Self::ZeroDivisor
            | Self::OutOfRange
            | Self::InvalidShift
            | Self::Inexact => BuiltinEnum::Numeric,
            Self::InvalidSequence => BuiltinEnum::Utf8,
            Self::Bounds | Self::Boundary => BuiltinEnum::Slice,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Argument => "Argument",
            Self::Open => "Open",
            Self::Read => "Read",
            Self::TooLarge => "TooLarge",
            Self::Write => "Write",
            Self::InvalidPath => "InvalidPath",
            Self::Overflow => "Overflow",
            Self::ZeroDivisor => "ZeroDivisor",
            Self::OutOfRange => "OutOfRange",
            Self::InvalidShift => "InvalidShift",
            Self::Inexact => "Inexact",
            Self::InvalidSequence => "InvalidSequence",
            Self::Bounds => "Bounds",
            Self::Boundary => "Boundary",
        }
    }

    pub fn payload(self) -> Option<super::Ty> {
        match self {
            Self::InvalidSequence | Self::Boundary => {
                Some(super::Ty::Integer(super::IntegerType::Int))
            }
            _ => None,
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
