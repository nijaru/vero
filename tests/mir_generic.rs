#[allow(dead_code)]
mod stage1;
use vero::checked::{self, CheckedProgram, Type};
use vero::mir::{
    verify::{Verify, VerifyContext},
    *,
};

fn verify(program: &CheckedProgram) -> MirModule<Type, Generic> {
    let m = program.mir.clone();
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
    // Standard methods (e.g. Command.run) can share a fixture function's name.
    let module = &m.functions[&m.entry.expect("fixture entry")]
        .0
        .stable_key
        .module_path;
    let mut matches = m
        .functions
        .values()
        .map(|b| &b.0)
        .filter(|b| &b.stable_key.module_path == module && b.stable_key.owner_name == name);
    let body = matches
        .next()
        .unwrap_or_else(|| panic!("missing fixture function {name}"));
    assert!(
        matches.next().is_none(),
        "ambiguous fixture function {name}"
    );
    body
}

#[test]
fn ownership_uses_acquired_snapshots_and_stops_at_specialization() {
    let (program, _) = stage1::check(
        r#"
fn exchange(mut dst: view [int] <= next, next: [int]) -> view [int] from dst {
    return replace(mut dst, next)
}
fn main() {
    var a = [1]
    var b = [2]
    var slot = a[..]
    let old = exchange(mut slot, b[..])
    let read = || old[0]
    assert(read() == 1)
    assert(slot[0] == 2)
}
test "borrow" { var a = [1]; var v = a[..]; let old = exchange(mut v, a[..]); assert(old[0] == 1) }
"#,
    );
    let m = verify(&program);
    assert_eq!(m.tests.len(), 1);
    assert!(m.tests[&0].0.semantics.ownership.is_some());
    let exchange = body(&m, "exchange");
    let facts = exchange.semantics.ownership.as_ref().unwrap();
    let (&site, store) = facts
        .stores
        .iter()
        .find(|(_, s)| s.replaced.is_some())
        .unwrap();
    let inst = exchange
        .blocks
        .iter()
        .flat_map(|b| &b.instructions)
        .find(|i| i.id == site)
        .unwrap();
    assert_eq!(store.replaced, inst.result);
    assert!(store.requires_live);
    let main = body(&m, "main");
    let facts = main.semantics.ownership.as_ref().unwrap();
    let (&id, op) = facts
        .calls
        .iter()
        .find(|(_, op)| !op.writebacks.is_empty() && !op.result_transfers.is_empty())
        .unwrap();
    let args = &main.semantics.calls[id].args;
    assert_eq!(op.writebacks[0].argument, args[0].value);
    assert_eq!(
        op.writebacks[0].incoming[0].source,
        semantics::Source::Value(args[1].value)
    );
    assert!(facts.inspected.contains_key(&args[0].value));
    assert!(!facts.environments.is_empty());
    let native = vero::lower::specialize(&program).unwrap();
    assert!(
        native
            .mir
            .functions
            .values()
            .all(|b| b.0.semantics.ownership.is_none())
    );
}

#[test]
fn inspection_joins_origins_and_loans_at_a_block_parameter() {
    let (program, _) = stage1::check(
        r#"
fn choose(flag: bool, a: [int], b: [int]) -> int {
    let selected = if flag { a } else { b }
    return selected[0]
}
fn main() {}
"#,
    );
    let b = body(&program.mir, "choose");
    let facts = b.semantics.ownership.as_ref().unwrap();
    let span = b
        .blocks
        .iter()
        .flat_map(|block| &block.params)
        .flat_map(|v| facts.inspected.get(v).into_iter().flatten())
        .map(|id| &facts.templates[id])
        .find(|e| matches!(e.ty, Type::Span(_)))
        .unwrap()
        .span;
    let inspected = program
        .inspected_exprs
        .iter()
        .find(|e| e.span == span)
        .unwrap();
    assert_eq!(
        inspected.origins,
        [checked::Origin::Param(1), checked::Origin::Param(2)].into()
    );
    assert_eq!(inspected.loans.len(), 2);
}

#[test]
fn ownership_marks_only_the_store_that_restores_a_hole() {
    let (program, _) = stage1::check(
        r#"
struct Pair { left: Text, right: Text }
fn restore(take input: Pair, flag: bool) {
    var pair = take input
    if flag { drop(take pair.left) }
    pair.left = text("restored") catch _ => trap()
    pair.left = text("replaced") catch _ => trap()
}
fn main() {}
"#,
    );
    let module = verify(&program);
    let b = body(&module, "restore");
    let facts = b.semantics.ownership.as_ref().unwrap();
    let stores: Vec<_> = b
        .blocks
        .iter()
        .flat_map(|block| &block.instructions)
        .filter(|inst| facts.stores.contains_key(&inst.id))
        .map(|inst| {
            let InstKind::Store(id) = inst.kind else {
                panic!("expected a field store")
            };
            b.semantics.stores[id].partial_init
        })
        .collect();
    assert_eq!(stores, [true, false]);
}

