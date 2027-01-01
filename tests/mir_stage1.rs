//! Exercise MIR lowering and specialization, then corrupt verified bodies
//! to check that the verifier rejects invalid transformations.

mod stage1;
use vero::backend::llvm;
use vero::checked::{self, CheckedProgram};
use vero::lower;
use vero::mir::fmt::{dump_body, fingerprint};
use vero::mir::lower::build_function;
use vero::mir::verify::{Verify, VerifyContext};
use vero::mir::{ConcreteTypeEnv, Generic, MirModule, Specialized, host_legalize};

fn emit((checked, sources): stage1::Program) -> (CheckedProgram, lower::NativeProgram, String) {
    let native = lower::specialize(&checked).unwrap();
    let entry = llvm::emit::Entry::Executable(native.checked.entry.unwrap());
    let ir = llvm::lower_native_to_llvm_ir(&native, &sources, entry, "", "").unwrap();
    assert!(
        !ir.contains("!llvm."),
        "LLVM IR dialect type in direct IR: {ir}"
    );
    assert!(ir.contains("define i32 @main("));
    (checked, native, ir)
}

fn verify_module(native: &lower::NativeProgram) -> MirModule<checked::Type, Specialized> {
    let program = &native.checked;
    assert!(
        program
            .functions
            .iter()
            .all(|f| f.locals.is_empty() && f.body.statements.is_empty() && f.body.tail.is_none())
    );
    let env = ConcreteTypeEnv::new(program);
    let module = native.mir.clone();
    let ctx = VerifyContext::structured(&env);
    for (id, body) in &module.functions {
        if let Err(errs) = body.verify(&ctx) {
            panic!(
                "MIR verification failed for fn#{} ({:?}):\n{}\nErrors: {errs:#?}",
                id.0,
                body.0.owner,
                dump_body(&body.0, &env)
            );
        }
        // Host legalization must also verify as General CFG.
        let host = host_legalize(body.clone());
        host.verify(&VerifyContext::new(&env))
            .expect("host_legalize body must verify");
    }
    for (idx, body) in &module.tests {
        if let Err(errs) = body.verify(&ctx) {
            panic!(
                "MIR verification failed for test#{idx}:\n{}\nErrors: {errs:#?}",
                dump_body(&body.0, &env)
            );
        }
    }
    module
}

#[test]
fn fixture_1_hello_example_lowers_and_verifies() {
    let (_, spec, _) = emit(stage1::hello());
    let module = verify_module(&spec);
    assert!(module.entry.is_some());
    assert!(!module.functions.is_empty());
}

#[test]
fn fixture_2_checked_loop_safe_and_trapping_indices() {
    let (_, spec, _) = emit(stage1::check(stage1::LOOP));
    let module = verify_module(&spec);
    let env = ConcreteTypeEnv::new(&spec.checked);
    let sum_fn = module
        .functions
        .values()
        .find(|b| matches!(&b.0.owner, vero::mir::BodyOwner::Function { name, .. } if name == "sum_range"))
        .expect("sum_range in MIR");
    let dump = dump_body(&sum_fn.0, &env);
    assert!(
        dump.contains("loop bb"),
        "expected structured loop region in MIR:\n{dump}"
    );
    assert!(
        dump.contains("load_index"),
        "expected explicit load_index in MIR:\n{dump}"
    );
}

#[test]
fn fixture_3_result_through_late_use_defer() {
    let (_, spec, _) = emit(stage1::check(stage1::DEFER));
    let _module = verify_module(&spec);
}

#[test]
fn fixture_4a_singleton_accessor_has_zero_continuation_tags() {
    let (_, spec, ir) = emit(stage1::check(stage1::SINGLETON));
    let module = verify_module(&spec);
    let env = ConcreteTypeEnv::new(&spec.checked);
    let bump_fn = module
        .functions
        .values()
        .find(
            |b| matches!(&b.0.owner, vero::mir::BodyOwner::Function { name, .. } if name == "bump"),
        )
        .expect("bump in MIR");
    let vero::mir::BodyOwner::Function { id, .. } = &bump_fn.0.owner else {
        unreachable!()
    };
    let (_, body) = ir
        .split_once(&format!("define internal void @vero_fn_{}(", id.0))
        .unwrap();
    let (body, _) = body.split_once("\n}").unwrap();
    for line in body.lines() {
        assert!(!line.trim_start().starts_with("switch "), "{body}");
        if let Some((_, ty)) = line.split_once(" = alloca ") {
            assert_eq!(ty, "ptr", "unexpected selector storage in bump: {body}");
        }
    }
    let dump = dump_body(&bump_fn.0, &env);
    assert_eq!(
        bump_fn.0.tagged_continuation_count(),
        0,
        "singleton accessor MUST have zero continuation tags even at O0:\n{dump}"
    );
    assert!(
        dump.contains("resume(direct)") && dump.contains("dispatch_pending(direct)"),
        "singleton accessor MUST use direct resume and direct dispatch:\n{dump}"
    );
}

#[test]
fn fixture_4b_nested_five_exit_accessor_and_gpu_readback() {
    let (_, spec, ir) = emit(stage1::check(&stage1::nested()));
    assert!(ir.contains("call ptr @__vero_gpu_download("));
    assert!(ir.contains("call void @__vero_gpu_drain("));
    let module = verify_module(&spec);
    let env = ConcreteTypeEnv::new(&spec.checked);
    let ex_fn = module
        .functions
        .values()
        .find(|b| matches!(&b.0.owner, vero::mir::BodyOwner::Function { name, .. } if name == "exercise"))
        .expect("exercise in MIR");
    let dump = dump_body(&ex_fn.0, &env);
    // A readback must name a registrar initialized on every path to it.
    let mut missing_init = ex_fn.clone();
    for block in missing_init.0.blocks.iter_mut() {
        block.instructions.retain(|inst| {
            !matches!(
                inst.kind,
                vero::mir::InstKind::Effect(vero::mir::ObligationOp::InitGpuScope { .. })
            )
        });
    }
    let errors = missing_init
        .verify(&VerifyContext::structured(&env))
        .unwrap_err();
    assert!(
        errors.iter().any(
            |error| error.kind == vero::mir::verify::VerifyErrorKind::DrainViolation
                && error.message.contains("readback registrar")
        ),
        "{errors:?}"
    );

    // The pending operand must be a typed exit rather than a raw integer.
    assert!(
        dump.contains("effect drain_gpu") && dump.contains("pending=v"),
        "expected typed dominating pending exit at DrainGpu:\n{dump}"
    );
    // Verify single-yield accessors have zero site tags.
    assert!(
        dump.contains("single-yield") && !dump.contains("multi-yield"),
        "expected single-yield accessors to avoid site tags:\n{dump}"
    );
}

