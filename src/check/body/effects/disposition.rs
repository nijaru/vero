//! Coupled whole-optional-family images through continuing borrowed storage.
//! A token is the complete original optional value, not its descriptor count:
//! empty Lists and inactive inner variants remain present T values.
mod footprint;
mod image;
mod plan;

use super::super::{
    FunctionChecker,
    inputs::{Input, Operand},
};
use crate::{
    check::call_header::CallHeader,
    ir::{Passing, Place, PlaceRoot, borrowing::Borrowing, capabilities::CallSite},
    source::Result,
};
use plan::Plan;

pub(super) struct Planned {
    pub result: Borrowing,
    pub slots: Vec<(Place, crate::ir::Ty, Borrowing)>,
    pub outgoing: Vec<super::super::capabilities::Outgoing>,
    pub images: Vec<(
        crate::ir::capabilities::Position,
        crate::ir::capabilities::Position,
    )>,
}

impl FunctionChecker<'_> {
    pub(super) fn disposition_effects(
        &mut self,
        header: &CallHeader<'_>,
        inputs: &mut [Input],
        site: &CallSite,
    ) -> Option<Result<Borrowing>> {
        let span = site.span();
        let mut plan = self.disposition_plan(header, inputs, span)?;
        if !self.disposition_separated(&plan, inputs, span) {
            return None;
        }
        let context = self.context_roots(self.active_arguments.len(), self.active_values.len());
        let observations = self.effect_observations.len();
        self.effect_observations.extend(
            inputs
                .iter()
                .flat_map(|input| input.positions.iter().cloned()),
        );
        // Capture both the original values and their original addresses. A
        // metadata hook may later rebind a descriptor without retargeting these
        // continuing slots or the frozen validity of their values.
        for source in &mut plan.sources {
            let receiver = inputs
                .iter()
                .find(|input| input.source == source.receiver)
                .expect("captured slot receiver");
            let loaded = match &source.place.root {
                PlaceRoot::Through { positions, .. } => positions.iter().cloned().collect(),
                _ => unreachable!("borrowed slot"),
            };
            let current_holder = receiver
                .storage
                .as_ref()
                .and_then(|storage| self.storage_holder(&storage.descriptor(), &loaded));
            let input = &mut inputs[source.input];
            let graph = input.family_graph.as_ref().expect("whole-family input");
            let graph = self.capture_effect_input(graph, site, &input.source);
            input.positions = graph.positions().cloned().collect();
            input.roots = graph.loans().collect();
            input.family_graph = Some(graph);
            self.effect_observations
                .extend(input.positions.iter().cloned());
            if let PlaceRoot::Through { holder, .. } = &mut source.place.root {
                *holder = current_holder;
            }
            let PlaceRoot::Through {
                positions, loans, ..
            } = &mut source.destination.root
            else {
                unreachable!("borrowed continuing slot")
            };
            let mut address = Borrowing::default();
            address.insert(vec![], loans.iter().copied());
            address.locate(&[], positions.iter().cloned());
            let address = self.capture_effect_input(&address, site, &source.receiver);
            *positions = address.positions_at(&[]).cloned().collect();
            self.effect_observations.extend(positions.iter().cloned());
        }
        let result = self.execute_dispositions(header, inputs, &plan, site, &context);
        self.effect_observations.truncate(observations);
        if let Ok(graph) = &result {
            let mut after = self.snapshot();
            after.retain_current(context, graph);
            self.restore(after);
        }
        Some(result)
    }

    fn execute_dispositions(
        &mut self,
        header: &CallHeader<'_>,
        inputs: &[Input],
        plan: &Plan,
        site: &CallSite,
        context: &[crate::ir::capabilities::Position],
    ) -> Result<Borrowing> {
        let span = site.span();
        let before = self.snapshot();
        let result_ty = header.ty(&header.signature.result);
        let mut paths = vec![];
        let mut results = vec![];
        for case in &plan.cases {
            let colors = plan
                .sources
                .iter()
                .map(|source| source.optional.parameter)
                .chain(case.sinks.iter().map(|sink| sink.parameter))
                .collect::<Vec<_>>();
            let source_colors = plan
                .sources
                .iter()
                .map(|source| source.optional.parameter)
                .collect::<Vec<_>>();
            let mut assignments = vec![];
            assign(
                &source_colors,
                &colors,
                0,
                &mut vec![None; colors.len()],
                &mut assignments,
            );
            for assignment in assignments {
                let discarded = (0..plan.sources.len())
                    .filter(|source| !assignment.contains(&Some(*source)))
                    .collect::<Vec<_>>();
                let mut orders = vec![discarded.clone()];
                if discarded.len() == 2 {
                    orders.push(discarded.into_iter().rev().collect());
                }
                for order in orders {
                    self.restore(before.clone());
                    let checked = (|| {
                        let image::Image {
                            planned,
                            provisional,
                            held,
                        } = self.disposition_image(
                            header.function,
                            inputs,
                            &plan.sources,
                            case,
                            &assignment,
                            site,
                        )?;
                        let active = self.active_values.len();
                        self.active_values.extend(held);
                        let pending = self.effect_observations.len();
                        self.effect_observations
                            .extend(planned.images.iter().map(|(_, image)| image.clone()));
                        let cleanup = (|| {
                            // Evacuating a survivor is transport, not Drop.
                            // Discarded originals remain initialized until their
                            // actual hook and all post-hook fields finish.
                            for (index, source) in plan.sources.iter().enumerate() {
                                if !order.contains(&index) {
                                    self.install_disposition_slot(
                                        &source.place,
                                        &source.ty,
                                        &empty_optional(source.optional.empty),
                                        span,
                                    )?;
                                }
                            }
                            for &index in &order {
                                let source = &plan.sources[index];
                                self.disposal_uses(
                                    &source.place,
                                    &source.ty,
                                    site,
                                    &inputs[source.input].source,
                                    self.program.destructor(&source.ty) == Some(header.function),
                                )?;
                                self.install_disposition_slot(
                                    &source.place,
                                    &source.ty,
                                    &empty_optional(source.optional.empty),
                                    span,
                                )?;
                            }
                            // Known metadata observes the final family population,
                            // but keeps the invocation's captured old addresses.
                            for ((place, graph), source) in provisional.iter().zip(&plan.sources) {
                                self.install_disposition_slot(place, &source.ty, graph, span)?;
                            }
                            self.function_effects_inputs(
                                header,
                                inputs,
                                site,
                                Some(planned),
                                vec![],
                            )
                        })();
                        self.active_values.truncate(active);
                        self.effect_observations.truncate(pending);
                        let result = cleanup?;
                        self.validate_cleanup_retention(span)?;
                        self.require_ready(
                            Operand {
                                ty: &result_ty,
                                borrowing: &result,
                                place: None,
                                span,
                            },
                            Passing::Take,
                        )?;
                        Ok(result)
                    })();
                    match checked {
                        Ok(result) => {
                            let mut path = self.snapshot();
                            path.retain_current(context.iter().cloned(), &result);
                            paths.push(path);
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
        Ok(self.join(
            &before,
            &paths,
            span,
            &results.iter().map(Some).collect::<Vec<_>>(),
            Some(&result_ty),
        ))
    }

    pub(super) fn install_disposition_slot(
        &mut self,
        place: &Place,
        ty: &crate::ir::Ty,
        graph: &Borrowing,
        span: crate::source::Span,
    ) -> Result<()> {
        self.store_contents(place, &[], graph, false, span)?;
        self.complete_storage_projection(place, ty, span);
        Ok(())
    }
}

fn empty_optional(tag: usize) -> Borrowing {
    let mut graph = Borrowing::default();
    graph.presence.select(&[], tag);
    graph
}

fn assign(
    sources: &[crate::ir::parameters::TypeParameter],
    sinks: &[crate::ir::parameters::TypeParameter],
    source: usize,
    current: &mut Vec<Option<usize>>,
    output: &mut Vec<Vec<Option<usize>>>,
) {
    if source == sources.len() {
        output.push(current.clone());
        return;
    }
    assign(sources, sinks, source + 1, current, output);
    for destination in 0..sinks.len() {
        if current[destination].is_none() && sources[source] == sinks[destination] {
            current[destination] = Some(source);
            assign(sources, sinks, source + 1, current, output);
            current[destination] = None;
        }
    }
}
