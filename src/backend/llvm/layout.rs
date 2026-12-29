//! Direct LLVM 23 native 64-bit layout and ABI computation.
//!
//! Uses `checked::representation::Bytes` directly.

use super::ir::LlvmType;
use crate::checked::representation::{self, Bytes};
use crate::checked::{
    CheckedParam, CheckedProgram, PoolKind, SyncKind, TableKind, Type, VariantId, VariantPayload,
};
use crate::mir::{MirTy, PendingExitSpec, SemanticTables};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LlvmLayout {
    pub ty: LlvmType,
    pub size: u64,
    pub align: u64,
}

impl LlvmLayout {
    pub fn new(ty: LlvmType, size: u64, align: u64) -> Self {
        Self { ty, size, align }
    }
}

pub fn product(fields: impl IntoIterator<Item = LlvmLayout>) -> LlvmLayout {
    let mut bytes = Bytes::EMPTY;
    let mut tys = Vec::new();
    for field in fields {
        tys.push(field.ty);
        let fbytes = Bytes::new(field.size, field.align);
        bytes = bytes.append(fbytes).unwrap_or_else(|| {
            Bytes::new(
                !(bytes.align.max(fbytes.align) - 1),
                bytes.align.max(fbytes.align),
            )
        });
    }
    let bytes = bytes
        .finish()
        .unwrap_or_else(|| Bytes::new(!(bytes.align - 1), bytes.align));
    LlvmLayout::new(LlvmType::Struct(tys), bytes.size, bytes.align)
}

#[derive(Clone, Copy, Debug)]
pub struct TargetLayout {
    pub ptr_bytes: u64,
}
impl Default for TargetLayout {
    fn default() -> Self {
        Self { ptr_bytes: 8 }
    }
}

fn range_layout() -> LlvmLayout {
    LlvmLayout::new(
        LlvmType::Struct(vec![
            LlvmType::I64,
            LlvmType::I64,
            LlvmType::I1,
            LlvmType::I1,
        ]),
        24,
        8,
    )
}

pub fn layout_of(program: &CheckedProgram, ty: &Type) -> LlvmLayout {
    TargetLayout::default().layout_of(program, ty)
}

