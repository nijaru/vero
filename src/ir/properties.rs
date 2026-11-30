//! Argument-dependent nominal value facts. These are type facts, never loan DATA.
use super::{CheckedProgram, Ty, loans::Access, origins::Owner, parameters::TypeRequirement};

#[derive(Clone, Copy)]
pub(crate) struct Properties {
    pub copyable: bool,
    pub needs_drop: bool,
    pub has_drop_hook: bool,
    pub contains_borrow: bool,
    pub must_use: bool,
    pub inhabited: bool,
}

impl Properties {
    const SCALAR: Self = Self {
        copyable: true,
        needs_drop: false,
        has_drop_hook: false,
        contains_borrow: false,
        must_use: false,
        inhabited: true,
    };

    fn include(&mut self, child: Self) {
        self.copyable &= child.copyable;
        self.needs_drop |= child.needs_drop;
        self.has_drop_hook |= child.has_drop_hook;
        self.contains_borrow |= child.contains_borrow;
        self.inhabited &= child.inhabited;
    }
}

impl Ty {
    // Nominal values have fixed layouts under their formation requirements.
    // Reference layout is fixed per instantiation, independently of its target.
    pub(crate) fn known_sized(&self) -> Option<bool> {
        match self {
            Self::Parameter(_) | Self::TypeVariable(_) => None,
            Self::Slice(_) => Some(false),
            Self::Unit
            | Self::Never
            | Self::Integer(_)
            | Self::Float(_)
            | Self::NumericVariable(_)
            | Self::Bool
            | Self::Bytes
            | Self::TextBacking
            | Self::ByteView(_)
            | Self::TextView(_)
            | Self::Reference { .. }
            | Self::BuiltinEnum(_)
            | Self::FunctionPointer(_)
            | Self::List(_)
            | Self::Array(..)
            | Self::Result(..)
            | Self::Tuple(_)
            | Self::Record(..)
            | Self::Enum(..) => Some(true),
        }
    }
}

impl CheckedProgram {
    pub(crate) fn value_requirements(&self, ty: &Ty) -> Vec<TypeRequirement> {
        let mut requirements = self.type_requirements(ty);
        if ty.known_sized() != Some(true) {
            requirements.push(TypeRequirement::Sized(ty.clone()));
        }
        requirements
    }

    // Ordinary application/storage requirements stop at an invocation frame.
    // Ty::terms still includes the entire domain for dependency/substitution
    // queries; it is not a storage-WF traversal.
    pub(crate) fn type_requirements(&self, ty: &Ty) -> Vec<TypeRequirement> {
        let mut requirements = vec![];
        let mut pending = vec![ty];
        while let Some(ty) = pending.pop() {
            let mut require_sized = |item: &Ty| {
                if item.known_sized() != Some(true) {
                    let required = TypeRequirement::Sized(item.clone());
                    if !requirements.contains(&required) {
                        requirements.push(required);
                    }
                }
            };
            match ty {
                Ty::Tuple(items) => {
                    for item in items {
                        require_sized(item);
                    }
                }
                Ty::List(item) | Ty::Slice(item) | Ty::Array(item, _) => require_sized(item),
                Ty::Result(ok, error) => {
                    require_sized(ok);
                    require_sized(error);
                }
                _ => {}
            }
            for required in self.application_type_requirements(ty) {
                if matches!(&required, TypeRequirement::Sized(ty) if ty.known_sized() == Some(true))
                {
                    continue;
                }
                if !requirements.contains(&required) {
                    requirements.push(required);
                }
            }
            if !matches!(ty, Ty::FunctionPointer(_)) {
                pending.extend(ty.terms());
            }
        }
        requirements
    }

    pub(crate) fn parameter_copyable(&self, parameter: super::parameters::TypeParameter) -> bool {
        fn entails(ty: &Ty, parameter: super::parameters::TypeParameter) -> bool {
            match ty {
                Ty::Parameter(other) => *other == parameter,
                Ty::Tuple(items) => items.iter().any(|item| entails(item, parameter)),
                Ty::Result(ok, error) => entails(ok, parameter) || entails(error, parameter),
                _ => false,
            }
        }
        let requirements = match parameter.owner {
            Owner::Record(id) => &self.records[id].type_requirements,
            Owner::Enum(id) => &self.enums[id].type_requirements,
            Owner::Function(id) => &self.signatures[id].type_requirements,
            _ => return false,
        };
        requirements
            .iter()
            .any(|required| matches!(required, TypeRequirement::Copy(ty) if entails(ty, parameter)))
    }

