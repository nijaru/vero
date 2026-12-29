#[allow(dead_code)]
mod stage1;
use vero::checked::{self, CheckedProgram, Type};
use vero::mir::{
    lower::build_generic_module,
    verify::{Verify, VerifyContext},
    *,
};

fn verify(program: &CheckedProgram) -> MirModule<Type, Generic> {
    let m = build_generic_module(program);
    let env = GenericTypeEnv::new(program);
    for b in m.functions.values().chain(m.tests.values()) {
        if let Err(errors) = b.verify(&VerifyContext::structured(&env)) {
            panic!(
                "{:?}: {errors:?}\n{}",
                b.0.owner,
                fmt::dump_body(&b.0, &env)
            );
        }
    }
    m
}
fn module(src: &str) -> MirModule<Type, Generic> {
    verify(&stage1::check(src).0)
}
fn body<'a>(m: &'a MirModule<Type, Generic>, name: &str) -> &'a Body<Type, Generic> {
    &m.functions
        .values()
        .find(|b| matches!(&b.0.owner,BodyOwner::Function{name:n,..} if n==name))
        .unwrap()
        .0
}

#[test]
fn specialization_uses_supplied_mir_and_replicates_accessor_plans() {
    let (mut program, _) = stage1::check(
        r#"
struct Cell { n: int }
impl Cell { accessor value(mut self) -> mut int { yield mut self.n } }
fn bump[const N: int](mut c: Cell) {
    comptime for i in 0..N {
        comptime for j in i..N {
            comptime if i == j { continue }
            if let mut v = c.value() { v += j }
        }
    }
}
fn main() { var c = Cell { n: 0 }; bump.[3](mut c); assert(c.n == 5) }
"#,
    );
    let generic = verify(&program);
    for f in &mut program.functions {
        f.locals.clear();
        f.body.statements.clear();
        f.body.tail = None;
        f.body.exit = None;
    }
    let native = vero::lower::specialize_from_generic(&program, &generic, false).unwrap();
    let b = &native
        .mir
        .functions
        .values()
        .find(|b| b.0.stable_key.owner_name == "bump")
        .unwrap()
        .0;
    assert_eq!(b.semantics.opens.len(), 3);
    assert_eq!(b.semantics.resumes.len(), 3);
    assert!(b.semantics.comptime_loops.is_empty() && b.semantics.comptime_branches.is_empty());
    for open in b.semantics.opens.iter() {
        assert_eq!(native.checked.functions[open.accessor.0].name, "value");
    }
    assert!(
        native
            .checked
            .functions
            .iter()
            .all(|f| f.locals.is_empty() && f.body.statements.is_empty() && f.body.tail.is_none())
    );
}

#[test]
fn portable_instance_has_two_execution_domains_and_one_body() {
    let (program, _) = stage1::check(
        r#"import std.gpu
import std.compute.{DeviceMutSpan}
portable fn adjust(x: f32) -> f32 { return x * x }
portable fn only_device(x: f32) -> f32 { return adjust(x) }
kernel[gpu] fn apply(grid: gpu.Grid[1, 1], mut xs: DeviceMutSpan[f32]) {
    for mut x in grid.partition(mut xs) { x = only_device(x) }
}
fn main() -> ! gpu.Error {
    assert(adjust(3.0) == 9.0)
    let d = gpu.open()?
    var data = d.upload.[f32]([3.0])?
    var xs = mut data.span()
    d.submit(apply, gpu.linear(1), mut xs)?.wait()?
}"#,
    );
    let native = vero::lower::specialize(&program).unwrap();
    let m = &native.mir;
    let find = |name: &str| {
        let mut ids = m
            .functions
            .keys()
            .filter(|id| native.checked.functions[id.0].name == name);
        let id = *ids.next().unwrap();
        assert!(ids.next().is_none());
        id
    };
    let shared = find("adjust");
    let kernel = find("apply");
    assert!(m.host_functions.contains(&shared) && m.device_functions.contains(&shared));
    for id in [kernel, find("only_device")] {
        assert!(m.device_functions.contains(&id) && !m.host_functions.contains(&id));
    }
    assert!(
        m.host_functions.contains(&find("main")) && !m.device_functions.contains(&find("main"))
    );
    let body = &m.functions[&shared];
    let _host = host_legalize(body.clone());
    device::legalize_device_body(&native.checked, body).unwrap();
    assert!(matches!(body.0.structure, Structure::Structured(_)));
}

