//! A supported bound call is a whole-outcome relay. Its declaration
//! selects the public effect route; its body cannot choose or weaken it.
use crate::{
    check::{Names, Symbol, parameters},
    ir::{
        CheckedProgram, Signature, Ty,
        loans::Access,
        origins::{Origin, Owner},
        parameters::{Argument, Substitution, TypeParameter, TypeRequirement},
        traits::{BoundMethod, BoundRelay, RelayKind},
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
        let into_iterator = match self.standard_symbol(crate::stdlib::Module::Iter, "IntoIterator")
        {
            Some(Symbol::Trait(id)) => Some(id),
            _ => None,
        };
        program.traits.bound_relays = (0..program.signatures.len())
            .filter_map(|function| {
                self.bound_relay(program, function, option, into_iterator)
                    .map(|relay| (function, relay))
            })
            .collect();
    }

    fn bound_relay(
        &self,
        program: &CheckedProgram,
        function: usize,
        option: usize,
        into_iterator: Option<usize>,
    ) -> Option<BoundRelay> {
        let owner = Owner::Function(function);
        let signature = &program.signatures[function];
        let [projection] = signature.parameters.associated.as_slice() else {
            return None;
        };
        if signature.implementation.is_some() || signature.parameters.types.len() != 2 {
            return None;
        }
        let trait_id = projection.trait_id;
        let declaration = &self.traits.declarations[trait_id];
        let member = declaration
            .associated
            .iter()
            .position(|name| name == &projection.member)?;
        let kind = if signature.parameters.origins.len() == 1
            && declaration.associated.len() == 1
            && step_shape(
                signature,
                owner,
                projection.subject,
                projection.index,
                option,
            ) {
            RelayKind::Step
        } else if into_iterator == Some(trait_id)
            && signature.parameters.origins.is_empty()
            && declaration.associated_bounds.contains_key(&member)
            && consume_shape(signature, owner, projection.subject, projection.index)
            && !program.copyable(&signature.params[0].ty)
        {
            RelayKind::Consume
        } else {
            return None;
        };
        let rigid = |index| Ty::Parameter(TypeParameter { owner, index });
        let origins = (0..signature.parameters.origins.len())
            .map(|index| Origin::Parameter { owner, index })
            .collect::<Vec<_>>();
        let mut matches = declaration.methods.values().copied().filter(|&id| {
            let required = &program.trait_signatures[id];
            let owner = Owner::TraitMethod(id);
            let shape = match kind {
                RelayKind::Step => step_shape(required, owner, 0, member + 1, option),
                RelayKind::Consume => consume_shape(required, owner, 0, member + 1),
            };
            if required.parameters.types.len() != 1 + declaration.associated.len()
                || required.parameters.origins.len() != origins.len()
                || !shape
            {
                return false;
            }
            let mut types = (0..required.parameters.types.len())
                .map(|index| Ty::Parameter(TypeParameter { owner, index }))
                .collect::<Vec<_>>();
            types[0] = rigid(projection.subject);
            types[member + 1] = rigid(projection.index);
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
        matches.next().is_none().then_some(BoundRelay {
            method: BoundMethod {
                trait_id,
                requirement,
                subject: projection.subject,
            },
            kind,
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

fn consume_shape(signature: &Signature, owner: Owner, subject: usize, result: usize) -> bool {
    let rigid = |index| Ty::Parameter(TypeParameter { owner, index });
    matches!(signature.params.as_slice(), [receiver] if receiver.ty == rigid(subject))
        && signature.result == rigid(result)
}

pub(in crate::check) fn relay_limit(span: Span) -> Diagnostic {
    Diagnostic::new(
        span,
        "T010",
        "bound method requires a single whole-result relay on its original receiver",
    )
}
