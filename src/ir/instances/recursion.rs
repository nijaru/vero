use super::calls;
use crate::ir::{CheckedProgram, Ty, origins::Owner};
use crate::source::{Diagnostic, Result, Span};

// Every edge inside a recursive component must transport a bijection of rigid
// type binders, and every cycle must compose to the identity. This rejects both
// growth and resetting to a concrete type without expanding any instances.
pub(crate) fn validate_recursion(program: &CheckedProgram) -> Result<()> {
    let edges: Vec<_> = program.functions.iter().map(|f| calls(&f.body)).collect();
    let adjacency: Vec<Vec<_>> = edges
        .iter()
        .map(|edges| edges.iter().map(|e| e.0).collect())
        .collect();
    let (components, groups) = components(&adjacency);
    for group in groups {
        let root = group[0];
        let arity = program.signatures[root].parameters.types.len();
        let mut coordinates = std::collections::BTreeMap::new();
        coordinates.insert(root, (0..arity).collect::<Vec<_>>());
        let mut pending = vec![root];
        while let Some(source) = pending.pop() {
            let current = coordinates[&source].clone();
            for &(target, arguments, span) in &edges[source] {
                if components[source] != components[target] {
                    continue;
                }
                let fail = || changing(span);
                if arguments.len() != current.len()
                    || program.signatures[target].parameters.types.len() != arity
                {
                    return Err(fail());
                }
                let mut seen = vec![false; arity];
                let mut next = Vec::with_capacity(arity);
                for argument in arguments {
                    let Ty::Parameter(parameter) = argument else {
                        return Err(fail());
                    };
                    if parameter.owner != Owner::Function(source)
                        || parameter.index >= arity
                        || seen[parameter.index]
                    {
                        return Err(fail());
                    }
                    seen[parameter.index] = true;
                    next.push(current[parameter.index]);
                }
                if let Some(previous) = coordinates.get(&target) {
                    if *previous != next {
                        return Err(fail());
                    }
                } else {
                    coordinates.insert(target, next);
                    pending.push(target);
                }
            }
        }
    }
    Ok(())
}

fn changing(span: Span) -> Diagnostic {
    Diagnostic::new(
        span,
        "T010",
        "recursive call changes its concrete type instantiation",
    )
}

// Iterative Kosaraju: stack usage depends on the graph, not Rust recursion.
pub(super) fn components(edges: &[Vec<usize>]) -> (Vec<usize>, Vec<Vec<usize>>) {
    let mut reverse = vec![Vec::new(); edges.len()];
    for (source, targets) in edges.iter().enumerate() {
        for &target in targets {
            reverse[target].push(source);
        }
    }
    let mut seen = vec![false; edges.len()];
    let mut order = Vec::new();
    for root in 0..edges.len() {
        if seen[root] {
            continue;
        }
        seen[root] = true;
        let mut pending = vec![(root, 0)];
        while let Some((node, next)) = pending.last_mut() {
            if *next == edges[*node].len() {
                order.push(*node);
                pending.pop();
            } else {
                let target = edges[*node][*next];
                *next += 1;
                if !seen[target] {
                    seen[target] = true;
                    pending.push((target, 0));
                }
            }
        }
    }
    let mut ids = vec![usize::MAX; edges.len()];
    let mut groups = Vec::new();
    for root in order.into_iter().rev() {
        if ids[root] != usize::MAX {
            continue;
        }
        let id = groups.len();
        let mut group = Vec::new();
        let mut pending = vec![root];
        ids[root] = id;
        while let Some(node) = pending.pop() {
            group.push(node);
            for &target in &reverse[node] {
                if ids[target] == usize::MAX {
                    ids[target] = id;
                    pending.push(target);
                }
            }
        }
        groups.push(group);
    }
    (ids, groups)
}