#[test]
fn symbolic_control_and_packs() {
    let m = module(
        r#"
trait Convert { type Output; fn convert(self) -> Self.Output }
fn convert_one[T: Convert](x: T) -> T.Output { return x.convert() }
fn keep[T](take x:T) -> T { return comptime if T implements Copy { x } else { x } }
fn sum[const N: int]() -> int {
    let a = [2; N]
    var total = 0
    comptime for i in 0..N { comptime if i == 1 { continue }; total += a[i] }
    return total
}
fn visit[...T: Copy](xs: ...T) { comptime for x in xs { let y = x; let _ = y } }
fn forward[...T: Copy](xs: ...T) { visit(...xs) }
fn main() { comptime if target.space == .Host { forward(1, true) } }
test "sum" { assert(sum.[3]() == 4) }
"#,
    );
    assert_eq!(m.tests.len(), 1);
    assert!(matches!(
        body(&m, "convert_one").return_ty,
        Type::AssocProj { .. }
    ));
    assert!(matches!(
        body(&m, "keep").semantics.comptime_branches[ComptimeBranchId(0)].predicate,
        MirComptimePredicate::Capability(..)
    ));
    assert!(matches!(
        body(&m, "main").semantics.comptime_branches[ComptimeBranchId(0)].predicate,
        MirComptimePredicate::Target(_)
    ));
    let sum = body(&m, "sum");
    assert!(
        sum.blocks
            .iter()
            .flat_map(|b| &b.instructions)
            .any(|i| matches!(
                i.kind,
                InstKind::Aggregate(AggregateKind::Repeat(RepeatLen::Symbolic(_)), _)
            ))
    );
    assert!(matches!(
        sum.semantics.comptime_branches[ComptimeBranchId(0)].predicate,
        MirComptimePredicate::Scalar(_)
    ));
    assert!(matches!(
        sum.semantics.comptime_loops[ComptimeLoopId(0)],
        ComptimeLoopPlan::Range {
            mir_induction: Some(_),
            ..
        }
    ));
    assert!(
        matches!(body(&m,"visit").semantics.comptime_loops[ComptimeLoopId(0)],ComptimeLoopPlan::Pack{binding:Some(_),ref inner_locals,..} if !inner_locals.is_empty())
    );
    assert!(
        body(&m, "forward")
            .semantics
            .calls
            .iter()
            .any(|p| p.args.iter().any(|a| a.is_pack_spread))
    );
}

#[test]
fn generic_accessor() {
    let m = module(
        r#"
struct Cell[T, const N: int] { n: T, data: Array[int,N] }
impl[T, const N: int] Cell[T,N] {
    accessor always value(mut self) -> mut T {
        let tmp = [1; N]
        comptime if N > 0 { let _ = tmp[0] }
        yield mut self.n
    }
}
fn bump(mut c: Cell[int,3]) { with mut v = c.value() { v += 1 } }
fn main() { var c = Cell { n: 10, data: [0;3] }; bump(mut c) }
"#,
    );
    let b = body(&m, "bump");
    assert_eq!(b.semantics.opens.len(), 1);
    assert!(b.locals.iter().all(|l| !l.ty.has_generic()));
    assert!(
        b.blocks
            .iter()
            .flat_map(|b| &b.instructions)
            .any(|i| matches!(
                i.kind,
                InstKind::Aggregate(AggregateKind::Repeat(RepeatLen::Concrete(3)), _)
            ))
    );
    let MirComptimePredicate::Scalar(e) =
        &b.semantics.comptime_branches[ComptimeBranchId(0)].predicate
    else {
        unreachable!()
    };
    let checked::CheckedExprKind::Binary(_, left, _) = &e.0.kind else {
        unreachable!()
    };
    assert!(
        matches!(&left.kind,checked::CheckedExprKind::ConstValue(c) if c.kind==checked::ConstExprKind::Integer(3))
    );
}

