//! Native 64-bit storage for the already resolved checked types.

use crate::checked::{
    CheckedProgram, PoolKind, SyncKind, TableKind, Type, VariantId, VariantPayload,
};

pub(super) const UNIT: &str = "!llvm.struct<()>";
pub(super) const VIEW: &str = "!llvm.struct<(ptr, i64)>";
pub(super) const POOL: &str = "!llvm.struct<(ptr, i32, i32, i32, i32)>";
pub(super) const ARENA: &str = "!llvm.struct<(ptr)>";
pub(super) const ERASED: &str = "!llvm.struct<(ptr, ptr)>";
pub(super) const LIST: &str = "!llvm.struct<(ptr, i64, i64)>";
pub(super) const MAP: &str = "!llvm.struct<(ptr, i64, i64)>";
pub(super) const RANGE: &str = "!llvm.struct<(i64, i64, i1, i1)>";

#[derive(Clone)]
pub(super) struct Layout {
    pub ir: String,
    pub size: u64,
    pub align: u64,
}

impl Layout {
    fn new(ir: impl Into<String>, size: u64, align: u64) -> Self {
        Self {
            ir: ir.into(),
            size,
            align,
        }
    }
}

fn round_up(size: u64, align: u64) -> u64 {
    size.saturating_add(align - 1) & !(align - 1)
}

pub(super) fn aggregate(fields: impl IntoIterator<Item = String>) -> String {
    let fields = fields
        .into_iter()
        .map(|ty| ty.trim_start_matches("!llvm.").to_owned())
        .collect::<Vec<_>>()
        .join(", ");
    format!("!llvm.struct<({fields})>")
}

pub(super) fn product(fields: impl IntoIterator<Item = Layout>) -> Layout {
    let (mut size, mut align) = (0, 1);
    let mut types = Vec::new();
    for field in fields {
        types.push(field.ir);
        size = round_up(size, field.align).saturating_add(field.size);
        align = align.max(field.align);
    }
    Layout::new(aggregate(types), round_up(size, align), align)
}

pub(super) fn of(program: &CheckedProgram, ty: &Type) -> Layout {
    match ty {
        Type::Void | Type::Never | Type::Args => Layout::new(UNIT, 0, 1),
        Type::FnPointer(_)
        | Type::RawPtr(..)
        | Type::CaptureAddress
        | Type::FileLines
        | Type::Text
        | Type::TextBuilder
        | Type::Scope
        | Type::TaskHandle(_) => Layout::new("!llvm.ptr", 8, 8),
        Type::Bool => Layout::new("i1", 1, 1),
        Type::I8 | Type::U8 => Layout::new("i8", 1, 1),
        Type::I16 | Type::U16 => Layout::new("i16", 2, 2),
        Type::I32 | Type::U32 | Type::Pool(PoolKind::Id, _) => Layout::new("i32", 4, 4),
        Type::Pool(PoolKind::PoolView, _) => Layout::new("!llvm.ptr", 8, 8),
        Type::Pool(PoolKind::Pool, _) => Layout::new(POOL, 24, 8),
        Type::Int | Type::UInt | Type::I64 | Type::U64 | Type::NativeHasher | Type::File => {
            Layout::new("i64", 8, 8)
        }
        Type::F32 => Layout::new("f32", 4, 4),
        Type::F64 => Layout::new("f64", 8, 8),
        Type::Str | Type::Span(_) | Type::MutSpan(_) => Layout::new(VIEW, 16, 8),
        Type::Map { .. } => Layout::new(MAP, 24, 8),
        Type::Table(kind, row) => table(*kind, row_fields(program, row).len()),
        Type::Arena => Layout::new(ARENA, 8, 8),
        Type::Sync(SyncKind::Atomic, elem) => match **elem {
            Type::Bool => Layout::new("i8", 1, 1),
            _ => of(program, elem),
        },
        Type::ArenaVal(_) | Type::Sync(..) => Layout::new("!llvm.ptr", 8, 8),
        Type::List(_) => Layout::new(LIST, 24, 8),
        Type::Dyn(_) => Layout::new(ERASED, 16, 8),
        Type::Box(elem) if matches!(**elem, Type::Dyn(_)) => Layout::new(ERASED, 16, 8),
        Type::Box(_) => Layout::new("!llvm.ptr", 8, 8),
        Type::Range(_) => Layout::new(RANGE, 24, 8),
        Type::Array { elem, len } => {
            let elem = of(program, elem);
            Layout::new(
                format!(
                    "!llvm.array<{len} x {}>",
                    elem.ir.trim_start_matches("!llvm.")
                ),
                elem.size.saturating_mul(*len),
                elem.align,
            )
        }
        Type::Tuple(types) => product(types.iter().map(|ty| of(program, ty))),
        Type::Struct(id, _) => product(
            program.structs[id.0]
                .fields
                .iter()
                .map(|field| of(program, &field.ty)),
        ),
        Type::Option(_)
        | Type::Result { .. }
        | Type::Enum(..)
        | Type::NumericError
        | Type::SliceError => {
            let tag = Layout::new("i32", 4, 4);
            let mut size = 0;
            let mut align = 1;
            for id in variants(program, ty) {
                let payload = product(
                    fields(program, ty, id)
                        .into_iter()
                        .map(|ty| of(program, ty)),
                );
                size = size.max(payload.size);
                align = align.max(payload.align);
            }
            let words = round_up(size, align) / align;
            let bits = align * 8;
            product([
                tag,
                Layout::new(
                    format!("!llvm.array<{words} x i{bits}>"),
                    words * align,
                    align,
                ),
            ])
        }
        Type::CVoid
        | Type::Param(_)
        | Type::AssocProj { .. }
        | Type::Callable(_)
        | Type::Closure(_)
        | Type::Opaque(..) => {
            unreachable!("monomorphized before native layout")
        }
    }
}

