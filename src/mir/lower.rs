//! Type-parametric `CheckedBody -> MIR` builder (`Builder<E: MirTypeEnv>`).
//!
//! Generic and specialized bodies share a single lowering path. The environment
//! interprets checked types without consulting native layout or runtime tables.

mod comptime;
mod indexed;

use super::{
    AccessPlan, AggregateKind, Block, BlockId, Body, BodyOwner, CallArg, CallPlan, CaptureOperand,
    ComptimeBranchPlan, ComptimeLoopPlan, DeviceInst, DispatchArm, DispatchPlan, Edge,
    EnvironmentPlan, ExitSite, Generic, GenericTypeEnv, Inst, InstKind, Local, LocalId, LocalKind,
    LoopBound, MirBuiltinOp, MirCallTarget, MirComptimeExpr, MirComptimePredicate, MirConstant,
    MirConstantValue, MirModule, MirTy, MirTypeEnv, Obligation, ObligationKind, ObligationOp,
    OpenId, OpenPlan, OriginId, PendingExitId, PendingExitSpec, PendingRoute, PendingRouteSpec,
    Phase, Place, PlaceId, PlaceProjection, Region, RepeatLen, ResumePlan, ResumeTarget, Scope,
    ScopeId, StableBodyKey, StorePlan, StoreTarget, Structure, StructuredBody, Terminator,
    TrapPlan, ValueDef, ValueId, ValueKind, ValueProjection, YieldPlan,
};
use crate::checked::gpu::{GpuOp, GpuType};
use crate::checked::{
    Acquisition, BinaryOp, BuiltinOp, CallTarget, CheckedArgument, CheckedBlock, CheckedCondition,
    CheckedExpr, CheckedExprKind as Expr, CheckedLocal, CheckedLoopHead, CheckedParam,
    CheckedPattern, CheckedPatternKind as Pattern, CheckedPlace, CheckedProgram, CheckedStmt,
    CheckedTest, CleanupStep, ComptimePredicate, DeferId, Exit, ExprId, FnId,
    LocalId as CheckedLocalId, LoopId, ParamIntent, Projection, Type, UnaryOp, VariantId,
};
use crate::diag::Span;
use std::collections::{BTreeMap, BTreeSet};

/// Retain every checked function and test before target or type specialization.
pub fn build_generic_module(program: &CheckedProgram) -> MirModule<Type, Generic> {
    build_module(program, &GenericTypeEnv::new(program))
}

fn build_module<P: Phase>(
    program: &CheckedProgram,
    env: &impl MirTypeEnv<Ty = Type>,
) -> MirModule<Type, P> {
    let mut module = MirModule {
        device_functions: program.gpu.device_functions.clone(),
        entry: program.entry,
        ..Default::default()
    };
    for (idx, func) in program.functions.iter().enumerate() {
        if func.accessor.is_some() || func.boundary == crate::checked::FunctionBoundary::CImport {
            continue;
        }
        if !module.device_functions.contains(&FnId(idx)) {
            module.host_functions.insert(FnId(idx));
        }
        let body = build_function(program, env, FnId(idx));
        module.functions.insert(FnId(idx), body);
    }
    for (idx, test) in program.tests.iter().enumerate() {
        let body = build_test(program, env, idx, test);
        module.tests.insert(idx, body);
    }
    module
}

/// Build a single function's structured MIR body using any `MirTypeEnv`.
pub fn build_function<E: MirTypeEnv, P: Phase>(
    program: &CheckedProgram,
    env: &E,
    fn_id: FnId,
) -> StructuredBody<E::Ty, P> {
    let func = &program.functions[fn_id.0];
    let ret_ty = env.resolve_type(&func.call_type());
    let key = function_key(env, fn_id);
    let owner = BodyOwner::Function {
        id: fn_id,
        name: key.owner_name.clone(),
    };
    let mut builder = Builder::new(program, env, owner, ret_ty, func.params.len(), func.span);
    builder.body.stable_key = key;
    builder.bind_function_locals(&func.locals, &func.params, func.span);
    if !P::IS_SPECIALIZED
        && (func.is_builtin || program.deferred_bodies.contains(&fn_id))
        && func.body.statements.is_empty()
        && func.body.tail.is_none()
        && func.body.exit.is_none()
    {
        // Intrinsic and deferred library declarations have no executable body.
        // Preserve their identity without inventing a unit return.
        builder.terminate(Terminator::Unreachable);
    } else {
        builder.lower_root_block(&func.body, func.span);
    }
    builder.finish()
}

fn module_identity(program: &CheckedProgram, span: Span) -> (String, usize) {
    let module = program
        .modules
        .iter()
        .find(|m| m.files.contains(&span.file));
    let module_path = module
        .map(|m| {
            let path = std::path::Path::new(&m.module_id);
            if path.is_absolute() {
                path.file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned()
            } else {
                m.module_id.clone()
            }
        })
        .unwrap_or_default();
    let file = module
        .and_then(|m| m.files.iter().position(|f| *f == span.file))
        .unwrap_or_default();
    (module_path, file)
}

pub(crate) fn function_key<E: MirTypeEnv>(env: &E, id: FnId) -> StableBodyKey {
    let program = env.program();
    let func = &program.functions[id.0];
    let (module_path, file) = module_identity(program, func.span);
    let owner_name = if func.name.starts_with("closure@") {
        let ordinal = program.functions[..id.0]
            .iter()
            .filter(|f| f.name.starts_with("closure@") && f.span.file == func.span.file)
            .count();
        format!("closure@{file}:{ordinal}")
    } else {
        func.name.clone()
    };
    let params: Vec<_> = func
        .params
        .iter()
        .map(|p| (p.intent, env.format_ty(&env.resolve_type(&p.ty))))
        .collect();
    let signature_hash = crate::util::sha256_hex(
        format!(
            "fn:{:?}:{params:?}:{}",
            func.generics,
            env.format_ty(&env.resolve_type(&func.call_type()))
        )
        .as_bytes(),
    );
    StableBodyKey {
        module_path,
        owner_name,
        signature_hash,
    }
}

/// Build a single test's structured MIR body using any `MirTypeEnv`.
pub fn build_test<E: MirTypeEnv, P: Phase>(
    program: &CheckedProgram,
    env: &E,
    index: usize,
    test: &CheckedTest,
) -> StructuredBody<E::Ty, P> {
    let ret_ty = match &test.err_ty {
        Some(err) => env.resolve_type(&Type::result(Type::Void, err.clone())),
        None => env.void_ty(),
    };
    let owner = BodyOwner::Test {
        index,
        name: test.name.clone(),
    };
    let mut builder = Builder::new(program, env, owner, ret_ty, 0, test.span);
    builder.bind_function_locals(&test.locals, &[], test.span);
    builder.lower_root_block(&test.body, test.span);
    builder.finish()
}

/// Active loop targets inside the current lexical frame.
#[derive(Clone, Copy)]
struct LoopContext {
    temporary_depth: usize,
    continuing: BlockId,
    merge: BlockId,
}

/// Active accessor provider suspension frame while inlining an accessor body.
struct ProviderFrame<Ty> {
    activation: OpenId,
    pending_spec: PendingExitId,
    result_ty: Ty,
    caller_body: BlockId,
    /// Block receiving the yielded address (and optional site tag) at `caller_body`.
    caller_addr_param: ValueId,
    caller_site_param: Option<ValueId>,
    /// Block receiving the represented pending exit and optional accessor result.
    finish_block: BlockId,
    finish_pending_param: Option<ValueId>,
    finish_result_param: Option<ValueId>,
    /// If the provider itself is executing inside an enclosing caller's pending exit,
    /// track resume blocks created for each yield site.
    yield_resume_blocks: Vec<(u32, BlockId)>,
    next_site_index: u32,
    /// Local mapping for the provider frame (isolated from caller locals).
    saved_locals: BTreeMap<CheckedLocalId, LocalId>,
    saved_defers: BTreeMap<DeferId, (CheckedExpr, usize)>,
    saved_loops: BTreeMap<LoopId, LoopContext>,
    saved_gpu_scopes: Vec<(usize, LocalId)>,
    saved_backings: Vec<(ExprId, LocalId)>,
}

/// Active caller-side projection continuation while lowering the body of `WithProjection`.
struct CallerProjection {
    checked_binding: CheckedLocalId,
    pending_spec: PendingExitId,
    resume_entry_bb: BlockId,
    /// Route index in `pending_spec` for each early `Exit` crossing this activation.
    exit_routes: BTreeMap<Exit, u32>,
}

#[derive(PartialEq, Eq, PartialOrd, Ord)]
struct ExitKey {
    provider: Option<OpenId>,
    resumed: Option<ValueId>,
    exit: Exit,
    loop_target: Option<BlockId>,
    payload: Option<Type>,
    gpu_slots: BTreeSet<LocalId>,
}
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum CleanupAction {
    Drain(LocalId),
    Gpu(LocalId),
    Drop(LocalId),
    Release(ValueId),
    End(LocalId),
    Defer(DeferId),
}

pub(super) fn maybe_indirect_input(intent: ParamIntent, ty: &Type) -> bool {
    indirect_input(intent, ty)
        || (intent.access() == ParamIntent::Read
            && matches!(
                ty,
                Type::Param(_)
                    | Type::AssocProj { .. }
                    | Type::Opaque(..)
                    | Type::Callable(_)
                    | Type::Closure(_)
            ))
}

/// Shared by direct calls, inlined accessors and the native parameter ABI.
pub(crate) fn indirect_input(intent: ParamIntent, ty: &Type) -> bool {
    use crate::checked::{PoolKind, SyncKind, TableKind};
    if matches!(ty, Type::Dyn(_)) {
        return false;
    }
    intent.access() == ParamIntent::Mut
        || (intent.access() == ParamIntent::Read
            && matches!(
                ty,
                Type::Array { .. }
                    | Type::Sync(SyncKind::Atomic, _)
                    | Type::Tuple(_)
                    | Type::Struct(..)
                    | Type::Enum(..)
                    | Type::Option(_)
                    | Type::Result { .. }
                    | Type::Map { .. }
                    | Type::Table(TableKind::Owned, _)
                    | Type::Pool(PoolKind::Pool, _)
                    | Type::List(_)
                    | Type::Deque(_)
                    | Type::Box(_)
                    | Type::Scope
                    | Type::Arena
            ))
}

struct CancelDispatch {
    entry: BlockId,
    tail: BlockId,
    heads: BTreeSet<BlockId>,
}

type EarlyCleanupGroup = (Vec<CleanupStep>, Vec<(Exit, u32, BlockId)>);

/// Type-parametric `CheckedBody -> MIR` builder.
pub struct Builder<'p, 'e, E: MirTypeEnv, P: Phase> {
    program: &'p CheckedProgram,
    env: &'e E,
    type_subst: Vec<Type>,
    body: Body<E::Ty, P>,
    current: BlockId,
    terminated: bool,
    current_scope: ScopeId,
    local_map: BTreeMap<CheckedLocalId, LocalId>,
    defers: BTreeMap<DeferId, (CheckedExpr, usize)>,
    cleanup_blocks: BTreeMap<(usize, BlockId, CleanupAction), BlockId>,
    ordinary_exits: BTreeMap<ExitKey, (PendingExitId, BlockId)>,
    cancel_blocks: BTreeMap<(LocalId, BlockId, PendingExitId), BlockId>,
    cancel_dispatch: BTreeMap<(PendingExitId, BlockId, LocalId), CancelDispatch>,
    loops: BTreeMap<LoopId, LoopContext>,
    gpu_scopes: Vec<(usize, LocalId)>,
    reserved_gpu: BTreeMap<(Option<OpenId>, usize), LocalId>,
    cancel_contexts: BTreeMap<ExprId, LocalId>,
    // MIR emission position at completion, retained when a value is spilled.
    temporaries: BTreeMap<ExprId, (usize, CleanupAction)>,
    // Rvalues borrowed by an operand outlive the call, up to the enclosing
    // full-expression boundary. Local readiness handles conditional evaluation.
    backings: Vec<(ExprId, LocalId)>,
    provider_stack: Vec<ProviderFrame<E::Ty>>,
    caller_projections: Vec<CallerProjection>,
    /// Active pending exit flowing through a provider's resume path when an outer
    /// accessor resumes an inner accessor (`outer.nested()` resuming `self.slot.entry()`).
    active_resumed_pending: Option<(PendingExitId, ValueId)>,
}

impl<'p, 'e, E: MirTypeEnv, P: Phase> Builder<'p, 'e, E, P> {
    fn new(
        program: &'p CheckedProgram,
        env: &'e E,
        owner: BodyOwner,
        return_ty: E::Ty,
        param_count: usize,
        span: Span,
    ) -> Self {
        let mut body = Body::new(owner, return_ty, param_count);
        if matches!(body.owner, BodyOwner::Test { .. }) {
            body.stable_key.module_path = module_identity(program, span).0;
            body.stable_key.signature_hash = crate::util::sha256_hex(
                format!("test:{}", env.format_ty(&body.return_ty)).as_bytes(),
            );
        }
        let root_origin = body.source.push(span);
        let root_scope = body.scopes.push(Scope {
            parent: None,
            origin: root_origin,
        });
        let entry = body.blocks.push(Block {
            params: Vec::new(),
            instructions: Vec::new(),
            terminator: Terminator::Unreachable,
        });
        body.entry = entry;
        Self {
            program,
            env,
            body,
            type_subst: Vec::new(),
            current: entry,
            terminated: false,
            current_scope: root_scope,
            local_map: BTreeMap::new(),
            defers: BTreeMap::new(),
            cleanup_blocks: BTreeMap::new(),
            ordinary_exits: BTreeMap::new(),
            cancel_blocks: BTreeMap::new(),
            cancel_dispatch: BTreeMap::new(),
            loops: BTreeMap::new(),
            gpu_scopes: Vec::new(),
            reserved_gpu: BTreeMap::new(),
            cancel_contexts: BTreeMap::new(),
            temporaries: BTreeMap::new(),
            backings: Vec::new(),
            provider_stack: Vec::new(),
            caller_projections: Vec::new(),
            active_resumed_pending: None,
        }
    }

    fn subst_ty(&self, ty: &Type) -> Type {
        ty.substitute(&self.type_subst)
    }
    fn resolve_ty(&self, ty: &Type) -> E::Ty {
        if self.type_subst.is_empty() {
            self.env.resolve_type(ty)
        } else {
            self.env.resolve_type(&self.subst_ty(ty))
        }
    }
    fn indirect(&self, intent: ParamIntent, ty: &Type) -> bool {
        if self.env.is_generic() {
            maybe_indirect_input(intent, ty)
        } else {
            indirect_input(intent, ty)
        }
    }

    fn finish(mut self) -> StructuredBody<E::Ty, P> {
        if !self.terminated {
            if self.env.is_void(&self.body.return_ty) {
                self.terminate(Terminator::Return(None));
            } else {
                self.terminate(Terminator::Unreachable);
            }
        }
        StructuredBody(self.body)
    }

    fn origin(&mut self, span: Span) -> OriginId {
        self.body.source.push(span)
    }

    fn cleanup_block(&mut self) -> BlockId {
        let bb = self.new_block();
        if let Structure::Structured(tree) = &mut self.body.structure {
            tree.cleanup_entries.insert(bb);
        }
        bb
    }

    fn new_block(&mut self) -> BlockId {
        self.body.blocks.push(Block {
            params: Vec::new(),
            instructions: Vec::new(),
            terminator: Terminator::Unreachable,
        })
    }

    fn add_block_param(&mut self, bb: BlockId, ty: MirTy<E::Ty>, span: Span) -> ValueId {
        let origin = self.origin(span);
        let index = self.body.blocks[bb].params.len() as u32;
        let val = self.body.values.push(ValueDef {
            ty,
            kind: ValueKind::BlockParam { block: bb, index },
            origin,
        });
        self.body.blocks[bb].params.push(val);
        val
    }

    fn switch_to(&mut self, bb: BlockId) {
        self.current = bb;
        self.terminated = false;
    }

    fn emit_val(&mut self, kind: InstKind, ty: MirTy<E::Ty>, span: Span) -> ValueId {
        let origin = self.origin(span);
        let id = self.body.next_inst_id();
        let val = self.body.values.push(ValueDef {
            ty,
            kind: ValueKind::Inst {
                block: self.current,
                inst: id,
            },
            origin,
        });
        self.body.blocks[self.current].instructions.push(Inst {
            id,
            result: Some(val),
            kind,
            origin,
        });
        val
    }

    fn emit_void(&mut self, kind: InstKind, span: Span) {
        let origin = self.origin(span);
        let id = self.body.next_inst_id();
        self.body.blocks[self.current].instructions.push(Inst {
            id,
            result: None,
            kind,
            origin,
        });
    }

    fn terminate(&mut self, term: Terminator) {
        if !self.terminated {
            self.body.blocks[self.current].terminator = term;
            self.terminated = true;
        }
    }

    fn mark_region(&mut self, header: BlockId, region: Region) {
        if let Structure::Structured(tree) = &mut self.body.structure {
            tree.markers.insert(header, region);
        }
    }

    fn emit_const(&mut self, value: MirConstantValue, ty: E::Ty, span: Span) -> ValueId {
        let cid = self.body.semantics.constants.push(MirConstant {
            value,
            ty: ty.clone(),
        });
        self.emit_val(InstKind::Constant(cid), MirTy::Value(ty), span)
    }

    fn emit_unit(&mut self, span: Span) -> ValueId {
        let ty = self.env.void_ty();
        self.emit_const(MirConstantValue::Unit, ty, span)
    }

    fn emit_trap(&mut self, message: impl Into<String>, span: Span) {
        let origin = self.origin(span);
        let id = self.body.semantics.traps.push(TrapPlan {
            message: message.into(),
            origin,
        });
        self.terminate(Terminator::Trap(id));
    }

    fn bind_function_locals(
        &mut self,
        locals: &[CheckedLocal],
        params: &[CheckedParam],
        span: Span,
    ) {
        let mut param_by_local: BTreeMap<CheckedLocalId, (usize, ParamIntent)> = BTreeMap::new();
        for (idx, p) in params.iter().enumerate() {
            param_by_local.insert(p.local, (idx, p.intent));
        }
        for (idx, local) in locals.iter().enumerate() {
            let checked_id = CheckedLocalId(idx);
            let origin = self.origin(local.span);
            let ty = self.env.resolve_type(&local.ty);
            let kind = if let Some(&(param_idx, intent)) = param_by_local.get(&checked_id) {
                LocalKind::Param {
                    index: param_idx,
                    intent,
                }
            } else if matches!(local.ty, Type::Scope) {
                LocalKind::ScopeRegistrar
            } else {
                LocalKind::User
            };
            let mir_local = self.body.locals.push(Local {
                name: local.name.clone(),
                ty,
                kind,
                checked_local: Some(checked_id),
                mutable: local.mutable,
                borrowed: local.borrowed,
                origin,
            });
            self.local_map.insert(checked_id, mir_local);
        }
        let _ = span;
    }

    fn alloc_temp_local(&mut self, name: &str, ty: E::Ty, kind: LocalKind, span: Span) -> LocalId {
        let origin = self.origin(span);
        self.body.locals.push(Local {
            name: name.into(),
            ty,
            kind,
            checked_local: None,
            mutable: true,
            borrowed: false,
            origin,
        })
    }

