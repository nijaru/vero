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
        let reborrow_trait = if let Some(implementation) = signature.implementation {
            let forwarding = program
                .traits
                .by_head
                .get(&crate::ir::traits::Head::ExclusiveReference)?;
            Some(forwarding.iter().find_map(|(&trait_id, witness)| {
                (witness.implementation == implementation).then_some(trait_id)
            })?)
        } else {
            None
        };
        let parameters = &signature.parameters;
        let [receiver] = signature.params.as_slice() else {
            return None;
        };
        let reborrow = reborrow_trait.is_some();
        let inherited_origins = usize::from(reborrow);
        let (subject, item, kind) = match (&receiver.ty, &signature.result) {
            (Ty::Reference { referent, .. }, Ty::Enum(id, args))
                if *id == option && parameters.origins.len() == inherited_origins + 1 =>
            {
                let referent = if reborrow {
                    let Ty::Reference {
                        access: Access::Exclusive,
                        referent,
                        ..
                    } = &**referent
                    else {
                        return None;
                    };
                    referent
                } else {
                    referent
                };
                let Ty::Parameter(subject) = &**referent else {
                    return None;
                };
                let [Argument::Type(Ty::Parameter(item))] = args.as_slice() else {
                    return None;
                };
                if !step_shape(
                    signature,
                    owner,
                    subject.index,
                    item.index,
                    option,
                    reborrow,
                ) {
                    return None;
                }
                (subject.index, item.index, RelayKind::Step)
            }
            (Ty::Parameter(subject), Ty::Parameter(item))
                if !reborrow
                    && parameters.origins.is_empty()
                    && consume_shape(signature, owner, subject.index, item.index)
                    && !program.copyable(&receiver.ty) =>
            {
                (subject.index, item.index, RelayKind::Consume)
            }
            _ => return None,
        };
        let projection = parameters
            .associated
            .iter()
            .find(|slot| slot.index == item)?;
        let enclosing = &self.traits.declarations[projection.trait_id];
        let member = enclosing
            .associated
            .iter()
            .position(|name| name == &projection.member)?;
        let (trait_id, member) = if subject == projection.subject && parameters.types.len() == 2 {
            match kind {
                RelayKind::Step if enclosing.associated.len() == 1 => {}
                RelayKind::Consume
                    if into_iterator == Some(projection.trait_id)
                        && enclosing.associated_bounds.contains_key(&member) => {}
                _ => return None,
            }
            (projection.trait_id, member)
        } else if kind == RelayKind::Step && parameters.types.len() == 3 {
            let cursor = parameters.associated.iter().find(|slot| {
                slot.index == subject
                    && slot.subject == projection.subject
                    && slot.trait_id == projection.trait_id
            })?;
            let bound = self.traits.associated_bound(cursor)?;
            let required = &self.traits.declarations[bound.trait_id];
            // A step consumes only one associated equality. Its payload may
            // use the sibling slot, never the receiver's fresh borrow.
            if required.associated.len() != 1 || bound.equalities.get(&0) != Some(&member) {
                return None;
            }
            (bound.trait_id, 0)
        } else {
            return None;
        };
        if reborrow_trait.is_some_and(|id| id != trait_id) {
            return None;
        }
        let declaration = &self.traits.declarations[trait_id];
        let rigid = |index| Ty::Parameter(TypeParameter { owner, index });
        let origins = (inherited_origins..signature.parameters.origins.len())
            .map(|index| Origin::Parameter { owner, index })
            .collect::<Vec<_>>();
        let mut matches = declaration.methods.values().copied().filter(|&id| {
            if reborrow && self.traits.requirement(function) != Some(id) {
                return false;
            }
            let required = &program.trait_signatures[id];
            let owner = Owner::TraitMethod(id);
            let shape = match kind {
                RelayKind::Step => step_shape(required, owner, 0, member + 1, option, false),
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
            types[0] = rigid(subject);
            types[member + 1] = rigid(item);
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
                subject,
            },
            kind,
            reborrow,
        })
    }

    pub(in crate::check) fn bound_member(
        &self,
        program: &CheckedProgram,
        (module, function): (usize, usize),
        subject: TypeParameter,
        name: &str,
        span: Span,
    ) -> Result<Option<BoundMethod>> {
        if subject.owner != Owner::Function(function) {
            return Ok(None);
        }
        let assumptions = &program.signatures[function].type_requirements;
        let mut selection = None;
        for required in assumptions {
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
        if let Some(bound) = selection
            && program.traits.blanket.keys().any(|&trait_id| {
                trait_id != bound.trait_id
                    && self.traits.declarations[trait_id]
                        .methods
                        .contains_key(name)
                    && self.trait_in_scope(module, trait_id)
                    && program
                        .traits
                        .proved_witness(&Ty::Parameter(subject), trait_id, assumptions)
                        .is_some()
            })
        {
            return Err(Diagnostic::new(
                span,
                "T001",
                format!("ambiguous bound method {name}; qualify it with its trait name"),
            ));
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
    reborrow: bool,
) -> bool {
    let rigid = |index| Ty::Parameter(TypeParameter { owner, index });
    let [receiver] = signature.params.as_slice() else {
        return false;
    };
    matches!(&receiver.ty, Ty::Reference { access: Access::Exclusive, origin, referent }
        if *origin == (Origin::Parameter { owner, index: usize::from(reborrow) })
            && if reborrow {
                matches!(referent.as_ref(), Ty::Reference { access: Access::Exclusive, origin, referent }
                    if *origin == (Origin::Parameter { owner, index: 0 }) && **referent == rigid(subject))
            } else { **referent == rigid(subject) })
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
