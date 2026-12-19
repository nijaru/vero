use super::*;

impl Checker<'_> {
    pub(super) fn validate_from_variants(&self, id: EnumId, source: &[ast::Variant]) -> Result<()> {
        let item = &self.checked.enums[id.0];
        let mut seen = Vec::new();
        for (source, variant) in source.iter().zip(&item.variants).filter(|(_, v)| v.from) {
            let VariantPayload::Tuple(types) = &variant.payload else {
                unreachable!()
            };
            let normalized = types[0].normalize(&self.checked, &item.generics);
            for (prior, span) in &seen {
                if types::payloads_overlap(prior, &normalized, item.generics.params.len()) {
                    let payload = normalized.display_in(&self.checked, &item.generics);
                    let message = if prior == &normalized {
                        format!("duplicate @from payload type: {payload}")
                    } else {
                        let first = prior.display_in(&self.checked, &item.generics);
                        format!(
                            "overlapping @from payload types: {first} and {payload} are not guaranteed to be distinct"
                        )
                    };
                    let mut error = invalid(source.span, message)
                        .hint("Remove `@from` from one variant and construct it explicitly in a `catch` handler.");
                    error.related.push((*span, "first @from case here".into()));
                    return Err(error);
                }
            }
            seen.push((normalized, source.span));
        }
        Ok(())
    }

    pub(super) fn validate_trait_cycles(&self) -> Result<()> {
        for start in 0..self.checked.traits.len() {
            let mut visited = BTreeSet::new();
            let mut stack: Vec<TraitId> = self.checked.traits[start]
                .supertraits
                .iter()
                .map(|s| s.trait_id)
                .collect();
            while let Some(cur) = stack.pop() {
                if cur.0 == start {
                    return Err(invalid(
                        self.checked.traits[start].span,
                        "cyclic supertrait hierarchy",
                    ));
                }
                if visited.insert(cur) {
                    stack.extend(
                        self.checked.traits[cur.0]
                            .supertraits
                            .iter()
                            .map(|s| s.trait_id),
                    );
                }
            }
        }
        Ok(())
    }

    // All fields and payloads are now known. Walk substituted storage, not
    // type arguments, so forward references work and phantom types stay free.
    pub(super) fn infer_nominal_storage(&mut self) -> Result<()> {
        for index in 0..self.checked.structs.len() {
            let item = &self.checked.structs[index];
            let ty = Type::Struct(StructId(index), item.generics.arguments());
            let mut env = TypeEnv::from_generics(item.generics.clone(), None);
            env.infer_signature_constraints = true;
            self.require_view_storage(&ty, &mut env, item.span)?;
            self.checked.structs[index].generics = env.generics;
        }
        for index in 0..self.checked.enums.len() {
            let item = &self.checked.enums[index];
            let ty = Type::Enum(EnumId(index), item.generics.arguments());
            let mut env = TypeEnv::from_generics(item.generics.clone(), None);
            env.infer_signature_constraints = true;
            self.require_view_storage(&ty, &mut env, item.span)?;
            self.checked.enums[index].generics = env.generics;
        }
        Ok(())
    }

    pub(super) fn validate_nominal_layouts(&self) -> Result<()> {
        let program = &self.checked;
        for s in &program.structs {
            for field in &s.fields {
                if !s.is_view && field.ty.is_view_in(program, &s.generics) {
                    return Err(Diagnostic::invalid(
                        "V1006",
                        "an owning struct cannot store a dependent view",
                    )
                    .at(field.span));
                }
            }
        }
        for e in &program.enums {
            if e.is_builtin || e.is_view {
                continue;
            }
            for variant in &e.variants {
                for ty in payload_types(&variant.payload) {
                    if ty.is_view_in(program, &e.generics) {
                        return Err(Diagnostic::invalid(
                            "V1006",
                            "an enum cannot store a dependent view",
                        )
                        .at(e.span));
                    }
                }
            }
        }
        // Reject recursive by-value layouts with an iterative topological pass.
        let mut edges = BTreeMap::new();
        let mut collect = |owner, span, fields: Vec<&Type>| {
            let mut fields = fields;
            let mut dependencies = BTreeSet::new();
            while let Some(ty) = fields.pop() {
                match ty {
                    Type::Struct(id, args) => {
                        dependencies.insert(DeclarationKey::Struct(*id));
                        fields.extend(args);
                    }
                    Type::Enum(id, args) => {
                        dependencies.insert(DeclarationKey::Enum(*id));
                        fields.extend(args);
                    }
                    Type::Array { elem, .. } | Type::Option(elem) | Type::Table(_, elem) => {
                        fields.push(elem);
                    }
                    Type::Tuple(items) => fields.extend(items),
                    Type::Result { ok, err } => fields.extend([ok.as_ref(), err.as_ref()]),
                    Type::Map { key, value } => fields.extend([key.as_ref(), value.as_ref()]),
                    _ => {}
                }
            }
            edges.insert(owner, (span, dependencies));
        };
        for (index, s) in program.structs.iter().enumerate() {
            collect(
                DeclarationKey::Struct(StructId(index)),
                s.span,
                s.fields.iter().map(|f| &f.ty).collect(),
            );
        }
        for (index, e) in program.enums.iter().enumerate() {
            collect(
                DeclarationKey::Enum(EnumId(index)),
                e.span,
                e.variants
                    .iter()
                    .flat_map(|v| payload_types(&v.payload))
                    .collect(),
            );
        }
        while !edges.is_empty() {
            let ready: BTreeSet<_> = edges
                .iter()
                .filter_map(|(id, (_, deps))| deps.is_empty().then_some(*id))
                .collect();
            if ready.is_empty() {
                return Err(invalid(
                    edges.values().next().unwrap().0,
                    "recursive by-value data layout",
                ));
            }
            edges.retain(|id, (_, deps)| {
                deps.retain(|dep| !ready.contains(dep));
                !ready.contains(id)
            });
        }
        Ok(())
    }

    pub(super) fn validate_explicit_copy(&self) -> Result<()> {
        let program = &self.checked;
        for imp in program
            .impls
            .iter()
            .filter(|imp| imp.trait_ref.trait_id == program.builtins.copy_trait)
        {
            let (args, fields): (&[Type], Vec<&Type>) = match &imp.target_ty {
                Type::Struct(id, args) => (
                    args,
                    program.structs[id.0].fields.iter().map(|f| &f.ty).collect(),
                ),
                Type::Enum(id, args) => (
                    args,
                    program.enums[id.0]
                        .variants
                        .iter()
                        .flat_map(|v| payload_types(&v.payload))
                        .collect(),
                ),
                _ => unreachable!("the Copy orphan rule requires a local nominal type"),
            };
            if fields.into_iter().any(|ty| {
                !ty.substitute_and_normalize(program, &imp.generics, args)
                    .is_copy_in(program, &imp.generics)
            }) {
                return Err(invalid(
                    imp.span,
                    "implementing Copy requires Copy components",
                ));
            }
        }
        Ok(())
    }

    pub(super) fn validate_derives(&self) -> Result<()> {
        let program = &self.checked;
        let b = program.builtins;
        let check_derive = |generics: &GenericParams,
                            types: &[&Type],
                            trait_id: TraitId,
                            msg: &str,
                            span: Span|
         -> Result<()> {
            // Conditional derives: assume each type param satisfies `trait_id` when validating
            // the declaration itself; concrete instantiations verify the actual type args.
            let mut assumed = generics.clone();
            let tr = TraitRef {
                trait_id,
                args: Vec::new(),
            };
            for gp in &mut assumed.params {
                if !gp.bounds.contains(&tr) {
                    gp.bounds.push(tr.clone());
                }
            }
            for ty in types {
                if !ty.implements_trait(program, &assumed, &tr) {
                    return Err(invalid(span, msg));
                }
            }
            Ok(())
        };

        for (sid, s) in program.structs.iter().enumerate() {
            if s.is_order && !s.is_equal {
                return Err(invalid(s.span, "deriving Order requires Equal"));
            }
            let fields: Vec<&Type> = s.fields.iter().map(|f| &f.ty).collect();
            if s.is_copy {
                check_derive(
                    &s.generics,
                    &fields,
                    b.copy_trait,
                    "deriving Copy requires Copy components",
                    s.span,
                )?;
            }
            if s.is_clone {
                check_derive(
                    &s.generics,
                    &fields,
                    b.clone_trait,
                    "deriving Clone requires Clone components",
                    s.span,
                )?;
            }
            if s.is_equal {
                check_derive(
                    &s.generics,
                    &fields,
                    b.equal_trait,
                    "deriving Equal requires Equal components",
                    s.span,
                )?;
            }
            if s.is_hash {
                check_derive(
                    &s.generics,
                    &fields,
                    b.hash_trait,
                    "deriving Hash requires Hash and Equal components",
                    s.span,
                )?;
                self.check_hash_supertrait(
                    Declaration::Struct(StructId(sid)),
                    &s.generics,
                    s.span,
                )?;
            }
            if s.is_order {
                check_derive(
                    &s.generics,
                    &fields,
                    b.order_trait,
                    "deriving Order requires Order components",
                    s.span,
                )?;
            }
            if s.is_debug {
                check_derive(
                    &s.generics,
                    &fields,
                    b.debug_trait,
                    "deriving Debug requires Debug components",
                    s.span,
                )?;
            }
        }
        for (eid, e) in program.enums.iter().enumerate() {
            if e.is_builtin {
                continue;
            }
            if e.is_order && !e.is_equal {
                return Err(invalid(e.span, "deriving Order requires Equal"));
            }
            let fields: Vec<&Type> = e
                .variants
                .iter()
                .flat_map(|v| payload_types(&v.payload))
                .collect();
            if e.is_copy {
                check_derive(
                    &e.generics,
                    &fields,
                    b.copy_trait,
                    "deriving Copy requires Copy components",
                    e.span,
                )?;
            }
            if e.is_clone {
                check_derive(
                    &e.generics,
                    &fields,
                    b.clone_trait,
                    "deriving Clone requires Clone components",
                    e.span,
                )?;
            }
            if e.is_equal {
                check_derive(
                    &e.generics,
                    &fields,
                    b.equal_trait,
                    "deriving Equal requires Equal components",
                    e.span,
                )?;
            }
            if e.is_hash {
                check_derive(
                    &e.generics,
                    &fields,
                    b.hash_trait,
                    "deriving Hash requires Hash and Equal components",
                    e.span,
                )?;
                self.check_hash_supertrait(Declaration::Enum(EnumId(eid)), &e.generics, e.span)?;
            }
            if e.is_order {
                check_derive(
                    &e.generics,
                    &fields,
                    b.order_trait,
                    "deriving Order requires Order components",
                    e.span,
                )?;
            }
            if e.is_debug {
                check_derive(
                    &e.generics,
                    &fields,
                    b.debug_trait,
                    "deriving Debug requires Debug components",
                    e.span,
                )?;
            }
        }
        Ok(())
    }

    pub(super) fn validate_impl_supertraits_and_assocs(
        &self,
        binding_sites: &BTreeMap<(ImplId, &str), Span>,
    ) -> Result<()> {
        let program = &self.checked;
        for (index, imp) in program.impls.iter().enumerate() {
            let tr = &program.traits[imp.trait_ref.trait_id.0];
            let mut sub = vec![imp.target_ty.clone()];
            sub.extend(imp.trait_ref.args.iter().cloned());
            for sup in &tr.supertraits {
                let req = sup.substitute_and_normalize(program, &imp.generics, &sub);
                if !imp.target_ty.implements_trait(program, &imp.generics, &req) {
                    return Err(invalid(
                        imp.span,
                        format!(
                            "impl of {} for {} requires supertrait {}",
                            tr.name,
                            imp.target_ty.display_in(program, &imp.generics),
                            req.display_in(program, &imp.generics)
                        ),
                    ));
                }
            }
            for assoc_def in &tr.assoc_types {
                if let Some((_, bound_ty)) = imp
                    .assoc_bindings
                    .iter()
                    .find(|(n, _)| *n == assoc_def.name)
                {
                    for b in &assoc_def.bounds {
                        let req = b.substitute_and_normalize(program, &imp.generics, &sub);
                        if !bound_ty.implements_trait(program, &imp.generics, &req) {
                            return Err(invalid(
                                binding_sites
                                    .get(&(ImplId(index), assoc_def.name.as_str()))
                                    .copied()
                                    .unwrap_or(imp.span),
                                format!(
                                    "associated type {} = {} does not satisfy bound {}",
                                    assoc_def.name,
                                    bound_ty.display_in(program, &imp.generics),
                                    req.display_in(program, &imp.generics)
                                ),
                            ));
                        }
                    }
                }
            }
        }
        Ok(())
    }

    pub(super) fn check_opaque_cycles(&self) -> Result<()> {
        fn visit_type(ty: &Type, program: &CheckedProgram, state: &mut [u8]) -> Result<()> {
            if let Type::Opaque(id, _) = ty {
                visit(*id, program, state)?;
            }
            let mut result = Ok(());
            ty.map_children(|child| {
                if result.is_ok() {
                    result = visit_type(child, program, state);
                }
                Type::Void
            });
            result
        }
        fn visit(id: OpaqueId, program: &CheckedProgram, state: &mut [u8]) -> Result<()> {
            let opaque = &program.opaques[id.0];
            match state[id.0] {
                2 => return Ok(()),
                1 => {
                    return Err(invalid(
                        opaque.span,
                        "recursive opaque result has no concrete representation",
                    ));
                }
                _ => {}
            }
            state[id.0] = 1;
            visit_type(
                opaque.hidden.as_ref().expect("inferred opaque result"),
                program,
                state,
            )?;
            state[id.0] = 2;
            Ok(())
        }
        let mut state = vec![0; self.checked.opaques.len()];
        for index in 0..state.len() {
            visit(OpaqueId(index), &self.checked, &mut state)?;
        }
        Ok(())
    }
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum DeclarationKey {
    Struct(StructId),
    Enum(EnumId),
}