    fn lower_root_block(&mut self, block: &CheckedBlock, span: Span) {
        if let Some(val) = self.lower_block(block)
            && !self.terminated
        {
            if self.env.is_void(&self.body.return_ty) {
                self.terminate(Terminator::Return(None));
            } else {
                self.terminate(Terminator::Return(Some(val)));
            }
        }
        let _ = span;
    }

    fn lower_block(&mut self, block: &CheckedBlock) -> Option<ValueId> {
        let parent_scope = self.current_scope;
        let origin = self.origin(block.span);
        let scope = self.body.scopes.push(Scope {
            parent: Some(parent_scope),
            origin,
        });
        self.current_scope = scope;

        let gpu_scope_id = block.cleanup.iter().find_map(|step| match step {
            CleanupStep::DrainGpu(id) => Some(*id),
            _ => None,
        });
        if let Some(id) = gpu_scope_id {
            let key = (self.provider_stack.last().map(|f| f.activation), id);
            let slot = self
                .reserved_gpu
                .remove(&key)
                .unwrap_or_else(|| self.alloc_gpu(id, block.span));
            self.body.obligations.push(Obligation {
                scope,
                kind: ObligationKind::GpuScope(slot),
            });
            self.emit_void(
                InstKind::Effect(ObligationOp::InitGpuScope { slot }),
                block.span,
            );
            self.gpu_scopes.push((id, slot));
        }

        let mut completed = true;
        for stmt in &block.statements {
            if self
                .full_expression(block.span, |this| this.lower_stmt(stmt))
                .is_none()
                || self.terminated
            {
                completed = false;
                break;
            }
        }

        let out = if completed {
            let val = match &block.tail {
                Some(tail) => self.full_expression(tail.span, |this| this.lower_expr(tail)),
                None => Some(self.emit_unit(block.span)),
            };
            if let Some(val) = val {
                if !self.terminated {
                    if let Some(exit) = block.exit {
                        self.lower_exit_transfer(
                            &block.cleanup,
                            exit,
                            Some(val),
                            block.tail.as_deref().map(|t| &t.ty),
                            block.span,
                        );
                        None
                    } else {
                        self.emit_normal_cleanup(&block.cleanup, block.span);
                        if self.terminated { None } else { Some(val) }
                    }
                } else {
                    None
                }
            } else {
                None
            }
        } else {
            None
        };

        if gpu_scope_id.is_some() {
            self.gpu_scopes.pop();
        }
        self.current_scope = parent_scope;
        out
    }

    fn lower_stmt(&mut self, stmt: &CheckedStmt) -> Option<()> {
        match stmt {
            CheckedStmt::Bind {
                pattern,
                value,
                otherwise,
            } => {
                let val = self.scrutinee(value, self.borrows(pattern))?;
                if let Pattern::Bind(id) = pattern.kind
                    && val.1.is_none()
                {
                    let root = self.local_map[&id];
                    let place = self.body.places.push(Place {
                        root,
                        ty: self.body.locals[root].ty.clone(),
                        projections: Box::new([]),
                    });
                    let store = self.body.semantics.stores.push(StorePlan {
                        target: StoreTarget::Place(place),
                        value: val.0,
                        op: None,
                        partial_init: false,
                    });
                    self.emit_void(InstKind::Store(store), value.span);
                    return Some(());
                }
                let yes = self.new_block();
                let no = self.new_block();
                self.lower_pattern_branch(pattern, val, yes, no, value.span);
                if let Some(else_block) = otherwise {
                    self.switch_to(no);
                    self.release_temp(value.id, value.span);
                    self.lower_block(else_block);
                    if !self.terminated {
                        self.terminate(Terminator::Unreachable);
                    }
                } else {
                    self.switch_to(no);
                    self.terminate(Terminator::Unreachable);
                }
                self.switch_to(yes);
                self.commit_pattern(pattern, val, value.id);
                Some(())
            }
            CheckedStmt::Assign { place, op, value } => {
                let partial = self.program.partial_initializations.contains(&value.id);
                if !partial
                    && op.is_none()
                    && let Some((src, lane, item)) = super::lane::lane_update(place, value)
                {
                    let receiver = self.lower_place(src)?;
                    let base = self.emit_val(
                        InstKind::AddressOf(receiver),
                        MirTy::PlaceRef(self.body.places[receiver].ty.clone()),
                        src.span,
                    );
                    let index = self.lower_expr(lane)?;
                    let item = self.lower_expr(item)?;
                    self.emit_void(
                        InstKind::StoreIndex {
                            base,
                            index,
                            value: item,
                            proven_in_bounds: true,
                        },
                        value.span,
                    );
                    return Some(());
                }
                if !partial
                    && op.is_none()
                    && let [Projection::Index(idx)] = place.projections.as_slice()
                    && let root = self.local_map[&place.root]
                    && self
                        .program
                        .gpu
                        .kind(self.env.checked_type(&self.body.locals[root].ty))
                        == Some(GpuType::MutSpan)
                {
                    // Plain assignment evaluates the RHS before its destination.
                    let rhs = self.lower_expr(value)?;
                    let ty = self.body.locals[root].ty.clone();
                    let receiver = self.body.places.push(Place {
                        root,
                        ty: ty.clone(),
                        projections: Box::new([]),
                    });
                    let base = self.emit_val(
                        InstKind::AddressOf(receiver),
                        MirTy::PlaceRef(ty),
                        place.span,
                    );
                    let index = self.lower_expr(idx)?;
                    self.emit_void(
                        InstKind::StoreIndex {
                            base,
                            index,
                            value: rhs,
                            proven_in_bounds: self.program.proven_indexes.contains(&idx.id),
                        },
                        place.span,
                    );
                    return Some(());
                }
                let (target, rhs) = if op.is_some() {
                    let p = self.lower_place(place)?;
                    let addr = self.emit_val(
                        InstKind::AddressOf(p),
                        MirTy::PlaceRef(self.body.places[p].ty.clone()),
                        place.span,
                    );
                    (StoreTarget::Address(addr), self.lower_expr(value)?)
                } else {
                    let rhs = self.lower_expr(value)?;
                    (StoreTarget::Place(self.lower_place(place)?), rhs)
                };
                let store_id = self.body.semantics.stores.push(StorePlan {
                    target,
                    value: rhs,
                    op: *op,
                    partial_init: partial,
                });
                self.emit_void(InstKind::Store(store_id), value.span);
                Some(())
            }
            CheckedStmt::Defer(id, expr) => {
                self.defers
                    .insert(*id, (expr.clone(), self.gpu_scopes.len()));
                Some(())
            }
            CheckedStmt::Yield(expr) => {
                let Expr::Place(place) = &expr.kind else {
                    unreachable!("checked yield must lend a direct place");
                };
                let mir_place = self.lower_place(place)?;
                let place_ty = self.body.places[mir_place].ty.clone();
                let addr = self.emit_val(
                    InstKind::AddressOf(mir_place),
                    MirTy::PlaceRef(place_ty),
                    expr.span,
                );
                self.emit_provider_yield(addr, expr.span);
                Some(())
            }
            CheckedStmt::YieldIfPresent(expr) => {
                let addr = self.lower_expr(expr)?;
                let activation = self
                    .provider_stack
                    .last()
                    .expect("builtin provider")
                    .activation;
                let open = &self.body.semantics.opens[activation];
                let failure = open.fallible.then(|| {
                    self.program.functions[open.accessor.0]
                        .result_header_err
                        .clone()
                        .unwrap()
                });
                if open.always && failure.is_none() {
                    self.lend_address(addr, expr.span);
                    return Some(());
                }
                let null_ptr = self.emit_const(
                    MirConstantValue::NullPtr,
                    self.resolve_ty(&expr.ty),
                    expr.span,
                );
                let is_hit = self.emit_val(
                    InstKind::Binary(BinaryOp::Ne, addr, null_ptr),
                    MirTy::Value(self.env.bool_ty()),
                    expr.span,
                );
                let lend_bb = self.new_block();
                let done_bb = self.new_block();
                let miss_bb = self.new_block();
                let merged = self.provider_merge(done_bb, true, expr.span);
                let header = self.current;
                self.mark_region(header, Region::Selection { merge: done_bb });
                self.terminate(Terminator::Branch {
                    condition: is_hit,
                    yes: Edge::goto(lend_bb),
                    no: Edge::goto(miss_bb),
                });
                self.switch_to(miss_bb);
                if let Some(error) = failure {
                    // Entry insertion consumes both inputs on refusal. A null slot
                    // returns AllocationError.Refused without entering the caller.
                    let Type::Enum(id, _) = &error else {
                        unreachable!()
                    };
                    let refused = self.emit_val(
                        InstKind::Aggregate(
                            AggregateKind::Variant(VariantId::Enum(*id, 0)),
                            Box::new([]),
                        ),
                        MirTy::Value(self.resolve_ty(&error)),
                        expr.span,
                    );
                    self.emit_final_transfer(Exit::Fail, Some(refused), expr.span);
                } else {
                    let miss = merged.map(|(s, _)| self.emit_miss_pending(s, expr.span));
                    self.terminate(Terminator::Goto(Edge::with_args(
                        done_bb,
                        miss.into_iter().collect::<Vec<_>>(),
                    )));
                }
                self.switch_to(lend_bb);
                self.lend_address(addr, expr.span);
                if !self.terminated {
                    let hit = merged.map(|(s, _)| self.provider_pending(s, expr.span));
                    self.terminate(Terminator::Goto(Edge::with_args(
                        done_bb,
                        hit.into_iter().collect::<Vec<_>>(),
                    )));
                }
                self.switch_to(done_bb);
                self.active_resumed_pending = merged;
                Some(())
            }
            CheckedStmt::Expression(expr) => {
                self.lower_expr(expr)?;
                self.release_temp(expr.id, expr.span);
                Some(())
            }
        }
    }

    fn lend_address(&mut self, address: ValueId, span: Span) {
        let provider = self.provider_stack.last().expect("builtin provider");
        let addr = self.emit_val(
            InstKind::PresentAddress {
                address,
                activation: provider.activation,
            },
            self.body.values[provider.caller_addr_param].ty.clone(),
            span,
        );
        self.emit_provider_yield(addr, span);
    }

    fn emit_provider_yield(&mut self, addr: ValueId, span: Span) {
        let resume_bb = self.new_block();
        let (activation, site_index, caller_body, needs_site_tag, pending_spec) = {
            let frame = self
                .provider_stack
                .last_mut()
                .expect("yield outside accessor provider");
            let site_index = frame.next_site_index;
            frame.next_site_index += 1;
            frame.yield_resume_blocks.push((site_index, resume_bb));
            let needs_site_tag = frame.caller_site_param.is_some();
            (
                frame.activation,
                site_index,
                frame.caller_body,
                needs_site_tag,
                frame.pending_spec,
            )
        };

        let mut args = vec![addr];
        if needs_site_tag {
            let tag = self.emit_const(
                MirConstantValue::Int(site_index as i128),
                self.env.int_ty(),
                span,
            );
            // Cast/record as SiteTag via constant value definition.
            self.body.values[tag].ty = MirTy::SiteTag(activation);
            args.push(tag);
        }

        let yield_id = self.body.semantics.yields.push(YieldPlan {
            activation,
            site_index,
            address: addr,
            caller_body: Edge::with_args(caller_body, args),
        });
        self.terminate(Terminator::AccessorYield(yield_id));

        // If this activation has a represented PendingExitSpec, the resume block
        // receives the caller's typed PendingExit as a block parameter so it
        // flows through provider cleanup cleanly in SSA form.
        let needs_pending_param =
            self.body.semantics.pending_specs[pending_spec].has_representation();
        if needs_pending_param {
            let p_param = self.add_block_param(resume_bb, MirTy::PendingExit(pending_spec), span);
            self.active_resumed_pending = Some((pending_spec, p_param));
        }
        self.switch_to(resume_bb);
    }

    fn lower_projection(&mut self, projection: &Projection) -> Option<PlaceProjection<E::Ty>> {
        Some(match projection {
            Projection::Field(i) => PlaceProjection::Field(*i),
            Projection::BoxPayload => PlaceProjection::DerefBox,
            Projection::Column(i, t) => PlaceProjection::Column(*i, self.resolve_ty(t)),
            Projection::Index(index) => PlaceProjection::Index {
                index: self.lower_expr(index)?,
                proven_in_bounds: self.program.proven_indexes.contains(&index.id),
            },
        })
    }

    fn lower_place(&mut self, place: &CheckedPlace) -> Option<PlaceId> {
        let root = self.local_map[&place.root];
        let mut projections = Vec::with_capacity(place.projections.len());
        for proj in &place.projections {
            projections.push(self.lower_projection(proj)?);
        }
        let ty = self.resolve_ty(&place.ty);
        Some(self.body.places.push(Place {
            root,
            projections: projections.into_boxed_slice(),
            ty,
        }))
    }

    fn full_expression<T>(
        &mut self,
        span: Span,
        lower: impl FnOnce(&mut Self) -> Option<T>,
    ) -> Option<T> {
        let depth = self.backings.len();
        let result = lower(self);
        while self.backings.len() > depth {
            let (_, local) = self.backings.pop().unwrap();
            if result.is_some() && !self.terminated {
                self.emit_void(InstKind::Effect(ObligationOp::DropLocal { local }), span);
            }
        }
        result
    }

    fn release_temp(&mut self, id: ExprId, span: Span) {
        let op = match self.temporaries.get(&id) {
            Some(&(_, CleanupAction::Release(value))) => ObligationOp::DropValue { value },
            Some(&(_, CleanupAction::Drop(local))) => ObligationOp::DropLocal { local },
            _ => return,
        };
        self.emit_void(InstKind::Effect(op), span);
    }

    fn lower_expr(&mut self, expr: &CheckedExpr) -> Option<ValueId> {
        let v = self.lower_expr_inner(expr)?;
        // Specialization retains native drop hooks, not the trait solver's
        // Copy environment. Let drop glue decide for aggregates and owners.
        if !matches!(
            expr.ty,
            Type::Void
                | Type::Never
                | Type::Str
                | Type::Bool
                | Type::F32
                | Type::F64
                | Type::Span(_)
                | Type::MutSpan(_)
        ) && expr.ty.integer_layout().is_none()
            && (!matches!(expr.kind, Expr::Place(_) | Expr::Project(..))
                || expr.acquisition == Some(Acquisition::Move))
        {
            self.temporaries
                .insert(expr.id, (self.body.values.len(), CleanupAction::Release(v)));
        }
        Some(v)
    }

