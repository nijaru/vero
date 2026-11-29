//! Capture fixed whole-family ports before ordinary invocation effects. The
//! relation transports their complete descriptor tuples together, including the
//! external canonical/child state correlated with each incoming bag.
use super::super::{
    FunctionChecker,
    inputs::{Input, Operand},
    list_members::FINITE_MEMBER_INVENTORY,
};
use crate::{
    check::{call_header::CallHeader, families::OpaqueEffects},
    ir::{
        Ty,
        borrowing::Borrowing,
        capabilities::{CallSite, EffectPart, EffectPort, Position},
    },
};

pub(super) struct Transport {
    pub inputs: Vec<Vec<Position>>,
    pub outputs: Vec<Vec<Position>>,
}

impl FunctionChecker<'_> {
    pub(super) fn whole_list_order<'a>(
        &self,
        header: &CallHeader<'_>,
        values: &[Operand<'a>],
        effects: OpaqueEffects,
    ) -> Option<&'a [Borrowing]> {
        let [parameter] = &header.signature.params[..] else {
            return None;
        };
        let [value] = values else { return None };
        // This is one rigid, conserved owner with no other argument or
        // visible storage route. A List[T] -> List[T] signature only makes
        // each element opaque; it can still rearrange or discard members.
        if effects != OpaqueEffects::Preserved
            || !matches!(parameter.ty, Ty::Parameter(_))
            || parameter.ty != header.signature.result
            || !matches!(value.ty, Ty::List(_))
        {
            return None;
        }
        let order = value.borrowing.ordered_members(&[])?;
        (order.len() <= FINITE_MEMBER_INVENTORY).then_some(order)
    }

    pub(super) fn capture_transports(
        &mut self,
        function: usize,
        inputs: &mut [Input],
        site: &CallSite,
    ) -> Vec<Transport> {
        let span = site.span();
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
                    let graph = self.capture_effect_input(&graph, site, source);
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
                                self.member_position(Position::Effect(
                                    site.clone(),
                                    EffectPort::Declared(port.clone(), path.clone()),
                                    EffectPart::Outgoing,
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