#[test]
fn nested_accessor_yielding_fallback() {
    verify_module(&check_and_specialize(stage1::FALLBACK));
}

#[test]
fn nested_accessor_yielding_only_in_else() {
    verify_module(&check_and_specialize(stage1::ELSE_ONLY_FALLBACK));
}

#[test]
fn propagated_gpu_failure_keeps_error_exit() {
    use vero::mir::{InstKind, ObligationOp};
    let module = verify_module(&check_and_specialize(stage1::GPU_PROPAGATE));
    let b = &module
        .functions
        .values()
        .find(|b| b.0.stable_key.owner_name == "download")
        .unwrap()
        .0;
    let instructions = || b.blocks.iter().flat_map(|bb| &bb.instructions);
    assert!(
        instructions().any(|i| matches!(i.kind, InstKind::BeginExit {site, ..}
        if b.semantics.exit_sites[site].exit == checked::Exit::Fail))
    );
    assert!(instructions().any(|i| matches!(
        i.kind,
        InstKind::Effect(ObligationOp::DrainGpu {
            pending: Some(_),
            ..
        })
    )));
}

#[test]
fn ordinary_gpu_exit_retains_a_tagless_receipt() {
    use vero::mir::{InstKind, MirTy, ObligationOp};
    let p = check_and_specialize(
        r#"import std.gpu
fn download(real: bool) {
    var host = [0u32; 2]
    if real {
        let d = gpu.open() catch _ => trap()
        let src = d.upload.[u32]([4u32, 9]) catch _ => trap()
        let copy = d.download_async(src.span(), mut host) catch _ => trap()
        drop(take copy)
        return
    }
}
fn main() { download(false) }"#,
    );
    let m = verify_module(&p);
    let b = &m
        .functions
        .values()
        .find(|b| b.0.stable_key.owner_name == "download")
        .unwrap()
        .0;
    let (slot, v) = b
        .blocks
        .iter()
        .flat_map(|bb| &bb.instructions)
        .find_map(|i| match i.kind {
            InstKind::Effect(ObligationOp::DrainGpu {
                slot,
                pending: Some(v),
            }) => Some((slot, v)),
            _ => None,
        })
        .unwrap();
    let MirTy::PendingExit(id) = b.values[v].ty else {
        panic!("untyped receipt")
    };
    let spec = &b.semantics.pending_specs[id];
    assert!(spec.needs_receipt() && !spec.needs_tag() && spec.has_representation());
    assert_eq!(
        spec.allowed_gpu_slots,
        std::collections::BTreeSet::from([slot])
    );
}

#[test]
fn fixture_5_generic_callback_and_generic_mir_phase() {
    let (generic_prog, spec, ir) = emit(stage1::callback());
    assert!(ir.contains("call i64 %"), "missing indirect call: {ir}");
    // Verify the same builder also lowers the unspecialized generic body.
    let gen_env = ConcreteTypeEnv::new(&generic_prog);
    let apply_id = generic_prog
        .functions
        .iter()
        .enumerate()
        .find_map(|(i, f)| (f.name == "apply").then_some(checked::FnId(i)))
        .expect("generic apply");
    let generic_body = build_function::<_, Generic>(&generic_prog, &gen_env, apply_id);
    generic_body
        .verify(&VerifyContext::structured(&gen_env))
        .expect("Generic MIR for unspecialized generic function must verify");

    // Concrete specialized module also verifies cleanly.
    let _module = verify_module(&spec);
}

#[test]
fn fixture_6_nested_mapper_lowers_and_verifies() {
    let (_, spec, _) = emit(stage1::check(stage1::MAPPER));
    let _module = verify_module(&spec);
}

#[test]
fn fixture_7_and_8_portable_helper_and_gpu_barrier_preserve_structure() {
    let (generic_prog, spec, _) = emit(stage1::check(stage1::PORTABLE));
    let gen_env = ConcreteTypeEnv::new(&generic_prog);
    let barrier_id = generic_prog
        .functions
        .iter()
        .enumerate()
        .find_map(|(i, f)| (f.name == "barrier_helper").then_some(checked::FnId(i)))
        .expect("barrier_helper");
    let barrier_mir = build_function::<_, Generic>(&generic_prog, &gen_env, barrier_id);
    barrier_mir
        .verify(&VerifyContext::structured(&gen_env))
        .expect("structured device barrier MIR must verify");
    let dump = dump_body(&barrier_mir.0, &gen_env);
    assert!(
        dump.contains("device Barrier { workgroup: true }"),
        "expected structured Barrier device op:\n{dump}"
    );

    let module = verify_module(&spec);
    let env = ConcreteTypeEnv::new(&spec.checked);
    let scaled_fn = module
        .functions
        .values()
        .find(|b| matches!(&b.0.owner, vero::mir::BodyOwner::Function { name, .. } if name == "scaled"))
        .expect("scaled in MIR");
    let sdump = dump_body(&scaled_fn.0, &env);
    assert!(
        sdump.contains("selection bb"),
        "portable helper must retain structured selection region before host legalization:\n{sdump}"
    );
}

fn check_and_specialize(source: &str) -> lower::NativeProgram {
    lower::specialize(&stage1::check(source).0).unwrap()
}

#[test]
fn array_to_mutable_span() {
    verify_module(&check_and_specialize(stage1::MUT_SPAN));
}

