use super::{CheckedProgram, Ty};
use std::collections::BTreeMap;

impl CheckedProgram {
    pub(crate) fn inhabited(&self, ty: &Ty) -> bool {
        match ty {
            Ty::Tuple(items) => items.iter().all(|item| self.inhabited(item)),
            Ty::Array(item, count) => *count == 0 || self.inhabited(item),
            Ty::Never => false,
            Ty::Parameter(_) => true,
            Ty::Record(..) | Ty::Enum(..) => self.generic_properties(ty).inhabited,
            Ty::Reference { referent, .. } => self.inhabited(referent),
            Ty::Result(ok, error) => self.inhabited(ok) || self.inhabited(error),
            // Empty collections exist even when no element can exist.
            _ => true,
        }
    }

    // Lexical inference can prove an empty container or empty variant exists
    // before its generic arguments settle, without guessing unknown payloads.
    pub(crate) fn partial_inhabitation(&self, ty: &Ty) -> Option<bool> {
        fn visit(
            program: &crate::ir::CheckedProgram,
            ty: &Ty,
            memo: &mut BTreeMap<Ty, Option<bool>>,
        ) -> Option<bool> {
            if let Some(inhabited) = memo.get(ty) {
                return *inhabited;
            }
            let result = if !ty.has_variables() {
                Some(program.inhabited(ty))
            } else {
                match ty {
                    Ty::Tuple(items) => {
                        let mut result = Some(true);
                        for item in items {
                            match visit(program, item, memo) {
                                Some(false) => {
                                    result = Some(false);
                                    break;
                                }
                                None => result = None,
                                Some(true) => {}
                            }
                        }
                        result
                    }
                    Ty::Array(_, 0) => Some(true),
                    Ty::Array(item, _) => visit(program, item, memo),
                    Ty::TypeVariable(_) => None,
                    Ty::List(_) | Ty::Slice(_) | Ty::FunctionPointer(..) => Some(true),
                    Ty::Reference { referent, .. } => visit(program, referent, memo),
                    Ty::Result(ok, error) => {
                        match (visit(program, ok, memo), visit(program, error, memo)) {
                            (Some(true), _) | (_, Some(true)) => Some(true),
                            (Some(false), Some(false)) => Some(false),
                            _ => None,
                        }
                    }
                    Ty::Record(id, _) | Ty::Enum(id, _) => {
                        // Inline layouts were checked before elaboration; recursive
                        // collections stop above. Memoize shared generic subtrees.
                        let record = matches!(ty, Ty::Record(..));
                        let count = if record {
                            program.records[*id].fields.len()
                        } else {
                            program.enums[*id].variants.len()
                        };
                        let mut result = Some(record);
                        for index in 0..count {
                            let member = if record {
                                Some(program.field_type(ty, index))
                            } else {
                                program.variant_type(ty, index)
                            };
                            let inhabited = member
                                .as_ref()
                                .map_or(Some(true), |ty| visit(program, ty, memo));
                            if inhabited == Some(!record) {
                                result = inhabited;
                                break;
                            }
                            if inhabited.is_none() {
                                result = None;
                            }
                        }
                        result
                    }
                    _ => unreachable!("component holes occur only in compound types"),
                }
            };
            memo.insert(ty.clone(), result);
            result
        }
        visit(self, ty, &mut BTreeMap::new())
    }

    pub(crate) fn resolve_inhabitation(&mut self) {
        loop {
            let mut changed = false;
            for id in 0..self.records.len() {
                if !self.records[id].inhabited
                    && self.records[id]
                        .fields
                        .iter()
                        .all(|field| self.inhabited(&field.ty))
                {
                    self.records[id].inhabited = true;
                    changed = true;
                }
            }
            for id in 0..self.enums.len() {
                if !self.enums[id].inhabited
                    && self.enums[id]
                        .variants
                        .iter()
                        .any(|(_, payload)| payload.as_ref().is_none_or(|ty| self.inhabited(ty)))
                {
                    self.enums[id].inhabited = true;
                    changed = true;
                }
            }
            if !changed {
                return;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Ty;
    use crate::ir::{loans::Access, origins::Origin};

    #[test]
    fn partial_inhabitation_distinguishes_unknown_payloads_from_empty_containers() {
        use crate::{
            ir::{TypeVariable, parameters::Argument},
            source::Span,
        };
        let program = crate::check_source("struct Single[T]{item:T}\nstruct Container[T]{item:List[T]}\nstruct Dead[T]{item:T,dead:never}\nenum Choice[T]{Full(T),Empty}\nenum Only[T]{Full(T)}\nfn main()->i64{0}").unwrap();
        let hole = Ty::TypeVariable(TypeVariable::Call(
            Span {
                source: 0,
                start: 0,
                end: 1,
            },
            0,
        ));
        let arguments = vec![Argument::Type(hole.clone())];
        for (ty, expected) in [
            (hole.clone(), None),
            (Ty::List(Box::new(hole.clone())), Some(true)),
            (Ty::Record(0, arguments.clone()), None),
            (Ty::Record(1, arguments.clone()), Some(true)),
            (Ty::Record(2, arguments.clone()), Some(false)),
            (Ty::Enum(0, arguments.clone()), Some(true)),
            (Ty::Enum(1, arguments), None),
            (
                Ty::Result(Box::new(hole.clone()), Box::new(Ty::Never)),
                None,
            ),
            (Ty::Result(Box::new(hole), Box::new(Ty::Unit)), Some(true)),
        ] {
            assert_eq!(program.partial_inhabitation(&ty), expected, "{ty:?}");
        }
    }

    #[test]
    fn inhabitation_follows_definitions_not_layout_or_declaration_order() {
        let program = crate::check_source("struct Forward {live:Later}\nstruct Dead{n:never,data:Bytes}\nstruct Later{}\nenum Empty{}\nenum Missing{Data(Dead)}\nenum Choice{Missing(Dead),Present(Later)}\nfn main()->i64{0}").unwrap();
        for (ty, expected) in [
            (Ty::Never, false),
            (Ty::Record(0, vec![]), true),
            (Ty::Record(1, vec![]), false),
            (Ty::Record(2, vec![]), true),
            (Ty::Enum(0, vec![]), false),
            (Ty::Enum(1, vec![]), false),
            (Ty::Enum(2, vec![]), true),
            (
                Ty::Reference {
                    origin: Origin::Static,
                    access: Access::Shared,
                    referent: Box::new(Ty::Enum(0, vec![])),
                },
                false,
            ),
            (Ty::List(Box::new(Ty::Never)), true),
            (Ty::Result(Box::new(Ty::Never), Box::new(Ty::Never)), false),
            (Ty::Result(Box::new(Ty::Never), Box::new(Ty::Unit)), true),
        ] {
            assert_eq!(program.inhabited(&ty), expected, "{ty:?}");
        }
    }
}
