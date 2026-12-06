//! Shared byte geometry for the current 64-bit checked and native representations.

use super::Type;

#[derive(Clone, Copy)]
pub(crate) struct Bytes {
    pub size: u64,
    pub align: u64,
}

impl Bytes {
    pub const EMPTY: Self = Self::new(0, 1);
    pub const TAG: Self = Self::new(4, 4);

    pub const fn new(size: u64, align: u64) -> Self {
        Self { size, align }
    }

    pub fn field_offset(self, field: Self) -> Option<u64> {
        round_up(self.size, field.align)
    }

    // An unfinished product has not yet received its trailing alignment.
    pub fn append(self, field: Self) -> Option<Self> {
        Some(Self::new(
            self.field_offset(field)?.checked_add(field.size)?,
            self.align.max(field.align),
        ))
    }

    pub fn finish(self) -> Option<Self> {
        Some(Self::new(round_up(self.size, self.align)?, self.align))
    }

    pub fn union(self, alternative: Self) -> Self {
        Self::new(
            self.size.max(alternative.size),
            self.align.max(alternative.align),
        )
    }
}

fn round_up(size: u64, align: u64) -> Option<u64> {
    Some(size.checked_add(align - 1)? & !(align - 1))
}

pub(crate) fn scalar(ty: &Type) -> Option<(&'static str, Bytes)> {
    let (ir, width) = match ty {
        Type::Bool => ("i1", 1),
        Type::I8 | Type::U8 => ("i8", 1),
        Type::I16 | Type::U16 => ("i16", 2),
        Type::I32 | Type::U32 => ("i32", 4),
        Type::Int | Type::UInt | Type::I64 | Type::U64 => ("i64", 8),
        Type::F32 => ("f32", 4),
        Type::F64 => ("f64", 8),
        _ => return None,
    };
    Some((ir, Bytes::new(width, width)))
}
