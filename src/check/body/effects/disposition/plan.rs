use super::super::super::{
    FunctionChecker,
    inputs::{Input, LendingTarget},
};
use crate::{
    check::call_header::CallHeader,
    ir::{
        Place, Ty,
        borrowing::{Borrowing, Component, Leaf},
        incoming::Incoming,
        parameters::TypeParameter,
    },
    source::Span,
};

pub(super) struct Optional {
    pub parameter: TypeParameter,
    pub retained: usize,
    pub empty: usize,
}

pub(super) struct Source {
    pub input: usize,
    pub receiver: Incoming,
    pub place: Place,
    pub destination: Place,
    pub ty: Ty,
    pub optional: Optional,
    pub graph: Borrowing,
}

#[derive(Clone)]
pub(super) struct Sink {
    pub path: Vec<Component>,
    pub parameter: TypeParameter,
    pub retained: usize,
    pub empty: usize,
}

#[derive(Clone, Default)]
pub(super) struct Case {
    pub graph: Borrowing,
    pub sinks: Vec<Sink>,
}

pub(super) struct Plan {
    pub sources: Vec<Source>,
    pub cases: Vec<Case>,
}

pub(super) fn optional(program: &crate::ir::CheckedProgram, ty: &Ty) -> Option<Optional> {
    if !matches!(ty, Ty::Result(..) | Ty::Enum(..)) {
        return None;
    }
    let tags = program.variant_tags(ty);
    let [left, right] = tags.as_slice() else {
        return None;
    };
    for (retained, empty) in [(*left, *right), (*right, *left)] {
        let Some(Ty::Parameter(parameter)) = program.payload_type(ty, retained) else {
            continue;
        };
        if program.copyable(&Ty::Parameter(parameter))
            || program
                .payload_type(ty, empty)
                .is_some_and(|ty| program.contains_borrow(&ty) || program.needs_drop(&ty))
        {
            continue;
        }
        let (Component::Variant(retained), Component::Variant(empty)) =
            (retained.component(), empty.component())
        else {
            unreachable!("sum tags")
        };
        return Some(Optional {
            parameter,
            retained,
            empty,
        });
    }
    None
}

impl FunctionChecker<'_> {
    pub(super) fn disposition_plan(
        &mut self,
        header: &CallHeader<'_>,
        inputs: &[Input],
        span: Span,
    ) -> Option<Plan> {
        if header.signature.params.iter().any(|parameter| {
            !matches!(parameter.ty, Ty::Reference { .. })
                && (!self.program.copyable(&parameter.ty)
                    || self.program.contains_borrow(&parameter.ty))
        }) {
            return None;
        }
        let mut sources = vec![];
        for (index, input) in inputs.iter().enumerate() {
            let Some(graph) = &input.family_graph else {
                continue;
            };
            if !input.writable
                || !header.permits_slot_transport(&input.source)
                || input.address_absent
                || graph.families().next().is_some()
            {
                return None;
            }
            let (receiver, mut component) = input.source.storage()?;
            if receiver.route.iter().any(|step| {
                matches!(
                    step,
                    crate::ir::incoming::Step::Component(
                        Component::Variant(_) | Component::Element
                    )
                )
            }) {
                return None;
            }
            let Component::Variant(retained) = component.pop()? else {
                return None;
            };
            if component
                .iter()
                .any(|part| !matches!(part, Component::Field(_)))
            {
                return None;
            }
            let Ty::Reference { referent, .. } =
                self.program.incoming_type(header.signature, &receiver)
            else {
                return None;
            };
            let formal = self.program.component_type(&referent, &component);
            let optional = optional(self.program, &formal)?;
            if optional.retained != retained {
                return None;
            }
            let storage = input.storage.as_ref()?;
            let mut place = storage.destination.clone();
            place.fields.extend(component);
            let targets = self.physical(&place);
            if !self.exact_address(&place) || targets.len() != 1
                || targets.iter().any(|target| target.fields.contains(&Component::Element)
                    || matches!(&target.root, crate::ir::PlaceRoot::Incoming(source) if source.is_repeated()))
            {
                return None;
            }
            let ty = header.ty(&formal);
            let graph = self.contents(&place, &ty, span);
            sources.push(Source {
                input: index,
                receiver,
                destination: place.clone(),
                place,
                ty,
                optional,
                graph,
            });
        }
        // This executor enumerates complete disposal orders. Larger inventories
        // still use general effects, rather than truncating possible fates.
        if sources.is_empty()
            || sources.len() > 2
            || !sources
                .iter()
                .any(|source| self.program.has_drop_hook(&inputs[source.input].actual))
        {
            return None;
        }
        for (index, source) in sources.iter().enumerate() {
            let target = self.physical(&source.place).into_iter().next()?;
            if sources[..index].iter().any(|other| {
                self.physical(&other.place)
                    .iter()
                    .any(|other| target.overlaps(other))
            }) {
                return None;
            }
        }
        // Known references in this bounded image observe continuing containers,
        // not a payload whose existence the disposition can change. In
        // particular peek(&mut Result[T,E])->&T stays on the general route.
        // Do not create a reference into a discarded variant and rely on owner
        // initialization (which is not variant presence) to validate it.
        for (_, leaf) in self.program.borrow_leaves(&header.signature.result) {
            let Leaf::Descriptor(output @ Ty::Reference { .. }) = leaf else {
                if matches!(leaf, Leaf::Descriptor(_)) {
                    return None;
                }
                continue;
            };
            for input in inputs {
                let Ty::Reference { referent, .. } = &input.ty else {
                    continue;
                };
                let wanted = LendingTarget::of_descriptor(&output);
                if self
                    .lending_paths(referent, wanted, &header.signature.bounds)
                    .iter()
                    .any(|(path, exact)| {
                        // A collapsed sequence route can hide a view below a
                        // variant or Element. It supplies a loan, not a proof
                        // that only continuing fields supplied the result.
                        (matches!(wanted, LendingTarget::SharedSlice(_)) && !exact)
                            || path.iter().any(|part| !matches!(part, Component::Field(_)))
                    })
                {
                    return None;
                }
            }
        }
        let cases = result_cases(self.program, &header.signature.result, &[])?;
        Some(Plan { sources, cases })
    }
}