#[test]
fn rejects_wrong_capture_address_type() {
    use vero::mir::{InstKind, MirCallTarget, MirTy};
    let p = check_and_specialize(
        "fn main() { let flag = true; var n = 1; let advance = |delta: int| { n += delta; return n }; assert(advance(1) == 2); assert(flag) }",
    );
    let mut m = verify_module(&p);
    let b = m
        .functions
        .values_mut()
        .find(|b| b.0.stable_key.owner_name == "main")
        .unwrap();
    let (env, closure) =
        b.0.blocks
            .iter()
            .flat_map(|bb| &bb.instructions)
            .find_map(|i| match i.kind {
                InstKind::MakeEnvironment(id) => Some((id, i.result.unwrap())),
                _ => None,
            })
            .unwrap();
    assert!(
        matches!(&b.0.semantics.environments[env].env_ty, checked::Type::Tuple(fields) if fields[0] == checked::Type::CaptureAddress)
    );
    // Bypass the local reload so the verifier can see the environment producer.
    for call in b.0.semantics.calls.iter_mut() {
        if let MirCallTarget::Callable {
            callee,
            direct: Some(_),
        } = &mut call.target
        {
            *callee = closure;
        }
    }
    let types = ConcreteTypeEnv::new(&p.checked);
    let ctx = VerifyContext::structured(&types);
    b.verify(&ctx).unwrap();
    let flag =
        b.0.values
            .iter_enumerated()
            .find(|(_, v)| v.ty == MirTy::Value(checked::Type::Bool))
            .unwrap()
            .0;
    b.0.semantics.environments[env].captures[0].value = flag;
    let errs = b.verify(&ctx).unwrap_err();
    assert!(
        errs.iter()
            .any(|e| e.message.contains("invalid signature Call")),
        "{errs:?}"
    );
}

#[test]
fn span_and_call_abi() {
    use vero::mir::{InstKind, MirCallTarget};
    let p = check_and_specialize(stage1::SPAN);
    let m = verify_module(&p);
    let env = ConcreteTypeEnv::new(&p.checked);
    let b = &m.functions[&m.entry.unwrap()];
    assert!(
        b.0.blocks
            .iter()
            .flat_map(|bb| &bb.instructions)
            .any(|i| matches!(i.kind, InstKind::MakeSpan { .. }))
    );
    for bad_index in [true, false] {
        let mut bad = b.clone();
        let plan = bad
            .0
            .semantics
            .calls
            .iter_mut()
            .find(|c| matches!(c.target, MirCallTarget::Function { .. }))
            .unwrap();
        if bad_index {
            plan.args[0].parameter = 999;
        } else {
            plan.args[0].value = bad.0.semantics.stores.iter().next().unwrap().value;
        }
        bad.verify(&VerifyContext::structured(&env)).unwrap_err();
    }
}

#[test]
fn scoped_mutable_argument() {
    use vero::mir::{InstKind, MirCallTarget, MirTy, ObligationOp};
    let p = check_and_specialize(stage1::SCOPED_MUT);
    let m = verify_module(&p);
    let b = &m.functions[&m.entry.unwrap()].0;
    let arg = b.semantics.calls.iter().find(|c| matches!(c.target, MirCallTarget::Function { id, .. } if p.checked.functions[id.0].name == "replace")).unwrap().args[0].value;
    assert!(matches!(b.values[arg].ty, MirTy::PlaceRef(_)));
    let mut insts = b.blocks.iter().flat_map(|bb| &bb.instructions);
    let InstKind::AddressOf(place) = insts.find(|i| i.result == Some(arg)).unwrap().kind else {
        panic!()
    };
    assert!(insts.any(|i| matches!(i.kind, InstKind::Effect(ObligationOp::DropLocal { local }) if local == b.places[place].root)));
}

#[test]
fn callable_parameter_out_of_bounds() {
    use vero::mir::{MirCallTarget, verify::VerifyErrorKind};
    let p = check_and_specialize(
        "fn main() { let pair = [10, 32]; let add = |i: int| pair[0] + pair[i]; assert(add(1) == 42) }",
    );
    let mut m = verify_module(&p);
    let b = m.functions.get_mut(&m.entry.unwrap()).unwrap();
    let call =
        b.0.semantics
            .calls
            .iter_mut()
            .find(|c| {
                matches!(
                    c.target,
                    MirCallTarget::Callable {
                        direct: Some(_),
                        ..
                    }
                )
            })
            .unwrap();
    call.args[0].parameter = 1; // The capture is not an explicit argument.
    let errors = b
        .verify(&VerifyContext::structured(&ConcreteTypeEnv::new(
            &p.checked,
        )))
        .unwrap_err();
    assert!(
        errors
            .iter()
            .any(|e| e.kind == VerifyErrorKind::TypeMismatch),
        "{errors:?}"
    );
}

#[test]
fn duplicate_call_slot() {
    let p = check_and_specialize(
        "fn pair(x: int, y: int) { assert(x == y) }\nfn main() { pair(1, 1) }",
    );
    let mut m = verify_module(&p);
    let b = m.functions.get_mut(&m.entry.unwrap()).unwrap();
    let plan = b.0.semantics.calls.iter_mut().next().unwrap();
    plan.args[1].parameter = plan.args[0].parameter;
    b.verify(&VerifyContext::structured(&ConcreteTypeEnv::new(
        &p.checked,
    )))
    .unwrap_err();
}

