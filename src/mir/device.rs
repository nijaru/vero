//! Structure-preserving device legalization. Facts never change an edge or remove an effect.

use super::verify::{Dominators, Verify, VerifyContext, VerifyError};
use super::*;
use crate::checked::{
    CheckedProgram,
    gpu::{GpuOp, GpuType},
};
use MirConstantValue::{Bool, Int};

type DeviceBody = Body<Type, Specialized>;

pub fn legalize_device_body(
    program: &CheckedProgram,
    body: &StructuredBody<Type, Specialized>,
) -> std::result::Result<StructuredBody<Type, Specialized>, Vec<VerifyError>> {
    let mut result = body.clone();
    let dom = Dominators::compute(&body.0);
    let facts = Facts::collect(program, &body.0, &dom);
    fold(&mut result.0, &facts, &dom);
    prove(program, &mut result.0, &facts, &dom);
    result.verify(&VerifyContext::structured(&ConcreteTypeEnv::new(program)))?;
    Ok(result)
}

// Only follow copies from single-definition locals. Writes through a device
// view can change its elements but not the length stored in its descriptor.
struct Facts {
    aliases: BTreeMap<ValueId, ValueId>,
    stores: BTreeMap<LocalId, Vec<(BlockId, usize, ValueId)>>,
    escaped: BTreeSet<LocalId>,
}
impl Facts {
    fn collect(program: &CheckedProgram, b: &DeviceBody, dom: &Dominators) -> Self {
        let mut f = Self {
            aliases: BTreeMap::new(),
            stores: BTreeMap::new(),
            escaped: BTreeSet::new(),
        };
        for (bb, block) in b.blocks.iter_enumerated() {
            for (idx, inst) in block.instructions.iter().enumerate() {
                let InstKind::Store(id) = inst.kind else {
                    continue;
                };
                let s = &b.semantics.stores[id];
                let StoreTarget::Place(p) = s.target else {
                    continue;
                };
                let place = &b.places[p];
                if s.op.is_some() || !place.projections.is_empty() {
                    f.escaped.insert(place.root);
                }
                f.stores
                    .entry(place.root)
                    .or_default()
                    .push((bb, idx, s.value));
            }
        }
        let mut indexed_views = BTreeSet::new();
        for i in b.blocks.iter().flat_map(|bb| &bb.instructions) {
            if let InstKind::StoreIndex { base, .. } = i.kind
                && let MirTy::PlaceRef(ty) = &b.values[base].ty
                && matches!(
                    program.gpu.kind(ty),
                    Some(GpuType::MutSpan | GpuType::Partition)
                )
            {
                indexed_views.insert(base);
            }
        }
        for i in b.blocks.iter().flat_map(|bb| &bb.instructions) {
            if let InstKind::AddressOf(p) | InstKind::MakeSpan { place: p, .. } = i.kind
                && !i.result.is_some_and(|v| indexed_views.contains(&v))
            {
                f.escaped.insert(b.places[p].root);
            }
        }
        for &bb in dom.reverse_postorder() {
            for (idx, i) in b.blocks[bb].instructions.iter().enumerate() {
                if let (Some(v), InstKind::Acquire(a)) = (i.result, &i.kind) {
                    let p = &b.places[b.semantics.accesses[*a].place];
                    if p.projections.is_empty()
                        && !matches!(b.locals[p.root].kind, LocalKind::Param { .. })
                        && !f.escaped.contains(&p.root)
                        && let Some([(store, pos, src)]) = f.stores.get(&p.root).map(Vec::as_slice)
                        && dominates_use(&b.structure, dom, (*store, *pos), (bb, idx))
                    {
                        f.aliases.insert(v, f.source(*src));
                    }
                }
            }
        }
        f
    }
    fn source(&self, v: ValueId) -> ValueId {
        self.aliases.get(&v).copied().unwrap_or(v)
    }
}

fn dominates_use(
    structure: &Structure,
    dom: &Dominators,
    (store, pos): (BlockId, usize),
    (bb, idx): (BlockId, usize),
) -> bool {
    if store == bb {
        return pos < idx;
    }
    if !dom.dominates(store, bb) {
        return false;
    }
    let Structure::Structured(tree) = structure else {
        return false;
    };
    for (&header, region) in &tree.markers {
        if let Region::Loop { merge, .. } = region
            && dom.dominates(header, bb)
            && !dom.dominates(*merge, bb)
            && !dom.dominates(store, header)
        {
            return false;
        }
    }
    true
}