impl TargetLayout {
    fn pointer(self) -> LlvmLayout {
        LlvmLayout::new(LlvmType::Ptr, self.ptr_bytes, self.ptr_bytes)
    }
    pub fn layout_of(self, program: &CheckedProgram, ty: &Type) -> LlvmLayout {
        let layout_of = |program: &CheckedProgram, ty: &Type| self.layout_of(program, ty);
        let word = LlvmLayout::new(LlvmType::I64, 8, 8);
        match ty {
            Type::Void | Type::Never | Type::Args => {
                LlvmLayout::new(LlvmType::Struct(vec![]), 0, 1)
            }
            Type::FnPointer(_)
            | Type::RawPtr(..)
            | Type::CaptureAddress
            | Type::FileLines
            | Type::Text
            | Type::TextBuilder
            | Type::Scope
            | Type::TaskHandle(_)
            | Type::Mut(_)
            | Type::Pool(PoolKind::PoolView, _)
            | Type::ArenaVal(_) => self.pointer(),
            Type::Arena => product([self.pointer()]),
            Type::Pool(PoolKind::Id, _) => LlvmLayout::new(LlvmType::I32, 4, 4),
            Type::Pool(PoolKind::Pool, _) => product(
                std::iter::once(self.pointer())
                    .chain(std::iter::repeat_n(LlvmLayout::new(LlvmType::I32, 4, 4), 4)),
            ),
            Type::NativeHasher | Type::File | Type::Index(_) => {
                LlvmLayout::new(LlvmType::I64, 8, 8)
            }
            Type::Bool => LlvmLayout::new(LlvmType::I1, 1, 1),
            Type::I8 | Type::U8 => LlvmLayout::new(LlvmType::I8, 1, 1),
            Type::I16 | Type::U16 => LlvmLayout::new(LlvmType::I16, 2, 2),
            Type::I32 | Type::U32 => LlvmLayout::new(LlvmType::I32, 4, 4),
            Type::Int | Type::UInt | Type::I64 | Type::U64 => LlvmLayout::new(LlvmType::I64, 8, 8),
            Type::F32 => LlvmLayout::new(LlvmType::Float, 4, 4),
            Type::F64 => LlvmLayout::new(LlvmType::Double, 8, 8),
            Type::Str | Type::Span(_) | Type::MutSpan(_) => product([self.pointer(), word]),
            Type::List(_) | Type::Map { .. } => product([self.pointer(), word.clone(), word]),
            Type::Deque(_) => product([self.pointer(), word.clone(), word.clone(), word]),
            Type::Range(_) => range_layout(),
            Type::Dyn(_) | Type::Callable(_) => product([self.pointer(), self.pointer()]),
            Type::Box(_) if ty.is_erased_box() => product([self.pointer(), self.pointer()]),
            Type::Box(_) => self.pointer(),
            Type::Sync(SyncKind::Atomic, elem) => match **elem {
                Type::Bool => LlvmLayout::new(LlvmType::I8, 1, 1),
                _ => layout_of(program, elem),
            },
            Type::Sync(..) => self.pointer(),
            Type::Simd(elem, n) => {
                let len = n.array_length();
                let elem = layout_of(program, elem);
                LlvmLayout::new(
                    LlvmType::Array(len, Box::new(elem.ty)),
                    elem.size.saturating_mul(len),
                    elem.align,
                )
            }
            Type::Mask(n) => {
                let len = n.array_length();
                LlvmLayout::new(LlvmType::Array(len, Box::new(LlvmType::I1)), len, 1)
            }
            Type::Table(kind, row) => {
                let Type::Struct(id, _) = row.as_ref() else {
                    unreachable!("checked table row")
                };
                let cols = program.structs[id.0].fields.len();
                let header = if *kind == TableKind::Owned { 2 } else { 1 };
                product(
                    std::iter::repeat_n(LlvmLayout::new(LlvmType::I64, 8, 8), header)
                        .chain(std::iter::repeat_n(self.pointer(), cols)),
                )
            }
            Type::Array { elem, len } => {
                let len = len.array_length();
                let elem = layout_of(program, elem);
                LlvmLayout::new(
                    LlvmType::Array(len, Box::new(elem.ty)),
                    elem.size.saturating_mul(len),
                    elem.align,
                )
            }
            Type::Tuple(types) => product(types.iter().map(|t| layout_of(program, t))),
            Type::Struct(id, _) => product(
                program.structs[id.0]
                    .fields
                    .iter()
                    .map(|f| layout_of(program, &f.ty)),
            ),
            Type::Option(_)
            | Type::Result { .. }
            | Type::Enum(..)
            | Type::NumericError
            | Type::SliceError => {
                let tag = LlvmLayout::new(LlvmType::I32, Bytes::TAG.size, Bytes::TAG.align);
                let mut storage = Bytes::EMPTY;
                for var in variants(program, ty) {
                    let payload = product(
                        variant_fields(program, ty, var)
                            .into_iter()
                            .map(|t| layout_of(program, t)),
                    );
                    storage = storage.union(Bytes::new(payload.size, payload.align));
                }
                let storage = storage
                    .finish()
                    .unwrap_or_else(|| Bytes::new(!(storage.align - 1), storage.align));
                let words = storage.size / storage.align;
                let bits = (storage.align * 8) as u32;
                product([
                    tag,
                    LlvmLayout::new(
                        LlvmType::Array(words, Box::new(LlvmType::Int(bits))),
                        storage.size,
                        storage.align,
                    ),
                ])
            }
            other => {
                let _ = representation::scalar(other);
                unreachable!("monomorphized type expected in direct LLVM layout: {other:?}")
            }
        }
    }
}

/// Compute layout for a `MirTy<Type>`.
/// Pending exits retain only the data needed by the continuation.
pub fn mir_ty_layout(
    program: &CheckedProgram,
    tables: &SemanticTables<Type>,
    ty: &MirTy<Type>,
) -> LlvmLayout {
    match ty {
        MirTy::Value(t) => layout_of(program, t),
        MirTy::PlaceRef(_) | MirTy::GpuScopeSlot => LlvmLayout::new(LlvmType::Ptr, 8, 8),
        MirTy::SiteTag(_) => LlvmLayout::new(LlvmType::I32, 4, 4),
        MirTy::PendingExit(spec_id) => {
            pending_exit_layout(program, tables, &tables.pending_specs[*spec_id])
        }
    }
}