#[test]
fn ownership_acquisitions_and_release_sites() {
    let m = module(
        r#"
fn finish(f: own once () -> int) -> int { return f() }
fn read_first_step(mut scan: dyn Cursor[view [u8]]) -> int {
    for bytes in mut scan { return bytes.len() }
    return 0
}
fn main() {
    var a = [1,2]
    var xs = mut a[..]
    var (left,right) = mut xs.split_at(1)
    left[0] += right[0]
    var map = Map.[int, Str].new()
    with mut v = map.entry_or_insert(1, "old") { v = "new" } catch _ => trap()
}
"#,
    );
    let finish = body(&m, "finish");
    let facts = finish.semantics.ownership.as_ref().unwrap();
    let (value, access) = finish
        .blocks
        .iter()
        .flat_map(|b| &b.instructions)
        .find_map(|i| match i.kind {
            InstKind::Acquire(id) => Some((i.result.unwrap(), id)),
            _ => None,
        })
        .unwrap();
    // A stale physical Copy would drop the consumed environment twice.
    assert_eq!(
        finish.semantics.accesses[access].acquisition,
        checked::Acquisition::Move
    );
    assert_eq!(
        facts.accesses[&value].accesses[0].acquisition,
        checked::Acquisition::Move
    );
    let first = body(&m, "read_first_step");
    assert!(
        first
            .blocks
            .iter()
            .flat_map(|b| &b.instructions)
            .any(|i| matches!(i.kind, InstKind::Effect(ObligationOp::EndStep { .. })))
    );
    let main = body(&m, "main");
    let facts = main.semantics.ownership.as_ref().unwrap();
    assert!(
        facts
            .calls
            .values()
            .any(|op| matches!(op.split, Some((_, Some(1)))))
    );
    assert!(facts.projections.values().any(|op| {
        op.release_writebacks
            .iter()
            .any(|w| matches!(w.incoming[0].source, semantics::Source::Local(_)))
    }));
    assert!(main.blocks.iter().flat_map(|b| &b.instructions).any(|i|matches!(&i.kind,InstKind::Effect(ObligationOp::LiveUses(values)) if values.iter().any(|v|facts.accesses.contains_key(v)))));
}

