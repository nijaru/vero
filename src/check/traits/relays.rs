//! The initial bound producer is a whole-outcome relay. Its declaration
//! selects the public effect route; its body cannot choose or weaken it.
use crate::{
    check::{Names, Symbol, parameters},
    ir::{
        CheckedProgram, Signature, Ty,
        loans::Access,
        origins::{Origin, Owner},
        parameters::{Argument, Substitution, TypeParameter, TypeRequirement},
        traits::BoundMethod,
    },
    source::{Diagnostic, Result, Span},
};

impl Names<'_> {
    pub(in crate::check) fn register_bound_relays(&self, program: &mut CheckedProgram) {
        let Some(Symbol::Enum(option)) =
            self.standard_symbol(crate::stdlib::Module::Option, "Option")
        else {
            return;
        };
        program.traits.bound_relays = (0..program.signatures.len())
            .filter_map(|function| {
                self.bound_relay(program, function, option)
                    .map(|method| (function, method))
            })
            .collect();
    }

    fn bound_relay(
        &self,
        program: &CheckedProgram,
        function: usize,
        option: usize,
    ) -> Option<BoundMethod> {
        let owner = Owner::Function(function);
        let signature = &program.signatures[function];
        let [projection] = signature.parameters.associated.as_slice() else {
            return None;
        };
        if signature.implementation.is_some()
            || signature.parameters.types.len() != 2
            || signature.parameters.origins.len() != 1
        {
            return None;
        }
        if !step_shape(
            signature,
            owner,
            projection.subject,
            projection.index,
            option,
        ) {
            return None;
        }
        let trait_id = projection.trait_id;
        let rigid = |index| Ty::Parameter(TypeParameter { owner, index });
        let types = [rigid(projection.subject), rigid(projection.index)];
        let origins = [Origin::Parameter { owner, index: 0 }];
        let mut matches = self.traits.declarations[trait_id]
            .methods
            .values()
            .copied()
            .filter(|&id| {
                let required = &program.trait_signatures[id];
                let [_, member] = required.parameters.types.as_slice() else {
                    return false;
                };
                let owner = Owner::TraitMethod(id);
                if member.strip_prefix("Self.") != Some(projection.member.as_str())
                    || required.parameters.origins.len() != 1
                    || !step_shape(required, owner, 0, 1, option)
                {
                    return false;
                }
                let contract = Substitution::for_owner(owner, &types, &origins);
                let requirements = required
                    .type_requirements
                    .iter()
                    .map(|req| req.substitute(&contract))
                    .collect::<Vec<_>>();
                required.bounds.iter().all(|(a, b)| {
                    signature
                        .bounds
                        .outlives(contract.origin(a), contract.origin(b))
                }) && parameters::requirements_hold(
                    program,
                    &requirements,
                    &signature.type_requirements,
                    &signature.bounds,
                )
            });
        let requirement = matches.next()?;
        matches.next().is_none().then_some(BoundMethod {
            trait_id,
            requirement,
            subject: projection.subject,
        })
    }

    pub(in crate::check) fn bound_member(
        &self,
        program: &CheckedProgram,
        function: usize,
        subject: TypeParameter,
        name: &str,
        span: Span,
    ) -> Result<Option<BoundMethod>> {
        if subject.owner != Owner::Function(function) {
            return Ok(None);
        }
        let mut selection = None;
        for required in &program.signatures[function].type_requirements {
            let TypeRequirement::Trait {
                ty: Ty::Parameter(bound),
                trait_id,
            } = required
            else {
                continue;
            };
            if *bound != subject {
                continue;
            }
            if let Some(&requirement) = self.traits.declarations[*trait_id].methods.get(name) {
                let method = BoundMethod {
                    trait_id: *trait_id,
                    requirement,
                    subject: subject.index,
                };
                if selection.is_some_and(|previous| previous != method) {
                    return Err(Diagnostic::new(
                        span,
                        "T001",
                        format!("ambiguous bound method {name}"),
                    ));
                }
                selection = Some(method);
            }
        }
        Ok(selection)
    }
}

// Check the rigid shape before substituting any requirement types.
fn step_shape(
    signature: &Signature,
    owner: Owner,
    subject: usize,
    item: usize,
    option: usize,
) -> bool {
    let rigid = |index| Ty::Parameter(TypeParameter { owner, index });
    let [receiver] = signature.params.as_slice() else {
        return false;
    };
    matches!(&receiver.ty, Ty::Reference { access: Access::Exclusive, origin, referent }
        if *origin == Origin::Parameter { owner, index: 0 } && **referent == rigid(subject))
        && matches!(&signature.result, Ty::Enum(id, args) if *id == option
            && matches!(args.as_slice(), [Argument::Type(ty)] if *ty == rigid(item)))
}

pub(in crate::check) fn relay_limit(span: Span) -> Diagnostic {
    Diagnostic::new(
        span,
        "T010",
        "bound method requires a single whole-result relay on its original mutable receiver",
    )
}