    fn lower_expr_inner(&mut self, expr: &CheckedExpr) -> Option<ValueId> {
        let ty = self.resolve_ty(&expr.ty);
        match &expr.kind {
            Expr::Literal(c) => Some(self.emit_const(
                MirConstantValue::from_checked_typed(c, self.env.checked_type(&ty)),
                ty,
                expr.span,
            )),
            Expr::Const(id) => {
                let c = &self.program.consts[id.0];
                Some(self.emit_const(
                    MirConstantValue::from_checked_typed(&c.value, self.env.checked_type(&ty)),
                    ty,
                    expr.span,
                ))
            }
            Expr::ConstParam(i) => Some(self.emit_const(
                Self::const_operand(self.subst_ty(&Type::Param(*i)), self.env.checked_type(&ty)),
                ty,
                expr.span,
            )),
            Expr::ConstValue(e) => {
                let Type::Const(e) = self.subst_ty(&Type::Const(e.clone())) else {
                    unreachable!()
                };
                Some(self.emit_const(MirConstantValue::ConstExpr(e), ty, expr.span))
            }
            Expr::Place(place) => {
                // Direct indexed load when the final projection is `Index` to expose
                // explicit `LoadIndex` instructions for bounds verification & optimization.
                // For deeper projections keep the entire place so each step
                // retains its container type, not the final element type.
                if let [Projection::Index(idx_expr)] = place.projections.as_slice() {
                    let root = self.local_map[&place.root];
                    let base = self.body.places.push(Place {
                        root,
                        projections: Box::new([]),
                        ty: self.body.locals[root].ty.clone(),
                    });
                    let index = self.lower_expr(idx_expr)?;
                    let proven = self.program.proven_indexes.contains(&idx_expr.id);
                    return Some(self.emit_val(
                        InstKind::LoadIndex {
                            base,
                            index,
                            proven_in_bounds: proven,
                        },
                        MirTy::Value(ty),
                        expr.span,
                    ));
                }
                let mir_place = self.lower_place(place)?;
                let acq = expr.acquisition.unwrap_or(Acquisition::Copy);
                let access_id = self.body.semantics.accesses.push(AccessPlan {
                    place: mir_place,
                    acquisition: acq,
                });
                Some(self.emit_val(InstKind::Acquire(access_id), MirTy::Value(ty), expr.span))
            }
            Expr::Block(block) => self.lower_block(block),
            Expr::Scope {
                registrar,
                deadline,
                body,
            } => {
                let deadline_val = match deadline {
                    Some(d) => Some(self.lower_expr(d)?),
                    None => None,
                };
                if let Some(checked_reg) = registrar {
                    let reg_local = self.local_map[checked_reg];
                    self.body.obligations.push(Obligation {
                        scope: self.current_scope,
                        kind: ObligationKind::TaskScope(reg_local),
                    });
                    self.emit_void(
                        InstKind::Effect(ObligationOp::EnterScope {
                            registrar: reg_local,
                            deadline: deadline_val,
                        }),
                        expr.span,
                    );
                } else if let Some(dl) = deadline_val {
                    let slot = self.alloc_temp_local(
                        &format!("__cancel_{}", expr.id.0),
                        self.env.ptr_ty(),
                        LocalKind::CancelContext { expr_id: expr.id },
                        expr.span,
                    );
                    self.cancel_contexts.insert(expr.id, slot);
                    self.body.obligations.push(Obligation {
                        scope: self.current_scope,
                        kind: ObligationKind::CancelContext(slot),
                    });
                    self.emit_void(
                        InstKind::Effect(ObligationOp::EnterCancelContext { slot, deadline: dl }),
                        expr.span,
                    );
                }
                self.lower_block(body)
            }
            Expr::Spawn {
                registrar,
                task,
                direct,
            } => {
                let reg_val = self.lower_expr(registrar)?;
                let env_val = self.lower_expr(task)?;
                Some(self.emit_val(
                    InstKind::Spawn {
                        registrar: reg_val,
                        task_env: env_val,
                        direct: *direct,
                    },
                    MirTy::Value(ty),
                    expr.span,
                ))
            }
            Expr::Tuple(elems) => {
                let mut vals = Vec::with_capacity(elems.len());
                for e in elems {
                    vals.push(self.lower_expr(e)?);
                }
                Some(self.emit_val(
                    InstKind::Aggregate(AggregateKind::Tuple, vals.into_boxed_slice()),
                    MirTy::Value(ty),
                    expr.span,
                ))
            }
            Expr::Array(elems) => {
                let mut vals = Vec::with_capacity(elems.len());
                for e in elems {
                    vals.push(self.lower_expr(e)?);
                }
                Some(self.emit_val(
                    InstKind::Aggregate(AggregateKind::Array, vals.into_boxed_slice()),
                    MirTy::Value(ty),
                    expr.span,
                ))
            }
            Expr::Repeat(item, len_ty) => {
                let val = self.lower_expr(item)?;
                let len = self.subst_ty(len_ty);
                let count = match len.as_const_integer() {
                    Some(n) => RepeatLen::Concrete(n.try_into().expect("checked repeat length")),
                    None => RepeatLen::Symbolic(Box::new(len)),
                };
                if count == RepeatLen::Concrete(0) {
                    self.release_temp(item.id, item.span);
                }
                Some(self.emit_val(
                    InstKind::Aggregate(AggregateKind::Repeat(count), Box::new([val])),
                    MirTy::Value(ty),
                    expr.span,
                ))
            }
            Expr::Record(struct_id, fields) => {
                let mut ordered = vec![None; fields.len()];
                for (field_idx, field_expr) in fields {
                    let v = self.lower_expr(field_expr)?;
                    ordered[*field_idx] = Some(v);
                }
                let vals: Vec<ValueId> = ordered.into_iter().map(Option::unwrap).collect();
                Some(self.emit_val(
                    InstKind::Aggregate(AggregateKind::Record(*struct_id), vals.into_boxed_slice()),
                    MirTy::Value(ty),
                    expr.span,
                ))
            }
            Expr::Variant(variant, fields) => {
                let mut ordered = vec![None; fields.len()];
                for (field_idx, field_expr) in fields {
                    let v = self.lower_expr(field_expr)?;
                    ordered[*field_idx] = Some(v);
                }
                let vals: Vec<ValueId> = ordered.into_iter().map(Option::unwrap).collect();
                Some(self.emit_val(
                    InstKind::Aggregate(AggregateKind::Variant(*variant), vals.into_boxed_slice()),
                    MirTy::Value(ty),
                    expr.span,
                ))
            }
            Expr::Project(base, proj) => {
                if let Projection::Index(idx_expr) = proj {
                    let base_val = self.lower_expr(base)?;
                    let base_ty = self.resolve_ty(&base.ty);
                    let tmp = self.alloc_temp_local(
                        "__index_base",
                        base_ty.clone(),
                        LocalKind::Temp,
                        base.span,
                    );
                    let tmp_place = self.body.places.push(Place {
                        root: tmp,
                        projections: Box::new([]),
                        ty: base_ty,
                    });
                    let st = self.body.semantics.stores.push(StorePlan {
                        target: StoreTarget::Place(tmp_place),
                        value: base_val,
                        op: None,
                        partial_init: false,
                    });
                    self.emit_void(InstKind::Store(st), base.span);
                    let index = self.lower_expr(idx_expr)?;
                    let proven = self.program.proven_indexes.contains(&idx_expr.id);
                    return Some(self.emit_val(
                        InstKind::LoadIndex {
                            base: tmp_place,
                            index,
                            proven_in_bounds: proven,
                        },
                        MirTy::Value(ty),
                        expr.span,
                    ));
                }
                if !matches!(proj, Projection::Field(_))
                    || matches!(
                        base.ty,
                        Type::ArenaVal(_)
                            | Type::Pool(crate::checked::PoolKind::PoolView, _)
                            | Type::Tuple(_)
                            | Type::Struct(..)
                    )
                {
                    let parent = self.materialize(base)?;
                    let mut place = self.body.places[parent].clone();
                    let mut path = place.projections.into_vec();
                    path.push(self.lower_projection(proj)?);
                    place.projections = path.into_boxed_slice();
                    place.ty = ty.clone();
                    let place = self.body.places.push(place);
                    let access = self.body.semantics.accesses.push(AccessPlan {
                        place,
                        acquisition: expr.acquisition.unwrap_or(Acquisition::Copy),
                    });
                    return Some(self.emit_val(
                        InstKind::Acquire(access),
                        MirTy::Value(ty),
                        expr.span,
                    ));
                }
                let base_val = self.lower_expr(base)?;
                let Projection::Field(i) = proj else {
                    unreachable!()
                };
                let vp = ValueProjection::Field(*i);
                Some(self.emit_val(
                    InstKind::Project {
                        base: base_val,
                        projection: vp,
                    },
                    MirTy::Value(ty),
                    expr.span,
                ))
            }
            Expr::Closure(captures) => {
                let mut cap_ops = Vec::with_capacity(captures.len());
                for cap in captures {
                    // Formation transfers ownership independently of how the closure
                    // later accesses the captured field (e.g. a mutable moved owner).
                    let val = if let Expr::Place(p) = &cap.value.kind {
                        let place = self.lower_place(p)?;
                        let ty = self.body.places[place].ty.clone();
                        if matches!(cap.formation, Acquisition::Read | Acquisition::Mut) {
                            self.emit_val(
                                InstKind::AddressOf(place),
                                MirTy::PlaceRef(ty),
                                cap.value.span,
                            )
                        } else {
                            let access = self.body.semantics.accesses.push(AccessPlan {
                                place,
                                acquisition: cap.formation,
                            });
                            self.emit_val(
                                InstKind::Acquire(access),
                                MirTy::Value(ty),
                                cap.value.span,
                            )
                        }
                    } else {
                        self.lower_expr(&cap.value)?
                    };
                    cap_ops.push(CaptureOperand {
                        value: val,
                        intent: cap.intent,
                        acquisition: cap.formation,
                    });
                }
                let env_id = self.body.semantics.environments.push(EnvironmentPlan {
                    captures: cap_ops.into_boxed_slice(),
                    env_ty: ty.clone(),
                });
                Some(self.emit_val(
                    InstKind::MakeEnvironment(env_id),
                    MirTy::Value(ty),
                    expr.span,
                ))
            }
            Expr::FunctionAddress(fn_id, args) => Some(self.emit_const(
                MirConstantValue::FunctionAddress {
                    id: *fn_id,
                    type_args: args.iter().map(|t| self.subst_ty(t)).collect(),
                },
                ty,
                expr.span,
            )),
            Expr::Unary(op, inner) => {
                let val = self.lower_expr(inner)?;
                Some(self.emit_val(InstKind::Unary(*op, val), MirTy::Value(ty), expr.span))
            }
            Expr::Binary(op @ (BinaryOp::And | BinaryOp::Or), lhs, rhs) => {
                let lv = self.lower_expr(lhs)?;
                let rhs_bb = self.new_block();
                let merge_bb = self.new_block();
                let header = self.current;
                let res_param = self.add_block_param(merge_bb, MirTy::Value(ty.clone()), expr.span);
                self.mark_region(header, Region::Selection { merge: merge_bb });
                let short_val =
                    self.emit_const(MirConstantValue::Bool(*op == BinaryOp::Or), ty, expr.span);
                if *op == BinaryOp::And {
                    self.terminate(Terminator::Branch {
                        condition: lv,
                        yes: Edge::goto(rhs_bb),
                        no: Edge::with_args(merge_bb, [short_val]),
                    });
                } else {
                    self.terminate(Terminator::Branch {
                        condition: lv,
                        yes: Edge::with_args(merge_bb, [short_val]),
                        no: Edge::goto(rhs_bb),
                    });
                }
                self.switch_to(rhs_bb);
                if let Some(rv) = self.lower_expr(rhs)
                    && !self.terminated
                {
                    self.terminate(Terminator::Goto(Edge::with_args(merge_bb, [rv])));
                }
                self.switch_to(merge_bb);
                Some(res_param)
            }
            Expr::Binary(op, lhs, rhs) => {
                let lv = self.lower_expr(lhs)?;
                let rv = self.lower_expr(rhs)?;
                Some(self.emit_val(InstKind::Binary(*op, lv, rv), MirTy::Value(ty), expr.span))
            }
            Expr::Range {
                inclusive,
                start,
                end,
            } => {
                let s = match start {
                    Some(e) => self.lower_expr(e)?,
                    None => self.emit_const(MirConstantValue::Int(0), self.env.int_ty(), expr.span),
                };
                let (e_val, open) = match end {
                    Some(e) => (self.lower_expr(e)?, false),
                    None => (
                        self.emit_const(MirConstantValue::Int(0), self.env.int_ty(), expr.span),
                        true,
                    ),
                };
                let inc = self.emit_const(
                    MirConstantValue::Bool(*inclusive),
                    self.env.bool_ty(),
                    expr.span,
                );
                let op_v =
                    self.emit_const(MirConstantValue::Bool(open), self.env.bool_ty(), expr.span);
                Some(self.emit_val(
                    InstKind::Aggregate(
                        AggregateKind::Range {
                            inclusive: *inclusive,
                            open,
                        },
                        Box::new([s, e_val, inc, op_v]),
                    ),
                    MirTy::Value(ty),
                    expr.span,
                ))
            }
            Expr::Call(target, args) => self.lower_call(target, args, &expr.ty, expr.span),
            Expr::Propagate {
                value,
                failure,
                cleanup,
            } => {
                let scrutinee = self.lower_expr(value)?;
                let (ok_var, err_var, err_ty) = match &value.ty {
                    Type::Result { err, .. } => (VariantId::Ok, VariantId::Err, Some(err.as_ref())),
                    Type::Option(_) => (VariantId::Some, VariantId::None, None),
                    _ => unreachable!("checked propagate on non-Result/Option"),
                };
                let is_ok = self.emit_val(
                    InstKind::IsVariant {
                        value: scrutinee,
                        variant: ok_var,
                    },
                    MirTy::Value(self.env.bool_ty()),
                    expr.span,
                );
                let ok_bb = self.new_block();
                let err_bb = self.new_block();
                let header = self.current;
                self.mark_region(header, Region::Selection { merge: ok_bb });
                self.terminate(Terminator::Branch {
                    condition: is_ok,
                    yes: Edge::goto(ok_bb),
                    no: Edge::goto(err_bb),
                });

                self.switch_to(err_bb);
                let err_payload = if let Some(ety) = err_ty {
                    let ety_mir = self.resolve_ty(ety);
                    Some(self.emit_val(
                        InstKind::VariantField {
                            value: scrutinee,
                            variant: err_var,
                            field: 0,
                        },
                        MirTy::Value(ety_mir),
                        expr.span,
                    ))
                } else {
                    None
                };
                let exit = failure.unwrap_or(if err_ty.is_some() {
                    Exit::Fail
                } else {
                    Exit::ReturnNone
                });
                self.lower_exit_transfer(cleanup, exit, err_payload, err_ty, expr.span);

                self.switch_to(ok_bb);
                let ok_val = if self.env.is_void(&ty) {
                    self.emit_unit(expr.span)
                } else {
                    self.emit_val(
                        InstKind::VariantField {
                            value: scrutinee,
                            variant: ok_var,
                            field: 0,
                        },
                        MirTy::Value(ty),
                        expr.span,
                    )
                };
                Some(ok_val)
            }
            Expr::Catch(value, arm) => {
                let (scrutinee, source) = self.scrutinee(value, self.borrows(&arm.pattern))?;
                let is_ok = self.emit_val(
                    InstKind::IsVariant {
                        value: scrutinee,
                        variant: VariantId::Ok,
                    },
                    MirTy::Value(self.env.bool_ty()),
                    expr.span,
                );
                let ok_bb = self.new_block();
                let err_bb = self.new_block();
                let merge_bb = self.new_block();
                let header = self.current;
                self.mark_region(header, Region::Selection { merge: merge_bb });
                let result_param = (!self.env.is_void(&ty))
                    .then(|| self.add_block_param(merge_bb, MirTy::Value(ty.clone()), expr.span));

                self.terminate(Terminator::Branch {
                    condition: is_ok,
                    yes: Edge::goto(ok_bb),
                    no: Edge::goto(err_bb),
                });

                self.switch_to(ok_bb);
                let ok_val = if self.env.is_void(&ty) {
                    None
                } else {
                    Some(self.emit_val(
                        InstKind::VariantField {
                            value: scrutinee,
                            variant: VariantId::Ok,
                            field: 0,
                        },
                        MirTy::Value(ty.clone()),
                        expr.span,
                    ))
                };
                self.terminate(Terminator::Goto(match ok_val {
                    Some(v) => Edge::with_args(merge_bb, [v]),
                    None => Edge::goto(merge_bb),
                }));

                self.switch_to(err_bb);
                let err_ty = match &value.ty {
                    Type::Result { err, .. } => self.resolve_ty(err),
                    _ => unreachable!("checked catch on Result"),
                };
                let err_val = self.emit_val(
                    InstKind::VariantField {
                        value: scrutinee,
                        variant: VariantId::Err,
                        field: 0,
                    },
                    MirTy::Value(err_ty),
                    expr.span,
                );
                let matched_bb = self.new_block();
                let nomatch_bb = self.new_block();
                let err_place = self.project_pattern(
                    source,
                    PlaceProjection::VariantPayload {
                        variant: VariantId::Err,
                        field: 0,
                    },
                    &arm.pattern,
                );
                self.lower_pattern_branch(
                    &arm.pattern,
                    (err_val, err_place),
                    matched_bb,
                    nomatch_bb,
                    arm.body.span,
                );
                self.switch_to(nomatch_bb);
                self.terminate(Terminator::Unreachable);

                self.switch_to(matched_bb);
                self.commit_pattern(&arm.pattern, (err_val, err_place), value.id);
                if let Some(arm_val) =
                    self.full_expression(arm.body.span, |this| this.lower_expr(&arm.body))
                    && !self.terminated
                {
                    self.emit_normal_cleanup(&arm.cleanup, arm.body.span);
                    if !self.terminated {
                        self.terminate(Terminator::Goto(match result_param {
                            Some(_) => Edge::with_args(merge_bb, [arm_val]),
                            None => Edge::goto(merge_bb),
                        }));
                    }
                }

                self.switch_to(merge_bb);
                Some(result_param.unwrap_or_else(|| self.emit_unit(expr.span)))
            }
            Expr::Coalesce(opt_expr, fallback_expr) => {
                let opt = self.lower_expr(opt_expr)?;
                let is_some = self.emit_val(
                    InstKind::IsVariant {
                        value: opt,
                        variant: VariantId::Some,
                    },
                    MirTy::Value(self.env.bool_ty()),
                    expr.span,
                );
                let some_bb = self.new_block();
                let none_bb = self.new_block();
                let merge_bb = self.new_block();
                let header = self.current;
                self.mark_region(header, Region::Selection { merge: merge_bb });
                let result_param = (!self.env.is_void(&ty))
                    .then(|| self.add_block_param(merge_bb, MirTy::Value(ty.clone()), expr.span));

                self.terminate(Terminator::Branch {
                    condition: is_some,
                    yes: Edge::goto(some_bb),
                    no: Edge::goto(none_bb),
                });

                self.switch_to(some_bb);
                let some_val = self.emit_val(
                    InstKind::VariantField {
                        value: opt,
                        variant: VariantId::Some,
                        field: 0,
                    },
                    MirTy::Value(ty.clone()),
                    expr.span,
                );
                self.terminate(Terminator::Goto(match result_param {
                    Some(_) => Edge::with_args(merge_bb, [some_val]),
                    None => Edge::goto(merge_bb),
                }));

                self.switch_to(none_bb);
                if let Some(fb) = self.lower_expr(fallback_expr)
                    && !self.terminated
                {
                    self.terminate(Terminator::Goto(match result_param {
                        Some(_) => Edge::with_args(merge_bb, [fb]),
                        None => Edge::goto(merge_bb),
                    }));
                }
                self.switch_to(merge_bb);
                Some(result_param.unwrap_or_else(|| self.emit_unit(expr.span)))
            }
            Expr::If(cond, then_block, else_expr, then_cleanup) => {
                let then_bb = self.new_block();
                let else_bb = self.new_block();
                let merge_bb = self.new_block();
                let result_param = (!self.env.is_void(&ty))
                    .then(|| self.add_block_param(merge_bb, MirTy::Value(ty.clone()), expr.span));

                // If we are inside a represented provider frame and either branch yields,
                // merge the provider's PendingExit across `merge_bb` in pure SSA form.
                let active_provider_spec = self
                    .provider_stack
                    .last()
                    .map(|pf| pf.pending_spec)
                    .filter(|&ps| self.body.semantics.pending_specs[ps].has_representation());
                let pre_pending = self.active_resumed_pending;
                let branch_yields = active_provider_spec.is_some()
                    && (count_yields_in_block(then_block) > 0
                        || else_expr
                            .as_deref()
                            .is_some_and(|e| count_yields_in_expr(e) > 0));
                let merge_pending_param = if branch_yields {
                    let ps = active_provider_spec.unwrap();
                    Some((
                        ps,
                        self.add_block_param(merge_bb, MirTy::PendingExit(ps), expr.span),
                    ))
                } else {
                    None
                };

                self.lower_condition(cond, then_bb, else_bb, expr.span, merge_bb)?;

                let mut any_merge = false;
                self.switch_to(then_bb);
                self.active_resumed_pending = pre_pending;
                if let Some(tv) = self.lower_block(then_block)
                    && !self.terminated
                {
                    self.emit_normal_cleanup(then_cleanup, then_block.span);
                    if !self.terminated {
                        let mut args = Vec::new();
                        if result_param.is_some() {
                            args.push(tv);
                        }
                        if let Some((ps, _)) = merge_pending_param {
                            let p_val = self
                                .active_resumed_pending
                                .filter(|&(s, _)| s == ps)
                                .map(|(_, v)| v)
                                .unwrap_or_else(|| self.emit_miss_pending(ps, expr.span));
                            args.push(p_val);
                        }
                        self.terminate(Terminator::Goto(Edge::with_args(merge_bb, args)));
                        any_merge = true;
                    }
                }

                self.switch_to(else_bb);
                self.active_resumed_pending = pre_pending;
                match else_expr {
                    Some(e) => {
                        if let Some(ev) = self.lower_expr(e)
                            && !self.terminated
                        {
                            let mut args = Vec::new();
                            if result_param.is_some() {
                                args.push(ev);
                            }
                            if let Some((ps, _)) = merge_pending_param {
                                let p_val = self
                                    .active_resumed_pending
                                    .filter(|&(s, _)| s == ps)
                                    .map(|(_, v)| v)
                                    .unwrap_or_else(|| self.emit_miss_pending(ps, expr.span));
                                args.push(p_val);
                            }
                            self.terminate(Terminator::Goto(Edge::with_args(merge_bb, args)));
                            any_merge = true;
                        }
                    }
                    None => {
                        let mut args = Vec::new();
                        if let Some((ps, _)) = merge_pending_param {
                            let p_val = self
                                .active_resumed_pending
                                .filter(|&(s, _)| s == ps)
                                .map(|(_, v)| v)
                                .unwrap_or_else(|| self.emit_miss_pending(ps, expr.span));
                            args.push(p_val);
                        }
                        self.terminate(Terminator::Goto(Edge::with_args(merge_bb, args)));
                        any_merge = true;
                    }
                }

                if any_merge {
                    self.switch_to(merge_bb);
                    if let Some((ps, p_param)) = merge_pending_param {
                        self.active_resumed_pending = Some((ps, p_param));
                    } else {
                        self.active_resumed_pending = pre_pending;
                    }
                    Some(result_param.unwrap_or_else(|| self.emit_unit(expr.span)))
                } else {
                    self.terminated = true;
                    None
                }
            }
            Expr::Match(scrutinee_expr, arms) => {
                let scrutinee = self.scrutinee(
                    scrutinee_expr,
                    arms.iter().any(|a| self.borrows(&a.pattern)),
                )?;
                let merge_bb = self.new_block();
                let result_param = (!self.env.is_void(&ty))
                    .then(|| self.add_block_param(merge_bb, MirTy::Value(ty.clone()), expr.span));

                // The match encloses a chain of refutable tests. Each test's
                // failure rejoins at the next arm; the whole chain joins here.
                self.mark_selection(merge_bb);
                let first_test = self.new_block();
                self.terminate(Terminator::Goto(Edge::goto(first_test)));
                self.switch_to(first_test);
                let pre_pending = self.active_resumed_pending;
                let merged = self.provider_merge(
                    merge_bb,
                    arms.iter().any(|a| count_yields_in_expr(&a.body) > 0),
                    expr.span,
                );
                let mut any_merge = false;
                for arm in arms {
                    self.active_resumed_pending = pre_pending;
                    let matched_bb = self.new_block();
                    let next_bb = self.new_block();
                    self.lower_pattern_branch(
                        &arm.pattern,
                        scrutinee,
                        matched_bb,
                        next_bb,
                        arm.body.span,
                    );

                    self.switch_to(matched_bb);
                    if let Some(guard) = &arm.guard {
                        let gval =
                            self.full_expression(guard.span, |this| this.lower_expr(guard))?;
                        let body_bb = self.new_block();
                        // Like a refutable pattern, a failed guard resumes at
                        // the next arm. Success exits to the match merge.
                        self.mark_selection(next_bb);
                        self.terminate(Terminator::Branch {
                            condition: gval,
                            yes: Edge::goto(body_bb),
                            no: Edge::goto(next_bb),
                        });
                        self.switch_to(body_bb);
                    }
                    self.commit_pattern(&arm.pattern, scrutinee, scrutinee_expr.id);
                    if let Some(val) = self.lower_expr(&arm.body)
                        && !self.terminated
                    {
                        self.emit_normal_cleanup(&arm.cleanup, arm.body.span);
                        if !self.terminated {
                            let mut args: Vec<_> = result_param.map(|_| val).into_iter().collect();
                            if let Some((spec, _)) = merged {
                                args.push(self.provider_pending(spec, expr.span));
                            }
                            self.terminate(Terminator::Goto(Edge::with_args(merge_bb, args)));
                            any_merge = true;
                        }
                    }
                    self.switch_to(next_bb);
                }
                if !self.terminated {
                    self.terminate(Terminator::Unreachable);
                }

                if any_merge {
                    self.switch_to(merge_bb);
                    self.active_resumed_pending = merged.or(pre_pending);
                    Some(result_param.unwrap_or_else(|| self.emit_unit(expr.span)))
                } else {
                    self.terminated = true;
                    None
                }
            }
            Expr::Loop(loop_id, head, body, cleanup) => {
                self.lower_loop(*loop_id, head, body, cleanup, &ty, expr.span)
            }
            Expr::WithProjection {
                accessor,
                args,
                binding,
                body,
                otherwise,
                type_args,
            } => self.lower_with_projection(
                *accessor,
                type_args,
                args,
                *binding,
                body,
                otherwise.as_deref(),
                &expr.ty,
                expr.span,
            ),
            Expr::Transfer {
                exit,
                value,
                cleanup,
            } => {
                // `return f()?` forwards both variants unchanged when their
                // cleanup paths agree. Keep the full result as the outgoing
                // value so recursive tail calls don't unpack and rebuild it.
                if *exit == Exit::ReturnOk
                    && self.provider_stack.is_empty()
                    && self.caller_projections.is_empty()
                    && let Some(v) = value
                    && let Expr::Propagate {
                        value: inner,
                        failure: None | Some(Exit::Fail),
                        cleanup: on_error,
                    } = &v.kind
                    && on_error == cleanup
                    // Equal steps can still observe the exit kind (e.g. GPU receipts).
                    && cleanup.iter().all(|step| matches!(step,
                        CleanupStep::ProtectOutgoing | CleanupStep::DropInitialized(_)))
                    && matches!(inner.ty, Type::Result { .. })
                    && self.resolve_ty(&inner.ty) == self.body.return_ty
                {
                    let result = self.lower_expr(inner)?;
                    self.lower_exit_transfer(
                        cleanup,
                        Exit::Return,
                        Some(result),
                        Some(&inner.ty),
                        expr.span,
                    );
                    return None;
                }
                let payload = match value {
                    Some(v) => Some(self.lower_expr(v)?),
                    None => None,
                };
                self.lower_exit_transfer(
                    cleanup,
                    *exit,
                    payload,
                    value.as_deref().map(|v| &v.ty),
                    expr.span,
                );
                None
            }
        }
    }

