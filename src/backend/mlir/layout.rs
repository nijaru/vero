//! Hosted 64-bit layouts and whole-program layout qualification.
//! Child aliases are emitted before their users; shared graphs stay shared.
use crate::ir::{CheckedProgram, Ty, instances::Instances};
use std::fmt::Write;

pub(super) struct Layout {
    pub ty: Ty,
    pub llvm: String,
    pub size: u64,
    pub align: u64,
    pub offsets: Vec<u64>,
    definition: Option<String>,
}

#[derive(Default)]
pub(super) struct Types {
    pub entries: Vec<Layout>,
    indirect: Vec<Ty>,
}

impl Types {
    pub fn checked(program: &CheckedProgram, instances: &Instances) -> Result<Self, String> {
        let mut types = Self::default();
        for ty in &instances.types {
            types.intern(program, ty)?;
        }
        Ok(types)
    }

    pub fn intern(&mut self, program: &CheckedProgram, ty: &Ty) -> Result<usize, String> {
        let id = self.inline(program, ty)?;
        // Pointer layouts need no pointee layout to become complete. Finish
        // the inline owner before traversing its indirect edges.
        while let Some(pointee) = self.indirect.pop() {
            self.inline(program, &pointee)?;
        }
        Ok(id)
    }

    fn inline(&mut self, program: &CheckedProgram, ty: &Ty) -> Result<usize, String> {
        let physical = ty.physical();
        let ty = &physical;
        if let Some(id) = self.entries.iter().position(|entry| entry.ty == *ty) {
            return Ok(id);
        }
        let limit = || {
            format!(
                "type {} exceeds hosted 64-bit layout limits",
                program.type_name(ty)
            )
        };
        let mut offsets = Vec::new();
        let (llvm, size, align, body) = match ty {
            Ty::Unit | Ty::Never => ("!llvm.struct<()>".into(), 0, 1, None),
            Ty::Bool => ("i1".into(), 1, 1, None),
            Ty::Integer(kind) => {
                let size = u64::from(kind.width() / 8);
                (format!("i{}", kind.width()), size, size, None)
            }
            Ty::Float(kind) => {
                let size = u64::from(kind.width() / 8);
                (format!("f{}", kind.width()), size, size, None)
            }
            Ty::BuiltinEnum(kind) => {
                let payloads = kind
                    .variants()
                    .iter()
                    .filter_map(|variant| variant.payload());
                let mut size = 0;
                for payload in payloads {
                    let id = self.inline(program, &payload)?;
                    size = size.max(self.entries[id].size);
                }
                if size == 0 {
                    ("i64".into(), 8, 8, None)
                } else {
                    let words = size.div_ceil(8);
                    (
                        String::new(),
                        8 + words * 8,
                        8,
                        Some(format!("i64, !llvm.array<{words} x i64>")),
                    )
                }
            }
            Ty::NumericVariable(_) | Ty::TypeVariable(_) | Ty::Parameter(_) => {
                unreachable!("unresolved type in checked program")
            }
            Ty::Bytes => ("!llvm.ptr".into(), 8, 8, None),
            Ty::List(item) => {
                self.indirect.push(*item.clone());
                ("!llvm.ptr".into(), 8, 8, None)
            }
            Ty::Reference { referent, .. } => {
                self.indirect.push(*referent.clone());
                ("!llvm.ptr".into(), 8, 8, None)
            }
            Ty::ByteView(_) | Ty::TextView(_) => {
                ("!llvm.struct<(!llvm.ptr, i64)>".into(), 16, 8, None)
            }
            Ty::Record(id, _) => {
                let mut size = 0;
                let mut align = 1;
                let mut fields = Vec::new();
                for field in 0..program.records[*id].fields.len() {
                    let field = program.field_type(ty, field);
                    let id = self.inline(program, &field)?;
                    let layout = &self.entries[id];
                    size = round_up(size, layout.align).ok_or_else(limit)?;
                    offsets.push(size);
                    size = size.checked_add(layout.size).ok_or_else(limit)?;
                    align = align.max(layout.align);
                    fields.push(layout.llvm.clone());
                }
                (
                    String::new(),
                    round_up(size, align).ok_or_else(limit)?,
                    align,
                    Some(fields.join(", ")),
                )
            }
            Ty::Result(ok, error) => {
                let ok = self.inline(program, ok)?;
                let error = self.inline(program, error)?;
                let words = self.entries[ok]
                    .size
                    .max(self.entries[error].size)
                    .div_ceil(8);
                (
                    String::new(),
                    8 + words * 8,
                    8,
                    Some(format!("i64, !llvm.array<{words} x i64>")),
                )
            }
            Ty::Enum(id, _) => {
                let mut size = 0;
                for variant in 0..program.enums[*id].variants.len() {
                    if let Some(payload) = program.variant_type(ty, variant) {
                        let id = self.inline(program, &payload)?;
                        size = size.max(self.entries[id].size);
                    }
                }
                let words = size.div_ceil(8);
                (
                    String::new(),
                    8 + words * 8,
                    8,
                    Some(format!("i64, !llvm.array<{words} x i64>")),
                )
            }
        };
        // All offsets, allocations, list strides and runtime sizes use signed i64.
        // Payload sizes have already passed this check, so rounding plus a tag
        // above cannot overflow u64; the combined aggregate is checked here.
        if size > i64::MAX as u64 {
            return Err(limit());
        }
        let id = self.entries.len();
        let (llvm, definition) = if let Some(body) = body {
            (
                format!("!k_t{id}"),
                Some(format!("!k_t{id} = !llvm.struct<\"k_t{id}\", ({body})>")),
            )
        } else {
            (llvm, None)
        };
        self.entries.push(Layout {
            ty: ty.clone(),
            llvm,
            size,
            align,
            offsets,
            definition,
        });
        Ok(id)
    }