#[test]
fn outstanding_download_prevents_registrar_reset() {
    use vero::mir::{
        Inst, InstKind, MirBuiltinOp, MirCallTarget, ObligationOp, verify::VerifyErrorKind,
    };
    let p = check_and_specialize(
        r#"import std.gpu
fn main() {
    var host = [0u32; 2]
    let d = gpu.open() catch _ => trap()
    let src = d.upload.[u32]([4u32, 9]) catch _ => trap()
    let copy = d.download_async(src.span(), mut host) catch _ => trap()
    drop(take copy)
}"#,
    );
    let mut m = verify_module(&p);
    let b = m.functions.get_mut(&m.entry.unwrap()).unwrap();
    let id = b.0.next_inst_id();
    for bb in b.0.blocks.iter_mut() {
        if let Some((index, slot, origin)) =
            bb.instructions.iter().enumerate().find_map(|(n, i)| {
                let InstKind::Call(c) = i.kind else {
                    return None;
                };
                let MirCallTarget::Builtin(MirBuiltinOp::GpuDownload { registrar }) =
                    b.0.semantics.calls[c].target
                else {
                    return None;
                };
                Some((n, registrar, i.origin))
            })
        {
            bb.instructions.insert(
                index + 1,
                Inst {
                    id,
                    origin,
                    result: None,
                    kind: InstKind::Effect(ObligationOp::InitGpuScope { slot }),
                },
            );
            break;
        }
    }
    let errors = b
        .verify(&VerifyContext::structured(&ConcreteTypeEnv::new(
            &p.checked,
        )))
        .unwrap_err();
    assert!(
        errors
            .iter()
            .any(|e| e.kind == VerifyErrorKind::DrainViolation && e.message.contains("overwrite")),
        "{errors:?}"
    );
}

#[test]
fn gpu_generations_require_retirement() {
    use vero::mir::{InstKind, ObligationOp};
    for count in [1, 2] {
        let source = r#"import std.gpu
fn main() {
    var host = [0u32; 2]
    let d = gpu.open() catch _ => trap()
    let src = d.upload.[u32]([4u32, 9]) catch _ => trap()
    DEFER
    let copy = d.download_async(src.span(), mut host) catch _ => trap()
    drop(take copy)
}"#
        .replace(
            "DEFER",
            if count == 2 {
                "defer { assert(true) }"
            } else {
                ""
            },
        );
        let p = check_and_specialize(&source);
        let mut m = verify_module(&p);
        let b = m.functions.get_mut(&m.entry.unwrap()).unwrap();
        let mut drains = Vec::new();
        for bb in b.0.blocks.iter_mut() {
            bb.instructions.retain(|i| {
                if let InstKind::Effect(ObligationOp::DrainGpu { slot, .. }) = i.kind {
                    drains.push(slot);
                    false
                } else {
                    true
                }
            });
        }
        assert_eq!(drains.len(), count);
        assert!(drains.iter().all(|slot| *slot == drains[0]));
        let errs = b
            .verify(&VerifyContext::structured(&ConcreteTypeEnv::new(
                &p.checked,
            )))
            .unwrap_err();
        assert!(
            errs.iter().any(|e| e.message.contains("outstanding GPU")),
            "{errs:?}"
        );
    }
}

#[test]
fn specialized_submission_requires_retirement() {
    use vero::mir::{InstKind, ObligationOp};
    let p = check_and_specialize(
        r#"import std.gpu
import std.compute.{DeviceMutSpan}
kernel[gpu] fn inspect(grid: gpu.Grid[1, 1], mut xs: DeviceMutSpan[u32]) {
    let n = xs.len()
}
fn main() {
    let d = gpu.open() catch _ => trap()
    var src = d.upload.[u32]([4u32, 9]) catch _ => trap()
    var xs = mut src.span()
    let h = d.submit(inspect, gpu.linear(2), mut xs) catch _ => trap()
    drop(take h)
}"#,
    );
    let mut m = verify_module(&p);
    let b = m.functions.get_mut(&m.entry.unwrap()).unwrap();
    for bb in b.0.blocks.iter_mut() {
        bb.instructions
            .retain(|i| !matches!(i.kind, InstKind::Effect(ObligationOp::DrainGpu { .. })));
    }
    let errs = b
        .verify(&VerifyContext::structured(&ConcreteTypeEnv::new(
            &p.checked,
        )))
        .unwrap_err();
    assert!(
        errs.iter().any(|e| e.message.contains("outstanding GPU")),
        "{errs:?}"
    );
}

#[test]
fn pending_cleanup_accessor() {
    verify_module(&check_and_specialize(stage1::DEFER_PICK));
}
#[test]
fn nested_pattern() {
    verify_module(&check_and_specialize(stage1::PATTERN));
}
#[test]
fn mutable_gpu_span() {
    verify_module(&check_and_specialize(stage1::MUT_GPU));
}

#[test]
fn selector_matches_yield_site() {
    use vero::mir::{InstKind, MirConstantValue};
    let p = check_and_specialize(&stage1::DEFER_PICK.replace(
        "yield mut self.n }",
        "yield mut self.n } else { yield mut self.n }",
    ));
    let mut m = verify_module(&p);
    let b = m
        .functions
        .values_mut()
        .find(|b| b.0.semantics.yields.len() == 2)
        .unwrap();
    let selector =
        b.0.semantics
            .yields
            .iter()
            .find(|y| y.site_index == 1)
            .unwrap()
            .caller_body
            .arguments[1];
    let inst =
        b.0.blocks
            .iter()
            .flat_map(|bb| &bb.instructions)
            .find(|i| i.result == Some(selector))
            .unwrap();
    let InstKind::Constant(c) = inst.kind else {
        panic!()
    };
    b.0.semantics.constants[c].value = MirConstantValue::Int(0);
    let errs = b
        .verify(&VerifyContext::structured(&ConcreteTypeEnv::new(
            &p.checked,
        )))
        .unwrap_err();
    assert!(errs.iter().any(|e| e.message.contains("selector")));
}

#[test]
fn pending_text_is_affine() {
    duplicate_pending_extraction(PendingAlias::Same);
}

#[test]
fn forwarded_pending_text_is_affine() {
    duplicate_pending_extraction(PendingAlias::Origin);
}

#[test]
fn nested_pending_text_is_affine() {
    duplicate_pending_extraction(PendingAlias::Nested);
}

enum PendingAlias {
    Same,
    Origin,
    Nested,
}