#[test]
fn checked_contracts_survive_independent_generic_lowering() {
    let (p, _) = stage1::check(
        r#"
trait Feed { fn next(mut self) -> Option[Result[Str, Str]] from self }
view struct Words { slot: Text, route: Str, key: Str }
impl Feed for Words {
    fn next(mut self) -> Option[Result[Str, Str]] from self {
        if self.key == "" { return Some(Ok(self.slot.str())) }
        return Some(Err(self.route))
    }
}
fn words(route: Str, key: Str) -> Words from (value route, value key)
    lends(next.Some.Err from value route) {
    return Words { slot: text("inline") catch _ => trap(), key, route }
}
fn consume(take q: Words lends(next.Some.Err from value q)) {}
struct Ledger { amount: int, limit: int, region data { amount } region policy { limit } }
impl Ledger {
    fn charge(mut(data) read(policy) self) { self.amount += self.limit }
}
fn run[const N: int](mut ledger: Ledger) -> void ! SpawnError {
    comptime for i in 0..N { ledger.charge() }
    scope s { s.spawn(|| { defer ledger.charge() })?; }
}
fn main() { consume(words("r", "k")) }
"#,
    );
    // No ownership checker runs when rebuilding from the resolved functions.
    for m in [&p.mir, &lower::build_generic_module(&p)] {
        let facts = |name| body(m, name).semantics.ownership.as_deref().unwrap();
        let record = facts("words")
            .flows
            .values()
            .find_map(|f| f.record.as_ref())
            .unwrap();
        assert_eq!(record.1.len(), 3);
        assert!(record.1[&2].start < record.1[&1].start);
        let main = facts("main");
        assert!(
            main.calls
                .values()
                .any(|op| !op.result_transfers.is_empty() && !op.carriers.is_empty())
        );
        let requirement = main
            .calls
            .values()
            .flat_map(|op| &op.requirements)
            .next()
            .unwrap();
        assert_eq!(
            requirement.allowed[0].source,
            semantics::Source::Value(requirement.argument)
        );
        let run = facts("run");
        assert!(
            run.accesses.values().any(|g| g.accesses.len() == 2
                && g.accesses.iter().all(|a| a.loan && !a.path.is_empty()))
        );
        assert!(run.environments.values().any(|env| env.dependent));
        assert_eq!(run.spawns.len(), 1);
        assert!(
            run.spawns
                .values()
                .next()
                .unwrap()
                .external_backing
                .is_none()
        );
        assert!(
            body(m, "run")
                .blocks
                .iter()
                .flat_map(|b| &b.instructions)
                .any(|i| matches!(
                    i.kind,
                    InstKind::Effect(ObligationOp::IterationInvariant { .. })
                ))
        );
        let closure = m
            .functions
            .values()
            .find(|b| {
                matches!(
                    &b.0.owner,
                    BodyOwner::Function { name, .. }
                        if name.starts_with("closure@") || name.contains("::closure@")
                ) && !b.0.semantics.provenance.defers.is_empty()
            })
            .unwrap();
        let f = closure.0.semantics.ownership.as_ref().unwrap();
        let receiver = f.accesses.values().find(|g| g.accesses.len() == 2).unwrap();
        assert_ne!(closure.0.locals[receiver.root].ty, Type::Void);
        assert!(f.templates.contains_key(&receiver.expr));
    }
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
    let caller = body(&generic, "bump");
    let ops = caller
        .blocks
        .iter()
        .flat_map(|b| &b.instructions)
        .map(|i| &i.kind);
    assert_eq!(
        ops.clone()
            .filter(|k| matches!(k, InstKind::Effect(ObligationOp::IterationInvariant { .. })))
            .count(),
        2
    );
    assert!(ops.clone().any(|k| matches!(
        k,
        InstKind::Effect(ObligationOp::BindProjection {
            activation: OpenId(0),
            ..
        })
    )));
    let open = &caller.semantics.opens[OpenId(0)];
    let OpenTarget::Call { hit, finish, .. } = &open.target else {
        panic!()
    };
    assert_eq!(
        Terminator::OpenAccessor(OpenId(0)).successors(&caller.semantics),
        [hit.target, finish.target]
    );
    assert!(caller.semantics.yields.is_empty());
    for f in &mut program.functions {
        f.locals.clear();
        f.body.statements.clear();
        f.body.tail = None;
        f.body.exit = None;
    }
    let native = vero::lower::specialize(&program).unwrap();
    let b = &native
        .mir
        .functions
        .values()
        .find(|b| b.0.stable_key.owner_name == "bump")
        .unwrap()
        .0;
    assert!(
        !b.blocks
            .iter()
            .flat_map(|b| &b.instructions)
            .any(|i| matches!(
                i.kind,
                InstKind::Effect(
                    ObligationOp::BindProjection { .. }
                        | ObligationOp::StorageDead { .. }
                        | ObligationOp::IterationInvariant { .. }
                        | ObligationOp::LiveUses(_)
                )
            ))
    );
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
fn strict_f32_tracks_comparison_operands_not_bit_transport() {
    let (program, _) = stage1::check(
        r#"import std.simd.{Simd, Mask}
fn compare(a: Simd[f32, 4], b: Simd[f32, 4]) -> Mask[4] { return a < b }
fn bits(x: u32) -> u32 { return f32.from_bits(x).to_bits() }
fn main() { let v = Simd.[f32, 4].splat(1.0); let _ = compare(v, v); let _ = bits(1) }
"#,
    );
    let native = vero::lower::specialize(&program).unwrap();
    for (name, strict) in [("compare", true), ("bits", false)] {
        assert_eq!(body(&program.mir, name).strict_f32(), strict);
        let (_, instance) = native
            .mir
            .functions
            .iter()
            .find(|(id, _)| native.checked.functions[id.0].name == name)
            .unwrap();
        assert_eq!(instance.0.strict_f32(), strict);
    }
}

#[test]
fn portable_instance_has_two_execution_domains_and_one_body() {
    let (program, _) = stage1::check(
        r#"import std.gpu
import std.compute.{DeviceMutSpan}
portable fn adjust[T: Real](x: T) -> T { return -(x - x * x) / x }
portable fn only_device(x: f32) -> f32 { return adjust(x) }
kernel[gpu] fn apply(grid: gpu.Grid[1, 1], mut xs: DeviceMutSpan[f32]) {
    for mut x in grid.partition(mut xs) { x = only_device(x) }
}
fn main() -> ! gpu.Error {
    assert(adjust(3.0f32) == 2.0f32)
    let d = gpu.open()?
    var data = d.upload.[f32]([3.0])?
    var xs = mut data.span()
    d.submit(apply, gpu.linear(1), mut xs)?.wait()?
}"#,
    );
    let host = body(&program.mir, "main");
    let facts = host.semantics.ownership.as_ref().unwrap();
    let inputs = facts
        .calls
        .values()
        .find_map(|op| op.gpu_admit.as_ref())
        .unwrap();
    assert_eq!(inputs.len(), 1);
    assert!(facts.accesses[&inputs[0]].accesses[0].loan);
    assert!(facts.calls.values().any(|op| op.gpu_wait.is_some()));
    assert!(
        host.blocks
            .iter()
            .flat_map(|b| &b.instructions)
            .any(|i| matches!(i.kind, InstKind::Effect(ObligationOp::DrainGpu { .. })))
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
    let pack = body(&m, "visit");
    let facts = pack.semantics.ownership.as_ref().unwrap();
    assert!(pack.blocks.iter().flat_map(|b| &b.instructions).any(|i|matches!(
        i.kind, InstKind::Effect(ObligationOp::BindAlias { source, .. }) if facts.snapshots.contains(&source)
    )));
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
fn lexical_drops_use_the_declaring_functions_copy_bounds() {
    let m = module(
        r#"
struct Cell[T] { n: T }
impl[T: Copy] Cell[T] {
    accessor always value(mut self) -> mut T {
        let saved = self.n
        yield mut self.n
    }
}
fn visit[U](mut c: Cell[int], take x: U) {
    with mut v = c.value() { v += 1 }
    let owner = take x
}
fn bounded[T: Copy](take x: T) { let saved = x }
fn main() {}
"#,
    );
    let drops = |name| {
        let b = body(&m, name);
        b.blocks
            .iter()
            .flat_map(|bb| &bb.instructions)
            .filter_map(|inst| match inst.kind {
                InstKind::Effect(ObligationOp::DropLocal { local }) => {
                    Some(b.locals[local].name.as_str())
                }
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    assert!(drops("bounded").is_empty());
    let mut actual = drops("visit");
    actual.sort_unstable();
    assert_eq!(actual, ["owner", "x"]);
}

#[test]
fn deferred_gpu_drains_keep_the_return_and_accessor_receipts() {
    let (p, _) = stage1::check(include_str!("fixtures/deferred_gpu.vro"));
    let m = verify(&p);
    let b = body(&m, "visit");
    let mut specs = std::collections::BTreeSet::new();
    for inst in b.blocks.iter().flat_map(|bb| &bb.instructions) {
        if let InstKind::Effect(ObligationOp::DrainGpu { slot, pending }) = inst.kind {
            let MirTy::PendingExit(spec) = b.values[pending.unwrap()].ty else {
                panic!()
            };
            assert!(
                b.semantics.pending_specs[spec]
                    .allowed_gpu_slots
                    .contains(&slot)
            );
            specs.insert(spec);
        }
    }
    assert_eq!(specs.len(), 2);
    assert!(specs.contains(&b.semantics.opens[OpenId(0)].pending_spec));
    let native = vero::lower::specialize_from_generic(&p, &m, false).unwrap();
    let env = ConcreteTypeEnv::new(&native.checked);
    for b in native.mir.functions.values() {
        b.verify(&VerifyContext::structured(&env)).unwrap();
    }
}

#[test]
fn caller_only_gpu_receipt_excludes_local_loop_exits() {
    let m = module(
        r#"import std.gpu
struct Cell { n: int }
impl Cell { accessor always value(mut self) -> mut int { yield mut self.n } }
fn visit(mut c: Cell) {
    with mut v = c.value() {
        for i in 0..2 { if i == 0 { continue }; break }
        var host = [0u32; 2]
        let d = gpu.open() catch _ => trap()
        let src = d.upload.[u32]([4u32, 9]) catch _ => trap()
        let copy = d.download_async(src.span(), mut host) catch _ => trap()
        drop(take copy)
        v += 1
        return
    }
}
fn main() {}
"#,
    );
    let b = body(&m, "visit");
    let spec = &b.semantics.pending_specs[b.semantics.opens[OpenId(0)].pending_spec];
    assert!(spec.is_singleton());
    assert_eq!(
        spec.routes[0].route,
        PendingRoute::Exit(checked::Exit::Return)
    );
    assert_eq!(spec.allowed_gpu_slots.len(), 1);
    let slots = b
        .blocks
        .iter()
        .flat_map(|bb| &bb.instructions)
        .filter_map(|i| match i.kind {
            InstKind::Effect(ObligationOp::InitGpuScope { slot }) => Some(slot),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(
        slots,
        spec.allowed_gpu_slots.iter().copied().collect::<Vec<_>>()
    );
}

#[test]
fn generic_accessor() {
    let (p, _) = stage1::check(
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
    let m = verify(&p);
    let b = body(&m, "bump");
    assert_eq!(b.semantics.opens.len(), 1);
    assert!(b.locals.iter().all(|l| !l.ty.has_generic()));
    let open = &b.semantics.opens[OpenId(0)];
    let OpenTarget::Call {
        receiver,
        hit,
        finish,
        ..
    } = &open.target
    else {
        panic!()
    };
    assert!(matches!(b.values[*receiver].ty, MirTy::PlaceRef(_)));
    assert_eq!(
        Terminator::OpenAccessor(OpenId(0)).successors(&b.semantics),
        [hit.target]
    );
    let [address] = b.blocks[hit.target].params.as_slice() else {
        panic!()
    };
    assert_eq!(b.values[*address].ty, MirTy::PlaceRef(Type::Int));
    assert!(b.semantics.comptime_branches.is_empty());
    assert!(b.semantics.yields.is_empty());
    let resume = &b.semantics.resumes[ResumeId(0)];
    assert!(resume.site_tag.is_none());
    assert_eq!(resume.targets[0].edge.target, finish.target);
    assert!(matches!(
        b.blocks[finish.target].terminator,
        Terminator::DispatchPending(_)
    ));
    let provider = &m.functions[&open.accessor].0;
    assert_eq!(provider.semantics.comptime_branches.len(), 1);
    assert!(
        provider
            .blocks
            .iter()
            .flat_map(|b| &b.instructions)
            .any(|i| matches!(
                i.kind,
                InstKind::Aggregate(AggregateKind::Repeat(RepeatLen::Symbolic(_)), _)
            ))
    );
    assert!(
        provider
            .blocks
            .iter()
            .any(|b| matches!(b.terminator, Terminator::Yield { .. }))
    );
    assert!(
        provider
            .blocks
            .iter()
            .any(|b| matches!(b.terminator, Terminator::Complete { .. }))
    );
    let env = GenericTypeEnv::new(&p);
    let dump = fmt::format_body(b, &env);
    assert!(dump.contains("receiver=v") && dump.contains("-> hit bb"));
    assert!(!dump.contains("site#"));
    assert!(fmt::format_body(provider, &env).contains("-> resume bb"));
    let mut bad = b.clone();
    bad.semantics.resumes[ResumeId(0)].targets[0].edge.target = hit.target;
    assert!(bad.verify(&VerifyContext::structured(&env)).is_err());
    let native = vero::lower::specialize(&p).unwrap();
    let bump = &native
        .mir
        .functions
        .values()
        .find(|b| b.0.stable_key.owner_name == "bump")
        .unwrap()
        .0;
    assert!(
        bump.blocks
            .iter()
            .flat_map(|b| &b.instructions)
            .any(|i| matches!(
                i.kind,
                InstKind::Aggregate(AggregateKind::Repeat(RepeatLen::Concrete(3)), _)
            ))
    );
    assert!(
        fmt::format_module(&native.mir, &ConcreteTypeEnv::new(&native.checked))
            .contains("accessor_yield open#")
    );
}

#[test]
fn nested_multi_site_selectors_dominate_resumes() {
    let (p, _) = stage1::check(include_str!("fixtures/nested_selectors.vro"));
    let native = vero::lower::specialize_from_generic(&p, &verify(&p), false).unwrap();
    let b = &native.mir.functions[&native.mir.entry.unwrap()];
    assert_eq!(
        b.0.semantics
            .opens
            .iter()
            .filter(|o| o.needs_site_tag())
            .count(),
        2
    );
    b.verify(&VerifyContext::structured(&ConcreteTypeEnv::new(
        &native.checked,
    )))
    .unwrap();
}

#[test]
fn nested_provider_return_erases_only_the_empty_payload() {
    let (p, _) = stage1::check(
        r#"
struct Cell { n: int }
impl Cell {
    accessor always value(mut self) -> mut int { yield mut self.n }
    accessor maybe(mut self) -> mut int { if self.n > 0 { yield mut self.n } }
}
struct Pair { a: Cell, b: Cell }
impl Pair {
    accessor always selected(mut self) -> mut int {
        if let mut a = self.a.maybe() {
            with mut b = self.b.value() { yield mut b; return }
        }
        yield mut self.b.n
    }
}
fn main() {
    var p = Pair { a: Cell { n: 1 }, b: Cell { n: 2 } }
    with mut x = p.selected() { x += 1 }
    assert(p.b.n == 3)
}
"#,
    );
    let generic = verify(&p);
    let nested = generic
        .functions
        .values()
        .find(|b| b.0.semantics.opens.len() == 2)
        .unwrap();
    assert_eq!(
        nested
            .0
            .semantics
            .ownership
            .as_ref()
            .unwrap()
            .projections
            .len(),
        2
    );
    let mut binds = 0;
    let mut ends = 0;
    for inst in nested.0.blocks.iter().flat_map(|b| &b.instructions) {
        match inst.kind {
            InstKind::Effect(ObligationOp::BindProjection { .. }) => binds += 1,
            InstKind::Effect(ObligationOp::EndProjection { .. }) => ends += 1,
            _ => (),
        }
    }
    assert_eq!((binds, ends), (2, 2));
    let native = vero::lower::specialize(&p).unwrap();
    let b = &native.mir.functions[&native.mir.entry.unwrap()].0;
    assert_eq!(b.semantics.opens.len(), 3);
    for open in b.semantics.opens.iter() {
        if open.always {
            assert!(b.semantics.pending_specs[open.pending_spec].is_empty_singleton());
        }
    }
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
        let Expr::Loop(_, head, _) = &mut loop_expr.kind else {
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
    p.mir = lower::build_generic_module(&p);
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
        stage1::SINGLETON,
        stage1::FALLBACK,
        stage1::ELSE_ONLY_FALLBACK,
        &stage1::nested(),
        "trait Read { fn get(self) -> int }\nstruct Cell { x: int }\nimpl Read for Cell { fn get(self) -> int { return self.x } }\nfn read(x: dyn Read) -> int { return x.get() }\nfn main() { assert(read(Cell { x: 4 }) == 4) }",
        "fn main() { var map = Map.[int, int].new(); with mut v = map.entry_or_insert(1, 2) { v += 1 } catch _ => trap() }",
        stage1::GPU_PROPAGATE,
        stage1::PORTABLE,
        "fn main() { let a = [1, 2]; var sum = 0; for x in a { sum += x }; assert(sum==3) }",
    ] {
        module(src);
    }
}

#[test]
fn scoped_closure_argument() {
    let (p, _) = stage1::check(
        "fn apply(f: (int) -> int) -> int { return f(1) }\nfn main() { assert(apply(|x| x + 1) == 2) }",
    );
    let mut m = verify(&p);
    let b = m.functions.get_mut(&p.entry.unwrap()).unwrap();
    let arg = b.0.semantics.calls[CallId(0)].args[0].value;
    let MirTy::PlaceRef(Type::Closure(shape)) = &mut b.0.values[arg].ty else {
        panic!("{:?}", b.0.values[arg])
    };
    shape
        .signature
        .effects
        .from
        .push(checked::DependencySource::broad(0));
    let env = GenericTypeEnv::new(&p);
    let errors = b.verify(&VerifyContext::structured(&env)).unwrap_err();
    assert!(
        errors.iter().any(|e| e.message.contains("Call")),
        "{errors:?}"
    );
}

#[test]
fn pointer_as_callable_argument() {
    module(
        "fn apply(f: (int) -> int) -> int { return f(1) }
fn via_pointer(f: fn(int) -> int) -> int { return apply(f) }
fn inc(x: int) -> int { return x + 1 }
fn main() { assert(via_pointer(inc) == 2) }",
    );
}

#[test]
fn shared_pending_cleanup_across_expansion() {
    let (p, _) = stage1::check(
        r#"fn run(stop: int) -> int {
    defer { print("done") catch _ => trap() }
    comptime if false { return 9 }
    comptime for i in 0..2 {
        if i == stop { return i }
    }
    return -1
}
fn main() { assert(run(1) == 1) }"#,
    );
    let native = vero::lower::specialize_from_generic(&p, &verify(&p), false).unwrap();
    let env = ConcreteTypeEnv::new(&native.checked);
    for b in native.mir.functions.values() {
        b.verify(&VerifyContext::structured(&env)).unwrap();
    }
}

#[test]
fn diverging_caller_does_not_activate_provider_cleanup() {
    let src = r#"struct Cell { x: int }
impl Cell {
    accessor always value(mut self) -> mut int {
        defer { comptime for i in 0..16385 { self.x += i } }
        yield mut self.x
    }
}
fn main() {
    var c = Cell { x: 1 }
    with mut v = c.value() { trap() }
}"#;
    let (p, _) = stage1::check(src);
    let native = vero::lower::specialize_from_generic(&p, &verify(&p), false).unwrap();
    assert!(
        native
            .mir
            .functions
            .values()
            .all(|b| b.0.semantics.resumes.is_empty())
    );
    let (p, _) = stage1::check(&src.replace("trap()", "v += 1"));
    let err = vero::lower::specialize_from_generic(&p, &verify(&p), false)
        .err()
        .unwrap();
    assert_eq!(err.code, "V0610");
}

#[test]
fn symbolic_exact_conversion_is_checked_after_substitution() {
    let src = r#"fn flag[const B: bool]() -> bool { return B }
fn positive[const N: int]() -> bool {
    return flag.[const N.exact.[f32]().or_trap() > 0.0]()
}
fn main() { assert(positive.[16777217]()) }"#;
    let p = stage1::check(src).0;
    let err = vero::lower::specialize(&p).err().unwrap();
    assert_eq!(err.code, "V1010");
    assert!(
        err.message.contains("constant conversion is not exact"),
        "{err:?}"
    );
    for valid in [
        src.replace("16777217", "16777216"),
        src.replace("exact.[f32]().or_trap()", "round_to.[f32]()"),
    ] {
        vero::lower::specialize(&stage1::check(&valid).0).unwrap();
    }
}

#[test]
fn symbolic_repeat_error_only_on_selected_path() {
    let src = "fn size[const N: int]() -> int { let items = [0; N - 2]; return items.len() }\nfn main() { let _ = size.[1]() }";
    let p = stage1::check(src).0;
    let err = vero::lower::specialize(&p).err().unwrap();
    assert_eq!(err.code, "V1010");
    assert!(
        err.primary.is_some() && err.message.contains("array length"),
        "{err:?}"
    );
    let p = stage1::check(&src.replace(
        "let items = [0; N - 2]; return items.len()",
        "comptime if false { let _ = [0; N - 2] }; return 1",
    ))
    .0;
    vero::lower::specialize(&p).unwrap();
}

#[test]
fn generic_fingerprint_ignores_comptime_locations() {
    let hash = |src: &str| {
        let p = stage1::check(src).0;
        let m = verify(&p);
        fmt::fingerprint(body(&m, "run"), &GenericTypeEnv::new(&p))
    };
    let src = "fn run[const N: int]() { comptime for i in 0..N { comptime if i + 1 == N { continue } } }\nfn main() {}";
    assert_eq!(
        hash(src),
        hash(&src.replace("comptime", "\n # shifted\n  comptime"))
    );
    assert_ne!(hash(src), hash(&src.replace("+ 1", "+ 2")));
}

#[test]
fn library_kernel_does_not_root_host_helpers() {
    let p = stage1::check(
        r#"import std.gpu
import std.compute.DeviceMutSpan
portable fn helper(x: i32) -> i32 { return x }
pub kernel[gpu] fn bump(grid: gpu.Grid[1, 1], mut xs: DeviceMutSpan[i32]) {
    for mut x in grid.partition(mut xs) { x = helper(x) }
}"#,
    )
    .0;
    let n = vero::lower::specialize_from_generic(&p, &verify(&p), true).unwrap();
    for name in ["helper", "bump"] {
        let id = n
            .mir
            .functions
            .keys()
            .find(|id| n.checked.functions[id.0].name == name)
            .unwrap();
        assert!(n.mir.device_functions.contains(id) && !n.mir.host_functions.contains(id));
    }
}

#[test]
fn specialized_f32_defaults_preserve_bits() {
    let p = stage1::check(r#"fn value[const N: int](x: f32 = if N == 1 { -0.0f32 } else { 1.5f32 }) -> f32 { return x }
fn run[const N: int]() -> f32 { return value.[N]() }
fn main() { let _ = run.[1](); let _ = run.[2]() }"#).0;
    let m = verify(&p);
    assert!(
        body(&m, "run")
            .semantics
            .constants
            .iter()
            .any(|c| matches!(c.value, MirConstantValue::ConstExpr(_)))
    );
    let n = vero::lower::specialize_from_generic(&p, &m, false).unwrap();
    for x in [-0.0f32, 1.5] {
        assert!(
            n.mir
                .functions
                .values()
                .flat_map(|b| b.0.semantics.constants.iter())
                .any(|c| c.ty == Type::F32
                    && c.value
                        == MirConstantValue::FloatBits {
                            bits: x.to_bits().into(),
                            is_f32: true
                        })
        );
    }
}

#[test]
fn scalar_and_vector_lane_updates_in_both_domains() {
    let p = stage1::check(r#"import std.simd.Simd
import std.gpu
import std.compute.DeviceMutSpan
portable fn replace_lane[const N: int](mut x: Simd[i32, N], i: Index[N], value: i32) -> Simd[i32, N] {
    x = x.replace(i, value)
    return x
}
# GPU helpers cannot take mutable scalar arguments. Exercise the same
# fusion on a local in shared code, and on mutable parameters on host.
portable fn local_lane[const N: int](v: Simd[i32, N], i: Index[N], value: i32) -> Simd[i32, N] {
    var x = v
    x = x.replace(i, value)
    return x
}
portable fn both(v: i32, i: Index[1], j: Index[4]) -> i32 {
    let a = local_lane.[1](v, i, 7)
    let b = local_lane.[4](Simd.[i32, 4].splat(v), j, 9)
    return if a == 7 { b.extract(j) } else { 0 }
}
pub kernel[gpu] fn bump(grid: gpu.Grid[1, 4]) {
    let block = grid.block()
    let (j, i) = block.lane()
    let _ = both(0, i, j)
}
fn main() {
    let i = Index.[1].new(0).or_trap()
    let j = Index.[4].new(2).or_trap()
    assert(both(0, i, j) == 9)
    var scalar = 0i32
    var wide = Simd.[i32, 4].splat(0)
    assert(replace_lane.[1](mut scalar, i, 7) == 7)
    assert(replace_lane.[4](mut wide, j, 9).extract(j) == 9)
}"#).0;
    let n = vero::lower::specialize_from_generic(&p, &verify(&p), true).unwrap();
    let mut widths = vec![];
    for (id, b) in &n.mir.functions {
        let name = n.checked.functions[id.0].name.as_str();
        if !matches!(name, "replace_lane" | "local_lane") {
            continue;
        }
        assert!(n.mir.host_functions.contains(id));
        assert_eq!(n.mir.device_functions.contains(id), name == "local_lane");
        b.verify(&VerifyContext::structured(&ConcreteTypeEnv::new(
            &n.checked,
        )))
        .unwrap();
        let wide = matches!(b.0.return_ty, Type::Simd(..));
        widths.push((name, wide));
        assert_eq!(
            wide,
            b.0.blocks
                .iter()
                .flat_map(|b| &b.instructions)
                .any(|i| matches!(i.kind, InstKind::StoreIndex { .. }))
        );
        assert_eq!(
            !wide,
            b.0.semantics
                .stores
                .iter()
                .any(|p| matches!(p.target, StoreTarget::Address(_)))
        );
    }
    widths.sort();
    assert_eq!(
        widths,
        [
            ("local_lane", false),
            ("local_lane", true),
            ("replace_lane", false),
            ("replace_lane", true)
        ]
    );
}

#[test]
fn reject_unspecialized_plans() {
    let (p, _) = stage1::check("fn main() { let a = [2; 3]; assert(a[0]==2) }");
    let env = ConcreteTypeEnv::new(&p);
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
    use checked::{BuiltinOp as B, FnId, ParamIntent, ReorderOp, SortKind};
    let target = |target| {
        let mut bad = good.clone();
        bad.0.semantics.calls[CallId(0)].target = target;
        reject(bad);
    };
    target(MirCallTarget::TraitMethod {
        trait_id: checked::TraitId(0),
        method_index: 0,
        receiver_ty: Type::Int,
        trait_args: Box::new([]),
        fn_args: Box::new([]),
    });
    target(MirCallTarget::Function {
        id: FnId(0),
        type_args: Box::new([Type::Int]),
    });
    target(MirCallTarget::Builtin(MirBuiltinOp::GpuSubmit {
        registrar: LocalId(0),
        kernel: FnId(0),
        types: vec![Type::Int],
    }));
    target(MirCallTarget::Builtin(MirBuiltinOp::MapEntryFactory {
        dispatch: None,
        direct: None,
    }));
    for op in [
        B::Raw(checked::RawOp::Offset(Type::Param(0))),
        B::Gpu(checked::GpuOp::Download),
        B::Gpu(checked::GpuOp::Submit(FnId(0))),
        B::DisplayScalar(None),
        B::WriteSink(None),
        B::Print {
            sink: None,
            write: Some(FnId(0)),
            renders: vec![],
        },
        B::Print {
            sink: Some(Type::Int),
            write: None,
            renders: vec![],
        },
        B::Traverse {
            intent: ParamIntent::Read,
            visit: None,
        },
        B::HashTableEqual(None),
        B::Set(checked::SetOp::Contains, None),
        B::Map(checked::MapOp::Contains, None),
        B::SequenceReorder(ReorderOp::Sort(SortKind::Stable, None)),
        B::SimdPreferredWidth(None),
    ] {
        target(MirCallTarget::Builtin(MirBuiltinOp::Checked(op)));
    }
    let mut bad = good.clone();
    bad.0.semantics.constants[ConstantId(0)].value = MirConstantValue::FunctionAddress {
        id: FnId(0),
        type_args: Box::new([Type::Int]),
    };
    reject(bad);
    let sig = checked::CallableSignature {
        abi: Default::default(),
        effects: Default::default(),
        owned: false,
        send: false,
        share: false,
        mode: checked::CallableMode::Serial,
        params: vec![],
        result: Type::Void,
    };
    let callable = Type::Callable(Box::new(sig.clone()));
    for ty in [
        Type::Param(0),
        Type::Opaque(checked::OpaqueId(0), vec![]),
        Type::const_integer(1),
        callable.clone(),
        Type::Closure(Box::new(checked::ClosureShape {
            function: FnId(0),
            named_captures: false,
            type_args: vec![],
            signature: sig.clone(),
            fields: vec![],
        })),
        Type::AssocProj {
            base: Box::new(Type::Int),
            trait_ref: checked::TraitRef {
                trait_id: checked::TraitId(0),
                args: vec![],
            },
            assoc: "Output".into(),
        },
    ] {
        let mut bad = good.clone();
        bad.0.return_ty = Type::Option(Box::new(ty));
        reject(bad);
    }
    for mutate in [
        (|b: &mut Body<Type, Specialized>| b.locals[LocalId(0)].ty = Type::Param(0))
            as fn(&mut Body<Type, Specialized>),
        |b| b.values[ValueId(0)].ty = MirTy::PlaceRef(Type::Param(0)),
        |b| b.places[PlaceId(0)].ty = Type::Param(0),
        |b| {
            b.places[PlaceId(0)].projections =
                Box::new([PlaceProjection::Column(0, Type::Param(0))])
        },
        |b| b.semantics.constants[ConstantId(0)].ty = Type::Param(0),
        |b| b.semantics.calls[CallId(0)].return_ty = Type::Param(0),
        |b| {
            b.semantics.environments.push(EnvironmentPlan {
                env_ty: Type::Param(0),
                captures: Box::new([]),
            });
        },
        |b| {
            b.semantics.pending_specs.push(PendingExitSpec {
                routes: Box::new([PendingRouteSpec {
                    route: PendingRoute::Normal,
                    payload_ty: Some(MirTy::Value(Type::Param(0))),
                }]),
                allowed_gpu_slots: Default::default(),
            });
        },
    ] {
        let mut bad = good.clone();
        mutate(&mut bad.0);
        reject(bad);
    }
    for ty in [
        Type::Box(Box::new(callable)),
        Type::FnPointer(Box::new(sig)),
    ] {
        let mut valid = good.clone();
        valid.0.semantics.environments.push(EnvironmentPlan {
            env_ty: ty,
            captures: Box::new([]),
        });
        valid.verify(&ctx).unwrap();
    }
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