    fn prepare_argument(
        &mut self,
        arg: &CheckedArgument,
        ty: &Type,
        indirect: bool,
    ) -> Option<ValueId> {
        if matches!(arg.acquisition, Acquisition::Span | Acquisition::MutSpan)
            && let Type::Array { elem, .. } | Type::List(elem) = ty
        {
            let place = self.materialize(&arg.value)?;
            let mutable = arg.acquisition == Acquisition::MutSpan;
            let ty = if mutable {
                Type::MutSpan(elem.clone())
            } else {
                Type::Span(elem.clone())
            };
            Some(self.emit_val(
                InstKind::MakeSpan { place, mutable },
                MirTy::Value(self.env.resolve_type(&ty)),
                arg.value.span,
            ))
        } else if indirect {
            let place = self.materialize(&arg.value)?;
            let ty = self.body.places[place].ty.clone();
            Some(self.emit_val(
                InstKind::AddressOf(place),
                MirTy::PlaceRef(ty),
                arg.value.span,
            ))
        } else {
            self.lower_expr(&arg.value)
        }
    }

    fn lower_call(
        &mut self,
        target: &CallTarget,
        args: &[CheckedArgument],
        result_ty: &Type,
        span: Span,
    ) -> Option<ValueId> {
        // Explicit trap diverges cleanly without falling through to a merge block.
        if matches!(target, CallTarget::Builtin(BuiltinOp::Trap)) {
            self.emit_trap("explicit trap", span);
            return None;
        }
        // Handle GPU barrier directly as a structured device instruction when present.
        if let CallTarget::Builtin(BuiltinOp::Gpu(crate::checked::gpu::GpuOp::Sync)) = target {
            self.emit_void(
                InstKind::Device(DeviceInst::Barrier { workgroup: true }),
                span,
            );
            return Some(self.emit_unit(span));
        }

        let mir_ret = self.resolve_ty(result_ty);
        let mut mir_target = match target {
            CallTarget::Function(id, type_args) => MirCallTarget::Function {
                id: *id,
                type_args: type_args.iter().map(|t| self.resolve_ty(t)).collect(),
            },
            CallTarget::TraitMethod {
                trait_id,
                method_index,
                receiver_ty,
                trait_args,
                fn_args,
            } => MirCallTarget::TraitMethod {
                trait_id: *trait_id,
                method_index: *method_index,
                receiver_ty: self.resolve_ty(receiver_ty),
                trait_args: trait_args.iter().map(|t| self.resolve_ty(t)).collect(),
                fn_args: fn_args.iter().map(|t| self.resolve_ty(t)).collect(),
            },
            CallTarget::Callable { callee, direct, .. } => {
                let cv = self.lower_expr(callee)?;
                if callee
                    .ty
                    .boxed_callable()
                    .is_some_and(|sig| sig.mode != crate::checked::CallableMode::Once)
                    && !matches!(callee.kind, Expr::Place(_))
                    && self.temporaries.contains_key(&callee.id)
                {
                    self.spill_backing(callee, cv);
                }
                MirCallTarget::Callable {
                    callee: cv,
                    direct: *direct,
                }
            }
            // The intrinsic declaration has no lexical registrar. Actual calls
            // carry the caller's checked drain obligation.
            CallTarget::Builtin(op @ BuiltinOp::Gpu(GpuOp::Download))
                if self.env.is_generic()
                    && matches!(self.body.owner,BodyOwner::Function{id,..} if self.program.functions[id.0].is_builtin)
                    && self.gpu_scopes.is_empty() =>
            {
                MirCallTarget::Builtin(MirBuiltinOp::Checked(op.clone()))
            }
            CallTarget::Builtin(BuiltinOp::Gpu(GpuOp::Download)) => {
                let &(_, registrar) = self.gpu_scopes.last().expect("checked readback scope");
                MirCallTarget::Builtin(MirBuiltinOp::GpuDownload { registrar })
            }
            CallTarget::Builtin(BuiltinOp::GpuSubmit(kernel, _))
            | CallTarget::Builtin(BuiltinOp::Gpu(crate::checked::gpu::GpuOp::Submit(kernel))) => {
                let &(_, registrar) = self.gpu_scopes.last().expect("checked submission scope");
                MirCallTarget::Builtin(MirBuiltinOp::GpuSubmit {
                    registrar,
                    kernel: *kernel,
                    types: match target {
                        CallTarget::Builtin(BuiltinOp::GpuSubmit(_, types)) => {
                            types.iter().map(|t| self.subst_ty(t)).collect()
                        }
                        _ => Vec::new(), // Specialized kernel already carries its arguments.
                    },
                })
            }
            CallTarget::Builtin(op) => {
                let mut op = op.clone();
                if let BuiltinOp::Raw(crate::checked::RawOp::Offset(t))
                | BuiltinOp::Print { sink: Some(t), .. } = &mut op
                {
                    *t = self.subst_ty(t);
                }
                MirCallTarget::Builtin(MirBuiltinOp::Checked(op))
            }
            CallTarget::DynMethod {
                slot,
                params,
                strip_never_error,
                ..
            } => MirCallTarget::DynMethod {
                slot: *slot,
                params: params
                    .iter()
                    .map(|p| (p.intent, self.resolve_ty(&p.ty)))
                    .collect(),
                strip_never_error: *strip_never_error,
            },
            CallTarget::Erase(kind) => {
                use crate::checked::Erasure;
                MirCallTarget::Erase(match kind {
                    Erasure::Reborrow => super::ErasureKind::Reborrow,
                    Erasure::Native(i) => super::ErasureKind::Native(*i),
                    Erasure::Concrete(dt) => {
                        super::ErasureKind::Concrete(Box::new(dt.map_types(|t| self.subst_ty(t))))
                    }
                    Erasure::Callable(sig) => {
                        super::ErasureKind::Callable(Box::new(sig.map_types(|t| self.subst_ty(t))))
                    }
                })
            }
        };

        // Intrinsics have their own operand contracts. Atomic operations
        // borrow storage just like calls through the native parameter ABI.
        let borrow_inputs = match target {
            CallTarget::Builtin(op) => {
                matches!(op, BuiltinOp::Sync(crate::checked::SyncOp::Atomic(_)))
            }
            _ => true,
        };
        let mut call_args = Vec::with_capacity(args.len());
        for arg in args {
            let is_pack_spread = self.program.pack_uses.contains(&arg.value.id);
            let substituted = (!self.type_subst.is_empty()).then(|| self.subst_ty(&arg.value.ty));
            let arg_ty = substituted.as_ref().unwrap_or(&arg.value.ty);
            let val = match (arg_ty, arg.acquisition) {
                _ if is_pack_spread => self.lower_expr(&arg.value)?,
                _ if arg.parameter == 2
                    && matches!(
                        target,
                        CallTarget::Builtin(BuiltinOp::Map(
                            crate::checked::MapOp::EntryOrInsert,
                            _
                        ))
                    )
                    && matches!(arg.value.kind, Expr::Call(CallTarget::Callable { .. }, _)) =>
                {
                    let Expr::Call(CallTarget::Callable { callee, direct, .. }, params) =
                        &arg.value.kind
                    else {
                        unreachable!()
                    };
                    debug_assert!(params.is_empty());
                    let CallTarget::Builtin(BuiltinOp::Map(_, dispatch)) = target else {
                        unreachable!()
                    };
                    mir_target = MirCallTarget::Builtin(MirBuiltinOp::MapEntryFactory {
                        dispatch: dispatch.map(|d| (d.hash, d.equal)),
                        direct: *direct,
                    });
                    self.lower_expr(callee)?
                }
                (ty, acquisition) => {
                    let indirect = acquisition == Acquisition::Mut
                        || (borrow_inputs
                            && matches!(acquisition, Acquisition::Read | Acquisition::MatchRead)
                            && self.indirect(ParamIntent::Read, ty));
                    self.prepare_argument(arg, ty, indirect)?
                }
            };
            self.retain_read_argument(arg);
            call_args.push(CallArg {
                is_pack_spread,
                parameter: arg.parameter,
                value: val,
                acquisition: arg.acquisition,
            });
        }

        // Handle TaskJoin directly as JoinTask instruction.
        if matches!(target, CallTarget::Builtin(BuiltinOp::TaskJoin)) && call_args.len() == 1 {
            return Some(self.emit_val(
                InstKind::JoinTask(call_args[0].value),
                MirTy::Value(mir_ret),
                span,
            ));
        }

        let call_id = self.body.semantics.calls.push(CallPlan {
            target: mir_target,
            args: call_args.into_boxed_slice(),
            return_ty: mir_ret.clone(),
        });
        if matches!(self.env.checked_type(&mir_ret), Type::Never) {
            self.emit_void(InstKind::Call(call_id), span);
            self.terminate(Terminator::Unreachable);
            return None;
        }
        let result = if self.env.is_void(&mir_ret) {
            self.emit_void(InstKind::Call(call_id), span);
            self.emit_unit(span)
        } else {
            self.emit_val(InstKind::Call(call_id), MirTy::Value(mir_ret), span)
        };
        Some(result)
    }

    fn provider_merge(
        &mut self,
        bb: BlockId,
        yields: bool,
        span: Span,
    ) -> Option<(PendingExitId, ValueId)> {
        let spec = self.provider_stack.last()?.pending_spec;
        (yields && self.body.semantics.pending_specs[spec].has_representation()).then(|| {
            (
                spec,
                self.add_block_param(bb, MirTy::PendingExit(spec), span),
            )
        })
    }
    fn provider_pending(&mut self, spec: PendingExitId, span: Span) -> ValueId {
        self.active_resumed_pending
            .filter(|(s, _)| *s == spec)
            .map(|(_, v)| v)
            .unwrap_or_else(|| self.emit_miss_pending(spec, span))
    }
    fn emit_miss_pending(&mut self, spec: PendingExitId, span: Span) -> ValueId {
        let miss_idx = self.body.semantics.pending_specs[spec]
            .routes
            .iter()
            .position(|r| r.route == PendingRoute::Miss)
            .unwrap_or(0) as u32;
        let origin = self.origin(span);
        let site = self.body.semantics.exit_sites.push(ExitSite {
            exit: Exit::Return,
            origin,
        });
        self.emit_val(
            InstKind::BeginExit {
                site,
                spec,
                route_index: miss_idx,
                payload: None,
            },
            MirTy::PendingExit(spec),
            span,
        )
    }

    fn lower_condition(
        &mut self,
        cond: &CheckedCondition,
        yes: BlockId,
        no: BlockId,
        span: Span,
        merge: BlockId,
    ) -> Option<()> {
        match cond {
            CheckedCondition::Value(expr) => {
                let v = self.full_expression(expr.span, |this| this.lower_expr(expr))?;
                self.mark_selection(merge);
                self.terminate(Terminator::Branch {
                    condition: v,
                    yes: Edge::goto(yes),
                    no: Edge::goto(no),
                });
                Some(())
            }
            CheckedCondition::Let(pattern, expr) => {
                let v = self.scrutinee(expr, self.borrows(pattern))?;
                self.mark_selection(merge);
                let test = self.new_block();
                self.terminate(Terminator::Goto(Edge::goto(test)));
                self.switch_to(test);
                let miss = self.new_block();
                let hit = self.new_block();
                self.lower_pattern_branch(pattern, v, hit, miss, span);
                self.switch_to(hit);
                self.commit_pattern(pattern, v, expr.id);
                self.terminate(Terminator::Goto(Edge::goto(yes)));
                self.switch_to(miss);
                self.release_temp(expr.id, span);
                self.terminate(Terminator::Goto(Edge::goto(no)));
                Some(())
            }
            CheckedCondition::Comptime(pred) => {
                let predicate = match pred {
                    ComptimePredicate::Target(b) => MirComptimePredicate::Target(*b),
                    ComptimePredicate::Capability(t, w) => MirComptimePredicate::Capability(
                        self.subst_ty(t),
                        w.substitute(&self.type_subst),
                    ),
                    ComptimePredicate::Scalar(e) => {
                        MirComptimePredicate::Scalar(self.comptime_expr(e))
                    }
                };
                self.mark_selection(merge);
                let id = self
                    .body
                    .semantics
                    .comptime_branches
                    .push(ComptimeBranchPlan {
                        predicate,
                        yes: Edge::goto(yes),
                        no: Edge::goto(no),
                    });
                self.terminate(Terminator::ComptimeBranch(id));
                Some(())
            }
        }
    }

    fn mark_selection(&mut self, merge: BlockId) {
        if let Structure::Structured(tree) = &mut self.body.structure {
            tree.markers
                .entry(self.current)
                .or_insert(Region::Selection { merge });
        }
    }

    fn borrows(&self, p: &CheckedPattern) -> bool {
        match &p.kind {
            Pattern::Bind(id) => self.body.locals[self.local_map[id]].borrowed,
            Pattern::Tuple(xs) => xs.iter().any(|x| self.borrows(x)),
            Pattern::Variant(_, xs) | Pattern::Record(_, xs) => {
                xs.iter().any(|(_, x)| self.borrows(x))
            }
            _ => false,
        }
    }

    fn retain_read_argument(&mut self, arg: &CheckedArgument) {
        if matches!(arg.acquisition, Acquisition::Read | Acquisition::MatchRead)
            && let Some(&(_, CleanupAction::Release(value))) = self.temporaries.get(&arg.value.id)
        {
            self.spill_backing(&arg.value, value);
        }
    }

    fn materialize(&mut self, e: &CheckedExpr) -> Option<PlaceId> {
        if let Expr::Place(p) = &e.kind
            && e.acquisition != Some(Acquisition::Move)
        {
            return self.lower_place(p);
        }
        // Preserve a single backing for a chain such as make().pair.left.
        // Copying intermediate aggregates loses the selected field's move path.
        if let Expr::Project(parent, projection) = &e.kind {
            let base = self.materialize(parent)?;
            let mut place = self.body.places[base].clone();
            let mut path = place.projections.into_vec();
            path.push(self.lower_projection(projection)?);
            place.projections = path.into_boxed_slice();
            place.ty = self.resolve_ty(&e.ty);
            return Some(self.body.places.push(place));
        }
        let value = self.lower_expr(e)?;
        Some(self.spill_backing(e, value))
    }

    fn spill_backing(&mut self, e: &CheckedExpr, value: ValueId) -> PlaceId {
        let place = self.spill_temp(value, e.span);
        if let Some((_, action)) = self.temporaries.get_mut(&e.id) {
            let root = self.body.places[place].root;
            *action = CleanupAction::Drop(root);
            self.backings.push((e.id, root));
        }
        place
    }