#[test]
fn device_and_shared_code() {
    let m = module(
        r#"import std.gpu
import std.compute.{DeviceSpan, DeviceMutSpan}
import std.simd.{Simd, Mask}
portable fn keep[T: Transfer + Copy](x:T) -> T { return x }
pub kernel[gpu] fn fill_generic[T: Transfer + Copy](grid: gpu.Grid[1, 1], mut xs: DeviceMutSpan[T], value: T) {
    for mut x in grid.partition(mut xs) { x = keep(value) }
}
pub kernel[gpu] fn tile_copy[T: Transfer + Copy, const S: int](
    grid: gpu.Grid[S, S], src: DeviceSpan[T], mut dst: DeviceMutSpan[T], pad: T,
) requires grid.groups().0 == 1 and grid.groups().1 == 1 and S > 0 and dst.len() >= S * S {
    let block = grid.block()
    let tile = block.tabulate(|r, c| {
        let i = r * S + c
        return if i < src.len() { src[i] } else { pad }
    })
    let (x, y) = block.lane()
    let value = tile[y][x]
    block.sync()
    let i = y * S + x
    dst[i] = value
}
fn compare(a:Simd[i32,4],b:Simd[i32,4])->Mask[4] { return a == b }
fn main() { assert(keep(1u32)==1u32) }
"#,
    );
    let b = body(&m, "fill_generic");
    let BodyOwner::Function { id, .. } = b.owner else {
        unreachable!()
    };
    assert!(m.device_functions.contains(&id));
    assert!(!m.host_functions.contains(&id));
    let BodyOwner::Function { id: shared, .. } = body(&m, "keep").owner else {
        unreachable!()
    };
    for caller in [b, body(&m, "main")] {
        assert!(
            caller
                .semantics
                .calls
                .iter()
                .any(|p| matches!(p.target,MirCallTarget::Function{id,..} if id==shared))
        );
    }
    let Structure::Structured(tree) = &b.structure else {
        unreachable!()
    };
    assert!(tree.markers.values().any(|r| matches!(
        r,
        Region::Loop {
            bound: LoopBound::Partition,
            ..
        }
    )));
    let insts = || b.blocks.iter().flat_map(|b| &b.instructions);
    for op in [DeviceInst::GlobalLaneId, DeviceInst::TotalLanes] {
        assert!(insts().any(|i| i.kind == InstKind::Device(op.clone())));
    }
    assert!(insts().any(|i| matches!(
        i.kind,
        InstKind::StoreIndex {
            proven_in_bounds: true,
            ..
        }
    )));
    let tile = body(&m, "tile_copy");
    assert!(
        tile.blocks
            .iter()
            .flat_map(|b| &b.instructions)
            .any(|i| matches!(i.kind, InstKind::StoreIndex { .. }))
    );
    assert!(
        tile.places.iter().any(|p| matches!(
            &*p.projections,
            [PlaceProjection::Index { .. }, PlaceProjection::Index { .. }]
        )) || tile
            .blocks
            .iter()
            .flat_map(|b| &b.instructions)
            .filter(|i| matches!(i.kind, InstKind::LoadIndex { .. }))
            .count()
            >= 2
    );
    assert!(
        tile.blocks
            .iter()
            .flat_map(|b| &b.instructions)
            .any(|i| matches!(i.kind, InstKind::Device(DeviceInst::Barrier { .. })))
    );
}