fn duplicate_pending_extraction(alias: PendingAlias) {
    use vero::mir::{InstKind, MirTy, ValueKind};
    let p = check_and_specialize(
        "fn make() -> Text { defer { assert(true) }; return text(\"a\") catch _ => trap() }\nfn main() { let x = make() }",
    );
    let mut m = verify_module(&p);
    let b = m
        .functions
        .values_mut()
        .find(|b| b.0.stable_key.owner_name == "make")
        .unwrap();
    let (block, mut i) =
        b.0.blocks
            .iter_enumerated()
            .find_map(|(bb, blk)| {
                blk.instructions
                    .iter()
                    .find(|i| matches!(i.kind, InstKind::ExtractPendingPayload { .. }))
                    .map(|i| (bb, i.clone()))
            })
            .unwrap();
    if let PendingAlias::Origin = alias {
        let InstKind::ExtractPendingPayload { pending, spec, .. } = &mut i.kind else {
            unreachable!()
        };
        assert!(matches!(
            b.0.values[*pending].kind,
            ValueKind::BlockParam { .. }
        ));
        *pending =
            b.0.blocks
                .iter()
                .flat_map(|bb| &bb.instructions)
                .find(|i| matches!(i.kind, InstKind::BeginExit { spec: s, .. } if s == *spec))
                .unwrap()
                .result
                .unwrap();
    }
    if let PendingAlias::Nested = alias {
        let InstKind::ExtractPendingPayload { pending, spec, .. } = i.kind else {
            unreachable!()
        };
        let site =
            b.0.blocks
                .iter()
                .flat_map(|bb| &bb.instructions)
                .find_map(|i| match i.kind {
                    InstKind::BeginExit { spec: s, site, .. } if s == spec => Some(site),
                    _ => None,
                })
                .unwrap();
        let mut wrapper = b.0.semantics.pending_specs[spec].clone();
        wrapper.routes[0].payload_ty = Some(MirTy::PendingExit(spec));
        let outer = b.0.semantics.pending_specs.push(wrapper);
        let mut at = b.0.blocks[block]
            .instructions
            .iter()
            .position(|op| op.id == i.id)
            .unwrap();
        let mut insert = |kind, ty| {
            let mut op = i.clone();
            op.id = b.0.next_inst_id();
            op.kind = kind;
            let mut def = b.0.values[pending].clone();
            def.kind = ValueKind::Inst { block, inst: op.id };
            def.ty = MirTy::PendingExit(ty);
            let result = b.0.values.push(def);
            op.result = Some(result);
            b.0.blocks[block].instructions.insert(at, op);
            at += 1;
            result
        };
        let packed = insert(
            InstKind::BeginExit {
                site,
                spec: outer,
                route_index: 0,
                payload: Some(pending),
            },
            outer,
        );
        let restored = insert(
            InstKind::ExtractPendingPayload {
                pending: packed,
                spec: outer,
                route_index: 0,
            },
            spec,
        );
        // Consume through the restored alias first, then retry via the original.
        b.0.blocks[block].instructions[at].kind = InstKind::ExtractPendingPayload {
            pending: restored,
            spec,
            route_index: 0,
        };
        b.verify(&VerifyContext::structured(&ConcreteTypeEnv::new(
            &p.checked,
        )))
        .unwrap();
    }
    i.id = b.0.next_inst_id();
    let mut def = b.0.values[i.result.unwrap()].clone();
    def.kind = ValueKind::Inst { block, inst: i.id };
    i.result = Some(b.0.values.push(def));
    b.0.blocks[block].instructions.push(i);
    let errs = b
        .verify(&VerifyContext::structured(&ConcreteTypeEnv::new(
            &p.checked,
        )))
        .unwrap_err();
    assert!(
        errs.iter().any(|e| e.message.contains("already consumed")),
        "{errs:?}"
    );
}

