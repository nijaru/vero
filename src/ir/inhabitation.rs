use super::{CheckedProgram, Ty};

impl CheckedProgram {
    pub(crate) fn inhabited(&self, ty: &Ty) -> bool {
        match ty {
            Ty::Never => false,
            Ty::Parameter(_) => {
                unreachable!("alias parameters are substituted before value checking")
            }
            Ty::Record(id, _) => self.records[*id].inhabited,
            Ty::Enum(id, _) => self.enums[*id].inhabited,
            Ty::Reference { referent, .. } => self.inhabited(referent),
            Ty::Result(ok, error) => self.inhabited(ok) || self.inhabited(error),
            // Empty collections exist even when no element can exist.
            _ => true,
        }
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
    fn inhabitation_follows_definitions_not_layout_or_declaration_order() {
        let program = crate::check_source("struct Forward {live:Later}\nstruct Dead{n:Never,data:Bytes}\nstruct Later{}\nenum Empty{}\nenum Missing{Data(Dead)}\nenum Choice{Missing(Dead),Present(Later)}\nfn main()->I64{0}").unwrap();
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
