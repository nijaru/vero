//! Hosted 64-bit layouts and whole-program layout qualification.
//! Child aliases are emitted before their users; shared graphs stay shared.
use crate::ir::{CheckedProgram, Ty, instances::Instances};
use std::{collections::BTreeMap, fmt::Write};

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
    ids: BTreeMap<Ty, usize>,
    indirect: Vec<Ty>,
}

impl Types {
    pub fn checked(program: &CheckedProgram, instances: &Instances) -> Result<Self, String> {
        let mut types = Self::default();
        // Signature/local roots are stored values, unlike expression roots
        // which also include unsized Deref places. Never tolerate an unsized
        // owner merely because the type also occurs as a valid referent.
        for function in &instances.functions {
            for parameter in &function.signature.params {
                types.intern(program, &parameter.ty)?;
            }
            types.intern(program, &function.signature.result)?;
            for local in &function.locals {
                types.intern(program, &local.ty)?;
            }
        }
        for ty in &instances.types {
            types.referent(program, ty)?;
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

    // Discovery includes referent places as well as stored values. A slice has
    // identity and a sized element layout, but never a value layout of its own.
    fn referent(&mut self, program: &CheckedProgram, ty: &Ty) -> Result<(), String> {
        if let Ty::Slice(item) = ty {
            self.intern(program, item)?;
        } else {
            self.intern(program, ty)?;
        }
        Ok(())
    }

    fn inline(&mut self, program: &CheckedProgram, ty: &Ty) -> Result<usize, String> {
        let root = ty.physical();
        let mut pending = vec![(root.clone(), None)];
        while let Some((ty, children)) = pending.pop() {
            if self.ids.contains_key(&ty) {
                continue;
            }
            if let Some(children) = children {
                self.finish(program, ty, children)?;
                continue;
            }
            // Inline layout is an acyclic checked graph, not a bounded-depth
            // type term. Traverse it child-first without using the host stack.
            let children: Vec<_> = match &ty {
                Ty::Tuple(items) => items.iter().map(Ty::physical).collect(),
                Ty::Array(item, _) => vec![item.physical()],
                Ty::Record(id, _) => (0..program.records[*id].fields.len())
                    .map(|field| program.field_type(&ty, field).physical())
                    .collect(),
                Ty::Enum(id, _) => (0..program.enums[*id].variants.len())
                    .filter_map(|variant| program.variant_type(&ty, variant))
                    .map(|ty| ty.physical())
                    .collect(),
                Ty::BuiltinEnum(kind) => kind
                    .variants()
                    .iter()
                    .filter_map(|variant| variant.payload())
                    .collect(),
                Ty::Result(ok, error) => vec![*ok.clone(), *error.clone()],
                _ => Vec::new(),
            };
            pending.push((ty, Some(children.clone())));
            pending.extend(children.into_iter().rev().map(|child| (child, None)));
        }
        Ok(self.ids[&root])
    }

    fn finish(
        &mut self,
        program: &CheckedProgram,
        ty: Ty,
        children: Vec<Ty>,
    ) -> Result<(), String> {
        let children: Vec<_> = children.iter().map(|ty| self.ids[ty]).collect();
        let limit = || {
            format!(
                "type {} exceeds hosted 64-bit layout limits",
                program.type_name(&ty)
            )
        };
        let mut offsets = Vec::new();
        let (llvm, size, align, body) = match &ty {
            Ty::Unit | Ty::Never => ("!llvm.struct<()>".into(), 0, 1, None),
            Ty::Bool => ("i1".into(), 1, 1, None),
            Ty::Array(_, count) => {
                let element = &self.entries[children[0]];
                let size = element
                    .size
                    .checked_mul(*count as u64)
                    .filter(|size| *size <= i64::MAX as u64)
                    .ok_or_else(limit)?;
                (
                    format!("!llvm.array<{count} x {}>", element.llvm),
                    size,
                    element.align,
                    None,
                )
            }
            Ty::Integer(kind) => {
                let size = u64::from(kind.width() / 8);
                (format!("i{}", kind.width()), size, size, None)
            }
            Ty::Float(kind) => {
                let size = u64::from(kind.width() / 8);
                (format!("f{}", kind.width()), size, size, None)
            }
            Ty::BuiltinEnum(_) => {
                let mut size = 0;
                for id in children {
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
            Ty::Bytes | Ty::TextBacking => ("!llvm.ptr".into(), 8, 8, None),
            // Contract terms do not form stored fields. Invoked and addressed
            // functions contribute their actual ABI types as separate roots.
            Ty::FunctionPointer(..) => ("!llvm.ptr".into(), 8, 8, None),
            Ty::List(item) => {
                self.indirect.push(*item.clone());
                ("!llvm.ptr".into(), 8, 8, None)
            }
            Ty::Reference { referent, .. } => {
                if let Ty::Slice(item) = referent.as_ref() {
                    self.indirect.push(*item.clone());
                    ("!llvm.struct<(!llvm.ptr, i64)>".into(), 16, 8, None)
                } else {
                    self.indirect.push(*referent.clone());
                    ("!llvm.ptr".into(), 8, 8, None)
                }
            }
            Ty::Slice(_) => {
                return Err(format!(
                    "unsized referent {} has no value layout",
                    program.type_name(&ty)
                ));
            }
            Ty::ByteView(_) | Ty::TextView(_) => {
                ("!llvm.struct<(!llvm.ptr, i64)>".into(), 16, 8, None)
            }
            Ty::Record(_, _) | Ty::Tuple(_) => {
                let (field_offsets, size, align) = product_layout(children.iter().map(|id| {
                    let layout = &self.entries[*id];
                    (layout.size, layout.align)
                }))
                .ok_or_else(limit)?;
                offsets = field_offsets;
                let fields = children
                    .iter()
                    .map(|id| self.entries[*id].llvm.as_str())
                    .collect::<Vec<_>>();
                (String::new(), size, align, Some(fields.join(", ")))
            }
            Ty::Result(_, _) => {
                let words = self.entries[children[0]]
                    .size
                    .max(self.entries[children[1]].size)
                    .div_ceil(8);
                (
                    String::new(),
                    8 + words * 8,
                    8,
                    Some(format!("i64, !llvm.array<{words} x i64>")),
                )
            }
            Ty::Enum(_, _) => {
                let mut size = 0;
                for id in children {
                    size = size.max(self.entries[id].size);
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
        self.ids.insert(ty.clone(), id);
        self.entries.push(Layout {
            ty,
            llvm,
            size,
            align,
            offsets,
            definition,
        });
        Ok(())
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

// Coercions are already checked. Callable contracts describe code, not stored
// fields; changing one preserves its code pointer and any enclosing tuple's
// offsets/ownership flags. Keep instance keys and all other stored types intact.
pub(super) fn coercion_preserves_storage(actual: &Ty, expected: &Ty) -> bool {
    let actual = actual.physical();
    let expected = expected.physical();
    let mut pending = vec![(&actual, &expected)];
    while let Some((actual, expected)) = pending.pop() {
        match (actual, expected) {
            (Ty::FunctionPointer(_), Ty::FunctionPointer(_)) => {}
            (Ty::Tuple(a), Ty::Tuple(b)) if a.len() == b.len() => pending.extend(a.iter().zip(b)),
            _ if actual == expected => {}
            _ => return false,
        }
    }
    true
}

fn product_layout(fields: impl IntoIterator<Item = (u64, u64)>) -> Option<(Vec<u64>, u64, u64)> {
    let mut offsets = Vec::new();
    let mut size = 0;
    let mut align = 1;
    for (field_size, field_align) in fields {
        size = round_up(size, field_align)?;
        offsets.push(size);
        size = size.checked_add(field_size)?;
        align = align.max(field_align);
    }
    Some((offsets, round_up(size, align)?, align))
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
            "struct Empty {}\nstruct Mixed { flag: bool, unit: void, n: i64, bytes: Bytes, last: bool }\nenum Choice { Empty, Value(Mixed) }\nfn main() -> i64 { 0 }",
        ).unwrap();
        let mut types = Types::default();
        let cases = [
            (Ty::Unit, 0, 1),
            (Ty::Bool, 1, 1),
            (Ty::Integer(crate::ir::IntegerType::I64), 8, 8),
            (Ty::Integer(crate::ir::IntegerType::Int), 8, 8),
            (Ty::Integer(crate::ir::IntegerType::Uint), 8, 8),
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
        let tuple = Ty::Tuple(vec![
            Ty::Bool,
            Ty::Unit,
            Ty::Integer(crate::ir::IntegerType::I64),
            Ty::Bytes,
            Ty::Bool,
        ]);
        let tuple_id = types.intern(&program, &tuple).unwrap();
        let layout = &types.entries[tuple_id];
        assert_eq!((layout.size, layout.align), (32, 8));
        assert_eq!(layout.offsets, [0, 1, 8, 16, 24]);
        assert_ne!(
            tuple_id, mixed,
            "structural identity is not a synthetic nominal"
        );
        let zst = types
            .intern(&program, &Ty::Tuple(vec![Ty::Record(0, vec![]), Ty::Unit]))
            .unwrap();
        assert_eq!((types.entries[zst].size, types.entries[zst].align), (0, 1));
        assert_eq!(types.entries[zst].offsets, [0, 0]);
    }

    #[test]
    fn product_packing_models_32_and_64_bit_components_without_claiming_a_native32_target() {
        // Model (Bool, Unit, int, &Slice[int], I32, &int). Only component
        // sizes/alignments are modeled; source checking and emission stay hosted64.
        for (word, offsets, size) in [
            (4, vec![0, 1, 4, 8, 16, 20], 24),
            (8, vec![0, 1, 8, 16, 32, 40], 48),
        ] {
            assert_eq!(
                product_layout([
                    (1, 1),
                    (0, 1),
                    (word, word),
                    (2 * word, word),
                    (4, 4),
                    (word, word)
                ]),
                Some((offsets, size, word)),
            );
        }
        assert_eq!(product_layout([(0, 1), (0, 1)]), Some((vec![0, 0], 0, 1)));
        assert!(product_layout([(u64::MAX, 1), (1, 1)]).is_none());
        assert!(product_layout([(u64::MAX, 8)]).is_none());
    }

    #[test]
    fn slices_qualify_referents_without_inventing_value_layouts() {
        use crate::ir::parameters::Argument;
        use crate::ir::{IntegerType, loans::Access, origins::Origin};
        let program =
            crate::check_source("struct Holder[origin a,T]{data:ref[a] T}\nfn main()->i64{0}")
                .unwrap();
        let integer = Ty::Integer(IntegerType::I64);
        let slice = Ty::Slice(Box::new(integer.clone()));
        let reference = |referent: Ty, access| Ty::Reference {
            origin: Origin::Static,
            access,
            referent: Box::new(referent),
        };
        let mut types = Types::default();
        for access in [Access::Shared, Access::Exclusive] {
            let id = types
                .intern(&program, &reference(slice.clone(), access))
                .unwrap();
            assert_eq!((types.entries[id].size, types.entries[id].align), (16, 8));
        }
        let thin = types
            .intern(
                &program,
                &reference(Ty::ByteView(Origin::Static), Access::Shared),
            )
            .unwrap();
        assert_eq!(types.entries[thin].size, 8);
        for (argument, size) in [(integer, 8), (slice.clone(), 16)] {
            let holder = Ty::Record(
                0,
                vec![Argument::Origin(Origin::Static), Argument::Type(argument)],
            );
            let id = types.intern(&program, &holder).unwrap();
            assert_eq!(types.entries[id].size, size);
        }
        assert!(!types.entries.iter().any(|layout| layout.ty == slice));
        for invalid in [slice.clone(), Ty::List(Box::new(slice.clone()))] {
            let error = Types::default().intern(&program, &invalid).unwrap_err();
            assert!(error.contains("no value layout"), "{error}");
        }
        assert_eq!(slice.known_sized(), Some(false));
        assert!(program.inhabited(&Ty::Slice(Box::new(Ty::Never))));
        assert!(program.inhabited(&reference(Ty::Slice(Box::new(Ty::Never)), Access::Shared)));
    }

    fn graph(depth: usize) -> CheckedProgram {
        let mut source = String::from("struct R0 { a: i64, b: i64 }\n");
        for id in 1..depth {
            writeln!(source, "struct R{id} {{ a: R{}, b: R{} }}", id - 1, id - 1).unwrap();
        }
        source.push_str("fn main() -> i64 { 0 }");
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
