use super::{
    Body, BuiltinOp, FnId, InstKind, MirBuiltinOp, MirCallTarget, Module, Specialized, Terminator,
    Type,
};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Default)]
struct InstanceCost {
    instructions: usize,
    blocks: usize,
    calls: usize,
    aggregate_ops: usize,
    checked_ops: usize,
    vector_ops: usize,
    cleanup_ops: usize,
}

impl InstanceCost {
    fn measure(body: &Body<Type, Specialized>) -> Self {
        let mut cost = Self::default();
        use crate::checked::{BinaryOp::*, UnaryOp};
        use crate::mir::{MirTy, PlaceProjection};
        let integer =
            |v: crate::mir::ValueId| body.values[v].ty.as_value().and_then(Type::integer_layout);
        cost.checked_ops = body
            .places
            .iter()
            .flat_map(|p| &p.projections)
            .filter(|p| {
                matches!(
                    p,
                    PlaceProjection::Index {
                        proven_in_bounds: false,
                        ..
                    }
                )
            })
            .count();
        let vector_ty = |ty: &MirTy<Type>| {
            matches!(
                ty,
                MirTy::Value(Type::Simd(..) | Type::Mask(_))
                    | MirTy::PlaceRef(Type::Simd(..) | Type::Mask(_))
            )
        };
        let vector = |v: crate::mir::ValueId| vector_ty(&body.values[v].ty);
        let has_vectors = body.values.iter().any(|v| vector_ty(&v.ty));
        for block in body.blocks.iter() {
            cost.blocks += 1;
            cost.instructions += block.instructions.len();
            match block.terminator {
                Terminator::Checked { .. } => cost.checked_ops += 1,
                Terminator::OpenAccessor(_)
                | Terminator::AccessorYield(_)
                | Terminator::Resume(_)
                | Terminator::DispatchPending(_) => cost.cleanup_ops += 1,
                _ => (),
            }
            for inst in &block.instructions {
                let mut simd = false;
                match inst.kind {
                    InstKind::Binary(Add | Sub | Mul | Div | Rem | Shl | Shr, v, _)
                        if integer(v).is_some() =>
                    {
                        cost.checked_ops += 1
                    }
                    InstKind::Unary(UnaryOp::Negate, v)
                        if matches!(integer(v), Some((true, _))) =>
                    {
                        cost.checked_ops += 1
                    }
                    InstKind::Store(id)
                        if matches!(
                            body.semantics.stores[id].op,
                            Some(Add | Sub | Mul | Div | Rem | Shl | Shr)
                        ) && integer(body.semantics.stores[id].value).is_some() =>
                    {
                        cost.checked_ops += 1
                    }
                    InstKind::LoadIndex {
                        proven_in_bounds: false,
                        ..
                    }
                    | InstKind::StoreIndex {
                        proven_in_bounds: false,
                        ..
                    } => cost.checked_ops += 1,
                    InstKind::Call(id) => {
                        cost.calls += 1;
                        simd = matches!(
                            body.semantics.calls[id].target,
                            MirCallTarget::Builtin(MirBuiltinOp::Checked(
                                BuiltinOp::Simd(_)
                                    | BuiltinOp::SimdChunks { .. }
                                    | BuiltinOp::SimdChunksVisit { .. }
                                    | BuiltinOp::SimdPreferredWidth(_)
                            ))
                        );
                    }
                    InstKind::Aggregate(..)
                    | InstKind::Project { .. }
                    | InstKind::IsVariant { .. }
                    | InstKind::VariantField { .. } => cost.aggregate_ops += 1,
                    InstKind::Effect(_)
                    | InstKind::BeginExit { .. }
                    | InstKind::PrepareCrossing { .. }
                    | InstKind::ForwardPending { .. }
                    | InstKind::ExtractPendingPayload { .. } => cost.cleanup_ops += 1,
                    _ => (),
                }
                if simd
                    || (has_vectors
                        && (inst.result.is_some_and(vector)
                            || crate::mir::verify::inst_uses(body, &inst.kind)
                                .into_iter()
                                .any(vector)))
                {
                    cost.vector_ops += 1;
                }
            }
        }
        cost
    }

    fn weight(&self) -> usize {
        self.instructions
            + 3 * self.blocks
            + 4 * self.calls
            + 4 * self.aggregate_ops
            // A trap path must outweigh an ordinary wrapping intrinsic call.
            + 5 * self.checked_ops
            + 5 * self.vector_ops
            + 3 * self.cleanup_ops
    }
}

#[test]
fn host_checks_increase_weight() {
    use crate::backend::cgu_tests::{optimized_package, specialize_package};
    let dir = optimized_package(
        r#"
fn add(x: int, y: int) -> int { return x + y }
fn wrap(x: int, y: int) -> int { return x.wrapping_add(y) }
fn at(xs: [int], i: int) -> int { return xs[i] }
fn main() { drop(at([add(1, 2)], wrap(0, 0))) }"#,
        "",
    );
    let native = specialize_package(dir.path());
    let body = |name: &str| {
        &native
            .mir
            .functions
            .values()
            .find(|b| b.0.stable_key.owner_name == name)
            .unwrap()
            .0
    };
    let weight = |body| InstanceCost::measure(body).weight();
    assert!(weight(body("add")) > weight(body("wrap")));
    let mut proven = body("at").clone();
    for inst in proven.blocks.iter_mut().flat_map(|b| &mut b.instructions) {
        if let InstKind::LoadIndex {
            proven_in_bounds, ..
        } = &mut inst.kind
        {
            *proven_in_bounds = true;
        }
    }
    for projection in proven.places.iter_mut().flat_map(|p| &mut p.projections) {
        if let crate::mir::PlaceProjection::Index {
            proven_in_bounds, ..
        } = projection
        {
            *proven_in_bounds = true;
        }
    }
    assert!(weight(body("at")) > weight(&proven));
}