    pub fn aliases(&self) -> String {
        let mut out = String::new();
        for layout in &self.entries {
            if let Some(definition) = &layout.definition {
                writeln!(out, "{definition}").unwrap();
            }
        }
        out
    }
}

fn round_up(size: u64, align: u64) -> Option<u64> {
    Some(size.checked_add(align - 1)? / align * align)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hosted_layouts_preserve_padding_and_payload_alignment() {
        let program = crate::check_source(
            "struct Empty {}\nstruct Mixed { flag: Bool, unit: Unit, n: I64, bytes: Bytes, last: Bool }\nenum Choice { Empty, Value(Mixed) }\nfn main() -> I64 { 0 }",
        ).unwrap();
        let mut types = Types::default();
        let cases = [
            (Ty::Unit, 0, 1),
            (Ty::Bool, 1, 1),
            (Ty::Integer(crate::ir::IntegerType::I64), 8, 8),
            (Ty::Bytes, 8, 8),
            (Ty::BuiltinEnum(crate::ir::BuiltinEnum::Io), 8, 8),
            (Ty::BuiltinEnum(crate::ir::BuiltinEnum::Numeric), 8, 8),
            (Ty::BuiltinEnum(crate::ir::BuiltinEnum::Utf8), 16, 8),
            (Ty::ByteView(crate::ir::origins::Origin::Static), 16, 8),
            (Ty::List(Box::new(Ty::Unit)), 8, 8),
            (Ty::Record(0, vec![]), 0, 1),
            (Ty::Record(1, vec![]), 32, 8),
            (Ty::Enum(0, vec![]), 40, 8),
            (Ty::Result(Box::new(Ty::Unit), Box::new(Ty::Unit)), 8, 8),
            (
                Ty::Result(
                    Box::new(Ty::Unit),
                    Box::new(Ty::BuiltinEnum(crate::ir::BuiltinEnum::Io)),
                ),
                16,
                8,
            ),
        ];
        for (ty, size, align) in cases {
            let id = types.intern(&program, &ty).unwrap();
            let layout = &types.entries[id];
            assert_eq!((layout.size, layout.align), (size, align), "{ty:?}");
        }
        let mixed = types.intern(&program, &Ty::Record(1, vec![])).unwrap();
        assert_eq!(types.entries[mixed].offsets, [0, 1, 8, 16, 24]);
    }

    fn graph(depth: usize) -> CheckedProgram {
        let mut source = String::from("struct R0 { a: I64, b: I64 }\n");
        for id in 1..depth {
            writeln!(source, "struct R{id} {{ a: R{}, b: R{} }}", id - 1, id - 1).unwrap();
        }
        source.push_str("fn main() -> I64 { 0 }");
        crate::check_source(&source).unwrap()
    }

    #[test]
    fn shared_nominal_graphs_emit_linear_child_first_aliases() {
        fn aliases(depth: usize) -> String {
            let program = graph(depth);
            let mut types = Types::default();
            let id = types
                .intern(&program, &Ty::Record(depth - 1, vec![]))
                .unwrap();
            assert_eq!(types.entries[id].size, 8 << depth);
            assert_eq!(types.entries.len(), depth + 1);
            let output = types.aliases();
            for child in 1..depth {
                let child_definition = output.find(&format!("!k_t{child} =")).unwrap();
                let parent_definition = output.find(&format!("!k_t{} =", child + 1)).unwrap();
                assert!(child_definition < parent_definition);
            }
            output
        }
        assert!(aliases(16).len() < aliases(8).len() * 3);
    }

    #[test]
    fn oversized_checked_graphs_diagnose_before_emission() {
        let program = graph(64);
        // Unused declarations are no longer layout roots. Explicitly qualify
        // this graph to retain the target-size overflow check.
        let mut types = Types::default();
        let error = match types.intern(&program, &Ty::Record(63, vec![])) {
            Ok(_) => panic!("unaddressable types must fail target qualification"),
            Err(error) => error,
        };
        assert!(error.contains("exceeds hosted 64-bit layout limits"));
    }
}