/// Layout of a typed affine `PendingExitSpec`:
/// - Singleton: no tag; payload and receipt are independently optional.
/// - Tagged: `{ i32 route_tag, i32 drain_receipt, [words x iBits] payload }`
///   (or `{ i32 route_tag, i32 drain_receipt }` when all payloads have zero physical size).
pub fn pending_exit_layout(
    program: &CheckedProgram,
    tables: &SemanticTables<Type>,
    spec: &PendingExitSpec<Type>,
) -> LlvmLayout {
    let receipt = LlvmLayout::new(LlvmType::I32, 4, 4);
    if !spec.needs_tag() {
        let payload = spec
            .singleton_payload()
            .map(|ty| mir_ty_layout(program, tables, ty));
        return match (spec.needs_receipt(), payload) {
            (false, None) => LlvmLayout::new(LlvmType::Void, 0, 1),
            (false, Some(payload)) => payload,
            (true, None) => receipt,
            (true, Some(payload)) => product([receipt, payload]),
        };
    }
    let tag = LlvmLayout::new(LlvmType::I32, 4, 4);
    let mut payload_bytes = Bytes::EMPTY;
    for route in &spec.routes {
        if let Some(pty) = &route.payload_ty {
            let l = mir_ty_layout(program, tables, pty);
            if l.size > 0 {
                payload_bytes = payload_bytes.union(Bytes::new(l.size, l.align));
            }
        }
    }
    if payload_bytes.size == 0 {
        product([tag, receipt])
    } else {
        let storage = payload_bytes
            .finish()
            .unwrap_or_else(|| Bytes::new(!(payload_bytes.align - 1), payload_bytes.align));
        let words = storage.size / storage.align;
        let bits = (storage.align * 8) as u32;
        product([
            tag,
            receipt,
            LlvmLayout::new(
                LlvmType::Array(words, Box::new(LlvmType::Int(bits))),
                storage.size,
                storage.align,
            ),
        ])
    }
}

pub fn variant_tag(variant: VariantId) -> u32 {
    match variant {
        VariantId::Enum(_, index) => index as u32,
        VariantId::None | VariantId::Ok => 0,
        VariantId::Some | VariantId::Err => 1,
    }
}

pub fn variants(program: &CheckedProgram, ty: &Type) -> Vec<VariantId> {
    match ty {
        Type::Option(_) => vec![VariantId::None, VariantId::Some],
        Type::Result { .. } => vec![VariantId::Ok, VariantId::Err],
        Type::Enum(id, _) => (0..program.enums[id.0].variants.len())
            .map(|i| VariantId::Enum(*id, i))
            .collect(),
        Type::NumericError | Type::SliceError => Vec::new(),
        _ => unreachable!("checked sum type: {ty:?}"),
    }
}

pub fn variant_fields<'p>(
    program: &'p CheckedProgram,
    ty: &'p Type,
    variant: VariantId,
) -> Vec<&'p Type> {
    match (ty, variant) {
        (Type::Option(inner), VariantId::Some) => vec![inner],
        (Type::Result { ok, .. }, VariantId::Ok) => vec![ok],
        (Type::Result { err, .. }, VariantId::Err) => vec![err],
        (Type::Option(_), VariantId::None) => Vec::new(),
        (Type::Enum(id, _), VariantId::Enum(_, index)) => {
            match &program.enums[id.0].variants[index].payload {
                VariantPayload::Unit => Vec::new(),
                VariantPayload::Tuple(types) => types.iter().collect(),
                VariantPayload::Record(fields) => fields.iter().map(|f| &f.ty).collect(),
            }
        }
        _ => Vec::new(),
    }
}

pub fn indirect(param: &CheckedParam) -> bool {
    indirect_input(param.intent, &param.ty)
}

pub(crate) use crate::mir::lower::indirect_input;

pub fn param_abi_ty(program: &CheckedProgram, param: &CheckedParam) -> LlvmType {
    if indirect(param) {
        LlvmType::Ptr
    } else {
        layout_of(program, &param.ty).ty
    }
}