    fn spill_temp(&mut self, value: ValueId, span: Span) -> PlaceId {
        let ty = self.body.values[value]
            .ty
            .as_value()
            .expect("owned temporary")
            .clone();
        let root = self.alloc_temp_local("__backing", ty.clone(), LocalKind::Temp, span);
        let place = self.body.places.push(Place {
            root,
            ty,
            projections: Box::new([]),
        });
        let store = self.body.semantics.stores.push(StorePlan {
            target: StoreTarget::Place(place),
            value,
            op: None,
            partial_init: false,
        });
        self.emit_void(InstKind::Store(store), span);
        place
    }

    fn scrutinee(&mut self, e: &CheckedExpr, borrow: bool) -> Option<(ValueId, Option<PlaceId>)> {
        if !borrow {
            return Some((self.lower_expr(e)?, None));
        }
        let place = self.materialize(e)?;
        let access = self.body.semantics.accesses.push(AccessPlan {
            place,
            acquisition: Acquisition::MatchRead,
        });
        let v = self.emit_val(
            InstKind::Acquire(access),
            MirTy::Value(self.body.places[place].ty.clone()),
            e.span,
        );
        Some((v, Some(place)))
    }

    fn project_pattern(
        &mut self,
        base: Option<PlaceId>,
        projection: PlaceProjection<E::Ty>,
        sub: &CheckedPattern,
    ) -> Option<PlaceId> {
        let mut p = self.body.places[base?].clone();
        let mut path = p.projections.into_vec();
        path.push(projection);
        p.projections = path.into_boxed_slice();
        p.ty = self.resolve_ty(&sub.ty);
        Some(self.body.places.push(p))
    }

    // A failed test or guard still owns the complete input. Only the
    // successful arm may destroy fields not transferred to bindings.
    fn commit_pattern(
        &mut self,
        pattern: &CheckedPattern,
        (value, source): (ValueId, Option<PlaceId>),
        input: ExprId,
    ) {
        if source.is_none() && self.temporaries.contains_key(&input) {
            self.finish_fields(pattern, value);
        }
    }

    fn finish_fields(&mut self, p: &CheckedPattern, value: ValueId) {
        // `..` does not bind the remaining fields, but the matched input
        // still owns them. Include them in reverse declaration-order cleanup.
        let record = match (&p.kind, &p.ty) {
            (Pattern::Record(id, _), Type::Struct(_, args)) => {
                Some((&self.program.structs[id.0].fields, args))
            }
            (Pattern::Variant(VariantId::Enum(id, index), _), Type::Enum(_, args)) => {
                match &self.program.enums[id.0].variants[*index].payload {
                    crate::checked::VariantPayload::Record(fields) => Some((fields, args)),
                    _ => None,
                }
            }
            _ => None,
        };
        let omitted: Vec<_> = record
            .into_iter()
            .flat_map(|(fields, args)| {
                fields.iter().enumerate().map(move |(i, f)| {
                    (
                        i,
                        CheckedPattern {
                            kind: Pattern::Wildcard,
                            span: p.span,
                            ty: f.ty.substitute(args),
                        },
                    )
                })
            })
            .collect();
        let fields: Vec<_> = match &p.kind {
            Pattern::Bind(_) => return,
            Pattern::Tuple(xs) => xs.iter().enumerate().collect(),
            Pattern::Record(_, xs) | Pattern::Variant(_, xs) => {
                if omitted.is_empty() {
                    xs.iter().map(|(i, p)| (*i, p)).collect()
                } else {
                    omitted
                        .iter()
                        .map(|(i, wild)| {
                            (*i, xs.iter().find(|(j, _)| j == i).map_or(wild, |(_, p)| p))
                        })
                        .collect()
                }
            }
            _ => {
                self.emit_void(InstKind::Effect(ObligationOp::DropValue { value }), p.span);
                return;
            }
        };
        for (field, sub) in fields.into_iter().rev() {
            if matches!(sub.kind, Pattern::Bind(_)) {
                continue;
            }
            let projection = match p.kind {
                Pattern::Variant(variant, _) => InstKind::VariantField {
                    value,
                    variant,
                    field,
                },
                Pattern::Tuple(_) => InstKind::Project {
                    base: value,
                    projection: ValueProjection::TupleIndex(field),
                },
                _ => InstKind::Project {
                    base: value,
                    projection: ValueProjection::Field(field),
                },
            };
            let child = self.emit_val(projection, MirTy::Value(self.resolve_ty(&sub.ty)), sub.span);
            self.finish_fields(sub, child);
        }
    }

    fn lower_pattern_branch(
        &mut self,
        pattern: &CheckedPattern,
        input: (ValueId, Option<PlaceId>),
        yes: BlockId,
        no: BlockId,
        span: Span,
    ) {
        let mut stores = Vec::new();
        let matched = self.new_block();
        self.test_pattern(pattern, input, matched, no, &mut stores);
        self.switch_to(matched);
        for store in stores {
            self.emit_void(store, span);
        }
        self.terminate(Terminator::Goto(Edge::goto(yes)));
    }

    fn test_pattern(
        &mut self,
        pattern: &CheckedPattern,
        (value, source): (ValueId, Option<PlaceId>),
        yes: BlockId,
        no: BlockId,
        stores: &mut Vec<InstKind>,
    ) {
        let span = pattern.span;
        match &pattern.kind {
            Pattern::Wildcard => {
                self.terminate(Terminator::Goto(Edge::goto(yes)));
            }
            Pattern::Bind(local_id) => {
                let mir_local = self.local_map[local_id];
                let place = self.body.places.push(Place {
                    root: mir_local,
                    projections: Box::new([]),
                    ty: self.body.locals[mir_local].ty.clone(),
                });
                let value = if self.body.locals[mir_local].borrowed {
                    self.emit_val(
                        InstKind::AddressOf(source.expect("borrowed pattern place")),
                        MirTy::PlaceRef(self.body.locals[mir_local].ty.clone()),
                        span,
                    )
                } else {
                    value
                };
                let store_id = self.body.semantics.stores.push(StorePlan {
                    target: StoreTarget::Place(place),
                    value,
                    op: None,
                    partial_init: false,
                });
                stores.push(InstKind::Store(store_id));
                self.terminate(Terminator::Goto(Edge::goto(yes)));
            }
            Pattern::Literal(c) => {
                self.mark_selection(no);
                let ty = self.resolve_ty(&pattern.ty);
                let lit = self.emit_const(
                    MirConstantValue::from_checked_typed(c, self.env.checked_type(&ty)),
                    ty,
                    span,
                );
                let eq = self.emit_val(
                    InstKind::Binary(BinaryOp::Eq, value, lit),
                    MirTy::Value(self.env.bool_ty()),
                    span,
                );
                self.terminate(Terminator::Branch {
                    condition: eq,
                    yes: Edge::goto(yes),
                    no: Edge::goto(no),
                });
            }
            Pattern::IntegerRange(lo, hi) => {
                self.mark_selection(no);
                let ty = self.resolve_ty(&pattern.ty);
                let lo_v = self.emit_const(MirConstantValue::Int(*lo), ty.clone(), span);
                let hi_v = self.emit_const(MirConstantValue::Int(*hi), ty, span);
                let ge = self.emit_val(
                    InstKind::Binary(BinaryOp::Ge, value, lo_v),
                    MirTy::Value(self.env.bool_ty()),
                    span,
                );
                let le = self.emit_val(
                    InstKind::Binary(BinaryOp::Le, value, hi_v),
                    MirTy::Value(self.env.bool_ty()),
                    span,
                );
                let both = self.emit_val(
                    InstKind::Binary(BinaryOp::And, ge, le),
                    MirTy::Value(self.env.bool_ty()),
                    span,
                );
                self.terminate(Terminator::Branch {
                    condition: both,
                    yes: Edge::goto(yes),
                    no: Edge::goto(no),
                });
            }
            Pattern::Tuple(elems) => {
                if elems.is_empty() {
                    self.terminate(Terminator::Goto(Edge::goto(yes)));
                    return;
                }
                for (i, sub) in elems.iter().enumerate() {
                    let elem_ty = self.resolve_ty(&sub.ty);
                    let elem_val = self.emit_val(
                        InstKind::Project {
                            base: value,
                            projection: ValueProjection::TupleIndex(i),
                        },
                        MirTy::Value(elem_ty),
                        sub.span,
                    );
                    let next = if i + 1 == elems.len() {
                        yes
                    } else {
                        self.new_block()
                    };
                    let child = self.project_pattern(source, PlaceProjection::Field(i), sub);
                    self.test_pattern(sub, (elem_val, child), next, no, stores);
                    if i + 1 < elems.len() {
                        self.switch_to(next);
                    }
                }
            }
            Pattern::Record(_, fields) => {
                if fields.is_empty() {
                    self.terminate(Terminator::Goto(Edge::goto(yes)));
                    return;
                }
                for (i, (field_idx, sub)) in fields.iter().enumerate() {
                    let field_ty = self.resolve_ty(&sub.ty);
                    let field_val = self.emit_val(
                        InstKind::Project {
                            base: value,
                            projection: ValueProjection::Field(*field_idx),
                        },
                        MirTy::Value(field_ty),
                        sub.span,
                    );
                    let next = if i + 1 == fields.len() {
                        yes
                    } else {
                        self.new_block()
                    };
                    let child =
                        self.project_pattern(source, PlaceProjection::Field(*field_idx), sub);
                    self.test_pattern(sub, (field_val, child), next, no, stores);
                    if i + 1 < fields.len() {
                        self.switch_to(next);
                    }
                }
            }
            Pattern::Variant(variant, fields) => {
                self.mark_selection(no);
                let is_var = self.emit_val(
                    InstKind::IsVariant {
                        value,
                        variant: *variant,
                    },
                    MirTy::Value(self.env.bool_ty()),
                    span,
                );
                if fields.is_empty() {
                    self.terminate(Terminator::Branch {
                        condition: is_var,
                        yes: Edge::goto(yes),
                        no: Edge::goto(no),
                    });
                    return;
                }
                let check_fields = self.new_block();
                self.terminate(Terminator::Branch {
                    condition: is_var,
                    yes: Edge::goto(check_fields),
                    no: Edge::goto(no),
                });
                self.switch_to(check_fields);
                for (i, (field_idx, sub)) in fields.iter().enumerate() {
                    let field_ty = self.resolve_ty(&sub.ty);
                    let field_val = self.emit_val(
                        InstKind::VariantField {
                            value,
                            variant: *variant,
                            field: *field_idx,
                        },
                        MirTy::Value(field_ty),
                        sub.span,
                    );
                    let next = if i + 1 == fields.len() {
                        yes
                    } else {
                        self.new_block()
                    };
                    let child = self.project_pattern(
                        source,
                        PlaceProjection::VariantPayload {
                            variant: *variant,
                            field: *field_idx,
                        },
                        sub,
                    );
                    self.test_pattern(sub, (field_val, child), next, no, stores);
                    if i + 1 < fields.len() {
                        self.switch_to(next);
                    }
                }
            }
        }
    }

    fn copy_place(&mut self, place: PlaceId, span: Span) -> ValueId {
        let id = self.body.semantics.accesses.push(AccessPlan {
            place,
            acquisition: Acquisition::Copy,
        });
        self.emit_val(
            InstKind::Acquire(id),
            MirTy::Value(self.body.places[place].ty.clone()),
            span,
        )
    }

    fn lower_loop(
        &mut self,
        loop_id: LoopId,
        head: &CheckedLoopHead,
        body: &CheckedBlock,
        cleanup: &[CleanupStep],
        result_ty: &E::Ty,
        span: Span,
    ) -> Option<ValueId> {
        if let CheckedLoopHead::Expanded(iterations) = head {
            let merge = self.new_block();
            for iter_block in iterations {
                // Expanded visits reuse checked defer IDs with different bindings.
                let saved_cleanup = std::mem::take(&mut self.cleanup_blocks);
                let continuing = self.new_block();
                self.loops.insert(
                    loop_id,
                    LoopContext {
                        continuing,
                        merge,
                        temporary_depth: self.backings.len(),
                    },
                );
                if self.lower_block(iter_block).is_some() && !self.terminated {
                    self.emit_normal_cleanup(cleanup, span);
                    self.terminate(Terminator::Goto(Edge::goto(continuing)));
                }
                self.cleanup_blocks = saved_cleanup;
                self.switch_to(continuing);
            }
            self.loops.remove(&loop_id);
            self.terminate(Terminator::Goto(Edge::goto(merge)));
            self.switch_to(merge);
            return Some(self.emit_unit(span));
        }

        let before_loop = self.active_resumed_pending;
        let header = self.new_block();
        let body_bb = self.new_block();
        let continuing = self.new_block();
        let merge = self.new_block();
        let merge_param = (!self.env.is_void(result_ty))
            .then(|| self.add_block_param(merge, MirTy::Value(result_ty.clone()), span));

        let mut indexed = None;
        let bound = match head {
            CheckedLoopHead::ComptimeFor(pattern, range) => {
                self.comptime_bound(pattern, range, body_bb, continuing, merge, span)
            }
            CheckedLoopHead::For(pattern, src) => {
                let ty = self.subst_ty(&src.ty);
                if self.program.gpu.kind(&ty) == Some(GpuType::Partition) {
                    indexed = Some(self.begin_indexed(src, pattern, None)?);
                    LoopBound::Partition
                } else if let Type::Array { len, .. } | Type::Simd(_, len) | Type::Mask(len) = ty {
                    let bound = len.as_const_integer().map_or(LoopBound::Range, |n| {
                        LoopBound::Static(n.try_into().unwrap())
                    });
                    indexed = Some(self.begin_indexed(src, pattern, Some(*len))?);
                    bound
                } else {
                    LoopBound::Range
                }
            }
            _ => LoopBound::Unbounded,
        };
        self.mark_region(
            header,
            Region::Loop {
                continuing,
                merge,
                bound,
            },
        );

        // For-range loops evaluate the range once before entering the header.
        let range_state = if indexed.is_none()
            && let CheckedLoopHead::For(pattern, range_expr) = head
        {
            let range_val = self.lower_expr(range_expr)?;
            let start = self.emit_val(
                InstKind::Project {
                    base: range_val,
                    projection: ValueProjection::RangeStart,
                },
                MirTy::Value(self.env.int_ty()),
                range_expr.span,
            );
            let cursor_local =
                self.alloc_temp_local("__range_cursor", self.env.int_ty(), LocalKind::Temp, span);
            let cursor_place = self.body.places.push(Place {
                root: cursor_local,
                projections: Box::new([]),
                ty: self.env.int_ty(),
            });
            let init_store = self.body.semantics.stores.push(StorePlan {
                target: StoreTarget::Place(cursor_place),
                value: start,
                op: None,
                partial_init: false,
            });
            self.emit_void(InstKind::Store(init_store), span);
            // Resume switches can return here from distinct yield sites. The
            // preheader's SSA range need not dominate every such continuation.
            let range = self.spill_temp(range_val, span);
            Some((range, cursor_place, pattern.clone()))
        } else {
            None
        };

        self.terminate(Terminator::Goto(Edge::goto(header)));
        self.loops.insert(
            loop_id,
            LoopContext {
                continuing,
                merge,
                temporary_depth: self.backings.len(),
            },
        );

        self.switch_to(header);
        match head {
            CheckedLoopHead::Loop => {
                self.terminate(Terminator::Goto(Edge::goto(body_bb)));
            }
            CheckedLoopHead::While(cond) | CheckedLoopHead::Cursor(cond) => {
                let test = self.new_block();
                self.terminate(Terminator::Goto(Edge::goto(test)));
                self.switch_to(test);
                self.lower_condition(cond, body_bb, merge, span, body_bb)?;
            }
            CheckedLoopHead::For(pattern, _) if indexed.is_some() => {
                self.indexed_header(indexed.as_ref().unwrap(), pattern, body_bb, merge, span);
            }
            CheckedLoopHead::For(..) => {
                let (range, cursor_place, pattern) = range_state.as_ref().unwrap();
                let range_val = &self.copy_place(*range, span);
                let load_id = self.body.semantics.accesses.push(AccessPlan {
                    place: *cursor_place,
                    acquisition: Acquisition::Copy,
                });
                let idx = self.emit_val(
                    InstKind::Acquire(load_id),
                    MirTy::Value(self.env.int_ty()),
                    span,
                );
                let bound_v = self.emit_val(
                    InstKind::Project {
                        base: *range_val,
                        projection: ValueProjection::RangeEnd,
                    },
                    MirTy::Value(self.env.int_ty()),
                    span,
                );
                let inclusive_v = self.emit_val(
                    InstKind::Project {
                        base: *range_val,
                        projection: ValueProjection::RangeInclusive,
                    },
                    MirTy::Value(self.env.bool_ty()),
                    span,
                );
                let open_v = self.emit_val(
                    InstKind::Project {
                        base: *range_val,
                        projection: ValueProjection::RangeOpen,
                    },
                    MirTy::Value(self.env.bool_ty()),
                    span,
                );
                let lt = self.emit_val(
                    InstKind::Binary(BinaryOp::Lt, idx, bound_v),
                    MirTy::Value(self.env.bool_ty()),
                    span,
                );
                let eq = self.emit_val(
                    InstKind::Binary(BinaryOp::Eq, idx, bound_v),
                    MirTy::Value(self.env.bool_ty()),
                    span,
                );
                let last = self.emit_val(
                    InstKind::Binary(BinaryOp::And, inclusive_v, eq),
                    MirTy::Value(self.env.bool_ty()),
                    span,
                );
                let bounded = self.emit_val(
                    InstKind::Binary(BinaryOp::Or, lt, last),
                    MirTy::Value(self.env.bool_ty()),
                    span,
                );
                let valid = self.emit_val(
                    InstKind::Binary(BinaryOp::Or, open_v, bounded),
                    MirTy::Value(self.env.bool_ty()),
                    span,
                );
                let bind_bb = self.new_block();
                self.terminate(Terminator::Branch {
                    condition: valid,
                    yes: Edge::goto(bind_bb),
                    no: Edge::goto(merge),
                });
                self.switch_to(bind_bb);
                self.lower_pattern_branch(pattern, (idx, None), body_bb, merge, span);
            }
            CheckedLoopHead::ComptimeFor(..) => {
                // The loop plan, not the placeholder condition, determines trip count.
                let condition =
                    self.emit_const(MirConstantValue::Bool(true), self.env.bool_ty(), span);
                self.terminate(Terminator::Branch {
                    condition,
                    yes: Edge::goto(body_bb),
                    no: Edge::goto(merge),
                });
            }
            CheckedLoopHead::Expanded(_) => unreachable!(),
        }

        let first_inner = self.body.blocks.len();
        self.switch_to(body_bb);
        if self.lower_block(body).is_some() && !self.terminated {
            // A partition still needs the current binding for its final store.
            if bound != LoopBound::Partition {
                self.emit_normal_cleanup(cleanup, span);
            }
            if !self.terminated {
                self.terminate(Terminator::Goto(Edge::goto(continuing)));
            }
        }

        if let LoopBound::Comptime(id) = bound
            && let Structure::Structured(tree) = &mut self.body.structure
        {
            tree.iteration_blocks
                .insert(id, first_inner..self.body.blocks.len());
        }
        self.switch_to(continuing);
        if let Some(indexed) = indexed {
            self.advance_indexed(indexed, span);
            if bound == LoopBound::Partition {
                self.emit_normal_cleanup(cleanup, span);
            }
            self.terminate(Terminator::Goto(Edge::goto(header)));
        } else if let Some((range, cursor_place, _)) = range_state {
            let range_val = self.copy_place(range, span);
            let load_id = self.body.semantics.accesses.push(AccessPlan {
                place: cursor_place,
                acquisition: Acquisition::Copy,
            });
            let idx = self.emit_val(
                InstKind::Acquire(load_id),
                MirTy::Value(self.env.int_ty()),
                span,
            );
            let bound_v = self.emit_val(
                InstKind::Project {
                    base: range_val,
                    projection: ValueProjection::RangeEnd,
                },
                MirTy::Value(self.env.int_ty()),
                span,
            );
            let inclusive_v = self.emit_val(
                InstKind::Project {
                    base: range_val,
                    projection: ValueProjection::RangeInclusive,
                },
                MirTy::Value(self.env.bool_ty()),
                span,
            );
            let open_v = self.emit_val(
                InstKind::Project {
                    base: range_val,
                    projection: ValueProjection::RangeOpen,
                },
                MirTy::Value(self.env.bool_ty()),
                span,
            );
            let eq = self.emit_val(
                InstKind::Binary(BinaryOp::Eq, idx, bound_v),
                MirTy::Value(self.env.bool_ty()),
                span,
            );
            let at_last = self.emit_val(
                InstKind::Binary(BinaryOp::And, inclusive_v, eq),
                MirTy::Value(self.env.bool_ty()),
                span,
            );
            let not_open = self.emit_val(
                InstKind::Unary(UnaryOp::Not, open_v),
                MirTy::Value(self.env.bool_ty()),
                span,
            );
            let done = self.emit_val(
                InstKind::Binary(BinaryOp::And, at_last, not_open),
                MirTy::Value(self.env.bool_ty()),
                span,
            );
            let inc_bb = self.new_block();
            self.mark_selection(inc_bb);
            self.terminate(Terminator::Branch {
                condition: done,
                yes: Edge::goto(merge),
                no: Edge::goto(inc_bb),
            });
            self.switch_to(inc_bb);
            let one = self.emit_const(MirConstantValue::Int(1), self.env.int_ty(), span);
            let next_idx = self.emit_val(
                InstKind::Binary(BinaryOp::Add, idx, one),
                MirTy::Value(self.env.int_ty()),
                span,
            );
            let store_id = self.body.semantics.stores.push(StorePlan {
                target: StoreTarget::Place(cursor_place),
                value: next_idx,
                op: None,
                partial_init: false,
            });
            self.emit_void(InstKind::Store(store_id), span);
            self.terminate(Terminator::Goto(Edge::goto(header)));
        } else {
            self.terminate(Terminator::Goto(Edge::goto(header)));
        }

        self.loops.remove(&loop_id);
        self.active_resumed_pending = before_loop;
        self.switch_to(merge);
        Some(merge_param.unwrap_or_else(|| self.emit_unit(span)))
    }

