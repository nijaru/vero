#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum IntegerType {
    I8,
    I16,
    I32,
    I64,
    U8,
    U16,
    U32,
    U64,
    Int,
    Uint,
}

impl IntegerType {
    pub const ALL: [Self; 10] = [
        Self::I8,
        Self::I16,
        Self::I32,
        Self::I64,
        Self::U8,
        Self::U16,
        Self::U32,
        Self::U64,
        Self::Int,
        Self::Uint,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::I8 => "i8",
            Self::I16 => "i16",
            Self::I32 => "i32",
            Self::I64 => "i64",
            Self::U8 => "u8",
            Self::U16 => "u16",
            Self::U32 => "u32",
            Self::U64 => "u64",
            Self::Int => "int",
            Self::Uint => "uint",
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
            // The current checked/native target contract is hosted 64-bit.
            // Native32 needs target selection before checking, not host-width aliases.
            Self::Int | Self::Uint => 64,
        }
    }

    pub fn native(self) -> bool {
        matches!(self, Self::Int | Self::Uint)
    }

    pub fn signed(self) -> bool {
        matches!(
            self,
            Self::I8 | Self::I16 | Self::I32 | Self::I64 | Self::Int
        )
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

#[cfg(test)]
mod tests {
    use super::IntegerType;
    use crate::ir::{FloatType, Ty};

    #[test]
    fn checked_literal_defaults_keep_native_identity_and_contextual_types() {
        let program = crate::check_source("fn fixed(n:i64)->void{}\nfn main()->void{let native=1;let converted=u64.from(native);let decimal=1.0;let byte=b'A';let unsigned:uint=1;let single:f32=1.0;let negative=-1;let contextual=1;fixed(contextual)}").unwrap();
        let locals = &program.functions[program.entry.as_ref().unwrap().function].locals;
        for (name, expected) in [
            ("native", Ty::Integer(IntegerType::Int)),
            ("converted", Ty::Integer(IntegerType::U64)),
            ("decimal", Ty::Float(FloatType::F64)),
            ("byte", Ty::Integer(IntegerType::U8)),
            ("unsigned", Ty::Integer(IntegerType::Uint)),
            ("single", Ty::Float(FloatType::F32)),
            ("negative", Ty::Integer(IntegerType::Int)),
            ("contextual", Ty::Integer(IntegerType::I64)),
        ] {
            let actual = &locals
                .iter()
                .find(|local| local.name == name)
                .expect("source binding")
                .ty;
            assert_eq!(actual, &expected, "{name}");
        }
    }
}
