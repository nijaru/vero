//! Capture fixed whole-family ports before ordinary invocation effects. The
//! relation transports their complete descriptor tuples together, including the
//! external canonical/child state correlated with each incoming bag.
use super::super::{FunctionChecker, inputs::Input};
use crate::{
    ir::{Ty, capabilities::Position},
    source::Span,
};

pub(super) struct Transport {
    pub inputs: Vec<Vec<Position>>,
    pub outputs: Vec<Vec<Position>>,
}

impl FunctionChecker<'_> {
    pub(super) fn capture_transports(
        &mut self,
        function: usize,
        inputs: &mut [Input],
        span: Span,
    ) -> Vec<Transport> {
        let plans = self.suppliers.transports(function).to_vec();
        plans
            .into_iter()
            .map(|plan| {
                let mut rows = vec![];
                let mut schema = None;
                for source in &plan.inputs {
                    let input = inputs
                        .iter_mut()
                        .find(|input| {
                            input.source == *source && input.ty == Ty::Parameter(plan.parameter)
                        })
                        .expect("fixed whole-family declaration input");
                    let graph = input
                        .family_graph
                        .as_ref()
                        .expect("whole-family input")
                        .clone();
                    let graph = self.complete_projection(&input.actual, graph, span);
                    let graph = self.freeze_family_input(&graph, span, source);
                    let paths = graph
                        .components()
                        .map(|(path, _)| path.to_vec())
                        .collect::<Vec<_>>();
                    if let Some(schema) = &schema {
                        assert_eq!(schema, &paths, "one actual type supplies each rigid family");
                    } else {
                        schema = Some(paths.clone());
                    }
                    rows.push(
                        paths
                            .iter()
                            .map(|path| {
                                let positions = graph.positions_at(path).collect::<Vec<_>>();
                                assert_eq!(positions.len(), 1, "captured whole-family component");
                                positions[0].clone()
                            })
                            .collect(),
                    );
                    input.positions = graph.positions().cloned().collect();
                    input.roots = graph.loans().collect();
                    input.family_graph = Some(graph);
                }
                let schema = schema.expect("nonempty fixed transport inventory");
                let outputs = plan
                    .outputs
                    .into_iter()
                    .map(|port| {
                        schema
                            .iter()
                            .map(|path| {
                                self.member_position(Position::FamilyOutput(
                                    span,
                                    port.clone(),
                                    path.clone(),
                                ))
                            })
                            .collect()
                    })
                    .collect();
                Transport {
                    inputs: rows,
                    outputs,
                }
            })
            .collect()
    }
}