    /// Lower an affine accessor activation (`WithProjection`):
    /// - Singleton activations (normal-only, 1 yield site) emit ZERO continuation
    ///   tags and branch directly on resume and dispatch even at O0.
    /// - Multi-exit activations construct typed `PendingExit` values flowing
    ///   through provider cleanup and shared outer cleanup in linear O(E+A+Y+C) size.
    #[allow(clippy::too_many_arguments)]
    fn lower_with_projection(
        &mut self,
        accessor: FnId,
        type_args: &[Type],
        args: &[CheckedArgument],
        binding: CheckedLocalId,
        caller_block: &CheckedBlock,
        otherwise: Option<&CheckedExpr>,
        expr_ty: &Type,
        span: Span,
    ) -> Option<ValueId> {
        let func = &self.program.functions[accessor.0];
        let acc_info = func.accessor.as_ref().expect("checked accessor function");
        let yield_count = count_yields_in_block(&func.body);
        let provider_types: Vec<_> = type_args.iter().map(|t| self.subst_ty(t)).collect();

        // 1. Evaluate receiver place address and extra arguments in caller frame.
        let arg_depth = self.backings.len();
        let Expr::Place(receiver_place) = &args[0].value.kind else {
            unreachable!("checked accessor receiver must be a direct place");
        };
        let recv_mir_place = self.lower_place(receiver_place)?;
        let recv_ty = self.body.places[recv_mir_place].ty.clone();
        let recv_addr = self.emit_val(
            InstKind::AddressOf(recv_mir_place),
            MirTy::PlaceRef(recv_ty),
            args[0].value.span,
        );
        let mut extra_arg_vals = Vec::with_capacity(args.len().saturating_sub(1));
        for arg in &args[1..] {
            let p = &func.params[arg.parameter];
            let indirect = self.indirect(p.intent, &p.ty.substitute(&provider_types));
            let v = self.prepare_argument(arg, &self.subst_ty(&arg.value.ty), indirect)?;
            self.retain_read_argument(arg);
            extra_arg_vals.push((arg.parameter, v));
        }
        // Transfer this range to the activation only after every argument
        // succeeded. Caller exits must not abandon owners the provider reads.
        let arg_temporaries = self.backings.split_off(arg_depth);

        // 2. Statically determine the exact set of surviving continuation routes
        //    so singleton activations erase all tags even at O0.
        let mut crossings = Crossings::default();
        collect_crossing_exits(caller_block, binding, &mut crossings);
        let early_exits = crossings.exits;

        let can_miss = !func.guaranteed_yield();
        let can_fallthrough = block_can_fallthrough(caller_block);

        // Collect all GPU registrar slots allowed to be crossed by early exits.
        let mut allowed_gpu_slots = BTreeSet::new();
        // Caller-body registrars may not have been initialized yet. Reserve
        // their identities now so the provider knows whether to carry a receipt.
        for id in crossings.gpu {
            let key = (self.provider_stack.last().map(|f| f.activation), id);
            let slot = self
                .gpu_slot(id)
                .or_else(|| self.reserved_gpu.get(&key).copied())
                .unwrap_or_else(|| {
                    let slot = self.alloc_gpu(id, span);
                    self.reserved_gpu.insert(key, slot);
                    slot
                });
            allowed_gpu_slots.insert(slot);
        }

        let mut routes: Vec<PendingRouteSpec<E::Ty>> = Vec::new();
        let mut exit_routes: BTreeMap<Exit, u32> = BTreeMap::new();
        let mut route_payloads: BTreeMap<u32, Option<MirTy<E::Ty>>> = BTreeMap::new();

        // Either arm can resume the outer provider, but only a hit must carry
        // that exit through the inner provider's cleanup before the join.
        let caller_yields = count_yields_in_block(caller_block) > 0;
        let else_yields = otherwise.is_some_and(|e| count_yields_in_expr(e) > 0);
        let enclosing_provider_pending = self
            .provider_stack
            .last()
            .filter(|pf| {
                (caller_yields || else_yields)
                    && self.body.semantics.pending_specs[pf.pending_spec].has_representation()
            })
            .map(|pf| pf.pending_spec);
        let caller_pending = enclosing_provider_pending.filter(|_| caller_yields);

        let miss_route = if can_miss {
            let idx = routes.len() as u32;
            routes.push(PendingRouteSpec {
                route: PendingRoute::Miss,
                payload_ty: None,
            });
            route_payloads.insert(idx, None);
            Some(idx)
        } else {
            None
        };

        let normal_route = if can_fallthrough || (routes.is_empty() && early_exits.is_empty()) {
            let idx = routes.len() as u32;
            let norm_payload = caller_pending.map(MirTy::PendingExit);
            routes.push(PendingRouteSpec {
                route: PendingRoute::Normal,
                payload_ty: norm_payload.clone(),
            });
            route_payloads.insert(idx, norm_payload);
            Some(idx)
        } else {
            None
        };

        let mut early_cleanup_suffix: BTreeMap<Exit, Vec<CleanupStep>> = BTreeMap::new();
        for (exit, (payload_ty_opt, suffix)) in early_exits {
            let idx = routes.len() as u32;
            let mir_payload = payload_ty_opt.as_ref().and_then(|t| {
                let resolved = self.resolve_ty(t);
                if self.env.is_void(&resolved) {
                    None
                } else {
                    Some(MirTy::Value(resolved))
                }
            });
            // A void provider return after a nested yield still transports
            // the outer caller's exit through the inner resume and cleanup.
            let mir_payload = mir_payload.or_else(|| {
                caller_pending
                    .filter(|_| exit == Exit::Return)
                    .map(MirTy::PendingExit)
            });
            routes.push(PendingRouteSpec {
                route: PendingRoute::Exit(exit),
                payload_ty: mir_payload.clone(),
            });
            exit_routes.insert(exit, idx);
            route_payloads.insert(idx, mir_payload);
            early_cleanup_suffix.insert(exit, suffix);
        }

        let pending_spec = self.body.semantics.pending_specs.push(PendingExitSpec {
            routes: routes.into_boxed_slice(),
            allowed_gpu_slots,
        });

        let binding_local = self.local_map[&binding];
        let provider_entry = self.new_block();
        let caller_body_bb = self.new_block();
        let finish_bb = self.cleanup_block();

        let open_id = self.body.semantics.opens.push(OpenPlan {
            accessor,
            type_args: provider_types.clone().into(),
            callable_args: extra_arg_vals
                .iter()
                .copied()
                .filter(|(i, _)| matches!(func.params[*i].ty, Type::Callable(_)))
                .collect(),
            binding: binding_local,
            always: acc_info.always,
            fallible: func.result_header_err.is_some(),
            provider_entry: Edge::goto(provider_entry),
            pending_spec,
            yield_site_count: yield_count,
        });
        // Update binding local metadata to link it to this activation.
        self.body.locals[binding_local].kind = LocalKind::ProjectionBinding {
            activation: open_id,
        };
        self.body.obligations.push(Obligation {
            scope: self.current_scope,
            kind: ObligationKind::AccessorActivation(open_id),
        });

        // Set up block parameters on caller_body and finish_bb.
        let saved_types = std::mem::replace(&mut self.type_subst, provider_types);
        let yielded_ty = self.resolve_ty(&acc_info.ty);
        let caller_addr_param =
            self.add_block_param(caller_body_bb, MirTy::PlaceRef(yielded_ty), span);
        let caller_site_param = if yield_count > 1 {
            Some(self.add_block_param(caller_body_bb, MirTy::SiteTag(open_id), span))
        } else {
            None
        };

        let represented = self.body.semantics.pending_specs[pending_spec].has_representation();
        let finish_pending_param = represented
            .then(|| self.add_block_param(finish_bb, MirTy::PendingExit(pending_spec), span));
        let provider_result_ty = self.resolve_ty(&func.call_type());
        let finish_result_param = (!self.env.is_void(&provider_result_ty)).then(|| {
            self.add_block_param(finish_bb, MirTy::Value(provider_result_ty.clone()), span)
        });

        // 3. Emit `OpenAccessor` terminator into provider entry.
        self.terminate(Terminator::OpenAccessor(open_id));

        // 4. Switch to isolated provider frame and lower provider body.
        let saved_locals = std::mem::take(&mut self.local_map);
        let saved_defers = std::mem::take(&mut self.defers);
        let saved_loops = std::mem::take(&mut self.loops);
        let saved_gpu_scopes = std::mem::take(&mut self.gpu_scopes);
        let saved_resumed_pending = self.active_resumed_pending.take();

        self.provider_stack.push(ProviderFrame {
            activation: open_id,
            pending_spec,
            result_ty: provider_result_ty.clone(),
            caller_body: caller_body_bb,
            caller_addr_param,
            caller_site_param,
            finish_block: finish_bb,
            finish_pending_param,
            finish_result_param,
            yield_resume_blocks: Vec::new(),
            next_site_index: 0,
            saved_locals,
            saved_defers,
            saved_loops,
            saved_gpu_scopes,
            saved_backings: std::mem::take(&mut self.backings),
        });

        self.switch_to(provider_entry);
        // Allocate isolated provider locals and initialize parameter slots.
        for (idx, local) in func.locals.iter().enumerate() {
            let cid = CheckedLocalId(idx);
            let origin = self.origin(local.span);
            let ty = self.resolve_ty(&local.ty);
            let mir_local = self.body.locals.push(Local {
                name: format!("{}::{}", func.name, local.name),
                ty,
                kind: if local.ty == Type::Scope {
                    LocalKind::ScopeRegistrar
                } else {
                    LocalKind::User
                },
                checked_local: Some(cid),
                mutable: local.mutable,
                borrowed: local.borrowed || func.params[0].local == cid,
                origin,
            });
            self.local_map.insert(cid, mir_local);
        }
        // Bind receiver (param 0) as PlaceRef stored in param 0's local, and bind remaining args.
        let recv_param_local = self.local_map[&func.params[0].local];
        let recv_param_place = self.body.places.push(Place {
            root: recv_param_local,
            projections: Box::new([]),
            ty: self.body.locals[recv_param_local].ty.clone(),
        });
        let recv_store = self.body.semantics.stores.push(StorePlan {
            target: StoreTarget::Place(recv_param_place),
            value: recv_addr,
            op: None,
            partial_init: false,
        });
        self.emit_void(InstKind::Store(recv_store), span);
        for (param_idx, val) in extra_arg_vals {
            let plocal = self.local_map[&func.params[param_idx].local];
            // A mutable span argument carries the descriptor by value, not
            // a pointer to the array/list or to a descriptor slot.
            self.body.locals[plocal].borrowed =
                matches!(self.body.values[val].ty, MirTy::PlaceRef(_));
            let pplace = self.body.places.push(Place {
                root: plocal,
                projections: Box::new([]),
                ty: self.body.locals[plocal].ty.clone(),
            });
            let st = self.body.semantics.stores.push(StorePlan {
                target: StoreTarget::Place(pplace),
                value: val,
                op: None,
                partial_init: false,
            });
            self.emit_void(InstKind::Store(st), span);
        }

        // Lower provider body.
        let prov_val = self.lower_block(&func.body);
        if !self.terminated {
            // Provider reached end of body cleanly (either after resume or after miss!).
            let p_val = self.active_resumed_pending.map(|(_, v)| v).or_else(|| {
                represented.then(|| {
                    let route_idx = miss_route.or(normal_route).unwrap_or(0);
                    let origin = self.origin(span);
                    let site = self.body.semantics.exit_sites.push(ExitSite {
                        exit: Exit::Return,
                        origin,
                    });
                    self.emit_val(
                        InstKind::BeginExit {
                            site,
                            spec: pending_spec,
                            route_index: route_idx,
                            payload: None,
                        },
                        MirTy::PendingExit(pending_spec),
                        span,
                    )
                })
            });
            let mut finish_args = Vec::new();
            if let Some(pv) = p_val {
                finish_args.push(pv);
            }
            if finish_result_param.is_some() {
                let rv = prov_val.unwrap_or_else(|| self.emit_unit(span));
                finish_args.push(rv);
            }
            self.terminate(Terminator::Goto(Edge::with_args(finish_bb, finish_args)));
        }

        // Restore caller frame.
        let prov_frame = self.provider_stack.pop().unwrap();
        self.type_subst = saved_types;
        self.local_map = prov_frame.saved_locals;
        self.defers = prov_frame.saved_defers;
        self.loops = prov_frame.saved_loops;
        self.gpu_scopes = prov_frame.saved_gpu_scopes;
        self.backings = prov_frame.saved_backings;
        self.active_resumed_pending = saved_resumed_pending;

        // If the provider body actually produced a different yield count than scanned, sync OpenPlan.
        let actual_yields = prov_frame.yield_resume_blocks.len() as u32;
        self.body.semantics.opens[open_id].yield_site_count = actual_yields;

        // 5. Lower caller_body (receiving yielded address as block parameter!).
        self.switch_to(caller_body_bb);
        let binding_place = self.body.places.push(Place {
            root: binding_local,
            projections: Box::new([]),
            ty: self.body.locals[binding_local].ty.clone(),
        });
        let bind_store = self.body.semantics.stores.push(StorePlan {
            target: StoreTarget::Place(binding_place),
            value: prov_frame.caller_addr_param,
            op: None,
            partial_init: false,
        });
        self.emit_void(InstKind::Store(bind_store), span);

        let resume_entry_bb = self.cleanup_block();
        self.caller_projections.push(CallerProjection {
            checked_binding: binding,
            pending_spec,
            resume_entry_bb,
            exit_routes,
        });

        let caller_fell_through = self.lower_block(caller_block).is_some() && !self.terminated;
        self.caller_projections.pop();

        if caller_fell_through {
            let normal_pending = if represented {
                let r_idx = normal_route.expect("normal route present when caller falls through");
                let origin = self.origin(span);
                let site = self.body.semantics.exit_sites.push(ExitSite {
                    exit: Exit::Return,
                    origin,
                });
                let carried_outer = caller_pending.and_then(|outer_spec| {
                    self.active_resumed_pending
                        .filter(|&(s, _)| s == outer_spec)
                        .map(|(_, v)| v)
                });
                Some(self.emit_val(
                    InstKind::BeginExit {
                        site,
                        spec: pending_spec,
                        route_index: r_idx,
                        payload: carried_outer,
                    },
                    MirTy::PendingExit(pending_spec),
                    span,
                ))
            } else {
                None
            };
            self.goto_pending(resume_entry_bb, normal_pending);
        }
        self.switch_to(resume_entry_bb);
        let pending = represented
            .then(|| self.add_block_param(resume_entry_bb, MirTy::PendingExit(pending_spec), span));
        self.emit_void(
            InstKind::Effect(ObligationOp::EndProjection {
                activation: open_id,
                binding: binding_local,
            }),
            span,
        );
        self.emit_resume_terminator(
            open_id,
            prov_frame.caller_site_param,
            pending,
            &prov_frame.yield_resume_blocks,
        );

        // 6. Emit `DispatchPending` at `finish_bb`.
        self.switch_to(finish_bb);
        // All paths (including early transfers) have finished provider cleanup.
        for (_, local) in arg_temporaries.into_iter().rev() {
            self.emit_void(InstKind::Effect(ObligationOp::DropLocal { local }), span);
        }
        let after_bb = self.new_block();
        let mir_expr_ty = self.resolve_ty(expr_ty);
        let after_param = (!self.env.is_void(&mir_expr_ty))
            .then(|| self.add_block_param(after_bb, MirTy::Value(mir_expr_ty.clone()), span));
        let after_outer_pending_param = enclosing_provider_pending
            .map(|outer_spec| self.add_block_param(after_bb, MirTy::PendingExit(outer_spec), span));

        // Build dispatch arms covering every route in `pending_spec`.
        let mut dispatch_arms: Vec<DispatchArm> = Vec::new();
        let mut early_arm_blocks: Vec<(Exit, u32, BlockId)> = Vec::new();
        let mut miss_arm_bb: Option<BlockId> = None;
        let mut normal_arm_bb: Option<BlockId> = None;

        let route_specs: Vec<PendingRoute> = self.body.semantics.pending_specs[pending_spec]
            .routes
            .iter()
            .map(|r| r.route)
            .collect();

        for (idx, route) in route_specs.iter().enumerate() {
            let route_index = idx as u32;
            match route {
                PendingRoute::Miss => {
                    let bb = self.new_block();
                    miss_arm_bb = Some(bb);
                    dispatch_arms.push(DispatchArm {
                        route_index,
                        edge: Edge::goto(bb),
                    });
                }
                PendingRoute::Normal => {
                    let bb = self.new_block();
                    normal_arm_bb = Some(bb);
                    dispatch_arms.push(DispatchArm {
                        route_index,
                        edge: Edge::goto(bb),
                    });
                }
                PendingRoute::Exit(exit) => {
                    let bb = self.new_block();
                    early_arm_blocks.push((*exit, route_index, bb));
                    let edge = if let Some(p) = prov_frame.finish_pending_param {
                        self.add_block_param(bb, MirTy::PendingExit(pending_spec), span);
                        Edge::with_args(bb, [p])
                    } else {
                        Edge::goto(bb)
                    };
                    dispatch_arms.push(DispatchArm { route_index, edge });
                }
            }
        }

        let dispatch_id = self.body.semantics.dispatches.push(DispatchPlan {
            spec: pending_spec,
            pending: prov_frame.finish_pending_param,
            arms: dispatch_arms.into_boxed_slice(),
        });
        self.terminate(Terminator::DispatchPending(dispatch_id));

        let mut any_reaches_after = false;

        // Lower Miss arm.
        if let Some(m_bb) = miss_arm_bb {
            self.switch_to(m_bb);
            // The hit and miss arms are siblings. A fallback can itself yield
            // and resume with a caller exit, so select its pending value last.
            self.active_resumed_pending = saved_resumed_pending;
            let result = if func.result_header_err.is_some() {
                after_param.map(|_| {
                    prov_frame
                        .finish_result_param
                        .unwrap_or_else(|| self.emit_unit(span))
                })
            } else if acc_info.always {
                self.emit_trap("required accessor did not yield", span);
                None
            } else {
                otherwise.and_then(|e| self.lower_expr(e))
            };
            if !self.terminated {
                let mut args = Vec::new();
                if let Some(v) = result.filter(|_| after_param.is_some()) {
                    args.push(v);
                }
                if let Some(spec) = enclosing_provider_pending {
                    args.push(self.provider_pending(spec, span));
                }
                self.terminate(Terminator::Goto(Edge::with_args(after_bb, args)));
                any_reaches_after = true;
            }
        }

        // Lower Normal arm.
        if let Some(n_bb) = normal_arm_bb {
            self.switch_to(n_bb);
            self.active_resumed_pending = saved_resumed_pending;
            let outer_norm_arg = enclosing_provider_pending.map(|outer_spec| {
                if !caller_yields {
                    return self.provider_pending(outer_spec, span);
                }
                let r_idx = normal_route.unwrap();
                let p_inner = prov_frame
                    .finish_pending_param
                    .expect("carried outer pending requires pending param");
                self.emit_val(
                    InstKind::ExtractPendingPayload {
                        pending: p_inner,
                        spec: pending_spec,
                        route_index: r_idx,
                    },
                    MirTy::PendingExit(outer_spec),
                    span,
                )
            });
            let mut args = Vec::new();
            if func.result_header_err.is_some() && after_param.is_some() {
                args.push(
                    prov_frame
                        .finish_result_param
                        .unwrap_or_else(|| self.emit_unit(span)),
                );
            }
            if let Some(oa) = outer_norm_arg {
                args.push(oa);
            }
            self.terminate(Terminator::Goto(Edge::with_args(after_bb, args)));
            any_reaches_after = true;
        }

        // Lower Early exit arms: share ONE outer cleanup spine per distinct cleanup
        // suffix so DrainGpu / drops / DrainScope appear ONCE (O(E + A + Y + C)),
        // with the typed PendingExit value strictly dominating DrainGpu!
        if !early_arm_blocks.is_empty() {
            // Group early arms by their post-accessor cleanup suffix so all exits
            // crossing the same lexical scopes share one cleanup spine!
            let mut groups: Vec<EarlyCleanupGroup> = Vec::new();
            for (exit, r_idx, bb) in early_arm_blocks {
                let suffix = early_cleanup_suffix.get(&exit).cloned().unwrap_or_default();
                if let Some((_, list)) = groups.iter_mut().find(|(s, _)| *s == suffix) {
                    list.push((exit, r_idx, bb));
                } else {
                    groups.push((suffix, vec![(exit, r_idx, bb)]));
                }
            }

            for (suffix, group) in groups {
                let shared_cleanup_bb = self.new_block();
                let shared_pending = represented.then(|| {
                    self.add_block_param(shared_cleanup_bb, MirTy::PendingExit(pending_spec), span)
                });
                // All crossed registrars were cancelled before the first resume.
                let entry =
                    self.cleanup_chain(&suffix, shared_cleanup_bb, pending_spec, false, span);
                for (_, _, arm_bb) in &group {
                    self.switch_to(*arm_bb);
                    self.goto_pending(entry, self.body.blocks[*arm_bb].params.first().copied());
                }

                self.switch_to(shared_cleanup_bb);
                let current_pending = shared_pending;
                if let Some(CleanupStep::ResumeAccessor(outer_binding)) = suffix
                    .iter()
                    .find(|s| matches!(s, CleanupStep::ResumeAccessor(_)))
                {
                    let outer_idx = self
                        .caller_projections
                        .iter()
                        .rposition(|p| p.checked_binding == *outer_binding)
                        .expect("enclosing checked activation");
                    let outer_spec = self.caller_projections[outer_idx].pending_spec;
                    let target = self.caller_projections[outer_idx].resume_entry_bb;
                    let mut route_map = Vec::new();
                    for &(exit, src_idx, _) in &group {
                        if let Some(&dst_idx) =
                            self.caller_projections[outer_idx].exit_routes.get(&exit)
                        {
                            route_map.push((src_idx, dst_idx));
                        }
                    }
                    let forwarded = self.body.semantics.pending_specs[outer_spec]
                        .has_representation()
                        .then(|| {
                            let kind = if let Some(pending) = current_pending {
                                InstKind::ForwardPending {
                                    pending,
                                    from_spec: pending_spec,
                                    to_spec: outer_spec,
                                    route_map: route_map.into_boxed_slice(),
                                }
                            } else {
                                let origin = self.origin(span);
                                let site = self.body.semantics.exit_sites.push(ExitSite {
                                    exit: group[0].0,
                                    origin,
                                });
                                InstKind::BeginExit {
                                    site,
                                    spec: outer_spec,
                                    route_index: route_map[0].1,
                                    payload: None,
                                }
                            };
                            self.emit_val(kind, MirTy::PendingExit(outer_spec), span)
                        });
                    self.goto_pending(target, forwarded);
                }

                // If not already terminated (e.g., forwarded to an outer accessor), dispatch
                // each exit in this group to its final transfer!
                if !self.terminated {
                    if group.len() == 1 {
                        let (exit, r_idx, _) = group[0];
                        let payload =
                            route_payloads
                                .get(&r_idx)
                                .and_then(|p| p.as_ref())
                                .map(|ty| {
                                    self.emit_val(
                                        InstKind::ExtractPendingPayload {
                                            pending: current_pending.expect("represented payload"),
                                            spec: pending_spec,
                                            route_index: r_idx,
                                        },
                                        ty.clone(),
                                        span,
                                    )
                                });
                        self.emit_final_transfer(exit, payload, span);
                    } else {
                        // Only routes refined into this cleanup group are live.
                        let mut final_arms = Vec::new();
                        let mut targets_to_emit = Vec::new();
                        for &(exit, r_idx, _) in &group {
                            let bb = self.new_block();
                            final_arms.push(DispatchArm {
                                route_index: r_idx,
                                edge: Edge::goto(bb),
                            });
                            targets_to_emit.push((r_idx, bb, exit));
                        }
                        let final_disp = self.body.semantics.dispatches.push(DispatchPlan {
                            spec: pending_spec,
                            pending: current_pending,
                            arms: final_arms.into_boxed_slice(),
                        });
                        self.terminate(Terminator::DispatchPending(final_disp));
                        for (r_idx, bb, exit) in targets_to_emit {
                            self.switch_to(bb);
                            let payload =
                                route_payloads
                                    .get(&r_idx)
                                    .and_then(|p| p.as_ref())
                                    .map(|ty| {
                                        self.emit_val(
                                            InstKind::ExtractPendingPayload {
                                                pending: current_pending
                                                    .expect("represented payload"),
                                                spec: pending_spec,
                                                route_index: r_idx,
                                            },
                                            ty.clone(),
                                            span,
                                        )
                                    });
                            self.emit_final_transfer(exit, payload, span);
                        }
                    }
                }
            }
        }

        if any_reaches_after {
            self.switch_to(after_bb);
            if let (Some(outer_spec), Some(outer_p)) =
                (enclosing_provider_pending, after_outer_pending_param)
            {
                self.active_resumed_pending = Some((outer_spec, outer_p));
            }
            Some(after_param.unwrap_or_else(|| self.emit_unit(span)))
        } else {
            self.terminated = true;
            None
        }
    }