#[test]
fn loop_carried_wrapper_preserves_consumed_inner_exit() {
    use vero::mir::{Block, Edge, InstKind, MirTy, Terminator, ValueKind};
    let p = check_and_specialize(
        "fn make() -> Text { defer { assert(true) }; return text(\"a\") catch _ => trap() }\nfn main() { let x = make() }",
    );
    let mut m = verify_module(&p);
    let b = m
        .functions
        .values_mut()
        .find(|b| b.0.stable_key.owner_name == "make")
        .unwrap();
    let (pre, at, seed, spec) =
        b.0.blocks
            .iter_enumerated()
            .find_map(|(bb, block)| {
                block
                    .instructions
                    .iter()
                    .enumerate()
                    .find_map(|(at, op)| match op.kind {
                        InstKind::ExtractPendingPayload { pending, spec, .. } => {
                            Some((bb, at, pending, spec))
                        }
                        _ => None,
                    })
            })
            .unwrap();
    let (site, begin) = b
        .0
        .blocks
        .iter()
        .flat_map(|bb| &bb.instructions)
        .find_map(|op| match op.kind {
            InstKind::BeginExit { spec: s, site, .. } if s == spec => Some((site, op.kind.clone())),
            _ => None,
        })
        .unwrap();
    let mut wrapper = b.0.semantics.pending_specs[spec].clone();
    wrapper.routes[0].payload_ty = Some(MirTy::PendingExit(spec));
    let outer = b.0.semantics.pending_specs.push(wrapper);
    let header = b.0.blocks.push(Block {
        params: vec![],
        instructions: vec![],
        terminator: Terminator::Goto(Edge::goto(pre)),
    });
    use vero::mir::{LoopBound, MirConstantValue, Region, Structure};
    let continuing = b.0.blocks.push(Block {
        params: vec![],
        instructions: vec![],
        terminator: Terminator::Goto(Edge::goto(header)),
    });
    let exit = b.0.blocks.push(Block {
        params: vec![],
        instructions: vec![],
        terminator: b.0.blocks[pre].terminator.clone(),
    });
    let Structure::Structured(tree) = &mut b.0.structure else {
        unreachable!()
    };
    tree.markers.insert(
        header,
        Region::Loop {
            continuing,
            merge: exit,
            bound: LoopBound::Unbounded,
        },
    );
    // Take the back-edge once, then extract from the carried wrapper.
    let (yes, mut no_const) =
        b.0.blocks
            .iter()
            .flat_map(|bb| &bb.instructions)
            .find_map(|op| match op.kind {
                InstKind::Constant(c)
                    if matches!(
                        b.0.semantics.constants[c].value,
                        MirConstantValue::Bool(true)
                    ) =>
                {
                    Some((op.result.unwrap(), b.0.semantics.constants[c].clone()))
                }
                _ => None,
            })
            .unwrap();
    no_const.value = MirConstantValue::Bool(false);
    let no_const = b.0.semantics.constants.push(no_const);
    let mut flag = b.0.values[yes].clone();
    flag.kind = ValueKind::BlockParam {
        block: header,
        index: 1,
    };
    let bool_ty = flag.ty.clone();
    let condition = b.0.values.push(flag);
    let mut param = b.0.values[seed].clone();
    param.kind = ValueKind::BlockParam {
        block: header,
        index: 0,
    };
    param.ty = MirTy::PendingExit(outer);
    let template = b.0.blocks[pre].instructions.remove(at);
    let carried = b.0.values.push(param);
    b.0.blocks[header].params.extend([carried, condition]);
    let mut emit = |block, kind, ty| {
        let mut op = template.clone();
        op.id = b.0.next_inst_id();
        op.kind = kind;
        let mut def = b.0.values[seed].clone();
        def.kind = ValueKind::Inst { block, inst: op.id };
        def.ty = ty;
        let result = b.0.values.push(def);
        op.result = Some(result);
        b.0.blocks[block].instructions.push(op);
        result
    };
    let pack = |inner| InstKind::BeginExit {
        site,
        spec: outer,
        route_index: 0,
        payload: Some(inner),
    };
    let extract = |pending, spec| InstKind::ExtractPendingPayload {
        pending,
        spec,
        route_index: 0,
    };
    let first = emit(pre, pack(seed), MirTy::PendingExit(outer));
    let fresh = emit(header, begin, MirTy::PendingExit(spec));
    let old = emit(exit, extract(carried, outer), MirTy::PendingExit(spec));
    let next = emit(continuing, pack(fresh), MirTy::PendingExit(outer));
    let no = emit(continuing, InstKind::Constant(no_const), bool_ty);
    let mut restore = template.clone();
    restore.kind = extract(old, spec);
    let payload = restore.result.unwrap();
    b.0.values[payload].kind = ValueKind::Inst {
        block: exit,
        inst: restore.id,
    };
    b.0.blocks[exit].instructions.push(restore);
    b.0.blocks[pre].terminator = Terminator::Goto(Edge::with_args(header, [first, yes]));
    b.0.blocks[header].terminator = Terminator::Branch {
        condition,
        yes: Edge::goto(continuing),
        no: Edge::goto(exit),
    };
    b.0.blocks[continuing].terminator = Terminator::Goto(Edge::with_args(header, [next, no]));
    let env = ConcreteTypeEnv::new(&p.checked);
    let ctx = VerifyContext::structured(&env);
    b.verify(&ctx).unwrap();

    // Consume the inner exit after packing it. The next iteration must reject
    // extraction via `old` even though `fresh` has been defined again.
    let mut consume = template;
    consume.kind = extract(fresh, spec);
    consume.id = b.0.next_inst_id();
    let mut def = b.0.values[payload].clone();
    def.kind = ValueKind::Inst {
        block: continuing,
        inst: consume.id,
    };
    consume.result = Some(b.0.values.push(def));
    b.0.blocks[continuing].instructions.push(consume);
    let errs = b.verify(&ctx).unwrap_err();
    assert!(
        errs.iter()
            .all(|e| e.block == Some(exit) && e.message.contains("already consumed"))
            && !errs.is_empty(),
        "{errs:?}"
    );
}

#[test]
fn linear_task_cancellation() {
    stage1::deep_fixture(check_task_growth);
}
fn check_task_growth() {
    use vero::mir::{InstKind, ObligationOp};
    for n in [2, 4, 8, 16] {
        let p = check_and_specialize(&stage1::task_exits(n));
        let m = verify_module(&p);
        assert_eq!(
            m.functions
                .values()
                .flat_map(|b| b.0.blocks.iter())
                .flat_map(|bb| &bb.instructions)
                .filter(|i| matches!(i.kind, InstKind::Effect(ObligationOp::CancelScope { .. })))
                .count(),
            n
        );
    }
}

#[test]
fn semantic_fingerprints() {
    let hashes = |source: &str| {
        let p = check_and_specialize(source);
        let m = verify_module(&p);
        m.functions
            .values()
            .map(|b| {
                (
                    b.0.stable_key.owner_name.clone(),
                    fingerprint(&b.0, &ConcreteTypeEnv::new(&p.checked)),
                )
            })
            .collect::<std::collections::BTreeMap<_, _>>()
    };
    let calls =
        "fn g() -> int { return 1 }\nfn h() -> int { return 2 }\nfn main() { assert(g() > 0) }";
    assert_ne!(
        hashes(calls)["main"],
        hashes(&calls.replace("assert(g", "assert(h"))["main"]
    );
    let source = "fn main() { let add = |i: int| i + 1; assert(add(1) == 2) }";
    let a = hashes(source);
    assert!(a.keys().any(|k| k == "main::closure@0"));
    assert_eq!(a, hashes(&format!("   # comment\n  {source}")));
}

#[test]
fn independent_builds_and_equal_length_bytes() {
    let build = |bytes: &str| {
        let p = check_and_specialize(&format!(
            r#"fn main() {{ let x = b"{bytes}"
            assert(x.len() == 3) }}"#
        ));
        let m = verify_module(&p);
        fingerprint(
            &m.functions[&m.entry.unwrap()].0,
            &ConcreteTypeEnv::new(&p.checked),
        )
    };
    assert_eq!(build("abc"), build("abc"));
    assert_ne!(build("abc"), build("abd"));
}