    pub(crate) fn generic_properties(&self, ty: &Ty) -> Properties {
        fn visit(
            program: &CheckedProgram,
            ty: &Ty,
            memo: &mut Vec<(Ty, Properties)>,
        ) -> Properties {
            if let Some((_, properties)) = memo.iter().find(|(seen, _)| seen == ty) {
                return *properties;
            }
            let mut result = Properties::SCALAR;
            match ty {
                Ty::Parameter(parameter) => {
                    result.copyable = program.parameter_copyable(*parameter);
                    result.needs_drop = !result.copyable;
                    result.has_drop_hook = !result.copyable;
                    result.contains_borrow = true;
                    // Abstract inputs carry no public must-use marker; concrete
                    // aggregate/result uses are checked with their actual types.
                }
                Ty::Tuple(items) => {
                    for item in items {
                        result.include(visit(program, item, memo));
                    }
                }
                Ty::Array(item, length) => {
                    if *length != 0 {
                        result.include(visit(program, item, memo));
                    }
                }
                Ty::Never => result.inhabited = false,
                Ty::Bytes | Ty::TextBacking => {
                    result.copyable = false;
                    result.needs_drop = true;
                }
                Ty::ByteView(_) | Ty::TextView(_) => result.contains_borrow = true,
                Ty::Reference {
                    access, referent, ..
                } => {
                    result.copyable = *access == Access::Shared;
                    result.contains_borrow = true;
                    result.inhabited = visit(program, referent, memo).inhabited;
                }
                Ty::Slice(item) => {
                    result.copyable = false;
                    result.contains_borrow = program.contains_borrow(item);
                }
                Ty::List(item) => {
                    let child = visit(program, item, memo);
                    result.copyable = false;
                    result.needs_drop = true;
                    result.has_drop_hook = child.has_drop_hook;
                    result.contains_borrow = child.contains_borrow;
                }
                Ty::Result(ok, error) => {
                    let ok = visit(program, ok, memo);
                    let error = visit(program, error, memo);
                    result.include(ok);
                    result.include(error);
                    result.must_use = true;
                    result.inhabited = ok.inhabited || error.inhabited;
                }
                Ty::Record(id, _) if !program.records[*id].parameters.types.is_empty() => {
                    let declaration = &program.records[*id];
                    result.copyable = declaration.copy_marker;
                    result.needs_drop = declaration.destructor.is_some();
                    result.has_drop_hook = declaration.destructor.is_some();
                    for field in 0..declaration.fields.len() {
                        result.include(visit(program, &program.field_type(ty, field), memo));
                    }
                    result.must_use = declaration.marker;
                }
                Ty::Enum(id, _) if !program.enums[*id].parameters.types.is_empty() => {
                    let declaration = &program.enums[*id];
                    result.copyable = declaration.copy_marker;
                    result.needs_drop = declaration.destructor.is_some();
                    result.has_drop_hook = declaration.destructor.is_some();
                    let mut inhabited = false;
                    for variant in 0..declaration.variants.len() {
                        if let Some(payload) = program.variant_type(ty, variant) {
                            let child = visit(program, &payload, memo);
                            inhabited |= child.inhabited;
                            result.include(child);
                        } else {
                            inhabited = true;
                        }
                    }
                    result.inhabited = inhabited;
                    result.must_use = declaration.marker;
                }
                Ty::Record(id, _) => {
                    let declaration = &program.records[*id];
                    result = Properties {
                        copyable: declaration.copyable,
                        needs_drop: declaration.needs_drop,
                        has_drop_hook: declaration.has_drop_hook,
                        contains_borrow: declaration.contains_borrow,
                        must_use: declaration.must_use,
                        inhabited: declaration.inhabited,
                    };
                }
                Ty::Enum(id, _) => {
                    let declaration = &program.enums[*id];
                    result = Properties {
                        copyable: declaration.copyable,
                        needs_drop: declaration.needs_drop,
                        has_drop_hook: declaration.has_drop_hook,
                        contains_borrow: declaration.contains_borrow,
                        must_use: declaration.must_use,
                        inhabited: declaration.inhabited,
                    };
                }
                Ty::TypeVariable(_) => unreachable!("properties follow component resolution"),
                _ => {}
            }
            memo.push((ty.clone(), result));
            result
        }
        visit(self, ty, &mut vec![])
    }
}