fn result_cases(
    program: &crate::ir::CheckedProgram,
    ty: &Ty,
    path: &[Component],
) -> Option<Vec<Case>> {
    if !program.contains_borrow(ty) {
        return Some(vec![Case::default()]);
    }
    if let Some(optional) = optional(program, ty) {
        return Some(vec![Case {
            graph: Borrowing::default(),
            sinks: vec![Sink {
                path: path.to_vec(),
                parameter: optional.parameter,
                retained: optional.retained,
                empty: optional.empty,
            }],
        }]);
    }
    match ty {
        Ty::Parameter(_) => None,
        Ty::Reference { .. } => Some(vec![Case::default()]),
        Ty::List(_) if program.contains_borrow(ty) => None,
        Ty::Record(..) | Ty::Tuple(_) => {
            let mut cases = vec![Case::default()];
            for field in 0..program.product_len(ty).expect("product") {
                let mut child_path = path.to_vec();
                child_path.push(Component::Field(field));
                let child = result_cases(program, &program.field_type(ty, field), &child_path)?;
                if cases.len().checked_mul(child.len())? > 32 {
                    return None;
                }
                cases = cases
                    .into_iter()
                    .flat_map(|case| {
                        child.iter().map(move |child| {
                            let mut merged = case.clone();
                            merged.graph.merge(&child.graph);
                            merged.sinks.extend(child.sinks.iter().cloned());
                            merged
                        })
                    })
                    .collect();
            }
            Some(cases)
        }
        Ty::Enum(..) | Ty::Result(..) => {
            let mut cases = vec![];
            for tag in program.variant_tags(ty) {
                let Component::Variant(index) = tag.component() else {
                    unreachable!("sum tag")
                };
                let mut child_path = path.to_vec();
                child_path.push(Component::Variant(index));
                let child = match program.payload_type(ty, tag) {
                    Some(payload) => result_cases(program, &payload, &child_path)?,
                    None => vec![Case::default()],
                };
                for mut case in child {
                    case.graph.presence.select(path, index);
                    cases.push(case);
                }
                if cases.len() > 32 {
                    return None;
                }
            }
            Some(cases)
        }
        _ => Some(vec![Case::default()]),
    }
}