fn nested_callers(n: usize) -> lower::NativeProgram {
    let mut source = stage1::SINGLETON
        .split("fn bump")
        .next()
        .unwrap()
        .to_owned();
    source.push_str("fn read(mut a: Cell, mut b: Cell, mode: int) -> int {\nwith mut x = a.value() {\nwith mut y = b.value() {\n");
    for _ in 0..n {
        source.push_str("defer { y += 1 }\n");
    }
    // The unconditional return below is the Nth exit.
    for i in 0..n - 1 {
        source.push_str(&format!("if mode == {i} {{ return x }}\n"));
    }
    source.push_str("return y\n}\n}\n}\nfn main() { var a = Cell { n: 1 }\n var b = Cell { n: 2 }\n assert(read(mut a, mut b, 0) == 1) }\n");
    check_and_specialize(&source)
}

#[test]
fn singleton_payload_forwarding_and_linear_cleanup() {
    use vero::mir::{InstKind, MirTy};
    let sizes = [2, 4, 8].map(|n| {
        let p = nested_callers(n);
        let m = verify_module(&p);
        let b = &m
            .functions
            .values()
            .find(|b| b.0.stable_key.owner_name == "read")
            .unwrap()
            .0;
        assert_eq!(b.semantics.exit_sites.len(), n);
        assert_eq!(b.semantics.opens.len(), 2);
        assert_eq!(b.semantics.resumes.len(), 2);
        for o in b.semantics.opens.iter() {
            let spec = &b.semantics.pending_specs[o.pending_spec];
            assert!(!spec.needs_tag());
            assert_eq!(
                spec.singleton_payload(),
                Some(&MirTy::Value(checked::Type::Int))
            );
        }
        let insts: Vec<_> = b.blocks.iter().flat_map(|bb| &bb.instructions).collect();
        assert_eq!(
            insts
                .iter()
                .filter(|i| matches!(i.kind, InstKind::ForwardPending { .. }))
                .count(),
            1
        );
        (b.blocks.len(), insts.len())
    });
    assert_eq!(
        sizes[2].0 - sizes[1].0,
        2 * (sizes[1].0 - sizes[0].0),
        "{sizes:?}"
    );
    assert_eq!(
        sizes[2].1 - sizes[1].1,
        2 * (sizes[1].1 - sizes[0].1),
        "{sizes:?}"
    );
}

#[test]
fn provider_match_shares_resume_and_preserves_local_loop() {
    let source = r#"struct Cell { x: int, y: int }
impl Cell {
    accessor pick(mut self, side: bool, mut attempts: int) -> mut int {
        attempts += 1
        for i in 0..2 { if i == 0 { continue } else { break } }
        match side {
            true => { yield mut self.x }
            false => { yield mut self.y }
        }
    }
}
fn read(mut c: Cell, side: bool) -> int {
    var attempts = 0
    if let mut v = c.pick(side, mut attempts) {
        if v > 0 and side { return v }
        if v < 0 or side { return -v }
    }
    return 0
}
fn main() { var c = Cell { x: 1, y: 2 }
    assert(read(mut c, true) == 1) }"#;
    let p = check_and_specialize(source);
    let m = verify_module(&p);
    let b = &m
        .functions
        .values()
        .find(|b| b.0.stable_key.owner_name == "read")
        .unwrap()
        .0;
    assert!(
        b.locals
            .iter()
            .any(|l| l.name.ends_with("::attempts") && l.borrowed)
    );
    assert_eq!(b.semantics.resumes.len(), 1);
    let resume = b.semantics.resumes.iter().next().unwrap();
    assert_eq!(resume.targets.len(), 2);
    assert!(resume.site_tag.is_some());
    assert!(resume.pending.is_some());
}

#[test]
fn assignment_evaluation_order() {
    use vero::mir::{InstKind, MirCallTarget, StoreTarget};
    let program = check_and_specialize(
        r#"fn index() -> int { return 0 }
fn rhs() -> int { return 5 }
fn main() {
    var xs = [1, 2]
    xs[index()] = rhs()
    xs[index()] += rhs()
    assert(xs[0] == 10)
}"#,
    );
    let m = verify_module(&program);
    let b = &m.functions[&m.entry.unwrap()].0;
    let mut trace = vec![];
    for i in b.blocks.iter().flat_map(|bb| &bb.instructions) {
        match i.kind {
            InstKind::Call(c) => {
                if let MirCallTarget::Function { id, .. } = b.semantics.calls[c].target {
                    trace.push(program.checked.functions[id.0].name.as_str())
                }
            }
            InstKind::AddressOf(_) => trace.push("address"),
            InstKind::Store(s) => match b.semantics.stores[s].target {
                StoreTarget::Place(p) if !b.places[p].projections.is_empty() => trace.push("store"),
                StoreTarget::Address(_) => trace.push("through"),
                _ => {}
            },
            _ => {}
        }
    }
    assert_eq!(
        trace,
        [
            "rhs", "index", "store", "index", "address", "rhs", "through"
        ]
    );
}

#[test]
fn match_read_binds_a_projected_address() {
    use vero::mir::{InstKind, MirTy, PlaceProjection, StoreTarget};
    let program = check_and_specialize(
        r#"fn read(item: Option[Text]) -> bool {
    if let Some(other) = item { assert(other.str() == "borrow") }
    return match item { Some(t) => t.str() == "borrow"
        None => false }
}
fn main() { assert(read(Some(text("borrow") catch _ => trap()))) }"#,
    );
    let m = verify_module(&program);
    let b = &m
        .functions
        .values()
        .find(|b| b.0.stable_key.owner_name == "read")
        .unwrap()
        .0;
    let addr = b
        .blocks
        .iter()
        .flat_map(|bb| &bb.instructions)
        .find_map(|i| match i.kind {
            InstKind::AddressOf(p)
                if matches!(
                    &*b.places[p].projections,
                    [PlaceProjection::VariantPayload {
                        variant: checked::VariantId::Some,
                        field: 0
                    }]
                ) =>
            {
                i.result
            }
            _ => None,
        })
        .unwrap();
    assert_eq!(b.values[addr].ty, MirTy::PlaceRef(checked::Type::Text));
    assert!(b.semantics.stores.iter().any(|s| s.value == addr
        && matches!(s.target,StoreTarget::Place(p) if b.locals[b.places[p].root].borrowed)));
}

