use super::{CheckedProgram, EnumId, LocalId, StructId};
use serde::Serialize;
use std::collections::BTreeSet;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Type {
    Void,
    Never,
    Bool,
    Int,
    UInt,
    I8,
    I16,
    I32,
    I64,
    U8,
    U16,
    U32,
    U64,
    F32,
    F64,
    Str,
    Array { elem: Box<Type>, len: u64 },
    Span(Box<Type>),
    MutSpan(Box<Type>),
    Range(Box<Type>),
    Option(Box<Type>),
    Result { ok: Box<Type>, err: Box<Type> },
    Tuple(Vec<Type>),
    Struct(StructId),
    Enum(EnumId),
    NumericError,
    SliceError,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Origin {
    Param(usize),
    Local(LocalId),
    Static,
}

pub type OriginSet = BTreeSet<Origin>;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ParamIntent {
    Read,
    Mut,
    Take,
}

impl Type {
    pub fn result(ok: Self, err: Self) -> Self {
        Self::Result {
            ok: Box::new(ok),
            err: Box::new(err),
        }
    }

    pub fn is_copy(&self, program: &CheckedProgram) -> bool {
        match self {
            Self::MutSpan(_) => false,
            Self::Struct(id) => program.structs[id.0].is_copy,
            Self::Enum(id) => program.enums[id.0].is_copy,
            Self::Array { elem, .. } | Self::Option(elem) => elem.is_copy(program),
            Self::Tuple(types) => types.iter().all(|ty| ty.is_copy(program)),
            Self::Result { ok, err } => ok.is_copy(program) && err.is_copy(program),
            _ => true,
        }
    }

    pub fn is_view(&self, program: &CheckedProgram) -> bool {
        match self {
            Self::Str | Self::Span(_) | Self::MutSpan(_) => true,
            Self::Struct(id) => program.structs[id.0].is_view,
            Self::Array { elem, .. } | Self::Option(elem) => elem.is_view(program),
            Self::Tuple(types) => types.iter().any(|ty| ty.is_view(program)),
            Self::Result { ok, err } => ok.is_view(program) || err.is_view(program),
            _ => false,
        }
    }

    pub fn is_debug(&self, program: &CheckedProgram) -> bool {
        match self {
            Self::Struct(id) => program.structs[id.0].is_debug,
            Self::Enum(id) => program.enums[id.0].is_debug,
            Self::Array { elem, .. }
            | Self::Span(elem)
            | Self::MutSpan(elem)
            | Self::Option(elem) => elem.is_debug(program),
            Self::Tuple(types) => types.iter().all(|ty| ty.is_debug(program)),
            Self::Result { ok, err } => ok.is_debug(program) && err.is_debug(program),
            Self::Never | Self::Range(_) => false,
            _ => true,
        }
    }

    pub fn display_name(&self, program: &CheckedProgram) -> String {
        self.display_with(program, &|_| None)
    }

    pub(super) fn display_with(
        &self,
        program: &CheckedProgram,
        nominal_name: &impl Fn(&Self) -> Option<String>,
    ) -> String {
        if let Some(name) = nominal_name(self) {
            return name;
        }
        let name = |ty: &Self| ty.display_with(program, nominal_name);
        match self {
            Self::Array { elem, len } => format!("Array[{}, {len}]", name(elem)),
            Self::Span(elem) => format!("Span[{}]", name(elem)),
            Self::MutSpan(elem) => format!("MutSpan[{}]", name(elem)),
            Self::Range(elem) => format!("Range[{}]", name(elem)),
            Self::Option(elem) => format!("Option[{}]", name(elem)),
            Self::Result { ok, err } => format!("Result[{}, {}]", name(ok), name(err)),
            Self::Tuple(types) => {
                let names = types.iter().map(name).collect::<Vec<_>>().join(", ");
                if types.len() == 1 {
                    format!("({names},)")
                } else {
                    format!("({names})")
                }
            }
            Self::Struct(id) => program.structs[id.0].name.clone(),
            Self::Enum(id) => program.enums[id.0].name.clone(),
            Self::Str => "Str".into(),
            Self::NumericError => "NumericError".into(),
            Self::SliceError => "SliceError".into(),
            _ => format!("{self:?}").to_ascii_lowercase(),
        }
    }

    pub(crate) fn integer_bounds(&self) -> Option<(i128, i128)> {
        let (signed, bits) = match self {
            Self::Int => (true, usize::BITS),
            Self::UInt => (false, usize::BITS),
            Self::I8 => (true, 8),
            Self::I16 => (true, 16),
            Self::I32 => (true, 32),
            Self::I64 => (true, 64),
            Self::U8 => (false, 8),
            Self::U16 => (false, 16),
            Self::U32 => (false, 32),
            Self::U64 => (false, 64),
            _ => return None,
        };
        let high = 1_i128 << (bits - u32::from(signed));
        Some((if signed { -high } else { 0 }, high - 1))
    }

    pub(crate) fn element(&self) -> Option<&Self> {
        match self {
            Self::Array { elem, .. } | Self::Span(elem) | Self::MutSpan(elem) => Some(elem),
            _ => None,
        }
    }
}