fn eval(op: BinaryOp, a: &MirConstantValue, b: &MirConstantValue) -> Option<MirConstantValue> {
    use BinaryOp::*;
    Some(match (a, b) {
        (Int(x), Int(y)) => match op {
            Add => Int(x.checked_add(*y)?),
            Sub => Int(x.checked_sub(*y)?),
            Mul => Int(x.checked_mul(*y)?),
            BitAnd => Int(x & y),
            BitOr => Int(x | y),
            BitXor => Int(x ^ y),
            Eq => Bool(x == y),
            Ne => Bool(x != y),
            Lt => Bool(x < y),
            Le => Bool(x <= y),
            Gt => Bool(x > y),
            Ge => Bool(x >= y),
            _ => return None,
        },
        (Bool(x), Bool(y)) => match op {
            And | BitAnd => Bool(*x && *y),
            Or | BitOr => Bool(*x || *y),
            BitXor | Ne => Bool(x != y),
            Eq => Bool(x == y),
            Lt => Bool(x < y),
            Le => Bool(x <= y),
            Gt => Bool(x > y),
            Ge => Bool(x >= y),
            _ => return None,
        },
        _ => return None,
    })
}

fn fold(b: &mut DeviceBody, f: &Facts, dom: &Dominators) {
    let mut constants = BTreeMap::new();
    let mut aggregates = BTreeMap::new();
    for &bb in dom.reverse_postorder() {
        for i in &mut b.blocks[bb].instructions {
            let Some(v) = i.result else { continue };
            let Some(ty) = b.values[v].ty.as_value() else {
                continue;
            };
            let get = |v| constants.get(&f.source(v));
            let value = match &i.kind {
                InstKind::Constant(c) => {
                    constants.insert(v, b.semantics.constants[*c].value.clone());
                    continue;
                }
                InstKind::Aggregate(k, fields) => {
                    aggregates.insert(v, (k.clone(), fields.clone()));
                    continue;
                }
                InstKind::Project { base, projection } => {
                    let Some((k, fields)) = aggregates.get(&f.source(*base)) else {
                        continue;
                    };
                    use ValueProjection::*;
                    match (k, projection) {
                        (AggregateKind::Range { inclusive, .. }, RangeInclusive) => {
                            Some(Bool(*inclusive))
                        }
                        (AggregateKind::Range { open, .. }, RangeOpen) => Some(Bool(*open)),
                        (AggregateKind::Range { .. }, RangeStart | RangeEnd) => fields
                            .get(usize::from(*projection == RangeEnd))
                            .and_then(|x| get(*x))
                            .cloned(),
                        (
                            AggregateKind::Tuple | AggregateKind::Array | AggregateKind::Record(_),
                            Field(n) | TupleIndex(n),
                        ) => fields.get(*n).and_then(|x| get(*x)).cloned(),
                        _ => None,
                    }
                }
                InstKind::Unary(op, x) => match (op, get(*x)) {
                    (UnaryOp::Not | UnaryOp::BitNot, Some(Bool(x))) => Some(Bool(!x)),
                    (UnaryOp::Negate, Some(Int(x))) => x.checked_neg().map(Int),
                    (UnaryOp::BitNot, Some(Int(x))) => ty
                        .integer_bounds()
                        .map(|(min, max)| Int(if min == 0 { !x & max } else { !x })),
                    _ => None,
                },
                InstKind::Binary(op, x, y) => {
                    get(*x).zip(get(*y)).and_then(|(x, y)| eval(*op, x, y))
                }
                _ => None,
            };
            let Some(value) = value else { continue };
            if let Int(n) = value
                && !match ty {
                    Type::Index(len) => (0..i128::from(len.array_length())).contains(&n),
                    _ => ty
                        .integer_bounds()
                        .is_some_and(|(lo, hi)| (lo..=hi).contains(&n)),
                }
            {
                continue;
            }
            constants.insert(v, value.clone());
            i.kind = InstKind::Constant(b.semantics.constants.push(MirConstant {
                value,
                ty: ty.clone(),
            }));
        }
    }
}

