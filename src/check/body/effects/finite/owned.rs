//! Affine injections between public, hook-free sum/product owner cases.
use super::super::super::{FunctionChecker, cleanup::Owner, inputs::Operand};
use crate::{
    check::call_header::CallHeader,
    ir::{
        Passing, Place, PlaceRoot, Ty,
        borrowing::{Borrowing, Component},
        capabilities::{CallSite, Port},
        incoming::Incoming,
        parameters::TypeParameter,
    },
    source::{Result, Span},
};
use std::collections::BTreeSet;

#[derive(Clone, Default)]
struct Case {
    tags: Vec<(Vec<Component>, usize)>,
    owners: Vec<(Vec<Component>, TypeParameter)>,
}

struct Image<'a> {
    source: &'a Case,
    destination: &'a Case,
    assignment: &'a [usize],
    order: &'a [usize],
    vacancies: &'a Borrowing,
}

impl Case {
    fn prefixed(mut self, component: Component) -> Self {
        for path in self
            .tags
            .iter_mut()
            .map(|(path, _)| path)
            .chain(self.owners.iter_mut().map(|(path, _)| path))
        {
            path.insert(0, component.clone());
        }
        self
    }
}

impl FunctionChecker<'_> {
    fn owner_cases(&mut self, ty: &Ty, span: Span) -> Result<Vec<Case>> {
        self.alternative_work.charge(1, span)?;
        if let Ty::Parameter(parameter) = ty {
            return Ok(vec![Case {
                owners: vec![(vec![], *parameter)],
                ..Case::default()
            }]);
        }
        if crate::check::families::owner_metadata(self.program, ty) {
            return Ok(vec![Case::default()]);
        }
        match ty {
            Ty::Record(..) | Ty::Tuple(_) => {
                let mut cases = vec![Case::default()];
                for field in 0..self.program.product_len(ty).expect("product") {
                    let children = self.owner_cases(&self.program.field_type(ty, field), span)?;
                    let children = children
                        .into_iter()
                        .map(|case| case.prefixed(Component::Field(field)))
                        .collect::<Vec<_>>();
                    cases = self.owner_products(&cases, &children, span)?;
                }
                Ok(cases)
            }
            Ty::Enum(..) | Ty::Result(..) => {
                let mut cases = vec![];
                for tag in self.program.variant_tags(ty) {
                    let children = match self.program.payload_type(ty, tag) {
                        Some(payload) if !self.program.inhabited(&payload) => continue,
                        Some(payload) => self.owner_cases(&payload, span)?,
                        None => vec![Case::default()],
                    };
                    for child in children {
                        let mut case = child.prefixed(tag.component());
                        case.tags.insert(0, (vec![], tag.number()));
                        cases.push(case);
                    }
                }
                Ok(cases)
            }
            _ => unreachable!("qualified hook-free owned envelope"),
        }
    }

    fn owner_products(&mut self, left: &[Case], right: &[Case], span: Span) -> Result<Vec<Case>> {
        self.alternative_work
            .charge(left.len().saturating_mul(right.len()), span)?;
        Ok(left
            .iter()
            .flat_map(|left| {
                right.iter().map(move |right| {
                    let mut case = left.clone();
                    case.tags.extend_from_slice(&right.tags);
                    case.owners.extend_from_slice(&right.owners);
                    case
                })
            })
            .collect())
    }

    pub(super) fn owned_effects(
        &mut self,
        header: &CallHeader<'_>,
        values: &[Operand<'_>],
        site: &CallSite,
    ) -> Result<Borrowing> {
        let span = site.span();
        // Input parameters form a virtual product; its first Field identifies
        // an argument, not an extra runtime record or an opaque owner.
        let mut sources = vec![Case::default()];
        for (index, parameter) in header.signature.params.iter().enumerate() {
            let cases = self.owner_cases(&parameter.ty, span)?;
            let cases = cases
                .into_iter()
                .map(|case| case.prefixed(Component::Field(index)))
                .collect::<Vec<_>>();
            sources = self.owner_products(&sources, &cases, span)?;
        }
        let destinations = self.owner_cases(&header.signature.result, span)?;
        let mut vacancies = Borrowing::default();
        let output_leaves = destinations
            .iter()
            .flat_map(|case| &case.owners)
            .collect::<BTreeSet<_>>();
        for (path, parameter) in output_leaves {
            if self.suppliers.get(header.function(), *parameter).is_empty() {
                // An unsupplied family still needs its checked public vacancy
                // certificate in impossible written arms and propagation paths.
                let vacant = self.family_transport(
                    &[],
                    &Ty::Parameter(*parameter),
                    header.function(),
                    Port::Result(path.clone()),
                    site,
                    &BTreeSet::new(),
                )?;
                vacancies.replace(path, &vacant.graph);
            }
        }
        let before = self.snapshot();
        let result_ty = header.ty(&header.signature.result);
        let mut paths = vec![];
        let mut results = vec![];
        for source in sources {
            for destination in &destinations {
                self.alternative_work.charge(1, span)?;
                let mut assignments = vec![];
                assignments_for(
                    &source,
                    destination,
                    &mut vec![],
                    &mut assignments,
                    &mut self.alternative_work,
                    span,
                )?;
                for assignment in assignments {
                    let mut discarded = (0..source.owners.len())
                        .filter(|index| !assignment.contains(index))
                        .collect::<Vec<_>>();
                    let mut orders = vec![];
                    cleanup_orders(
                        &mut discarded,
                        0,
                        &mut orders,
                        &mut self.alternative_work,
                        span,
                    )?;
                    for order in orders {
                        self.alternative_work.charge(1, span)?;
                        self.restore(before.clone());
                        if !self.select_owner_case(values, &source) {
                            continue;
                        }
                        let checked = self.owner_image(
                            header,
                            values,
                            Image {
                                source: &source,
                                destination,
                                assignment: &assignment,
                                order: &order,
                                vacancies: &vacancies,
                            },
                            site,
                        );
                        match checked {
                            Ok(result) => {
                                paths.push(self.snapshot());
                                results.push(result);
                            }
                            Err(error) => {
                                self.restore(before);
                                return Err(error);
                            }
                        }
                    }
                }
            }
        }
        if paths.is_empty() {
            self.restore(before);
            return Err(crate::source::Diagnostic::new(
                span,
                "T010",
                "finite whole-owner call has no returning owner image",
            ));
        }
        Ok(self.join(
            &before,
            &paths,
            span,
            &results.iter().map(Some).collect::<Vec<_>>(),
            Some(&result_ty),
        ))
    }

    fn select_owner_case(&mut self, values: &[Operand<'_>], case: &Case) -> bool {
        for (path, tag) in &case.tags {
            let (argument, path) = argument_path(path);
            let value = values[argument];
            let mut selected = path.to_vec();
            selected.push(Component::Variant(*tag));
            if !value.borrowing.may_contain(&selected) {
                return false;
            }
            // A public tag excludes descriptors in other variants. Restrict
            // their shared current choices before forgetting their positions,
            // so external publication remains correlated with this case.
            // Absence never establishes a tag or an opaque owner's existence:
            // cases/counts come from the type, even for empty actual Lists.
            for (component, _) in value.borrowing.components() {
                if component.starts_with(path)
                    && matches!(component.get(path.len()), Some(Component::Variant(other)) if other != tag)
                {
                    for position in value.borrowing.positions_at(component) {
                        if !self.capabilities.restrict_absent(position) {
                            return false;
                        }
                    }
                }
            }
            if let Some(owner) = value.temporary {
                self.select_variant(
                    &Place {
                        root: PlaceRoot::Temporary(owner),
                        fields: path.to_vec(),
                    },
                    Component::Variant(*tag),
                );
            }
        }
        true
    }

    fn owner_image(
        &mut self,
        header: &CallHeader<'_>,
        values: &[Operand<'_>],
        image: Image<'_>,
        site: &CallSite,
    ) -> Result<Borrowing> {
        let Image {
            source,
            destination,
            assignment,
            order,
            vacancies,
        } = image;
        let span = site.span();
        // Project the captured operands into the same typed source world as
        // Current before reading descriptors. Inactive variants may already
        // have retired their roles; the original unrefined graph is not a
        // second source of live DATA.
        let mut inputs = vec![];
        for (argument, (parameter, value)) in header.signature.params.iter().zip(values).enumerate()
        {
            let mut borrowing = value.borrowing.clone();
            for (path, tag) in &source.tags {
                let (selected, path) = argument_path(path);
                if selected == argument {
                    borrowing.presence.select(path, *tag);
                }
            }
            inputs.extend(self.input_descriptors(
                argument,
                Passing::Take,
                &parameter.ty,
                Operand {
                    borrowing: &borrowing,
                    ..*value
                },
            ));
        }
        let mut result = vacancies.clone();
        let mut outgoing = vec![];
        let mut images = vec![];
        for (path, tag) in &destination.tags {
            result.presence.select(path, *tag);
        }
        for ((destination, parameter), selected) in destination.owners.iter().zip(assignment) {
            let (argument, path) = argument_path(&source.owners[*selected].0);
            let incoming = Incoming::new(argument, path.to_vec());
            let input = inputs
                .iter()
                .find(|input| input.source == incoming)
                .expect("typed opaque owner source");
            let transferred = self.family_transport(
                std::slice::from_ref(input),
                &Ty::Parameter(*parameter),
                header.function(),
                Port::Result(destination.clone()),
                site,
                &BTreeSet::new(),
            )?;
            outgoing.extend(transferred.outgoing);
            images.extend(transferred.images);
            result.replace(destination, &transferred.graph);
            if let Some(owner) = values[argument].temporary {
                // The envelope has no hook; evacuating this whole leaf is not
                // destruction of either the survivor or its opaque internals.
                self.storage_mut(&PlaceRoot::Temporary(owner))
                    .replace(path, &Borrowing::default());
            }
        }
        // Publish opaque owners and known metadata in one invocation transition:
        // they are sibling results, including metadata without an input supplier.
        // Installing owners first would make them old outside holders when the
        // metadata arrives, losing the producer's joint-result guarantee. Ordinary
        // suppliers/writes still apply; hold the complete result through cleanup
        // without running the selected T effects again.
        let result = self.function_effects_inputs(
            header,
            &inputs,
            site,
            Some(super::super::FamilyImage {
                result,
                slots: vec![],
                outgoing,
                images,
            }),
            vec![],
        )?;
        let held = self.active_values.len();
        self.active_values.extend(result.positions().cloned());
        // The acquired metadata descriptors remain held through real cleanup,
        // even when supplied inside an owned shell. They own no referent and
        // never become extra T suppliers. Post-call reachability retires only
        // invocation-local descriptors, not their referents or outside holders.
        self.active_values.extend(
            inputs
                .iter()
                .filter(|input| input.family_graph.is_none() && !input.inactive)
                .flat_map(|input| input.positions.iter().cloned()),
        );
        let cleanup = (|| {
            for &index in order {
                let (argument, path) = argument_path(&source.owners[index].0);
                let Some(owner) = values[argument].temporary else {
                    continue;
                };
                let ty = self.program.component_type(values[argument].ty, path);
                let place = Place {
                    root: PlaceRoot::Temporary(owner),
                    fields: path.to_vec(),
                };
                self.cleanup_owned_part(&Owner::Temporary(owner), &place, &ty, span)?;
                self.storage_mut(&place.root)
                    .replace(path, &Borrowing::default());
            }
            for value in values {
                if let Some(owner) = value.temporary {
                    self.temporary_contents.remove(&owner);
                }
            }
            self.validate_cleanup_retention(span)
        })();
        self.active_values.truncate(held);
        cleanup?;
        self.require_ready(
            Operand {
                ty: &header.ty(&header.signature.result),
                borrowing: &result,
                temporary: None,
                place: None,
                span,
            },
            Passing::Take,
        )?;
        Ok(result)
    }
}

fn argument_path(path: &[Component]) -> (usize, &[Component]) {
    let [Component::Field(argument), path @ ..] = path else {
        unreachable!("virtual input product")
    };
    (*argument, path)
}

fn assignments_for(
    source: &Case,
    destination: &Case,
    selected: &mut Vec<usize>,
    result: &mut Vec<Vec<usize>>,
    budget: &mut crate::check::typing::PatternBudget,
    span: Span,
) -> Result<()> {
    budget.charge(1, span)?;
    if selected.len() == destination.owners.len() {
        result.push(selected.clone());
        return Ok(());
    }
    let color = destination.owners[selected.len()].1;
    for (index, (_, parameter)) in source.owners.iter().enumerate() {
        if *parameter == color && !selected.contains(&index) {
            selected.push(index);
            assignments_for(source, destination, selected, result, budget, span)?;
            selected.pop();
        }
    }
    Ok(())
}

fn cleanup_orders(
    remaining: &mut [usize],
    fixed: usize,
    orders: &mut Vec<Vec<usize>>,
    budget: &mut crate::check::typing::PatternBudget,
    span: Span,
) -> Result<()> {
    budget.charge(1, span)?;
    if fixed == remaining.len() {
        orders.push(remaining.to_vec());
        return Ok(());
    }
    for next in fixed..remaining.len() {
        remaining.swap(fixed, next);
        cleanup_orders(remaining, fixed + 1, orders, budget, span)?;
        remaining.swap(fixed, next);
    }
    Ok(())
}
