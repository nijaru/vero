//! Construct one coupled family image before executing any actual cleanup.
use super::super::{FamilyImage, FamilyTransport};
use super::{
    FunctionChecker, empty_optional,
    plan::{Case, Source},
};
use crate::{
    check::body::inputs::Input,
    ir::{
        borrowing::{Borrowing, Component},
        capabilities::{CallSite, Port, Position},
    },
    source::Result,
};
use std::collections::BTreeSet;

pub(super) struct Image {
    pub planned: FamilyImage,
    pub provisional: Vec<(crate::ir::Place, Borrowing)>,
    pub held: Vec<Position>,
}

impl FunctionChecker<'_> {
    pub(super) fn disposition_image(
        &mut self,
        function: usize,
        inputs: &[Input],
        sources: &[Source],
        case: &Case,
        assignment: &[Option<usize>],
        site: &CallSite,
    ) -> Result<Image> {
        let mut planned = FamilyImage {
            result: case.graph.clone(),
            slots: vec![],
            outgoing: vec![],
            images: vec![],
        };
        let mut provisional = vec![];
        let mut held = vec![];
        for (destination, selected) in assignment.iter().enumerate() {
            let (port, retained, empty) = if destination < sources.len() {
                let source = &sources[destination];
                (
                    Port::Slot(inputs[source.input].source.clone()),
                    source.optional.retained,
                    source.optional.empty,
                )
            } else {
                let sink = &case.sinks[destination - sources.len()];
                let mut path = sink.path.clone();
                path.push(Component::Variant(sink.retained));
                (Port::Result(path), sink.retained, sink.empty)
            };
            let mut image = empty_optional(empty);
            let mut initial = image.clone();
            if let Some(selected) = selected {
                let source = &sources[*selected];
                let input = &inputs[source.input];
                let FamilyTransport {
                    graph,
                    outgoing,
                    images,
                } = self.family_transport(
                    std::slice::from_ref(input),
                    &input.ty,
                    function,
                    port,
                    site,
                    &BTreeSet::new(),
                )?;
                held.extend(input.positions.iter().cloned());
                image = optional_image(source, &graph, retained, empty);
                initial = optional_image(
                    source,
                    input.family_graph.as_ref().expect("captured family"),
                    retained,
                    empty,
                );
                planned.outgoing.extend(outgoing);
                planned.images.extend(images);
            }
            if destination < sources.len() {
                let place = sources[destination].destination.clone();
                planned
                    .slots
                    .push((place.clone(), sources[destination].ty.clone(), image));
                provisional.push((place, initial));
            } else {
                let sink = &case.sinks[destination - sources.len()];
                planned.result.replace(&sink.path, &image);
            }
        }
        Ok(Image {
            planned,
            provisional,
            held,
        })
    }
}

fn optional_image(
    source: &Source,
    payload: &Borrowing,
    retained: usize,
    empty: usize,
) -> Borrowing {
    let mut image = Borrowing::default();
    if source
        .graph
        .may_contain(&[Component::Variant(source.optional.retained)])
    {
        image.presence.select(&[], retained);
        image.replace(&[Component::Variant(retained)], payload);
        if source
            .graph
            .may_contain(&[Component::Variant(source.optional.empty)])
        {
            image.merge(&empty_optional(empty));
        }
    } else {
        image = empty_optional(empty);
    }
    image
}