    fn emit_resume_terminator(
        &mut self,
        activation: OpenId,
        site_tag: Option<ValueId>,
        pending: Option<ValueId>,
        resume_targets: &[(u32, BlockId)],
    ) {
        let targets: Vec<ResumeTarget> = resume_targets
            .iter()
            .map(|&(site_index, target_bb)| ResumeTarget {
                site_index,
                edge: match pending {
                    Some(p) => Edge::with_args(target_bb, [p]),
                    None => Edge::goto(target_bb),
                },
            })
            .collect();
        let resume_id = self.body.semantics.resumes.push(ResumePlan {
            activation,
            site_tag,
            pending,
            targets: targets.into_boxed_slice(),
        });
        self.terminate(Terminator::Resume(resume_id));
    }

    fn run_defer(&mut self, id: DeferId) {
        if let Some((expr, depth)) = self.defers.get(&id).cloned() {
            let inner = self.gpu_scopes.split_off(depth);
            self.full_expression(expr.span, |this| this.lower_expr(&expr));
            self.gpu_scopes.extend(inner);
        }
    }

    fn emit_normal_cleanup(&mut self, steps: &[CleanupStep], span: Span) {
        for step in steps {
            if self.terminated {
                break;
            }
            match step {
                CleanupStep::DrainGpu(id) => {
                    if let Some((_, slot)) =
                        self.gpu_scopes.iter().rev().find(|(s, _)| s == id).copied()
                    {
                        self.emit_void(
                            InstKind::Effect(ObligationOp::DrainGpu {
                                slot,
                                pending: None,
                            }),
                            span,
                        );
                    }
                }
                CleanupStep::DropInitialized(local) => {
                    if let Some(&ml) = self.local_map.get(local) {
                        self.emit_void(
                            InstKind::Effect(ObligationOp::DropLocal { local: ml }),
                            span,
                        );
                    }
                }
                CleanupStep::DrainScope(local) => {
                    if let Some(&ml) = self.local_map.get(local) {
                        self.emit_void(
                            InstKind::Effect(ObligationOp::DrainScope { registrar: ml }),
                            span,
                        );
                    }
                }
                CleanupStep::EndCancelContext(id) => {
                    if let Some(&slot) = self.cancel_contexts.get(id) {
                        self.emit_void(
                            InstKind::Effect(ObligationOp::ExitCancelContext { slot }),
                            span,
                        );
                    }
                }
                CleanupStep::RunDefer(id) => self.run_defer(*id),
                CleanupStep::ReleaseArgument(id) | CleanupStep::ReleaseGuardInput(id) => {
                    self.release_temp(*id, span)
                }
                CleanupStep::ResumeAccessor(_) | CleanupStep::ProtectOutgoing => {}
            }
        }
    }

    fn goto_pending(&mut self, target: BlockId, pending: Option<ValueId>) {
        self.terminate(Terminator::Goto(match pending {
            Some(v) => Edge::with_args(target, [v]),
            None => Edge::goto(target),
        }));
    }

    // Hash-cons each step with its continuation. A block ID denotes the entire
    // remaining suffix, including its final transfer and pending type.
    fn cleanup_chain(
        &mut self,
        steps: &[CleanupStep],
        mut next: BlockId,
        spec: PendingExitId,
        prepare_crossings: bool,
        span: Span,
    ) -> BlockId {
        use CleanupAction::*;
        let saved = self.current;
        let mut actions = Vec::new();
        let target = next;
        let scopes: Vec<_> = steps
            .iter()
            .rev()
            .filter_map(|step| match step {
                CleanupStep::DrainScope(reg) if prepare_crossings => Some(self.local_map[reg]),
                _ => None,
            })
            .collect();
        for step in steps {
            actions.push(match step {
                CleanupStep::ResumeAccessor(_) => break,
                CleanupStep::DrainScope(reg) => Drain(self.local_map[reg]),
                CleanupStep::DrainGpu(id) => {
                    let Some(slot) = self.gpu_slot(*id) else {
                        continue;
                    };
                    Gpu(slot)
                }
                CleanupStep::DropInitialized(id) => Drop(self.local_map[id]),
                CleanupStep::EndCancelContext(id) => End(self.cancel_contexts[id]),
                CleanupStep::RunDefer(id) => Defer(*id),
                CleanupStep::ReleaseArgument(id) | CleanupStep::ReleaseGuardInput(id) => {
                    let Some(&(_, action)) = self.temporaries.get(id) else {
                        continue;
                    };
                    // A path-local SSA value cannot dominate the far side
                    // of a shared cancellation prefix.
                    if let Release(value) = action
                        && !scopes.is_empty()
                    {
                        let place = self.spill_temp(value, span);
                        Drop(self.body.places[place].root)
                    } else {
                        action
                    }
                }
                _ => continue,
            });
        }
        for action in actions.into_iter().rev() {
            let key = (self.caller_projections.len(), next, action);
            if let Some(&bb) = self.cleanup_blocks.get(&key) {
                next = bb;
                continue;
            }
            let bb = self.cleanup_block();
            self.switch_to(bb);
            let p = self.body.semantics.pending_specs[spec]
                .has_representation()
                .then(|| self.add_block_param(bb, MirTy::PendingExit(spec), span));
            let op = match action {
                Drain(registrar) => Some(ObligationOp::DrainScope { registrar }),
                Gpu(slot) => Some(ObligationOp::DrainGpu { slot, pending: p }),
                Drop(local) => Some(ObligationOp::DropLocal { local }),
                Release(value) => Some(ObligationOp::DropValue { value }),
                End(slot) => Some(ObligationOp::ExitCancelContext { slot }),
                Defer(id) => {
                    self.run_defer(id);
                    None
                }
            };
            if let Some(op) = op {
                self.emit_void(InstKind::Effect(op), span);
            }
            self.goto_pending(next, p);
            self.cleanup_blocks.insert(key, bb);
            next = bb;
        }
        if !scopes.is_empty() {
            next = self.cancel_chain(&scopes, spec, target, next, span);
        }
        self.switch_to(saved);
        next
    }

    // All crossed scopes must be cancelled before the first drain. Paths
    // sharing an outer scope can require different cleanup heads, so carry
    // that choice through the shared prefix, independently of the exit payload.
    fn cancel_chain(
        &mut self,
        scopes: &[LocalId],
        spec: PendingExitId,
        target: BlockId,
        head: BlockId,
        span: Span,
    ) -> BlockId {
        let represented = self.body.semantics.pending_specs[spec].has_representation();
        let key = (spec, target, scopes[0]);
        let mut routes = self.cancel_dispatch.remove(&key).unwrap_or_else(|| {
            let bb = self.cleanup_block();
            self.add_block_param(bb, MirTy::Value(self.env.int_ty()), span);
            if represented {
                self.add_block_param(bb, MirTy::PendingExit(spec), span);
            }
            self.switch_to(bb);
            self.goto_pending(head, self.body.blocks[bb].params.get(1).copied());
            CancelDispatch {
                entry: bb,
                tail: bb,
                heads: BTreeSet::from([head]),
            }
        });
        let dispatch = routes.entry;
        if routes.heads.insert(head) {
            let selector = self.body.blocks[dispatch].params[0];
            let pending = self.body.blocks[dispatch].params.get(1).copied();
            self.switch_to(routes.tail);
            let tag = self.emit_const(
                MirConstantValue::Int(head.0.into()),
                self.env.int_ty(),
                span,
            );
            let condition = self.emit_val(
                InstKind::Binary(BinaryOp::Eq, selector, tag),
                MirTy::Value(self.env.bool_ty()),
                span,
            );
            let hit = self.new_block();
            let miss = self.new_block();
            self.body.blocks[miss].terminator = self.body.blocks[routes.tail].terminator.clone();
            self.mark_selection(miss);
            self.terminate(Terminator::Branch {
                condition,
                yes: Edge::goto(hit),
                no: Edge::goto(miss),
            });
            self.switch_to(hit);
            self.goto_pending(head, pending);
            routes.tail = miss;
        }
        self.cancel_dispatch.insert(key, routes);

        let mut next = dispatch;
        for &registrar in scopes {
            let key = (registrar, next, spec);
            if let Some(&bb) = self.cancel_blocks.get(&key) {
                next = bb;
                continue;
            }
            let bb = self.cleanup_block();
            self.switch_to(bb);
            let selector = self.add_block_param(bb, MirTy::Value(self.env.int_ty()), span);
            let mut args = vec![selector];
            if represented {
                let pending = self.add_block_param(bb, MirTy::PendingExit(spec), span);
                args.push(self.emit_val(
                    InstKind::PrepareCrossing {
                        pending,
                        scope: registrar,
                    },
                    MirTy::PendingExit(spec),
                    span,
                ));
            }
            self.emit_void(
                InstKind::Effect(ObligationOp::CancelScope { registrar }),
                span,
            );
            self.terminate(Terminator::Goto(Edge::with_args(next, args)));
            self.cancel_blocks.insert(key, bb);
            next = bb;
        }
        let entry = self.cleanup_block();
        self.switch_to(entry);
        let mut args = vec![self.emit_const(
            MirConstantValue::Int(head.0.into()),
            self.env.int_ty(),
            span,
        )];
        if represented {
            args.push(self.add_block_param(entry, MirTy::PendingExit(spec), span));
        }
        self.terminate(Terminator::Goto(Edge::with_args(next, args)));
        entry
    }

    fn alloc_gpu(&mut self, id: usize, span: Span) -> LocalId {
        self.alloc_temp_local(
            &format!("__gpu_scope_{id}"),
            self.env.ptr_ty(),
            LocalKind::GpuRegistrar { scope_id: id },
            span,
        )
    }
    fn gpu_slot(&self, id: usize) -> Option<LocalId> {
        self.gpu_scopes
            .iter()
            .rev()
            .find(|(g, _)| *g == id)
            .map(|(_, s)| *s)
    }