struct Group {
    anchor: usize,
    weight: usize,
    members: Vec<usize>,
}

fn root(parents: &mut [usize], mut i: usize) -> usize {
    while parents[i] != i {
        parents[i] = parents[parents[i]];
        i = parents[i];
    }
    i
}

pub(super) fn partition(
    mir: &Module,
    symbols: &[String],
    edges: &[BTreeSet<usize>],
    owners: &[usize],
    cyclic: &[bool],
    closure_sites: &[(FnId, FnId)],
    opt: u8,
) -> Vec<(String, Vec<usize>)> {
    let budget = match opt {
        0 => 8192,
        1 => 12288,
        _ => 16384,
    };
    let body = |i| &mir.functions[&FnId(i)].0;
    let module = |i| &body(i).stable_key.module_path;
    let mut groups = BTreeMap::new();
    let mut incoming = vec![0; edges.len()];
    for &FnId(i) in &mir.host_functions {
        let group = groups.entry(owners[i]).or_insert_with(|| Group {
            anchor: owners[i],
            weight: 0,
            members: Vec::new(),
        });
        // A Tarjan root is traversal-dependent. Anchor a hard group on its
        // least recursive symbol, not the first function discovered.
        if cyclic[i] && symbols[i] < symbols[group.anchor] {
            group.anchor = i;
        }
        group.weight += InstanceCost::measure(body(i)).weight();
        group.members.push(i);
        for &callee in &edges[i] {
            incoming[callee] += 1;
        }
    }

    // Prefer the creator of an environment to an incidental user. Then
    // absorb small private helpers with a single caller in the same module.
    let mut affinity = Vec::new();
    for &(creator, callback) in closure_sites {
        if mir.host_functions.contains(&creator) && mir.host_functions.contains(&callback) {
            affinity.push((0, creator.0, callback.0));
        }
    }
    for &FnId(i) in &mir.host_functions {
        for call in body(i).semantics.calls.iter() {
            let mut callback = |id: FnId| {
                if mir.host_functions.contains(&id) && incoming[id.0] == 1 {
                    affinity.push((1, i, id.0));
                }
            };
            match &call.target {
                MirCallTarget::Callable {
                    direct: Some(id), ..
                } => callback(*id),
                MirCallTarget::Builtin(op) => op.visit_callees(callback),
                _ => (),
            }
        }
        for &j in &edges[i] {
            if incoming[j] == 1 && !cyclic[j] {
                if body(j).stable_key.owner_name.contains("::closure@") {
                    affinity.push((1, i, j));
                } else if groups[&owners[j]].weight <= budget / 16 {
                    affinity.push((2, i, j));
                }
            }
        }
    }
    affinity.sort_by_key(|&(priority, i, j)| (priority, &symbols[i], &symbols[j]));
    let mut parents = owners.to_vec();
    for (_, i, j) in affinity {
        let a = root(&mut parents, i);
        let b = root(&mut parents, j);
        if a == b
            || module(groups[&a].anchor) != module(groups[&b].anchor)
            || groups[&a].weight + groups[&b].weight > budget
        {
            continue;
        }
        let mut child = groups.remove(&b).unwrap();
        let parent = groups.get_mut(&a).unwrap();
        parent.weight += child.weight;
        parent.members.append(&mut child.members);
        parents[b] = a;
    }

    let mut modules = BTreeMap::<_, Vec<Group>>::new();
    let mut clusters = Vec::new();
    for group in groups.into_values() {
        if group.weight > budget {
            clusters.push(group.members);
        } else {
            modules.entry(module(group.anchor)).or_default().push(group);
        }
    }
    for mut groups in modules.into_values() {
        groups.sort_by_key(|g| &symbols[g.anchor]);
        split(&mut groups, symbols, budget, &mut clusters);
    }
    let mut units = Vec::new();
    for mut ids in clusters {
        ids.sort_by_key(|&i| &symbols[i]);
        units.push((stem(&ids, symbols), ids));
    }
    units.sort_by(|a, b| a.0.cmp(&b.0));
    units
}

pub(super) fn stem(ids: &[usize], symbols: &[String]) -> String {
    let names: Vec<_> = ids.iter().map(|&i| symbols[i].as_str()).collect();
    let hash = crate::util::sha256_hex16(names.join("\0").as_bytes());
    format!("cgu_{hash}")
}

// Split only an overflowing prefix, at the first differing bit of the
// sorted anchors. A change on one side cannot move the other boundary.
fn split(groups: &mut [Group], symbols: &[String], budget: usize, out: &mut Vec<Vec<usize>>) {
    if groups.iter().map(|g| g.weight).sum::<usize>() <= budget {
        out.push(
            groups
                .iter_mut()
                .flat_map(|g| g.members.drain(..))
                .collect(),
        );
        return;
    }
    let key = |g: &Group| symbols[g.anchor].as_bytes();
    let first = key(&groups[0]);
    let last = key(groups.last().unwrap());
    let pos = first.iter().zip(last).position(|(a, b)| a != b).unwrap();
    let bit = 0x80 >> (first[pos] ^ last[pos]).leading_zeros();
    let mid = groups.partition_point(|g| key(g)[pos] & bit == 0);
    let (left, right) = groups.split_at_mut(mid);
    split(left, symbols, budget, out);
    split(right, symbols, budget, out);
}