#[test]
fn checked_indexed_heads() {
    use checked::{CheckedExprKind as Expr, CheckedLoopHead, CheckedPlace, CheckedStmt};
    // Surface array traversal uses a visitor. Exercise the direct checked For
    // representation independently, retaining the checked loop and binding IDs.
    let (mut p, _) = stage1::check(
        r#"import std.simd.{Simd, Mask}
fn indexed_array[const N: int](a: Array[int, N]) { for i in 0..4 {}; return }
fn indexed_vector(a: Simd[i32,4]) { for i in 0..4 {}; return }
fn indexed_mask(a: Mask[4]) { for i in 0..4 {}; return }
fn main() {}"#,
    );
    for f in p
        .functions
        .iter_mut()
        .filter(|f| f.name.starts_with("indexed_"))
    {
        let arg = &f.params[0];
        let elem = match &arg.ty {
            Type::Array { elem, .. } | Type::Simd(elem, _) => *elem.clone(),
            Type::Mask(_) => Type::Bool,
            _ => unreachable!(),
        };
        let CheckedStmt::Expression(loop_expr) = &mut f.body.statements[0] else {
            unreachable!()
        };
        let Expr::Loop(_, head, _, _) = &mut loop_expr.kind else {
            unreachable!()
        };
        let CheckedLoopHead::For(pattern, src) = head.as_mut() else {
            unreachable!()
        };
        let checked::CheckedPatternKind::Bind(id) = pattern.kind else {
            unreachable!()
        };
        f.locals[id.0].ty = elem.clone();
        pattern.ty = elem;
        src.ty = arg.ty.clone();
        src.kind = Expr::Place(CheckedPlace {
            root: arg.local,
            ty: arg.ty.clone(),
            span: src.span,
            projections: vec![],
        });
    }
    let m = verify(&p);
    for name in ["indexed_array", "indexed_vector", "indexed_mask"] {
        let b = body(&m, name);
        assert!(
            b.blocks
                .iter()
                .flat_map(|b| &b.instructions)
                .any(|i| matches!(
                    i.kind,
                    InstKind::LoadIndex {
                        proven_in_bounds: true,
                        ..
                    }
                ))
        );
    }
}

#[test]
fn ordinary_checked_callers() {
    verify(&stage1::callback().0);
    for src in [
        stage1::MAPPER,
        "trait Read { fn get(self) -> int }\nstruct Cell { x: int }\nimpl Read for Cell { fn get(self) -> int { return self.x } }\nfn read(x: dyn Read) -> int { return x.get() }\nfn main() { assert(read(Cell { x: 4 }) == 4) }",
        stage1::GPU_PROPAGATE,
        stage1::PORTABLE,
        "fn main() { let a = [1, 2]; var sum = 0; for x in a { sum += x }; assert(sum==3) }",
    ] {
        module(src);
    }
}

#[test]
fn reject_unspecialized_plans() {
    let (p, _) = stage1::check("fn main() { let a = [2; 3]; assert(a[0]==2) }");
    let env = GenericTypeEnv::new(&p);
    let ctx = VerifyContext::structured(&env);
    let good: StructuredBody<Type, Specialized> = lower::build_function(&p, &env, p.entry.unwrap());
    good.verify(&ctx).unwrap();
    let reject = |bad: StructuredBody<Type, Specialized>| {
        assert!(
            bad.verify(&ctx)
                .unwrap_err()
                .iter()
                .any(|e| e.message.contains("specialized MIR"))
        )
    };
    let mut bad = good.clone();
    bad.0.blocks[bad.0.entry].terminator = Terminator::ComptimeBranch(ComptimeBranchId(0));
    reject(bad);
    let mut bad = good.clone();
    bad.0.semantics.constants[ConstantId(0)].value = MirConstantValue::ConstParam(0);
    reject(bad);
    let mut bad = good.clone();
    let i = bad
        .0
        .blocks
        .iter_mut()
        .flat_map(|b| &mut b.instructions)
        .find(|i| matches!(i.kind, InstKind::Aggregate(AggregateKind::Repeat(_), _)))
        .unwrap();
    let InstKind::Aggregate(k, _) = &mut i.kind else {
        unreachable!()
    };
    *k = AggregateKind::Repeat(RepeatLen::Symbolic(Box::new(Type::Param(0))));
    reject(bad);
    let mut bad = good.clone();
    bad.0.semantics.calls[CallId(0)].args[0].is_pack_spread = true;
    reject(bad);
    let mut bad = good;
    bad.0.semantics.calls[CallId(0)].target =
        MirCallTarget::Erase(ErasureKind::Concrete(Box::new(checked::DynTrait {
            primary: checked::TraitRef {
                trait_id: checked::TraitId(0),
                args: vec![],
            },
            bindings: vec![],
            send: false,
            share: false,
        })));
    reject(bad);
}
