use super::*;

impl Checker<'_> {
    pub(super) fn register_transfer_markers(&mut self) {
        let mut marker = |name: &str, supertraits| {
            let id = TraitId(self.checked.traits.len());
            self.checked.traits.push(CheckedTrait {
                name: name.into(),
                is_pub: true,
                is_builtin: true,
                generics: GenericParams::default(),
                supertraits,
                defaults: vec![],
                assoc_types: vec![],
                methods: vec![],
                span: builtin_span(),
            });
            id
        };
        self.checked.builtins.diagnostic_trait = marker("Diagnostic", vec![]);
        let storable = marker("Storable", vec![]);
        self.checked.builtins.storable_trait = storable;
        let transfer = marker(
            "Transfer",
            vec![TraitRef {
                trait_id: storable,
                args: vec![],
            }],
        );
        self.checked.builtins.transfer_trait = transfer;
        self.checked.builtins.zeroable_trait = marker(
            "Zeroable",
            vec![TraitRef {
                trait_id: transfer,
                args: vec![],
            }],
        );
    }

    pub(super) fn validate_zeroable_derives(&self) -> Result<()> {
        let program = &self.checked;
        let args = |g: &GenericParams| {
            g.params
                .iter()
                .enumerate()
                .map(|(i, p)| p.argument(i))
                .collect()
        };
        let validate = |generics: &GenericParams, ty: Type, span| {
            if transfer::valid_zeroable_derive(program, generics, &ty) {
                Ok(())
            } else {
                Err(invalid(
                    span,
                    "deriving Zeroable requires a defined, padding-free Transfer representation, no custom Drop, and a Zeroable zero payload or fields",
                ))
            }
        };
        for &id in &program.zeroable_structs {
            let s = &program.structs[id.0];
            validate(&s.generics, Type::Struct(id, args(&s.generics)), s.span)?;
        }
        for &id in &program.zeroable_enums {
            let e = &program.enums[id.0];
            validate(&e.generics, Type::Enum(id, args(&e.generics)), e.span)?;
        }
        Ok(())
    }
}
