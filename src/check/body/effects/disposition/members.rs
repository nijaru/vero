//! Finite whole-family transfer from an owned collection to continuing slots.
//! The declaration determines what may be transferred; the caller supplies
//! the exact inventory. Neither list order nor the callee's body chooses the
//! assignment, and an unfilled slot remains a possibility.
use super::{assign, empty_optional, plan::optional};
use crate::{
    check::{
        body::{
            FunctionChecker,
            capabilities::{Address, Opaque},
            effects::FamilyImage,
            inputs::{Input, Operand},
            list_members::FINITE_MEMBER_INVENTORY,
        },
        call_header::CallHeader,
        families::owner_metadata,
    },
    ir::{
        CheckedProgram, Place, PlaceRoot, Ty,
        borrowing::{Borrowing, Component},
        capabilities::{CallSite, EffectPart, EffectPort, Port, Position},
        incoming::Step,
        loans::Access,
    },
    source::Result,
};

impl FunctionChecker<'_> {
    pub(in crate::check::body::effects) fn member_disposition(
        &mut self,
        header: &CallHeader<'_>,
        values: &[Operand<'_>],
        inputs: &[Input],
        site: &CallSite,
    ) -> Option<Result<Borrowing>> {
        let function = header.declaration?;
        let [operand] = values else { return None };
        let [parameter] = header.signature.params.as_slice() else {
            return None;
        };
        let (Ty::Unit, Ty::List(member_type)) = (&header.signature.result, &parameter.ty) else {
            return None;
        };
        let owned_base = Place {
            root: PlaceRoot::Temporary(operand.temporary?),
            fields: vec![],
        };
        let members = operand.borrowing.ordered_members(&[])?;
        // Each member supplies at most one owned item and one optional old
        // item. Two destinations therefore permit at most 21 assignments.
        if members.len() != FINITE_MEMBER_INVENTORY
            || inputs.len() != 3
            || self.program.has_drop_hook(operand.ty)
        {
            return None;
        }
        let receiver = inputs.iter().find(|input| input.family_graph.is_none())?;
        let owned = inputs
            .iter()
            .find(|input| input.family_graph.is_some() && !input.writable)?;
        let continuing = inputs
            .iter()
            .find(|input| input.family_graph.is_some() && input.writable)?;
        let Ty::Reference {
            access: Access::Exclusive,
            referent,
            ..
        } = &receiver.ty
        else {
            return None;
        };
        let address = member_path(&receiver.source.route)?;
        let item = member_path(&owned.source.route)?;
        let (parent, mut slot) = continuing.source.storage()?;
        let Component::Variant(tag) = slot.pop()? else {
            return None;
        };
        if parent != receiver.source || !slot.iter().all(|part| matches!(part, Component::Field(_)))
        {
            return None;
        }
        let formal = self.program.component_type(referent, &slot);
        let shape = optional(self.program, &formal)?;
        if tag != shape.retained
            || owned.ty != Ty::Parameter(shape.parameter)
            || continuing.ty != owned.ty
            || !self.program.contains_borrow(&owned.actual)
            || self
                .program
                .has_drop_hook(&self.inference.ty(&header.ty(referent)))
            || !closed_metadata_except(self.program, member_type, &[&address, &item])
            || !closed_metadata_except(self.program, referent, &[&slot])
            || self
                .program
                .variant_tags(&formal)
                .into_iter()
                .find(|tag| tag.number() == shape.empty)
                .and_then(|tag| self.program.payload_type(&formal, tag))
                .is_some_and(|ty| {
                    !self.program.inhabited(&ty) || !owner_metadata(self.program, &ty)
                })
        {
            return None;
        }
        let ty = header.ty(&formal);
        // Capture one exact base per *caller* member. A repeated formal port
        // still supplies no storage identity, even if all actuals have one type.
        let mut bases = Vec::<Place>::new();
        for member in members {
            let mut positions = member.positions_at(&address);
            let pointer = self.capabilities.get(positions.next()?)?;
            if positions.next().is_some()
                || pointer.supply.is_absent()
                || pointer.address != Address::Exact
                || pointer.opaque != Opaque::None
                || !pointer.validity.complete()
                || pointer.places.len() != 1
            {
                return None;
            }
            let base = pointer.places.first()?;
            if !matches!(base.root, PlaceRoot::Local(_) | PlaceRoot::Temporary(_))
                || base.fields.contains(&Component::Element)
                || base.overlaps(&owned_base)
                || bases.iter().any(|other| base.overlaps(other))
            {
                return None;
            }
            bases.push(base.clone());
        }
        let destinations = bases
            .iter()
            .map(|base| {
                let mut destination = base.clone();
                destination.fields.extend_from_slice(&slot);
                destination
            })
            .collect::<Vec<_>>();
        let span = site.span();
        let before = self.snapshot();
        let mut originals = vec![];
        let retained = Component::Variant(shape.retained);
        for (member, destination) in members.iter().zip(&destinations) {
            let mut item_value = empty_optional(shape.retained);
            item_value.embed(retained.clone(), &member.subtree(&item));
            originals.push(item_value);
            let old = self.contents(destination, &ty, span);
            if old.may_contain(std::slice::from_ref(&retained)) {
                // Preserve the whole optional original, including a possible
                // empty tag. Metadata cannot reconstruct a live T in it.
                originals.push(old);
            }
        }
        // Ordinary mutation of known pool metadata may not change the data
        // or storage guards of an opaque original in this finite image. An
        // independent source token is NOT a physical-disjointness guarantee.
        for original in &originals {
            let graph = original.project(retained.clone());
            let separated = self
                .disposition_footprint(&owned.actual, &graph, span)
                .is_some_and(|footprint| {
                    footprint
                        .referents
                        .iter()
                        .chain(&footprint.guards)
                        .all(|target| {
                            !target.overlaps(&owned_base)
                                && !bases.iter().any(|base| target.overlaps(base))
                        })
                });
            if !separated {
                self.restore(before);
                return None;
            }
        }
        self.require_family_contract(function, Port::Slot(continuing.source.clone()), span);
        for (index, original) in originals.iter_mut().enumerate() {
            *original = self.freeze_current_value(original, |path| {
                Position::Effect(
                    site.clone(),
                    EffectPort::MemberCapture(index, path),
                    EffectPart::Captured,
                )
            });
        }
        Some((|| {
            // Widen the usual writable metadata before installing the final
            // whole slot images. The qualified inventory has no custom hooks
            // to execute on unused owners and no other borrowed output ports.
            self.function_effects_inputs(
                header,
                inputs,
                site,
                Some(FamilyImage {
                    result: Borrowing::default(),
                    slots: vec![],
                    outgoing: vec![],
                    images: vec![],
                }),
                vec![],
            )?;
            let before = self.snapshot();
            let context = self.context_roots(self.active_arguments.len(), self.active_values.len());
            let sources = vec![shape.parameter; originals.len()];
            let sinks = vec![shape.parameter; destinations.len()];
            let mut assignments = vec![];
            assign(
                &sources,
                &sinks,
                0,
                &mut vec![None; sinks.len()],
                &mut assignments,
            );
            let empty = empty_optional(shape.empty);
            let mut paths = Vec::with_capacity(assignments.len());
            for assignment in assignments {
                self.restore(before.clone());
                for (place, selected) in destinations.iter().zip(assignment) {
                    let value = selected.map_or(&empty, |index| &originals[index]);
                    self.install_disposition_slot(place, &ty, value, span)?;
                }
                let mut after = self.snapshot();
                after.retain_current(context.iter().cloned(), &Borrowing::default());
                paths.push(after);
            }
            Ok(self.join(&before, &paths, span, &[], None))
        })())
    }
}

fn member_path(route: &[Step]) -> Option<Vec<Component>> {
    let [Step::Component(Component::Element), path @ ..] = route else {
        return None;
    };
    path.iter()
        .map(|step| match step {
            Step::Component(Component::Field(field)) => Some(Component::Field(*field)),
            _ => None,
        })
        .collect()
}

// Only whole T ports may expose the opaque owner. In particular an otherwise
// borrow-free sibling cannot contain a callable that produces an unrelated T.
fn closed_metadata_except(program: &CheckedProgram, ty: &Ty, ports: &[&[Component]]) -> bool {
    if ports.is_empty() {
        return owner_metadata(program, ty);
    }
    if ports.iter().any(|path| path.is_empty()) {
        return true;
    }
    let Some(fields) = program.product_len(ty) else {
        return false;
    };
    (0..fields).all(|field| {
        let nested = ports
            .iter()
            .filter_map(|path| match path {
                [Component::Field(index), rest @ ..] if *index == field => Some(rest),
                _ => None,
            })
            .collect::<Vec<_>>();
        closed_metadata_except(program, &program.field_type(ty, field), &nested)
    })
}