fn dimension(p: &CheckedProgram, ty: &Type) -> Option<u64> {
    match ty {
        Type::Array { len, .. } | Type::Simd(_, len) | Type::Mask(len) => Some(len.array_length()),
        _ => match p.gpu.descriptor(ty)? {
            (GpuType::Tile | GpuType::TileRow, [_, n, ..]) => Some(n.array_length()),
            _ => None,
        },
    }
}

fn prove(program: &CheckedProgram, b: &mut DeviceBody, f: &Facts, dom: &Dominators) {
    let defs: BTreeMap<_, _> = b
        .blocks
        .iter()
        .flat_map(|bb| &bb.instructions)
        .filter_map(|i| Some((i.result?, i.kind.clone())))
        .collect();
    let def = |v| defs.get(&f.source(v));
    let constant = |v| match def(v)? {
        InstKind::Constant(c) => Some(&b.semantics.constants[*c].value),
        _ => None,
    };
    let number = |v| match constant(v)? {
        Int(n) => u64::try_from(*n).ok(),
        _ => None,
    };
    let mut roots = IndexVec::<PlaceId, _>::new();
    for place in b.places.iter() {
        roots.push(place.projections.is_empty().then_some(place.root));
    }
    let root = |v| {
        let InstKind::Acquire(a) = def(v)? else {
            return None;
        };
        roots[b.semantics.accesses[*a].place]
    };
    // The range builder tests open || (lt || (inclusive && equal)). Only
    // discard false alternatives in the proof, never in the emitted CFG.
    let mut guards = Vec::new();
    for (bb, block) in b.blocks.iter_enumerated() {
        let Terminator::Branch { condition, yes, no } = &block.terminator else {
            continue;
        };
        if yes.target == no.target || dom.predecessors(yes.target) != [bb] {
            continue;
        }
        let mut test = *condition;
        while let Some(InstKind::Binary(BinaryOp::Or, x, y)) = def(test) {
            if constant(*x) == Some(&Bool(false)) {
                test = *y;
            } else if matches!(def(*y),Some(InstKind::Binary(BinaryOp::And,a,_)) if constant(*a)==Some(&Bool(false)))
            {
                test = *x;
            } else {
                break;
            }
        }
        let Some(InstKind::Binary(BinaryOp::Lt, index, end)) = def(test) else {
            continue;
        };
        let nonnegative = number(*index).is_some()
            || matches!(
                b.values[*index].ty.as_value(),
                Some(Type::Index(_) | Type::UInt | Type::U64 | Type::U32 | Type::U16 | Type::U8)
            )
            || matches!(
                def(*index),
                Some(InstKind::Device(DeviceInst::GlobalLaneId))
            );
        // A generated range cursor starts nonnegative and is changed only
        // by the unit increment in its continuing construct.
        let induction = if let Structure::Structured(tree) = &b.structure
            && let Some(Region::Loop {
                bound: LoopBound::Range | LoopBound::Static(_),
                continuing,
                merge,
                ..
            }) = tree.markers.get(&bb)
            && let Some(local) = root(*index)
            && b.locals[local].kind == LocalKind::Temp
            && !f.escaped.contains(&local)
            && let Some([first, second]) = f.stores.get(&local).map(Vec::as_slice)
        {
            let ((pre, _, init), (latch, _, next)) = if dom.dominates(first.0, bb) {
                (*first, *second)
            } else {
                (*second, *first)
            };
            let defined_in = |v, header| matches!(b.values[f.source(v)].kind, ValueKind::Inst { block, .. } if dom.dominates(header, block));
            pre != bb
                && dom.dominates(pre, bb)
                && dom.dominates(bb, latch)
                && dom.dominates(*continuing, latch)
                && !dom.dominates(*merge, latch)
                && number(init).is_some()
                && defined_in(*index, bb)
                && defined_in(next, *continuing)
                && matches!(def(next), Some(InstKind::Binary(BinaryOp::Add, x, one))
                    if defined_in(*x, bb) && root(*x) == Some(local) && number(*one) == Some(1))
        } else {
            false
        };
        if nonnegative || induction {
            // A dynamic range end is not a constant, but the original SSA
            // operand still identifies the exact view whose length was read.
            let limit = if let Some(InstKind::Project {
                base,
                projection: ValueProjection::RangeEnd,
            }) = def(*end)
                && let Some(InstKind::Aggregate(AggregateKind::Range { .. }, fields)) = def(*base)
                && let Some(limit) = fields.get(1)
            {
                *limit
            } else {
                *end
            };
            guards.push((yes.target, f.source(*index), limit));
        }
    }
    let proven = |index: ValueId,
                  dim: Option<u64>,
                  view: Option<LocalId>,
                  bb: BlockId,
                  pos: usize| {
        let idx = f.source(index);
        if let Some(n) = dim
            && (number(idx).is_some_and(|x| x < n)
                || matches!(b.values[idx].ty.as_value(),Some(Type::Index(m)) if m.array_length()<=n))
        {
            return true;
        }
        guards.iter().any(|&(start, i, end)| {
            if !dom.dominates(start, bb) {
                return false;
            }
            if idx != i {
                // The range pattern binds the tested cursor on the true edge.
                // It is not loop-invariant: transfer only this guard, and only
                // when the binding dominates the read in this iteration.
                let Some(local) = root(idx) else { return false };
                let Some([(store, _, value)]) = f.stores.get(&local).map(Vec::as_slice) else {
                    return false;
                };
                let ValueKind::Inst { block, .. } = b.values[idx].kind else {
                    return false;
                };
                if f.escaped.contains(&local)
                    || matches!(b.locals[local].kind, LocalKind::Param { .. })
                    || f.source(*value) != i
                    || !dom.dominates(start, *store)
                    || *store == block
                    || !dom.dominates(*store, block)
                {
                    return false;
                }
            }
            if let Some(n) = dim {
                return number(end).is_some_and(|limit| limit <= n);
            }
            let Some(local) = view else { return false };
            let Some(InstKind::Call(c)) = def(end) else {
                return false;
            };
            let call = &b.semantics.calls[*c];
            matches!(
                call.target,
                MirCallTarget::Builtin(MirBuiltinOp::Checked(BuiltinOp::Gpu(GpuOp::Len)))
            ) && call.args.first().is_some_and(|arg| {
                let src = f.source(arg.value);
                if f.escaped.contains(&local) {
                    return false;
                }
                match f.stores.get(&local).map(Vec::as_slice) {
                    None => root(src) == Some(local),
                    Some([(store, idx, v)]) => {
                        dominates_use(&b.structure, dom, (*store, *idx), (bb, pos))
                            && !matches!(b.locals[local].kind, LocalKind::Param { .. })
                            && f.source(*v) == src
                    }
                    _ => false,
                }
            })
        })
    };
    for &bb in dom.reverse_postorder() {
        for (pos, i) in b.blocks[bb].instructions.iter_mut().enumerate() {
            let (base, index, flag) = match &mut i.kind {
                InstKind::LoadIndex {
                    base,
                    index,
                    proven_in_bounds,
                } => (*base, *index, proven_in_bounds),
                InstKind::StoreIndex {
                    base,
                    index,
                    proven_in_bounds,
                    ..
                } => {
                    let Some(InstKind::AddressOf(p)) = def(*base) else {
                        continue;
                    };
                    (*p, *index, proven_in_bounds)
                }
                _ => continue,
            };
            let p = &b.places[base];
            *flag |= proven(
                index,
                dimension(program, &p.ty),
                p.projections.is_empty().then_some(p.root),
                bb,
                pos,
            );
        }
    }
    for p in b.places.iter_mut() {
        let mut ty = &b.locals[p.root].ty;
        let mut tile_row = None;
        for (pos, proj) in p.projections.iter_mut().enumerate() {
            match proj {
                PlaceProjection::Field(i) => {
                    ty = match ty {
                        Type::Tuple(ts) => &ts[*i],
                        Type::Struct(id, _) => &program.structs[id.0].fields[*i].ty,
                        _ => break,
                    }
                }
                PlaceProjection::Index {
                    index,
                    proven_in_bounds,
                } => {
                    // A shared place must be safe at every use. A guard that
                    // dominates the index definition dominates all its uses.
                    let bb = match b.values[*index].kind {
                        ValueKind::Inst { block, .. } | ValueKind::BlockParam { block, .. } => {
                            block
                        }
                    };
                    if let Some((cols, elem)) = tile_row.take() {
                        *proven_in_bounds |= proven(*index, Some(cols), None, bb, 0);
                        ty = elem;
                        continue;
                    }
                    *proven_in_bounds |= proven(
                        *index,
                        dimension(program, ty),
                        (pos == 0).then_some(p.root),
                        bb,
                        0,
                    );
                    ty = match ty {
                        Type::Array { elem, .. } | Type::Simd(elem, _) => elem,
                        _ => match program.gpu.descriptor(ty) {
                            Some((GpuType::Tile, [elem, _, cols])) => {
                                tile_row = Some((cols.array_length(), elem));
                                continue;
                            }
                            Some((_, [elem, ..])) => elem,
                            _ => break,
                        },
                    };
                }
                _ => break,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn body() -> DeviceBody {
        let mut b = Body::new(
            BodyOwner::Function {
                id: FnId(0),
                name: "device".into(),
            },
            Type::Void,
            0,
        );
        b.source.push(Span {
            file: crate::diag::FileId(0),
            start: 0,
            end: 0,
        });
        b.blocks.push(Block {
            params: vec![],
            instructions: vec![],
            terminator: Terminator::Return(None),
        });
        b
    }
    fn emit(b: &mut DeviceBody, kind: InstKind, ty: MirTy<Type>) -> ValueId {
        let id = b.next_inst_id();
        let origin = OriginId(0);
        let v = b.values.push(ValueDef {
            ty,
            origin,
            kind: ValueKind::Inst {
                block: b.entry,
                inst: id,
            },
        });
        b.blocks[b.entry].instructions.push(Inst {
            id,
            result: Some(v),
            kind,
            origin,
        });
        v
    }
    fn literal(b: &mut DeviceBody, ty: Type, value: MirConstantValue) -> ValueId {
        let c = b.semantics.constants.push(MirConstant {
            ty: ty.clone(),
            value,
        });
        emit(b, InstKind::Constant(c), MirTy::Value(ty))
    }
    #[test]
    fn folds_values_without_removing_arms_or_touching_ieee_arithmetic() {
        let mut b = body();
        let two = literal(&mut b, Type::Int, Int(2));
        let four = emit(
            &mut b,
            InstKind::Binary(BinaryOp::Mul, two, two),
            MirTy::Value(Type::Int),
        );
        let cond = emit(
            &mut b,
            InstKind::Binary(BinaryOp::Lt, two, four),
            MirTy::Value(Type::Bool),
        );
        let x = literal(
            &mut b,
            Type::F32,
            MirConstantValue::FloatBits {
                bits: 0x80000000,
                is_f32: true,
            },
        );
        emit(
            &mut b,
            InstKind::Binary(BinaryOp::Add, x, x),
            MirTy::Value(Type::F32),
        );
        let max = literal(&mut b, Type::I8, Int(127));
        emit(
            &mut b,
            InstKind::Binary(BinaryOp::Add, max, max),
            MirTy::Value(Type::I8),
        );
        let merge = b.blocks.push(Block {
            params: vec![],
            instructions: vec![],
            terminator: Terminator::Return(None),
        });
        let arm = b.blocks.push(Block {
            params: vec![],
            instructions: vec![],
            terminator: Terminator::Goto(Edge::goto(merge)),
        });
        b.blocks[b.entry].terminator = Terminator::Branch {
            condition: cond,
            yes: Edge::goto(arm),
            no: Edge::goto(merge),
        };
        let Structure::Structured(tree) = &mut b.structure else {
            unreachable!()
        };
        tree.markers.insert(b.entry, Region::Selection { merge });
        let before = StructuredBody(b);
        let after = legalize_device_body(&CheckedProgram::default(), &before)
            .unwrap()
            .0;
        assert_eq!(before.0.structure, after.structure);
        assert_eq!(before.0.blocks.len(), after.blocks.len());
        assert_eq!(
            before.0.blocks[after.entry].terminator,
            after.blocks[after.entry].terminator
        );
        let inst = &after.blocks[after.entry].instructions;
        assert!(
            matches!(inst[2].kind,InstKind::Constant(c) if after.semantics.constants[c].value==Bool(true))
        );
        for n in [4, 6] {
            assert!(matches!(inst[n].kind, InstKind::Binary(BinaryOp::Add, ..)));
        }
    }
    fn local(b: &mut DeviceBody, ty: Type) -> LocalId {
        b.locals.push(Local {
            name: "temp".into(),
            ty,
            kind: LocalKind::Temp,
            mutable: true,
            borrowed: false,
            checked_local: None,
            origin: OriginId(0),
        })
    }

    #[test]
    fn loop_carried_read_cannot_borrow_a_future_constant() {
        let program = CheckedProgram::default();
        let mut b = body();
        let root = local(&mut b, Type::Int);
        let place = b.places.push(Place {
            root,
            ty: Type::Int,
            projections: Box::new([]),
        });
        let access = b.semantics.accesses.push(AccessPlan {
            place,
            acquisition: Acquisition::Copy,
        });
        let zero = literal(&mut b, Type::Int, Int(0));
        let before = emit(&mut b, InstKind::Acquire(access), MirTy::Value(Type::Int));
        let store = b.semantics.stores.push(StorePlan {
            target: StoreTarget::Place(place),
            value: zero,
            op: None,
            partial_init: false,
        });
        let id = b.next_inst_id();
        b.blocks[b.entry].instructions.push(Inst {
            id,
            kind: InstKind::Store(store),
            origin: OriginId(0),
            result: None,
        });
        let after = emit(&mut b, InstKind::Acquire(access), MirTy::Value(Type::Int));
        b.blocks[b.entry].terminator = Terminator::Goto(Edge::goto(b.entry));
        let xs = local(
            &mut b,
            Type::Array {
                elem: Box::new(Type::Int),
                len: Box::new(Type::const_integer(1)),
            },
        );
        for index in [before, after] {
            b.places.push(Place {
                root: xs,
                ty: Type::Int,
                projections: Box::new([PlaceProjection::Index {
                    index,
                    proven_in_bounds: false,
                }]),
            });
        }
        let dom = Dominators::compute(&b);
        let f = Facts::collect(&program, &b, &dom);
        assert_eq!(f.source(before), before);
        assert_eq!(f.source(after), zero);
        prove(&program, &mut b, &f, &dom);
        assert_eq!(projection_flags(&b), [false, true]);
    }

    fn projection_flags(b: &DeviceBody) -> Vec<bool> {
        b.places
            .iter()
            .flat_map(|p| &p.projections)
            .filter_map(|part| match part {
                PlaceProjection::Index {
                    proven_in_bounds, ..
                } => Some(*proven_in_bounds),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn tile_row_preserves_the_element_array_dimension() {
        let mut p = CheckedProgram::default();
        let mut b = body();
        let array = Type::Array {
            elem: Box::new(Type::Int),
            len: Box::new(Type::const_integer(4)),
        };
        p.gpu.types.insert(
            StructId(0),
            (
                GpuType::Tile,
                vec![array, Type::const_integer(2), Type::const_integer(3)],
            ),
        );
        let root = local(&mut b, Type::Struct(StructId(0), vec![]));
        for indices in [[1, 2, 3], [2, 3, 4]] {
            let projections = indices.map(|n| PlaceProjection::Index {
                index: literal(&mut b, Type::Int, Int(n)),
                proven_in_bounds: false,
            });
            b.places.push(Place {
                root,
                ty: Type::Int,
                projections: Box::new(projections),
            });
        }
        let dom = Dominators::compute(&b);
        let facts = Facts::collect(&p, &b, &dom);
        prove(&p, &mut b, &facts, &dom);
        assert_eq!(
            projection_flags(&b),
            [true, true, true, false, false, false]
        );
    }

    #[test]
    fn range_proofs_require_both_bounds() {
        use crate::{checked, diag::SourceMap, hir, pkg, util::TempDir};
        let dir = TempDir::new(&std::env::temp_dir()).unwrap();
        let path = dir.path().join("main.vro");
        std::fs::write(
            &path,
            r#"fn main() {
            let xs = [1, 2, 3]
            for i in 0..3 { assert(xs[i] > 0) }
            for i in -1..3 { assert(xs[i] > 0) }
            for i in 0..4 { assert(xs[i] > 0) }
        }"#,
        )
        .unwrap();
        let graph = pkg::load(
            dir.path(),
            Some(&path),
            None,
            pkg::Target::host(),
            pkg::Mode::Compile,
        )
        .unwrap();
        let hir = hir::build(&graph, &mut SourceMap::default()).unwrap();
        let mut program = checked::check_package(&hir, &graph).unwrap();
        program.proven_indexes.clear();
        let before = lower::build_function(
            &program,
            &ConcreteTypeEnv::new(&program),
            program.entry.unwrap(),
        );
        // Semantic table allocation order is not execution order. Swap the
        // first cursor's store records without changing the instructions.
        let mut before = before;
        let b = &mut before.0;
        let dom = Dominators::compute(b);
        let facts = Facts::collect(&program, b, &dom);
        let stores = facts.stores.values().find(|s| s.len() == 2).unwrap();
        let ids = stores
            .iter()
            .map(|&(bb, i, _)| match b.blocks[bb].instructions[i].kind {
                InstKind::Store(s) => s,
                _ => unreachable!(),
            })
            .collect::<Vec<_>>();
        let (a, z) = (ids[0], ids[1]);
        let first = b.semantics.stores[a].clone();
        b.semantics.stores[a] = b.semantics.stores[z].clone();
        b.semantics.stores[z] = first;
        for i in b.blocks.iter_mut().flat_map(|bb| &mut bb.instructions) {
            if let InstKind::Store(s) = &mut i.kind {
                if *s == a {
                    *s = z;
                } else if *s == z {
                    *s = a;
                }
            }
        }
        let after = legalize_device_body(&program, &before).unwrap();
        assert_eq!(before.0.structure, after.0.structure);
        let flags = |body: &DeviceBody| {
            let mut flags = projection_flags(body);
            for i in body.blocks.iter().flat_map(|bb| &bb.instructions) {
                if let InstKind::LoadIndex {
                    proven_in_bounds, ..
                } = i.kind
                {
                    flags.push(proven_in_bounds);
                }
            }
            flags
        };
        assert_eq!(flags(&after.0), [true, false, false]);
        // Same constant and increment, but the init no longer dominates the
        // first test. A value-only inspection would still certify this range.
        let (pre, pos, _) = stores[0];
        let latch = stores[1].0;
        let init = before.0.blocks[pre].instructions.remove(pos);
        before.0.blocks[latch].instructions.insert(0, init);
        let unproven = legalize_device_body(&program, &before).unwrap();
        assert_eq!(flags(&unproven.0), [false; 3]);
    }

    #[test]
    fn proves_folded_indices_but_not_the_exclusive_end() {
        let mut b = body();
        let ty = Type::Array {
            elem: Box::new(Type::Int),
            len: Box::new(Type::const_integer(3)),
        };
        let root = b.locals.push(Local {
            name: "xs".into(),
            ty: ty.clone(),
            kind: LocalKind::Temp,
            mutable: true,
            borrowed: false,
            checked_local: None,
            origin: OriginId(0),
        });
        let base = b.places.push(Place {
            root,
            ty: ty.clone(),
            projections: Box::new([]),
        });
        let address = emit(&mut b, InstKind::AddressOf(base), MirTy::PlaceRef(ty));
        let one = literal(&mut b, Type::Int, Int(1));
        let index = emit(
            &mut b,
            InstKind::Binary(BinaryOp::Add, one, one),
            MirTy::Value(Type::Int),
        );
        let end = literal(&mut b, Type::Int, Int(3));
        for index in [index, end] {
            emit(
                &mut b,
                InstKind::LoadIndex {
                    base,
                    index,
                    proven_in_bounds: false,
                },
                MirTy::Value(Type::Int),
            );
            let id = b.next_inst_id();
            b.blocks[b.entry].instructions.push(Inst {
                id,
                result: None,
                kind: InstKind::StoreIndex {
                    base: address,
                    index,
                    value: one,
                    proven_in_bounds: false,
                },
                origin: OriginId(0),
            });
            b.places.push(Place {
                root,
                ty: Type::Int,
                projections: Box::new([PlaceProjection::Index {
                    index,
                    proven_in_bounds: false,
                }]),
            });
        }
        let after = legalize_device_body(&CheckedProgram::default(), &StructuredBody(b))
            .unwrap()
            .0;
        let flags = after.blocks[after.entry]
            .instructions
            .iter()
            .filter_map(|i| match i.kind {
                InstKind::LoadIndex {
                    proven_in_bounds, ..
                }
                | InstKind::StoreIndex {
                    proven_in_bounds, ..
                } => Some(proven_in_bounds),
                _ => None,
            })
            .collect::<Vec<_>>();
        assert_eq!(flags, [true, true, false, false]);
        for (p, expected) in after.places.iter().skip(1).zip([true, false]) {
            assert!(
                matches!(p.projections[0],PlaceProjection::Index{proven_in_bounds,..} if proven_in_bounds==expected)
            );
        }
    }
}