pub(super) fn table(kind: TableKind, columns: usize) -> Layout {
    let header = if kind == TableKind::Owned { 2 } else { 1 };
    product(
        std::iter::repeat_n(Layout::new("i64", 8, 8), header)
            .chain(std::iter::repeat_n(Layout::new("!llvm.ptr", 8, 8), columns)),
    )
}

pub(super) fn row_fields<'p>(
    program: &'p CheckedProgram,
    row: &Type,
) -> &'p [crate::checked::CheckedField] {
    let Type::Struct(id, _) = row else {
        unreachable!("checked Table row")
    };
    &program.structs[id.0].fields
}

pub(super) fn variants(program: &CheckedProgram, ty: &Type) -> Vec<VariantId> {
    match ty {
        Type::Result { .. } => vec![VariantId::Ok, VariantId::Err],
        Type::Option(_) => vec![VariantId::None, VariantId::Some],
        Type::Enum(id, _) => (0..program.enums[id.0].variants.len())
            .map(|i| VariantId::Enum(*id, i))
            .collect(),
        Type::SliceError | Type::NumericError => vec![VariantId::None],
        _ => unreachable!("checked sum type"),
    }
}

pub(super) fn tag(variant: VariantId) -> usize {
    match variant {
        VariantId::None | VariantId::Ok => 0,
        VariantId::Some | VariantId::Err => 1,
        VariantId::Enum(_, index) => index,
    }
}

pub(super) fn fields<'p>(
    program: &'p CheckedProgram,
    ty: &'p Type,
    variant: VariantId,
) -> Vec<&'p Type> {
    match (ty, variant) {
        (_, VariantId::None) => vec![],
        (Type::Option(ty), VariantId::Some)
        | (Type::Result { ok: ty, .. }, VariantId::Ok)
        | (Type::Result { err: ty, .. }, VariantId::Err) => vec![ty],
        (Type::Enum(..), VariantId::Enum(id, index)) => {
            match &program.enums[id.0].variants[index].payload {
                VariantPayload::Unit => vec![],
                VariantPayload::Tuple(types) => types.iter().collect(),
                VariantPayload::Record(fields) => fields.iter().map(|field| &field.ty).collect(),
            }
        }
        _ => unreachable!("checked variant"),
    }
}

pub(super) fn field<'p>(program: &'p CheckedProgram, ty: &'p Type, index: usize) -> &'p Type {
    match ty {
        Type::Struct(id, _) => &program.structs[id.0].fields[index].ty,
        Type::Tuple(types) => &types[index],
        _ => unreachable!("checked field projection"),
    }
}