    fn lower_exit_transfer(
        &mut self,
        steps: &[CleanupStep],
        exit: Exit,
        payload: Option<ValueId>,
        payload_ty: Option<&Type>,
        span: Span,
    ) {
        let depth = match exit {
            Exit::Break(id) | Exit::Continue(id) => {
                self.loops.get(&id).map_or(0, |l| l.temporary_depth)
            }
            _ => 0,
        };
        let mut abandoned = Vec::new();
        for &(id, _) in self.backings[depth..].iter().rev() {
            if !steps.iter().any(|s| matches!(s, CleanupStep::ReleaseArgument(e) | CleanupStep::ReleaseGuardInput(e) if *e == id)) {
                abandoned.push(CleanupStep::ReleaseArgument(id));
            }
        }
        let steps = if abandoned.is_empty() {
            steps
        } else {
            // Merge prepared owners and projection backings in reverse
            // evaluation order. A moved field precedes its backing on exit,
            // but a later argument's backing precedes both. Never reorder
            // across a lexical cleanup or an accessor boundary.
            let count = steps
                .iter()
                .take_while(|s| {
                    matches!(
                        s,
                        CleanupStep::ProtectOutgoing
                            | CleanupStep::ReleaseArgument(_)
                            | CleanupStep::ReleaseGuardInput(_)
                    )
                })
                .count();
            abandoned.splice(..0, steps[..count].iter().cloned());
            abandoned.sort_by_key(|step| {
                std::cmp::Reverse(match step {
                    CleanupStep::ReleaseArgument(id) | CleanupStep::ReleaseGuardInput(id) => self
                        .temporaries
                        .get(id)
                        .map_or(0, |&(position, _)| position),
                    _ => usize::MAX,
                })
            });
            abandoned.extend_from_slice(&steps[count..]);
            &abandoned
        };
        let projection = steps.iter().find_map(|s| match s {
            CleanupStep::ResumeAccessor(id) => self
                .caller_projections
                .iter()
                .rev()
                .find(|p| p.checked_binding == *id),
            _ => None,
        });
        let gpu_slots_crossed: BTreeSet<LocalId> = steps
            .iter()
            .filter_map(|s| match s {
                CleanupStep::DrainGpu(id) => self.gpu_slot(*id),
                _ => None,
            })
            .collect();

        let (spec, target, route_index) = if let Some(p) = projection {
            let spec = p.pending_spec;
            self.body.semantics.pending_specs[spec]
                .allowed_gpu_slots
                .extend(gpu_slots_crossed);
            (spec, p.resume_entry_bb, p.exit_routes[&exit])
        } else {
            if !steps.iter().any(|s| {
                matches!(
                    s,
                    CleanupStep::DrainScope(_)
                        | CleanupStep::ReleaseArgument(_)
                        | CleanupStep::ReleaseGuardInput(_)
                        | CleanupStep::RunDefer(_)
                        | CleanupStep::DrainGpu(_)
                        | CleanupStep::DropInitialized(_)
                        | CleanupStep::EndCancelContext(_)
                )
            }) {
                return self.emit_final_transfer(exit, payload, span);
            }
            let loop_target = match exit {
                Exit::Break(id) => Some(self.loops[&id].merge),
                Exit::Continue(id) => Some(self.loops[&id].continuing),
                _ => None,
            };
            let key = ExitKey {
                provider: self.provider_stack.last().map(|p| p.activation),
                resumed: self.active_resumed_pending.map(|(_, v)| v),
                exit,
                loop_target,
                payload: payload_ty.cloned(),
                gpu_slots: gpu_slots_crossed,
            };
            if let Some(&(spec, target)) = self.ordinary_exits.get(&key) {
                (spec, target, 0)
            } else {
                let ty = payload_ty
                    .map(|t| self.resolve_ty(t))
                    .filter(|t| !self.env.is_void(t))
                    .map(MirTy::Value);
                let spec = self.body.semantics.pending_specs.push(PendingExitSpec {
                    routes: Box::new([PendingRouteSpec {
                        route: PendingRoute::Exit(exit),
                        payload_ty: ty.clone(),
                    }]),
                    allowed_gpu_slots: key.gpu_slots.clone(),
                });
                let saved = self.current;
                let target = self.cleanup_block();
                self.switch_to(target);
                let p = self.body.semantics.pending_specs[spec]
                    .has_representation()
                    .then(|| self.add_block_param(target, MirTy::PendingExit(spec), span));
                let value = ty.map(|ty| {
                    self.emit_val(
                        InstKind::ExtractPendingPayload {
                            pending: p.unwrap(),
                            spec,
                            route_index: 0,
                        },
                        ty,
                        span,
                    )
                });
                self.emit_final_transfer(exit, value, span);
                self.switch_to(saved);
                self.ordinary_exits.insert(key, (spec, target));
                (spec, target, 0)
            }
        };
        let pending = self.body.semantics.pending_specs[spec]
            .has_representation()
            .then(|| {
                let origin = self.origin(span);
                let site = self
                    .body
                    .semantics
                    .exit_sites
                    .push(ExitSite { exit, origin });
                let payload = match self.body.semantics.pending_specs[spec].routes
                    [route_index as usize]
                    .payload_ty
                {
                    Some(MirTy::PendingExit(outer)) => Some(self.provider_pending(outer, span)),
                    Some(_) => payload,
                    None => None,
                };
                self.emit_val(
                    InstKind::BeginExit {
                        site,
                        spec,
                        route_index,
                        payload,
                    },
                    MirTy::PendingExit(spec),
                    span,
                )
            });
        let entry = self.cleanup_chain(steps, target, spec, true, span);
        self.goto_pending(entry, pending);
    }

    fn emit_final_transfer(&mut self, exit: Exit, payload: Option<ValueId>, span: Span) {
        let local_loop =
            matches!(exit,Exit::Break(id)|Exit::Continue(id) if self.loops.contains_key(&id));
        if !local_loop && let Some(pf) = self.provider_stack.last() {
            let finish_block = pf.finish_block;
            let finish_pending = pf.finish_pending_param;
            let finish_result = pf.finish_result_param;
            let result_ty = pf.result_ty.clone();
            let pending_spec = pf.pending_spec;
            let mut args = Vec::new();
            if finish_pending.is_some() {
                let pv = payload
                    .filter(|v| self.body.values[*v].ty == MirTy::PendingExit(pending_spec))
                    .or_else(|| self.active_resumed_pending.map(|(_, v)| v))
                    .unwrap_or_else(|| {
                        let origin = self.origin(span);
                        let site = self
                            .body
                            .semantics
                            .exit_sites
                            .push(ExitSite { exit, origin });
                        self.emit_val(
                            InstKind::BeginExit {
                                site,
                                spec: pending_spec,
                                route_index: 0,
                                payload: None,
                            },
                            MirTy::PendingExit(pending_spec),
                            span,
                        )
                    });
                args.push(pv);
            }
            if finish_result.is_some() {
                let rv = match exit {
                    Exit::ReturnOk => {
                        let p = payload.unwrap_or_else(|| self.emit_unit(span));
                        self.emit_val(
                            InstKind::Aggregate(
                                AggregateKind::Variant(VariantId::Ok),
                                Box::new([p]),
                            ),
                            MirTy::Value(result_ty),
                            span,
                        )
                    }
                    Exit::Fail => {
                        let p = payload.unwrap_or_else(|| self.emit_unit(span));
                        self.emit_val(
                            InstKind::Aggregate(
                                AggregateKind::Variant(VariantId::Err),
                                Box::new([p]),
                            ),
                            MirTy::Value(result_ty),
                            span,
                        )
                    }
                    _ => payload.unwrap_or_else(|| self.emit_unit(span)),
                };
                args.push(rv);
            }
            self.terminate(Terminator::Goto(Edge::with_args(finish_block, args)));
            return;
        }

        match exit {
            Exit::Return => {
                if self.env.is_void(&self.body.return_ty) {
                    self.terminate(Terminator::Return(None));
                } else {
                    let v = payload.unwrap_or_else(|| self.emit_unit(span));
                    self.terminate(Terminator::Return(Some(v)));
                }
            }
            Exit::ReturnOk => {
                let p = payload.unwrap_or_else(|| self.emit_unit(span));
                let wrapped = self.emit_val(
                    InstKind::Aggregate(AggregateKind::Variant(VariantId::Ok), Box::new([p])),
                    MirTy::Value(self.body.return_ty.clone()),
                    span,
                );
                self.terminate(Terminator::Return(Some(wrapped)));
            }
            Exit::Fail => {
                let p = payload.unwrap_or_else(|| self.emit_unit(span));
                let wrapped = self.emit_val(
                    InstKind::Aggregate(AggregateKind::Variant(VariantId::Err), Box::new([p])),
                    MirTy::Value(self.body.return_ty.clone()),
                    span,
                );
                self.terminate(Terminator::Return(Some(wrapped)));
            }
            Exit::ReturnNone => {
                let wrapped = self.emit_val(
                    InstKind::Aggregate(AggregateKind::Variant(VariantId::None), Box::new([])),
                    MirTy::Value(self.body.return_ty.clone()),
                    span,
                );
                self.terminate(Terminator::Return(Some(wrapped)));
            }
            Exit::Report => {
                if let Some(p) = payload {
                    self.emit_void(
                        InstKind::Effect(ObligationOp::ReportError { value: p }),
                        span,
                    );
                }
                self.terminate(Terminator::Return(None));
            }
            Exit::Break(loop_id) => {
                let target = self.loops[&loop_id].merge;
                let edge = if self.body.blocks[target].params.is_empty() {
                    Edge::goto(target)
                } else {
                    Edge::with_args(target, [payload.unwrap_or_else(|| self.emit_unit(span))])
                };
                self.terminate(Terminator::Goto(edge));
            }
            Exit::Continue(loop_id) => {
                let target = self.loops[&loop_id].continuing;
                self.terminate(Terminator::Goto(Edge::goto(target)));
            }
        }
    }
}

fn count_yields_in_block(block: &CheckedBlock) -> u32 {
    let mut count = 0;
    for stmt in &block.statements {
        match stmt {
            CheckedStmt::Yield(_) | CheckedStmt::YieldIfPresent(_) => count += 1,
            CheckedStmt::Bind {
                value, otherwise, ..
            } => {
                count += count_yields_in_expr(value);
                if let Some(b) = otherwise {
                    count += count_yields_in_block(b);
                }
            }
            CheckedStmt::Assign { value, .. }
            | CheckedStmt::Defer(_, value)
            | CheckedStmt::Expression(value) => {
                count += count_yields_in_expr(value);
            }
        }
    }
    if let Some(tail) = &block.tail {
        count += count_yields_in_expr(tail);
    }
    count
}

fn count_yields_in_expr(expr: &CheckedExpr) -> u32 {
    match &expr.kind {
        Expr::Block(b) | Expr::Scope { body: b, .. } => count_yields_in_block(b),
        Expr::If(_, then_b, else_e, _) => {
            count_yields_in_block(then_b) + else_e.as_deref().map_or(0, count_yields_in_expr)
        }
        Expr::Match(_, arms) => arms.iter().map(|a| count_yields_in_expr(&a.body)).sum(),
        Expr::Loop(_, _, body, _) => count_yields_in_block(body),
        Expr::WithProjection {
            body, otherwise, ..
        } => count_yields_in_block(body) + otherwise.as_deref().map_or(0, count_yields_in_expr),
        Expr::Catch(v, arm) => count_yields_in_expr(v) + count_yields_in_expr(&arm.body),
        Expr::Coalesce(a, b) => count_yields_in_expr(a) + count_yields_in_expr(b),
        _ => 0,
    }
}

#[derive(Default)]
struct Crossings {
    exits: BTreeMap<Exit, (Option<Type>, Vec<CleanupStep>)>,
    gpu: BTreeSet<usize>,
}
fn collect_crossing_exits(block: &CheckedBlock, binding: CheckedLocalId, out: &mut Crossings) {
    for stmt in &block.statements {
        match stmt {
            CheckedStmt::Bind {
                value, otherwise, ..
            } => {
                collect_crossing_exits_expr(value, binding, out);
                if let Some(b) = otherwise {
                    collect_crossing_exits(b, binding, out);
                }
            }
            CheckedStmt::Assign { place, value, .. } => {
                collect_crossing_exits_expr(value, binding, out);
                for proj in &place.projections {
                    if let Projection::Index(e) = proj {
                        collect_crossing_exits_expr(e, binding, out)
                    }
                }
            }
            CheckedStmt::Defer(_, value)
            | CheckedStmt::Expression(value)
            | CheckedStmt::Yield(value)
            | CheckedStmt::YieldIfPresent(value) => {
                collect_crossing_exits_expr(value, binding, out);
            }
        }
    }
    if let Some(tail) = &block.tail {
        collect_crossing_exits_expr(tail, binding, out);
    }
    if let Some(exit) = block.exit {
        record_crossing_cleanup(
            &block.cleanup,
            binding,
            exit,
            block.tail.as_deref().map(|t| t.ty.clone()),
            out,
        );
    }
}

fn collect_crossing_exits_expr(expr: &CheckedExpr, binding: CheckedLocalId, out: &mut Crossings) {
    match &expr.kind {
        Expr::Block(b) => collect_crossing_exits(b, binding, out),
        Expr::Scope { deadline, body, .. } => {
            if let Some(d) = deadline {
                collect_crossing_exits_expr(d, binding, out)
            }
            collect_crossing_exits(body, binding, out);
        }
        Expr::Spawn {
            registrar, task, ..
        } => {
            collect_crossing_exits_expr(registrar, binding, out);
            collect_crossing_exits_expr(task, binding, out)
        }
        Expr::Place(p) => {
            for proj in &p.projections {
                if let Projection::Index(e) = proj {
                    collect_crossing_exits_expr(e, binding, out)
                }
            }
        }
        Expr::Tuple(xs) | Expr::Array(xs) => {
            for e in xs {
                collect_crossing_exits_expr(e, binding, out)
            }
        }
        Expr::Record(_, xs) | Expr::Variant(_, xs) => {
            for (_, e) in xs {
                collect_crossing_exits_expr(e, binding, out)
            }
        }
        Expr::Range { start, end, .. } => {
            for e in start.iter().chain(end) {
                collect_crossing_exits_expr(e, binding, out)
            }
        }
        Expr::Closure(xs) => {
            for c in xs {
                collect_crossing_exits_expr(&c.value, binding, out)
            }
        }
        Expr::If(cond, then_b, else_e, _) => {
            match cond.as_ref() {
                CheckedCondition::Value(e) | CheckedCondition::Let(_, e) => {
                    collect_crossing_exits_expr(e, binding, out);
                }
                CheckedCondition::Comptime(ComptimePredicate::Scalar(e)) => {
                    collect_crossing_exits_expr(e, binding, out);
                }
                CheckedCondition::Comptime(_) => {}
            }
            collect_crossing_exits(then_b, binding, out);
            if let Some(e) = else_e {
                collect_crossing_exits_expr(e, binding, out);
            }
        }
        Expr::Match(s, arms) => {
            collect_crossing_exits_expr(s, binding, out);
            for arm in arms {
                if let Some(g) = &arm.guard {
                    collect_crossing_exits_expr(g, binding, out);
                }
                collect_crossing_exits_expr(&arm.body, binding, out);
            }
        }
        Expr::Loop(_, head, body, _) => {
            match &**head {
                CheckedLoopHead::Expanded(xs) => {
                    for b in xs {
                        collect_crossing_exits(b, binding, out)
                    }
                }
                CheckedLoopHead::For(_, e) | CheckedLoopHead::ComptimeFor(_, e) => {
                    collect_crossing_exits_expr(e, binding, out)
                }
                CheckedLoopHead::While(c) | CheckedLoopHead::Cursor(c) => match c {
                    CheckedCondition::Let(_, e) | CheckedCondition::Value(e) => {
                        collect_crossing_exits_expr(e, binding, out)
                    }
                    CheckedCondition::Comptime(ComptimePredicate::Scalar(e)) => {
                        collect_crossing_exits_expr(e, binding, out)
                    }
                    _ => {}
                },
                CheckedLoopHead::Loop => {}
            }
            collect_crossing_exits(body, binding, out);
        }
        Expr::WithProjection {
            args,
            body,
            otherwise,
            ..
        } => {
            for a in args {
                collect_crossing_exits_expr(&a.value, binding, out);
            }
            collect_crossing_exits(body, binding, out);
            if let Some(e) = otherwise {
                collect_crossing_exits_expr(e, binding, out);
            }
        }
        Expr::Propagate {
            value,
            failure,
            cleanup,
        } => {
            collect_crossing_exits_expr(value, binding, out);
            let err_ty = match &value.ty {
                Type::Result { err, .. } => Some((**err).clone()),
                _ => None,
            };
            let exit = failure.unwrap_or(if err_ty.is_some() {
                Exit::Fail
            } else {
                Exit::ReturnNone
            });
            record_crossing_cleanup(cleanup, binding, exit, err_ty, out);
        }
        Expr::Catch(v, arm) => {
            collect_crossing_exits_expr(v, binding, out);
            if let Some(g) = &arm.guard {
                collect_crossing_exits_expr(g, binding, out)
            }
            collect_crossing_exits_expr(&arm.body, binding, out);
        }
        Expr::Coalesce(a, b) | Expr::Binary(_, a, b) => {
            collect_crossing_exits_expr(a, binding, out);
            collect_crossing_exits_expr(b, binding, out);
        }
        Expr::Project(a, proj) => {
            collect_crossing_exits_expr(a, binding, out);
            if let Projection::Index(e) = proj {
                collect_crossing_exits_expr(e, binding, out)
            }
        }
        Expr::Unary(_, a) | Expr::Repeat(a, _) => {
            collect_crossing_exits_expr(a, binding, out);
        }
        Expr::Call(target, args) => {
            if let CallTarget::Callable { callee, .. } = target {
                collect_crossing_exits_expr(callee, binding, out)
            }
            for a in args {
                collect_crossing_exits_expr(&a.value, binding, out);
            }
        }
        Expr::Transfer {
            exit,
            value,
            cleanup,
        } => {
            if let Some(v) = value {
                collect_crossing_exits_expr(v, binding, out);
            }
            record_crossing_cleanup(
                cleanup,
                binding,
                *exit,
                value.as_deref().map(|v| v.ty.clone()),
                out,
            );
        }
        Expr::Literal(_)
        | Expr::Const(_)
        | Expr::ConstParam(_)
        | Expr::ConstValue(_)
        | Expr::FunctionAddress(..) => {}
    }
}

fn record_crossing_cleanup(
    cleanup: &[CleanupStep],
    binding: CheckedLocalId,
    exit: Exit,
    payload_ty: Option<Type>,
    out: &mut Crossings,
) {
    if let Some(pos) = cleanup
        .iter()
        .position(|s| *s == CleanupStep::ResumeAccessor(binding))
    {
        for step in cleanup {
            if let CleanupStep::DrainGpu(id) = step {
                out.gpu.insert(*id);
            }
        }
        out.exits
            .entry(exit)
            .or_insert_with(|| (payload_ty, cleanup[pos + 1..].to_vec()));
    }
}

fn block_can_fallthrough(block: &CheckedBlock) -> bool {
    if block.exit.is_some() {
        return false;
    }
    for stmt in &block.statements {
        if let CheckedStmt::Expression(e) = stmt
            && matches!(e.kind, Expr::Transfer { .. })
        {
            return false;
        }
    }
    if let Some(tail) = &block.tail {
        return !matches!(tail.kind, Expr::Transfer { .. }) && !matches!(tail.ty, Type::Never);
    }
    true
}