#[test]
fn builtin_nullable_provider_merges_hit_and_miss() {
    let p = check_and_specialize(
        r#"fn get(mut table: Map[int, int]) -> int {
    if let mut v = table.entry(0) { return v }
    return -1
}
fn main() { var table = Map.[int, int].new()
    assert(get(mut table) == -1) }"#,
    );
    let m = verify_module(&p);
    assert!(m.functions.values().any(|b| b.0.semantics.opens.len() == 1));
}

#[test]
fn imported_gpu_barrier() {
    use std::{fs, path::Path};
    use vero::{diag::SourceMap, hir, pkg};
    let dir = vero::util::TempDir::new(&std::env::temp_dir()).unwrap();
    fs::write(
        dir.path().join("vero.toml"),
        "[package]\nname = 'barrier'\nroot = '.'\nentry = '.'\n",
    )
    .unwrap();
    for (path, src) in [
        (
            "helpers/lib.vro",
            "import std.gpu\npub fn barrier(block: gpu.Block[2, 2]) { block.sync() }\n".into(),
        ),
        (
            "kernels/lib.vro",
            format!(
                "import ..helpers.barrier\n{}",
                include_str!("specimens/gpu-transpose/kernels/lib.vro")
                    .replace("block.sync()", "barrier(block)")
            ),
        ),
        (
            "main.vro",
            include_str!("specimens/gpu-transpose/main.vro").into(),
        ),
    ] {
        let file = dir.path().join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, src).unwrap();
    }
    let mut sources = SourceMap::default();
    let graph = pkg::load_with_sources(
        dir.path(),
        Some(Path::new(".")),
        None,
        pkg::Target::host(),
        pkg::Mode::Test,
        &mut sources,
    )
    .unwrap();
    let hir = hir::build(&graph, &mut sources).unwrap();
    let p = checked::check_package(&hir, &graph).unwrap();
    let env = ConcreteTypeEnv::new(&p);
    let id = checked::FnId(
        p.functions
            .iter()
            .position(|f| f.name == "barrier")
            .unwrap(),
    );
    let b = build_function::<_, Generic>(&p, &env, id);
    b.verify(&VerifyContext::structured(&env)).unwrap();
    assert!(dump_body(&b.0, &env).contains("device Barrier { workgroup: true }"));
    let kernel_id = checked::FnId(
        p.functions
            .iter()
            .position(|f| f.name == "transpose")
            .unwrap(),
    );
    let kernel = build_function::<_, Generic>(&p, &env, kernel_id);
    kernel.verify(&VerifyContext::structured(&env)).unwrap();
    assert_ne!(kernel.0.stable_key.module_path, b.0.stable_key.module_path);
    assert!(kernel.0.semantics.calls.iter().any(
        |call| matches!(call.target,vero::mir::MirCallTarget::Function{id:callee,..} if callee==id)
    ));
}

const WORDS: &str = r#"pub trait Feed { fn next(mut self) -> Option[Result[Str, Str]] from self }
pub view struct Words { slot: Text, route: Str, key: Str }
impl Feed for Words {
    fn next(mut self) -> Option[Result[Str, Str]] from self {
        if self.key == "" { return Some(Ok(self.slot.str())) }
        return Some(Err(self.route))
    }
}
pub fn words(route: Str, key: Str) -> Words from (value route, value key)
    lends(next.Some.Err from value route) {
    return Words { slot: text("inline") catch _ => trap(), route, key }
}
"#;

#[test]
fn dynamic_index_publication() {
    let source = WORDS.to_owned()
        + r#"view struct Pair { inner: Words }
fn select(i: int) {
    var saved: Str = ""
    {
        let tmp = text("short") catch _ => trap()
        var a = [Pair { inner: words("r", "") }, Pair { inner: words("r", tmp.str()) }]
        saved = match a[i].inner.next() { Some(Err(s)) => s
            _ => trap() }
    }
    print(saved) catch _ => trap()
}
fn main() { select(1) }"#;
    verify_module(&check_and_specialize(&source));
}

#[test]
fn nested_mapper_lending() {
    let source = WORDS.replace("self.slot.str()", "self.route").replace(
        "next.Some.Err from value route",
        "next.Some.Ok from value route",
    ) + r#"trait Mapper { fn call(mut self, take x: Str) -> Str from (self, value x) }
view struct Label { label: Str }
fn label(s: Str) -> Label from value s lends(call from value s) { return Label { label: s } }
impl Mapper for Label {
    fn call(mut self, take x: Str) -> Str from (self, value x) {
        if x == "" { return self.label }
        return x
    }
}
struct Trim {}
impl Mapper for Trim { fn call(mut self, take item: Str) -> Str from value item { return item.trim() } }
view struct Nested[Q: Feed, F: Mapper, G: Mapper] { q: Q, f: F, g: G }
fn nest[Q: Feed, F: Mapper, G: Mapper](take q: Q, take f: F, take g: G) -> Nested[Q, F, G]
    from (value q, value f, value g)
    lends(next.Some.Ok from f.call(value x from g.call(value x from q.next.Some.Ok))) {
    return Nested { q: take q, f: take f, g: take g }
}
impl[Q: Feed, F: Mapper, G: Mapper] Feed for Nested[Q, F, G] {
    fn next(mut self) -> Option[Result[Str, Str]] from self {
        return match self.q.next() {
            Some(Ok(s)) => Some(Ok(self.f.call(self.g.call(take s))))
            _ => None
        }
    }
}
fn main() {
    let outer = text("outer")?
    var saved: Str = ""
    {
        var q = nest(words(outer.str(), ""), Trim {}, label("fallback"))
        saved = match q.next() { Some(Ok(s)) => s
            _ => trap() }
    }
    print(saved)?
}"#;
    verify_module(&check_and_specialize(&source));
}
